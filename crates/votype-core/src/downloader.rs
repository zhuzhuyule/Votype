//! Foolproof resumable model downloader:
//! - Mandatory `User-Agent` (prevents ModelScope LFS HTTP 403)
//! - `connect_timeout(15s)` + `read_timeout(60s)` with NO whole-package total timeout
//! - `.partial` HTTP Range resumable download
//! - Streaming SHA256 verification prior to atomic rename
//! - Multi-mirror fallback (ModelScope / HuggingFace / Blob mirror)

use crate::error::{CoreError, CoreResult};
use crate::paths::{AppPaths, LEGACY_BUNDLE_ID};
use futures_util::StreamExt;
use reqwest::header::{RANGE, USER_AGENT};
use reqwest::{Client, StatusCode};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};
use tokio::fs::{self, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DOWNLOADER_USER_AGENT: &str = "Votype-Next/0.1 (macOS; ResumableModelDownloader)";
pub const CONNECT_TIMEOUT_SECS: u64 = 15;
pub const READ_TIMEOUT_SECS: u64 = 60;
/// Persisted large-file SHA256 cache filename inside the `com.votype.app` data directory.
pub const MODEL_FILE_HASHES_FILENAME: &str = "model-file-hashes.json";
/// Only files >= 1 MiB participate in the `(size_bytes, mtime_secs)` SHA256 cache.
pub const SHA256_CACHE_MIN_BYTES: u64 = 1024 * 1024;

static HASH_CACHE_IO_LOCK: OnceLock<StdMutex<()>> = OnceLock::new();
static HASH_CACHE_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct DownloadSpec {
    pub urls: Vec<String>,
    pub destination: PathBuf,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub resumed: bool,
}

#[derive(Debug, Clone)]
pub struct DownloadResult {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub resumed: bool,
    pub source_url: String,
}

/// Builds the canonical model download HTTP client.
/// Explicitly omits `.timeout(...)` so multi-GB weights on slow links never hit a total deadline.
pub fn build_download_client() -> CoreResult<Client> {
    let client = Client::builder()
        .user_agent(DOWNLOADER_USER_AGENT)
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .read_timeout(Duration::from_secs(READ_TIMEOUT_SECS))
        .build()?;
    Ok(client)
}

pub fn partial_path_for(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(".partial");
    PathBuf::from(os)
}

pub async fn compute_file_sha256(path: &Path) -> CoreResult<String> {
    let mut file = fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Returns `<data_dir>/model-file-hashes.json`.
pub fn model_file_hashes_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MODEL_FILE_HASHES_FILENAME)
}

/// Returns the default `com.votype.app/model-file-hashes.json` path.
pub fn default_model_file_hashes_path() -> PathBuf {
    model_file_hashes_path(&AppPaths::system_default().data_dir)
}

fn cache_path_for_file(file_path: &Path) -> PathBuf {
    if let Some(parent) = file_path.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some("models") {
            if let Some(data_dir) = parent.parent() {
                let is_legacy = data_dir
                    .components()
                    .any(|c| c.as_os_str() == LEGACY_BUNDLE_ID);
                if !is_legacy {
                    return model_file_hashes_path(data_dir);
                }
            }
        }
    }
    default_model_file_hashes_path()
}

/// Extracts the `(size_bytes, mtime_secs)` cache key for regular files >= 1 MiB.
/// Returns `Ok(None)` for files smaller than 1 MiB (bypassed) or non-regular files.
pub fn hash_cache_key_for_file(path: &Path) -> CoreResult<Option<(u64, u64)>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Ok(None);
    }
    let size_bytes = meta.len();
    if size_bytes < SHA256_CACHE_MIN_BYTES {
        return Ok(None);
    }
    let mtime_secs = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(Some((size_bytes, mtime_secs)))
}

fn format_cache_key(size_bytes: u64, mtime_secs: u64) -> String {
    format!("{size_bytes}:{mtime_secs}")
}

fn read_hash_cache_map(cache_path: &Path) -> BTreeMap<String, String> {
    let Ok(raw) = std::fs::read_to_string(cache_path) else {
        return BTreeMap::new();
    };
    serde_json::from_str::<BTreeMap<String, String>>(&raw).unwrap_or_default()
}

fn write_hash_cache_map(cache_path: &Path, map: &BTreeMap<String, String>) -> CoreResult<()> {
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = HASH_CACHE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_name = format!(".{MODEL_FILE_HASHES_FILENAME}.tmp.{pid}.{seq}");
    let tmp_path = cache_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));

    let payload = serde_json::to_string_pretty(map)?;
    std::fs::write(&tmp_path, payload)?;
    std::fs::rename(&tmp_path, cache_path)?;
    Ok(())
}

/// Persists a verified SHA256 in the specified `model-file-hashes.json` keyed solely by
/// `(size_bytes, mtime_secs)` (NOT path, so atomic temp-file renames keep cache entries valid).
///
/// Returns `Ok(true)` if persisted, or `Ok(false)` if bypassed (file `< 1 MiB`).
pub fn record_sha256_at(cache_path: &Path, file_path: &Path, sha256: &str) -> CoreResult<bool> {
    let Some((size_bytes, mtime_secs)) = hash_cache_key_for_file(file_path)? else {
        return Ok(false);
    };
    let key = format_cache_key(size_bytes, mtime_secs);
    let normalized = sha256.trim().to_ascii_lowercase();

    let lock = HASH_CACHE_IO_LOCK.get_or_init(|| StdMutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = read_hash_cache_map(cache_path);
    map.insert(key, normalized);
    write_hash_cache_map(cache_path, &map)?;
    Ok(true)
}

/// Persists a verified SHA256 into the inferred Votype `model-file-hashes.json`.
pub fn record_sha256(file_path: &Path, sha256: &str) -> CoreResult<bool> {
    let cache_path = cache_path_for_file(file_path);
    record_sha256_at(&cache_path, file_path, sha256)
}

/// Fast `stat`-only cache lookup against an explicit `model-file-hashes.json`.
/// Always returns `Ok(None)` for files `< 1 MiB`.
pub fn lookup_cached_sha256_at(cache_path: &Path, file_path: &Path) -> CoreResult<Option<String>> {
    let Some((size_bytes, mtime_secs)) = hash_cache_key_for_file(file_path)? else {
        return Ok(None);
    };
    let key = format_cache_key(size_bytes, mtime_secs);

    let lock = HASH_CACHE_IO_LOCK.get_or_init(|| StdMutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let map = read_hash_cache_map(cache_path);
    Ok(map.get(&key).cloned())
}

/// Fast `stat`-only cache lookup against the inferred Votype `model-file-hashes.json`.
pub fn lookup_cached_sha256(file_path: &Path) -> CoreResult<Option<String>> {
    let cache_path = cache_path_for_file(file_path);
    lookup_cached_sha256_at(&cache_path, file_path)
}

/// Computes SHA256 with `(size_bytes, mtime_secs)` caching at `cache_path` for files >= 1 MiB.
/// Returns `(sha256, cache_hit)`.
pub async fn compute_file_sha256_cached_at(
    cache_path: &Path,
    file_path: &Path,
) -> CoreResult<(String, bool)> {
    if let Some(cached) = lookup_cached_sha256_at(cache_path, file_path)? {
        return Ok((cached, true));
    }
    let actual = compute_file_sha256(file_path).await?;
    let _ = record_sha256_at(cache_path, file_path, &actual);
    Ok((actual, false))
}

/// Computes SHA256 with `(size_bytes, mtime_secs)` caching in the inferred Votype data dir.
/// Returns `(sha256, cache_hit)`.
pub async fn compute_file_sha256_cached(file_path: &Path) -> CoreResult<(String, bool)> {
    let cache_path = cache_path_for_file(file_path);
    compute_file_sha256_cached_at(&cache_path, file_path).await
}

pub async fn download_with_resume<F>(
    spec: &DownloadSpec,
    mut on_progress: F,
) -> CoreResult<DownloadResult>
where
    F: FnMut(DownloadProgress),
{
    if spec.urls.is_empty() {
        return Err(CoreError::InvalidArgument(
            "download spec requires at least one URL".into(),
        ));
    }
    if let Some(parent) = spec.destination.parent() {
        fs::create_dir_all(parent).await?;
    }

    let client = build_download_client()?;
    let partial = partial_path_for(&spec.destination);
    let mut last_err: Option<CoreError> = None;

    for url in &spec.urls {
        match download_single_url(
            &client,
            url,
            &partial,
            &spec.destination,
            spec.expected_sha256.as_deref(),
            &mut on_progress,
        )
        .await
        {
            Ok(res) => return Ok(res),
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    Err(last_err
        .unwrap_or_else(|| CoreError::InvalidArgument("all download mirrors failed".into())))
}

async fn download_single_url<F>(
    client: &Client,
    url: &str,
    partial: &Path,
    dest: &Path,
    expected_sha256: Option<&str>,
    on_progress: &mut F,
) -> CoreResult<DownloadResult>
where
    F: FnMut(DownloadProgress),
{
    let existing_len = fs::metadata(partial).await.map(|m| m.len()).unwrap_or(0);

    let mut req = client.get(url).header(USER_AGENT, DOWNLOADER_USER_AGENT);
    if existing_len > 0 {
        req = req.header(RANGE, format!("bytes={existing_len}-"));
    }

    let resp = req.send().await?;
    let status = resp.status();

    let (resumed, mut downloaded, total_bytes, mut file) =
        if status == StatusCode::PARTIAL_CONTENT && existing_len > 0 {
            let total = resp
                .content_length()
                .map(|rem| rem.saturating_add(existing_len));
            let f = OpenOptions::new().append(true).open(partial).await?;
            (true, existing_len, total, f)
        } else if status == StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
            // Already completely downloaded in `.partial`; verify SHA256 directly.
            let sha = compute_file_sha256(partial).await?;
            verify_sha256_or_remove(partial, expected_sha256, &sha).await?;
            fs::rename(partial, dest).await?;
            let _ = record_sha256(dest, &sha);
            return Ok(DownloadResult {
                path: dest.to_path_buf(),
                bytes: existing_len,
                sha256: sha,
                resumed: true,
                source_url: url.to_string(),
            });
        } else if status.is_success() {
            let total = resp.content_length();
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(partial)
                .await?;
            (false, 0u64, total, f)
        } else {
            return Err(CoreError::InvalidArgument(format!(
                "download failed with HTTP {} for {}",
                status.as_u16(),
                url
            )));
        };

    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(DownloadProgress {
            downloaded_bytes: downloaded,
            total_bytes,
            resumed,
        });
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    let actual_sha = compute_file_sha256(partial).await?;
    verify_sha256_or_remove(partial, expected_sha256, &actual_sha).await?;
    fs::rename(partial, dest).await?;
    let _ = record_sha256(dest, &actual_sha);

    Ok(DownloadResult {
        path: dest.to_path_buf(),
        bytes: downloaded,
        sha256: actual_sha,
        resumed,
        source_url: url.to_string(),
    })
}

async fn verify_sha256_or_remove(
    partial: &Path,
    expected: Option<&str>,
    actual: &str,
) -> CoreResult<()> {
    if let Some(exp) = expected {
        if !exp.eq_ignore_ascii_case(actual) {
            let _ = fs::remove_file(partial).await;
            return Err(CoreError::ChecksumMismatch {
                expected: exp.to_string(),
                actual: actual.to_string(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode as AxStatus};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use axum::Router;
    use std::sync::Arc;
    use tempfile::tempdir;

    #[tokio::test]
    async fn enforces_user_agent_resumes_partial_and_verifies_sha256() {
        let payload: Arc<Vec<u8>> = Arc::new((0..4096u32).map(|i| (i % 251) as u8).collect());
        let expected_sha = {
            let mut h = Sha256::new();
            h.update(payload.as_slice());
            format!("{:x}", h.finalize())
        };

        let app = Router::new()
            .route(
                "/model.gguf",
                get(
                    |State(data): State<Arc<Vec<u8>>>, headers: HeaderMap| async move {
                        // Simulate ModelScope LFS 403 when User-Agent is missing
                        let ua = headers
                            .get(USER_AGENT)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if ua.is_empty() {
                            return (AxStatus::FORBIDDEN, Vec::new()).into_response();
                        }
                        if let Some(range_hdr) = headers.get(RANGE).and_then(|v| v.to_str().ok()) {
                            if let Some(start_str) = range_hdr
                                .strip_prefix("bytes=")
                                .and_then(|s| s.strip_suffix('-'))
                            {
                                if let Ok(start) = start_str.parse::<usize>() {
                                    if start < data.len() {
                                        return (AxStatus::PARTIAL_CONTENT, data[start..].to_vec())
                                            .into_response();
                                    }
                                }
                            }
                        }
                        (AxStatus::OK, (*data).clone()).into_response()
                    },
                ),
            )
            .with_state(payload.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = tempdir().unwrap();
        let dest = dir.path().join("model.gguf");
        let partial = partial_path_for(&dest);
        // Seed first 1024 bytes as an interrupted download
        std::fs::write(&partial, &payload[..1024]).unwrap();

        let spec = DownloadSpec {
            urls: vec![format!("http://{addr}/model.gguf")],
            destination: dest.clone(),
            expected_sha256: Some(expected_sha.clone()),
        };

        let mut seen_resumed = false;
        let res = download_with_resume(&spec, |p| {
            if p.resumed {
                seen_resumed = true;
            }
        })
        .await
        .unwrap();

        assert!(res.resumed);
        assert!(seen_resumed);
        assert_eq!(res.bytes, 4096);
        assert_eq!(res.sha256, expected_sha);
        assert!(dest.is_file());
        assert!(!partial.exists());

        server.abort();
    }

    #[tokio::test]
    async fn sha256_cache_hits_across_atomic_rename_invalidates_on_mtime_and_size_and_bypasses_small_files(
    ) {
        let dir = tempdir().unwrap();
        let cache_path = model_file_hashes_path(dir.path());

        // 1. Files < 1 MiB bypass the cache completely
        let small_file = dir.path().join("small.bin");
        std::fs::write(
            &small_file,
            vec![0xABu8; (SHA256_CACHE_MIN_BYTES - 1) as usize],
        )
        .unwrap();
        assert_eq!(hash_cache_key_for_file(&small_file).unwrap(), None);
        assert!(!record_sha256_at(&cache_path, &small_file, "deadbeef").unwrap());
        assert!(!cache_path.exists());
        assert_eq!(
            lookup_cached_sha256_at(&cache_path, &small_file).unwrap(),
            None
        );
        let (_, hit_small) = compute_file_sha256_cached_at(&cache_path, &small_file)
            .await
            .unwrap();
        assert!(!hit_small);
        assert!(!cache_path.exists());

        // 2. Files >= 1 MiB record by (size_bytes, mtime_secs) and survive atomic temp-file rename
        let temp_file = dir.path().join("model.gguf.partial");
        let final_file = dir.path().join("model.gguf");
        let big_data = vec![0x42u8; SHA256_CACHE_MIN_BYTES as usize];
        std::fs::write(&temp_file, &big_data).unwrap();
        let expected_sha = compute_file_sha256(&temp_file).await.unwrap();

        assert!(record_sha256_at(&cache_path, &temp_file, &expected_sha).unwrap());
        assert!(cache_path.is_file());

        // Atomic rename to final path MUST still hit cache because key is (size, mtime), NOT path
        std::fs::rename(&temp_file, &final_file).unwrap();
        assert_eq!(
            lookup_cached_sha256_at(&cache_path, &final_file).unwrap(),
            Some(expected_sha.clone())
        );
        let (cached_sha, was_hit) = compute_file_sha256_cached_at(&cache_path, &final_file)
            .await
            .unwrap();
        assert!(was_hit);
        assert_eq!(cached_sha, expected_sha);

        // 3. Changing mtime invalidates cache even when size is identical
        let shifted_time =
            std::fs::metadata(&final_file).unwrap().modified().unwrap() + Duration::from_secs(120);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&final_file)
            .unwrap()
            .set_modified(shifted_time)
            .unwrap();
        assert_eq!(
            lookup_cached_sha256_at(&cache_path, &final_file).unwrap(),
            None
        );

        // Re-record at new mtime, then verify changing file size invalidates cache
        assert!(record_sha256_at(&cache_path, &final_file, &expected_sha).unwrap());
        assert_eq!(
            lookup_cached_sha256_at(&cache_path, &final_file).unwrap(),
            Some(expected_sha)
        );
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&final_file)
                .unwrap();
            f.write_all(b"!").unwrap();
            f.set_modified(shifted_time).unwrap();
        }
        assert_eq!(
            lookup_cached_sha256_at(&cache_path, &final_file).unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn download_with_resume_records_large_file_sha256_for_instant_post_download_verification()
    {
        let payload: Arc<Vec<u8>> = Arc::new(
            (0..(SHA256_CACHE_MIN_BYTES as usize + 256))
                .map(|i| (i % 251) as u8)
                .collect(),
        );
        let expected_sha = {
            let mut h = Sha256::new();
            h.update(payload.as_slice());
            format!("{:x}", h.finalize())
        };

        let app = Router::new()
            .route(
                "/big.gguf",
                get(|State(data): State<Arc<Vec<u8>>>| async move {
                    (AxStatus::OK, (*data).clone()).into_response()
                }),
            )
            .with_state(payload.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let data_dir = tempdir().unwrap();
        let dest = data_dir.path().join("models").join("big.gguf");
        let spec = DownloadSpec {
            urls: vec![format!("http://{addr}/big.gguf")],
            destination: dest.clone(),
            expected_sha256: Some(expected_sha.clone()),
        };

        let res = download_with_resume(&spec, |_| {}).await.unwrap();
        assert_eq!(res.sha256, expected_sha);

        // Immediately after download, model-file-hashes.json in data_dir must have a cache hit!
        let cache_path = model_file_hashes_path(data_dir.path());
        assert!(cache_path.is_file());
        let (cached_sha, hit) = compute_file_sha256_cached_at(&cache_path, &dest)
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(cached_sha, expected_sha);

        server.abort();
    }
}
