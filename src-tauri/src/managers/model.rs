use crate::settings::{get_settings, write_settings};
use anyhow::Result;
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use tar::Archive;
use tauri::{AppHandle, Emitter, Manager};

/// Download id under which a standalone language detector download reports
/// progress and completion, matching regular models.
pub const LANGUAGE_DETECTOR_ID: &str = "language-detector";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EngineType {
    /// Unified transcribe.cpp (ggml / GGUF) engine.
    TranscribeCpp,
    /// FireTable/stream-asr static MNN engine (zh+en CPU streaming & offline).
    StreamAsr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub filename: String,
    pub url: Option<String>,
    pub size_mb: u64,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub partial_size: u64,
    pub is_directory: bool,
    pub engine_type: EngineType,
    pub accuracy_score: f32, // 0.0 to 1.0, higher is more accurate
    pub speed_score: f32,    // 0.0 to 1.0, higher is faster
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub is_default: bool, // True if it is a built-in default model
    #[serde(default)]
    pub sha256: Option<String>,
    /// Whether the engine can run this model with live streaming decode
    /// (transcribe-cpp `Capabilities::supports_streaming`). Catalog-sourced;
    /// the streaming worker re-probes the loaded model at run time.
    #[serde(default)]
    pub supports_streaming: bool,
    #[serde(default)]
    pub supported_languages: Vec<String>,
    #[serde(default)]
    pub supports_language_detection: bool,
    #[serde(default)]
    pub supports_translation: bool,
}

const CHINESE_LANGUAGE_CODE: &str = "zh";

fn recognition_language(language: &str) -> &str {
    match language {
        "zh-Hans" | "zh-Hant" => CHINESE_LANGUAGE_CODE,
        other => other,
    }
}

fn base_language(language: &str) -> &str {
    language.split(['-', '_']).next().unwrap_or(language)
}

pub(crate) fn canonical_language_code(language: &str) -> &str {
    match base_language(language) {
        "no" => "nb",
        "tl" => "fil",
        "iw" => "he",
        "jw" => "jv",
        base => base,
    }
}

pub fn effective_language(
    intent: &str,
    preferred_languages: &[String],
    supported_languages: &[String],
    supports_language_detection: bool,
) -> String {
    if supported_languages.is_empty() {
        return intent.to_string();
    }

    if intent != "auto" {
        if let Some(code) = supported_code(intent, supported_languages) {
            return code.clone();
        }
    }

    if supports_language_detection {
        return "auto".to_string();
    }

    if let [only] = preferred_languages {
        if let Some(code) = supported_code(only, supported_languages) {
            return code.clone();
        }
    }
    if let Some(en) = supported_languages
        .iter()
        .find(|language| base_language(language) == "en")
    {
        return en.clone();
    }
    recognition_language(&supported_languages[0]).to_string()
}

pub(crate) fn supported_code<'a>(
    language: &str,
    supported_languages: &'a [String],
) -> Option<&'a String> {
    supported_languages
        .iter()
        .find(|code| base_language(code) == base_language(language))
        .or_else(|| {
            supported_languages
                .iter()
                .find(|code| canonical_language_code(code) == canonical_language_code(language))
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserModelEntry {
    id: String,
    name: String,
    description: String,
    filename: String,
    url: String,
    size_mb: u64,
    is_directory: bool,
    #[serde(default = "default_engine_type")]
    engine_type: EngineType,
    accuracy_score: f32,
    speed_score: f32,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    sha256: Option<String>,
}

fn default_engine_type() -> EngineType {
    EngineType::TranscribeCpp
}

impl UserModelEntry {
    fn into_model_info(self) -> ModelInfo {
        ModelInfo {
            id: self.id,
            name: self.name,
            description: self.description,
            filename: self.filename,
            url: Some(self.url),
            size_mb: self.size_mb,
            is_downloaded: false,
            is_downloading: false,
            partial_size: 0,
            is_directory: self.is_directory,
            engine_type: self.engine_type,
            accuracy_score: self.accuracy_score,
            speed_score: self.speed_score,
            tags: self.tags,
            is_default: false,
            sha256: self.sha256,
            // User-added models carry no capability metadata; streaming stays
            // off and the live-probe path in the stream worker guards the rest.
            supports_streaming: false,
            supported_languages: Vec::new(),
            supports_language_detection: false,
            supports_translation: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub model_id: String,
    pub downloaded: u64,
    pub total: u64,
    pub percentage: f64,
}

pub struct ModelManager {
    app_handle: AppHandle,
    models_dir: PathBuf,
    user_catalog_path: PathBuf,
    available_models: Mutex<HashMap<String, ModelInfo>>,
}

fn compute_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536]; // 64KB chunks
    loop {
        let bytes_read = file.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn verify_sha256(path: &Path, expected: &str) -> Result<()> {
    let actual = compute_sha256(path)?;
    if actual != expected {
        // Delete the corrupt file
        let _ = fs::remove_file(path);
        return Err(anyhow::anyhow!(
            "SHA256 mismatch: expected {}, got {}. Corrupt file deleted.",
            expected,
            actual
        ));
    }
    Ok(())
}

impl ModelManager {
    fn read_user_catalog(path: &Path) -> Result<Vec<UserModelEntry>> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        let data = fs::read_to_string(path)?;
        if data.trim().is_empty() {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_str::<Vec<UserModelEntry>>(&data)?)
    }

    fn write_user_catalog(path: &Path, entries: &[UserModelEntry]) -> Result<()> {
        let json = serde_json::to_string_pretty(entries)?;
        fs::write(path, json)?;
        Ok(())
    }

    fn calculate_dir_size(path: &Path) -> u64 {
        if path.is_file() {
            return path.metadata().map(|m| m.len()).unwrap_or(0);
        }
        fs::read_dir(path)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .map(|e| Self::calculate_dir_size(&e.path()))
                    .sum()
            })
            .unwrap_or(0)
    }

    fn update_user_catalog_size(&self, model_id: &str, size_mb: u64) -> Result<()> {
        let mut entries = Self::read_user_catalog(&self.user_catalog_path)?;
        if let Some(entry) = entries.iter_mut().find(|e| e.id == model_id) {
            entry.size_mb = size_mb;
            Self::write_user_catalog(&self.user_catalog_path, &entries)?;
        }
        Ok(())
    }

    fn filename_from_url(url: &str) -> Result<String> {
        let without_query = url.split('?').next().unwrap_or(url);
        let filename = without_query
            .split('/')
            .filter(|s| !s.is_empty())
            .last()
            .ok_or_else(|| anyhow::anyhow!("URL missing filename"))?;
        Ok(filename.to_string())
    }

    fn strip_archive_extensions(name: &str) -> String {
        let mut s = name.to_string();
        for ext in [".tar.bz2", ".tar.gz", ".tgz"] {
            if s.ends_with(ext) {
                s.truncate(s.len() - ext.len());
                return s;
            }
        }
        s
    }

    fn strip_known_prefixes(name: &str) -> String {
        let s = name.trim();
        let s = s.strip_prefix("sherpa-onnx-").unwrap_or(s);
        s.to_string()
    }

    fn infer_engine_type_from_name(_name: &str) -> EngineType {
        // Every local model now runs through the unified transcribe.cpp engine.
        EngineType::TranscribeCpp
    }

    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        // Create models directory in app data
        let models_dir = app_handle
            .path()
            .app_data_dir()
            .map_err(|e| anyhow::anyhow!("Failed to get app data dir: {}", e))?
            .join("models");

        if !models_dir.exists() {
            fs::create_dir_all(&models_dir)?;
        }

        let user_catalog_path = models_dir.join("catalog.user.json");

        let mut available_models = HashMap::new();

        // Populate the built-in library from the vendored catalog. Each entry
        // is a single-file GGUF model downloaded from a handy-computer Hugging
        // Face repo through a direct resolve URL.
        for model in crate::catalog::catalog_models() {
            available_models.insert(model.id.clone(), model);
        }

        // Punctuation (post-processing): zh+en mixed. This is NOT an ASR engine
        // — it is a standalone CT-Transformer model referenced by id through the
        // punct path (transcribe-rs `punct` feature). The `punct-` id prefix is
        // what the frontend uses to group it under "Punctuation". The
        // `engine_type` is irrelevant here (it never goes through `load_model`),
        // so we use the only variant that exists.
        available_models.insert(
            "punct-zh-en-ct-transformer-2024-04-12-int8".to_string(),
            ModelInfo {
                id: "punct-zh-en-ct-transformer-2024-04-12-int8".to_string(),
                name: "Punctuation Chinese + English".to_string(),
                description: "models.punct-zh-en-ct-transformer-2024-04-12-int8.description"
                    .to_string(),
                filename: "sherpa-onnx-punct-ct-transformer-zh-en-vocab272727-2024-04-12-int8"
                    .to_string(),
                url: Some("https://github.com/k2-fsa/sherpa-onnx/releases/download/punctuation-models/sherpa-onnx-punct-ct-transformer-zh-en-vocab272727-2024-04-12-int8.tar.bz2".to_string()),
                size_mb: 62,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::TranscribeCpp,
                accuracy_score: 0.80,
                speed_score: 0.95,
                tags: None,
                is_default: true,
                sha256: None,
                supports_streaming: false,
                supported_languages: vec!["zh".to_string(), "en".to_string()],
                supports_language_detection: false,
                supports_translation: false,
            },
        );

        // Built-in bilingual (zh+en) streaming & offline ASR powered by static MNN.
        available_models.insert(
            "stream-asr-v1".to_string(),
            ModelInfo {
                id: "stream-asr-v1".to_string(),
                name: "StreamASR (Zh/En)".to_string(),
                description:
                    "Fast CPU streaming & offline bilingual (Chinese/English) ASR engine powered by MNN"
                        .to_string(),
                filename: "stream-asr-v1".to_string(),
                url: Some(
                    "https://cdn.firetable.tech/stream-asr/v1/model_chunks/model.json".to_string(),
                ),
                size_mb: 175,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::StreamAsr,
                accuracy_score: 0.85,
                speed_score: 0.92,
                tags: Some(vec!["Streaming".to_string(), "Bilingual".to_string()]),
                is_default: false,
                sha256: None,
                supports_streaming: true,
                supported_languages: vec!["zh".to_string(), "en".to_string()],
                supports_language_detection: false,
                supports_translation: false,
            },
        );

        // Merge user-provided catalog entries.
        if let Ok(user_entries) = Self::read_user_catalog(&user_catalog_path) {
            for entry in user_entries {
                let model = entry.into_model_info();
                available_models.entry(model.id.clone()).or_insert(model);
            }
        }

        let manager = Self {
            app_handle: app_handle.clone(),
            models_dir,
            user_catalog_path,
            available_models: Mutex::new(available_models),
        };

        // Migrate any bundled models to user directory
        manager.migrate_bundled_models()?;

        // Check which models are already downloaded
        manager.update_download_status()?;

        // Auto-select a model if none is currently selected
        manager.auto_select_model_if_needed()?;

        Ok(manager)
    }

    pub fn add_model_from_url(
        &self,
        url: String,
        name: Option<String>,
        tags: Option<Vec<String>>,
    ) -> Result<String> {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(anyhow::anyhow!("URL must start with http:// or https://"));
        }

        let archive_name = Self::filename_from_url(&url)?;
        let base_name = Self::strip_archive_extensions(&archive_name);
        let is_directory = archive_name.ends_with(".tar.gz")
            || archive_name.ends_with(".tgz")
            || archive_name.ends_with(".tar.bz2")
            || archive_name.ends_with(".bz2");
        let filename = if is_directory {
            base_name.clone()
        } else {
            archive_name.clone()
        };

        let preferred_id = Self::strip_known_prefixes(&base_name);

        // Check if it already exists
        {
            let models = self.available_models.lock().unwrap();

            if models.contains_key(&preferred_id) {
                // It exists. Check if it's a user model we can update.
                drop(models); // Release lock before file operations

                let mut entries = Self::read_user_catalog(&self.user_catalog_path)?;
                if let Some(pos) = entries.iter().position(|e| e.id == preferred_id) {
                    // Update existing user model
                    if let Some(n) = name {
                        entries[pos].name = n;
                    }
                    if let Some(t) = tags.clone() {
                        entries[pos].tags = Some(t);
                    }

                    Self::write_user_catalog(&self.user_catalog_path, &entries)?;

                    // Update in-memory
                    let mut models = self.available_models.lock().unwrap();
                    if let Some(m) = models.get_mut(&preferred_id) {
                        m.name = entries[pos].name.clone();
                        m.tags = entries[pos].tags.clone();
                    }
                    return Ok(preferred_id);
                } else {
                    // It's a built-in model, just return the ID
                    return Ok(preferred_id);
                }
            }
        }

        // Doesn't exist, proceed to creation
        let final_id = preferred_id; // Uniqueness guaranteed by check above

        let entry = UserModelEntry {
            id: final_id.clone(),
            name: name.unwrap_or_else(|| final_id.replace('-', " ")),
            description: "modelSelector.userAddedModel".to_string(),
            filename,
            url: url.clone(),
            size_mb: 0,
            is_directory,
            engine_type: Self::infer_engine_type_from_name(&base_name),
            accuracy_score: 0.8,
            speed_score: 0.8,
            tags,
            sha256: None,
        };

        let mut entries = Self::read_user_catalog(&self.user_catalog_path)?;
        entries.push(entry.clone());
        Self::write_user_catalog(&self.user_catalog_path, &entries)?;

        {
            let mut models = self.available_models.lock().unwrap();
            models.insert(final_id.clone(), entry.into_model_info());
        }
        self.update_download_status()?;

        Ok(final_id)
    }

    pub fn get_available_models(&self) -> Vec<ModelInfo> {
        let models = self.available_models.lock().unwrap();
        models.values().cloned().collect()
    }

    pub fn get_model_info(&self, model_id: &str) -> Option<ModelInfo> {
        let models = self.available_models.lock().unwrap();
        models.get(model_id).cloned()
    }

    fn migrate_bundled_models(&self) -> Result<()> {
        // Check for bundled models and copy them to user directory
        let bundled_models = ["ggml-small.bin"]; // Add other bundled models here if any

        for filename in &bundled_models {
            let bundled_path = self.app_handle.path().resolve(
                &format!("resources/models/{}", filename),
                tauri::path::BaseDirectory::Resource,
            );

            if let Ok(bundled_path) = bundled_path {
                if bundled_path.exists() {
                    let user_path = self.models_dir.join(filename);

                    // Only copy if user doesn't already have the model
                    if !user_path.exists() {
                        info!("Migrating bundled model {} to user directory", filename);
                        fs::copy(&bundled_path, &user_path)?;
                        info!("Successfully migrated {}", filename);
                    }
                }
            }
        }

        Ok(())
    }

    fn update_download_status(&self) -> Result<()> {
        let mut size_updates: Vec<(String, u64)> = Vec::new();

        {
            let mut models = self.available_models.lock().unwrap();

            for model in models.values_mut() {
                if model.is_directory {
                    // For directory-based models, check if the directory exists
                    let model_path = self.models_dir.join(&model.filename);
                    let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));
                    let extracting_path = self
                        .models_dir
                        .join(format!("{}.extracting", &model.filename));

                    // Clean up any leftover .extracting directories from interrupted extractions
                    if extracting_path.exists() {
                        warn!("Cleaning up interrupted extraction for model: {}", model.id);
                        let _ = fs::remove_dir_all(&extracting_path);
                    }

                    model.is_downloaded = if matches!(model.engine_type, EngineType::StreamAsr) {
                        Self::is_stream_asr_dir_complete(&model_path)
                    } else {
                        model_path.exists() && model_path.is_dir()
                    };
                    model.is_downloading = false;

                    // Get partial file size if it exists (for the .tar.gz being downloaded)
                    if partial_path.exists() {
                        model.partial_size = partial_path.metadata().map(|m| m.len()).unwrap_or(0);
                    } else {
                        model.partial_size = 0;
                    }

                    // Fix size_mb for downloaded models that have size_mb=0 (legacy data)
                    if model.is_downloaded && model.size_mb == 0 {
                        model.size_mb = Self::calculate_dir_size(&model_path) / (1024 * 1024);
                        size_updates.push((model.id.clone(), model.size_mb));
                    }
                } else {
                    // For file-based models (existing logic)
                    let model_path = self.models_dir.join(&model.filename);
                    let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));

                    model.is_downloaded = model_path.exists();
                    model.is_downloading = false;

                    // Get partial file size if it exists
                    if partial_path.exists() {
                        model.partial_size = partial_path.metadata().map(|m| m.len()).unwrap_or(0);
                    } else {
                        model.partial_size = 0;
                    }

                    // Fix size_mb for downloaded models that have size_mb=0 (legacy data)
                    if model.is_downloaded && model.size_mb == 0 {
                        model.size_mb =
                            model_path.metadata().map(|m| m.len()).unwrap_or(0) / (1024 * 1024);
                        size_updates.push((model.id.clone(), model.size_mb));
                    }
                }
            }
        }

        // Persist size_mb fixes to user catalog for any updated models
        if !size_updates.is_empty() {
            if let Ok(mut entries) = Self::read_user_catalog(&self.user_catalog_path) {
                let mut changed = false;
                for (id, size_mb) in &size_updates {
                    if let Some(entry) = entries.iter_mut().find(|e| e.id == *id) {
                        entry.size_mb = *size_mb;
                        changed = true;
                    }
                }
                if changed {
                    let _ = Self::write_user_catalog(&self.user_catalog_path, &entries);
                }
            }
        }

        Ok(())
    }

    fn auto_select_model_if_needed(&self) -> Result<()> {
        let settings = get_settings(&self.app_handle);

        // The selection is valid only if it still exists in the catalog. After
        // the transcribe.cpp migration, legacy ids (e.g. "small", "parakeet-*")
        // no longer exist, so fall back to a default rather than leaving a
        // dangling selection that would fail to load.
        let pick = {
            let models = self.available_models.lock().unwrap();
            // A selection only sticks if the model exists AND its files are
            // still on disk — externally deleted models must fall back rather
            // than stay "selected" against a missing file.
            let selection_valid = !settings.selected_model.is_empty()
                && models
                    .get(&settings.selected_model)
                    .is_some_and(|m| m.is_downloaded);
            if selection_valid {
                None
            } else {
                // Prefer a downloaded model, then the default whisper-tiny, then
                // any known model.
                models
                    .values()
                    .find(|model| model.is_downloaded)
                    .map(|m| m.id.clone())
                    .or_else(|| {
                        if models.contains_key("whisper-tiny") {
                            Some("whisper-tiny".to_string())
                        } else {
                            models.keys().next().cloned()
                        }
                    })
            }
        };

        if let Some(model_id) = pick {
            info!("Auto-selecting model: {}", model_id);
            let mut updated_settings = settings;
            updated_settings.selected_model = model_id.clone();
            write_settings(&self.app_handle, updated_settings);
            info!("Successfully auto-selected model: {}", model_id);
        }

        Ok(())
    }

    /// Download the first working candidate URL into `partial_path`, verifying
    /// size and SHA256 when provided, and return the URL that succeeded.
    async fn download_to_partial(
        &self,
        candidates: &[(String, Option<String>)],
        partial_path: &Path,
        progress_id: &str,
    ) -> Result<String> {
        let client = crate::http_client::build_http_client(
            None,
            std::time::Duration::from_secs(300),
            reqwest::header::HeaderMap::new(),
        )
        .map_err(|e| anyhow::anyhow!(e))?;

        let mut last_err: Option<anyhow::Error> = None;

        for (candidate_url, expected_sha) in candidates {
            match self
                .download_single_url_to_partial(
                    &client,
                    candidate_url,
                    expected_sha.as_deref(),
                    partial_path,
                    progress_id,
                )
                .await
            {
                Ok(()) => return Ok(candidate_url.clone()),
                Err(e) => {
                    warn!(
                        "Download candidate '{}' failed for '{}': {}",
                        candidate_url, progress_id, e
                    );
                    last_err = Some(e);
                }
            }
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("No download URLs available")))
    }

    async fn download_single_url_to_partial(
        &self,
        client: &reqwest::Client,
        url: &str,
        expected_sha: Option<&str>,
        partial_path: &Path,
        progress_id: &str,
    ) -> Result<()> {
        let mut resume_from = if partial_path.exists() {
            let size = partial_path.metadata()?.len();
            info!("Resuming download of {} from byte {}", progress_id, size);
            size
        } else {
            info!("Starting fresh download of {} from {}", progress_id, url);
            0
        };

        let mut request = client.get(url);
        if resume_from > 0 {
            request = request.header("Range", format!("bytes={}-", resume_from));
        }

        let mut response = request.send().await?;

        // If we tried to resume but server returned 200 (not 206 Partial Content),
        // the server doesn't support range requests. Delete partial file and restart
        // fresh to avoid file corruption (appending full file to partial).
        if resume_from > 0 && response.status() == reqwest::StatusCode::OK {
            warn!(
                "Server doesn't support range requests for {}, restarting download",
                progress_id
            );
            drop(response);
            let _ = fs::remove_file(partial_path);
            resume_from = 0;
            response = client.get(url).send().await?;
        }

        if !response.status().is_success()
            && response.status() != reqwest::StatusCode::PARTIAL_CONTENT
        {
            return Err(anyhow::anyhow!(
                "Failed to download {}: HTTP {}",
                progress_id,
                response.status()
            ));
        }

        let total_size = if resume_from > 0 {
            resume_from + response.content_length().unwrap_or(0)
        } else {
            response.content_length().unwrap_or(0)
        };

        let mut downloaded = resume_from;
        let mut stream = response.bytes_stream();

        let mut file = if resume_from > 0 {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(partial_path)?
        } else {
            std::fs::File::create(partial_path)?
        };

        let initial_progress = DownloadProgress {
            model_id: progress_id.to_string(),
            downloaded,
            total: total_size,
            percentage: if total_size > 0 {
                (downloaded as f64 / total_size as f64) * 100.0
            } else {
                0.0
            },
        };
        let _ = self
            .app_handle
            .emit("model-download-progress", &initial_progress);

        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;

            let percentage = if total_size > 0 {
                (downloaded as f64 / total_size as f64) * 100.0
            } else {
                0.0
            };

            let progress = DownloadProgress {
                model_id: progress_id.to_string(),
                downloaded,
                total: total_size,
                percentage,
            };
            let _ = self.app_handle.emit("model-download-progress", &progress);
        }

        file.flush()?;
        drop(file);

        if total_size > 0 {
            let actual_size = partial_path.metadata()?.len();
            if actual_size != total_size {
                let _ = fs::remove_file(partial_path);
                return Err(anyhow::anyhow!(
                    "Download incomplete: expected {} bytes, got {} bytes",
                    total_size,
                    actual_size
                ));
            }
        }

        if let Some(expected_hash) = expected_sha {
            info!("Verifying SHA256 for: {}", progress_id);
            verify_sha256(partial_path, expected_hash)?;
            info!("SHA256 verified for: {}", progress_id);
        }

        Ok(())
    }

    pub fn language_detector_path(&self) -> Option<PathBuf> {
        let detector = crate::catalog::LANGUAGE_DETECTOR.as_ref()?;
        let path = self.models_dir.join(&detector.filename);
        path.is_file().then_some(path)
    }

    pub async fn download_language_detector(&self) -> Result<()> {
        let detector = crate::catalog::LANGUAGE_DETECTOR
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No language detector defined in catalog"))?;
        let final_path = self.models_dir.join(&detector.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &detector.filename));

        if final_path.is_file() {
            if partial_path.exists() {
                let _ = fs::remove_file(&partial_path);
            }
            return Ok(());
        }

        let candidates: Vec<(String, Option<String>)> =
            crate::catalog::language_detector_download_urls()
                .into_iter()
                .map(|m| (m.url, Some(m.sha256)))
                .collect();

        if let Err(e) = self
            .download_to_partial(&candidates, &partial_path, LANGUAGE_DETECTOR_ID)
            .await
        {
            let _ = self.app_handle.emit(
                "model-download-error",
                &serde_json::json!({
                    "model_id": LANGUAGE_DETECTOR_ID,
                    "error": format!("{}", e)
                }),
            );
            return Err(e);
        }

        fs::rename(&partial_path, &final_path)?;
        let _ = self
            .app_handle
            .emit("model-download-complete", LANGUAGE_DETECTOR_ID);
        info!("Downloaded language detector to {:?}", final_path);
        Ok(())
    }

    pub fn delete_language_detector(&self) -> Result<()> {
        let Some(detector) = crate::catalog::LANGUAGE_DETECTOR.as_ref() else {
            return Ok(());
        };
        let final_path = self.models_dir.join(&detector.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &detector.filename));
        if final_path.exists() {
            fs::remove_file(&final_path)?;
        }
        if partial_path.exists() {
            fs::remove_file(&partial_path)?;
        }
        Ok(())
    }

    pub async fn download_model(&self, model_id: &str) -> Result<()> {
        let model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        };

        let model_info =
            model_info.ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        let primary_url = model_info
            .url
            .clone()
            .ok_or_else(|| anyhow::anyhow!("No download URL for model"))?;
        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        // Don't download if complete version already exists
        let already_complete = if matches!(model_info.engine_type, EngineType::StreamAsr) {
            Self::is_stream_asr_dir_complete(&model_path)
        } else {
            model_path.exists()
        };
        if already_complete {
            // Clean up any partial file that might exist
            if partial_path.exists() {
                let _ = fs::remove_file(&partial_path);
            }
            self.update_download_status()?;
            return Ok(());
        }

        // Mark as downloading
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = true;
            }
        }

        if matches!(model_info.engine_type, EngineType::StreamAsr) {
            if let Err(e) = self
                .download_and_extract_stream_asr(&primary_url, &partial_path, &model_path, model_id)
                .await
            {
                self.record_download_failure(model_id, &partial_path, &e);
                return Err(e);
            }
        } else {
            let mut candidates: Vec<(String, Option<String>)> =
                vec![(primary_url, model_info.sha256.clone())];
            for mirror in crate::catalog::mirror_fallbacks(model_id) {
                if !candidates.iter().any(|(u, _)| u == &mirror.url) {
                    candidates.push((mirror.url, Some(mirror.sha256)));
                }
            }

            let url = match self
                .download_to_partial(&candidates, &partial_path, model_id)
                .await
            {
                Ok(downloaded_url) => downloaded_url,
                Err(e) => {
                    self.record_download_failure(model_id, &partial_path, &e);
                    return Err(e);
                }
            };

            // Handle directory-based models (extract tar.gz/bz2) vs file-based models
            if model_info.is_directory {
                // Emit extraction started event
                let _ = self.app_handle.emit("model-extraction-started", model_id);
                info!("Extracting archive for directory-based model: {}", model_id);

                // Use a temporary extraction directory to ensure atomic operations
                let temp_extract_dir = self
                    .models_dir
                    .join(format!("{}.extracting", &model_info.filename));
                let final_model_dir = self.models_dir.join(&model_info.filename);

                // Clean up any previous incomplete extraction
                if temp_extract_dir.exists() {
                    let _ = fs::remove_dir_all(&temp_extract_dir);
                }

                // Create temporary extraction directory
                fs::create_dir_all(&temp_extract_dir)?;

                // Open the downloaded archive file
                let archive_file = File::open(&partial_path)?;
                let url_path = url.split('?').next().unwrap_or(&url);
                let reader: Box<dyn Read> = if url_path.ends_with(".bz2") {
                    Box::new(bzip2::read::BzDecoder::new(archive_file))
                } else {
                    // Default to gzip
                    Box::new(GzDecoder::new(archive_file))
                };
                let mut archive = Archive::new(reader);

                // Extract to the temporary directory first
                archive.unpack(&temp_extract_dir).map_err(|e| {
                    let error_msg = format!("Failed to extract archive: {}", e);
                    // Clean up failed extraction
                    let _ = fs::remove_dir_all(&temp_extract_dir);
                    let _ = self.app_handle.emit(
                        "model-extraction-failed",
                        &serde_json::json!({
                            "model_id": model_id,
                            "error": error_msg
                        }),
                    );
                    anyhow::anyhow!(error_msg)
                })?;

                // Find the actual extracted directory (archive might have a nested structure)
                let extracted_dirs: Vec<_> = fs::read_dir(&temp_extract_dir)?
                    .filter_map(|entry| entry.ok())
                    .filter(|entry| entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                    .collect();

                if extracted_dirs.len() == 1 {
                    // Single directory extracted, move it to the final location
                    let source_dir = extracted_dirs[0].path();
                    if final_model_dir.exists() {
                        fs::remove_dir_all(&final_model_dir)?;
                    }
                    fs::rename(&source_dir, &final_model_dir)?;
                    // Clean up temp directory
                    let _ = fs::remove_dir_all(&temp_extract_dir);
                } else {
                    // Multiple items or no directories, rename the temp directory itself
                    if final_model_dir.exists() {
                        fs::remove_dir_all(&final_model_dir)?;
                    }
                    fs::rename(&temp_extract_dir, &final_model_dir)?;
                }

                info!("Successfully extracted archive for model: {}", model_id);
                // Emit extraction completed event
                let _ = self.app_handle.emit("model-extraction-completed", model_id);

                // Remove the downloaded tar.gz file
                let _ = fs::remove_file(&partial_path);
            } else {
                // Move partial file to final location for file-based models
                fs::rename(&partial_path, &model_path)?;
            }
        }

        // Calculate actual file size after download
        let actual_size_mb = if model_info.is_directory {
            Self::calculate_dir_size(&model_path) / (1024 * 1024)
        } else {
            model_path.metadata().map(|m| m.len()).unwrap_or(0) / (1024 * 1024)
        };

        // Update download status and size in memory
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
                model.is_downloaded = true;
                model.partial_size = 0;
                model.size_mb = actual_size_mb;
            }
        }

        // Persist size_mb to user catalog
        let _ = self.update_user_catalog_size(model_id, actual_size_mb);

        // Emit completion event
        let _ = self.app_handle.emit("model-download-complete", model_id);

        info!(
            "Successfully downloaded model {} to {:?}",
            model_id, model_path
        );

        Ok(())
    }

    pub fn delete_model(&self, model_id: &str) -> Result<()> {
        debug!("ModelManager: delete_model called for: {}", model_id);

        let model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        };

        let model_info =
            model_info.ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        debug!("ModelManager: Found model info: {:?}", model_info);

        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));
        debug!("ModelManager: Model path: {:?}", model_path);
        debug!("ModelManager: Partial path: {:?}", partial_path);

        let mut deleted_something = false;

        if model_info.is_directory {
            // Delete complete model directory if it exists
            if model_path.exists() && model_path.is_dir() {
                info!("Deleting model directory at: {:?}", model_path);
                fs::remove_dir_all(&model_path)?;
                info!("Model directory deleted successfully");
                deleted_something = true;
            }
        } else {
            // Delete complete model file if it exists
            if model_path.exists() {
                info!("Deleting model file at: {:?}", model_path);
                fs::remove_file(&model_path)?;
                info!("Model file deleted successfully");
                deleted_something = true;
            }
        }

        // Delete partial file if it exists (same for both types)
        if partial_path.exists() {
            info!("Deleting partial file at: {:?}", partial_path);
            fs::remove_file(&partial_path)?;
            info!("Partial file deleted successfully");
            deleted_something = true;
        }

        if !deleted_something {
            // Files were already gone (e.g. deleted in Finder). Treat the
            // delete as idempotent and let the status refresh below clear
            // the stale entry instead of erroring out.
            debug!(
                "ModelManager: no files found to delete for '{}', refreshing status",
                model_id
            );
        }

        // Update download status
        self.update_download_status()?;
        debug!("ModelManager: download status updated");

        Ok(())
    }

    pub fn get_model_path(&self, model_id: &str) -> Result<PathBuf> {
        let model_info = self
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        if !model_info.is_downloaded {
            return Err(anyhow::anyhow!("Model not available: {}", model_id));
        }

        // Ensure we don't return partial files/directories
        if model_info.is_downloading {
            return Err(anyhow::anyhow!(
                "Model is currently downloading: {}",
                model_id
            ));
        }

        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        if model_info.is_directory {
            let dir_complete = if matches!(model_info.engine_type, EngineType::StreamAsr) {
                Self::is_stream_asr_dir_complete(&model_path)
            } else {
                model_path.exists() && model_path.is_dir()
            };
            // For directory-based models, ensure the directory exists and is complete
            if dir_complete && !partial_path.exists() {
                Ok(model_path)
            } else {
                self.mark_model_unavailable(model_id);
                if partial_path.exists() {
                    Err(anyhow::anyhow!(
                        "Model directory is incomplete: {}",
                        model_id
                    ))
                } else {
                    Err(anyhow::anyhow!(
                        "Complete model directory not found: {}",
                        model_id
                    ))
                }
            }
        } else {
            // For file-based models (existing logic)
            if model_path.exists() && !partial_path.exists() {
                Ok(model_path)
            } else {
                self.mark_model_unavailable(model_id);
                if partial_path.exists() {
                    Err(anyhow::anyhow!("Model file is incomplete: {}", model_id))
                } else {
                    Err(anyhow::anyhow!(
                        "Complete model file not found: {}",
                        model_id
                    ))
                }
            }
        }
    }

    /// Model files vanished externally (deleted in Finder while the UI still
    /// claims "downloaded"): sync the map entry to not-downloaded and notify
    /// the frontend. Deliberately does NOT clear `settings.selected_model` —
    /// a loaded engine may still be serving from memory, and the next
    /// `auto_select_model_if_needed` pass picks the fallback.
    fn mark_model_unavailable(&self, model_id: &str) {
        let found = {
            let mut models = self.available_models.lock().unwrap();
            match models.get_mut(model_id) {
                Some(m) => {
                    m.is_downloaded = false;
                    true
                }
                None => false,
            }
        };
        if found {
            info!(
                "ModelManager: files missing for '{}', marking it unavailable",
                model_id
            );
            let _ = self.app_handle.emit("models-updated", ());
        }
    }

    pub fn cancel_download(&self, model_id: &str) -> Result<()> {
        debug!("ModelManager: cancel_download called for: {}", model_id);

        let _model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        };

        let _model_info =
            _model_info.ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        // Mark as not downloading
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
            }
        }

        // Note: The actual download cancellation would need to be handled
        // by the download task itself. This just updates the state.
        // The partial file is kept so the download can be resumed later.

        // Update download status to reflect current state
        self.update_download_status()?;

        info!("Download cancelled for: {}", model_id);
        Ok(())
    }

    pub fn remove_custom_model(&self, model_id: &str, delete_files: bool) -> Result<()> {
        info!("ModelManager: remove_custom_model called for: {}", model_id);

        // 1. Remove from user catalog
        let mut entries = Self::read_user_catalog(&self.user_catalog_path)?;
        let initial_len = entries.len();
        entries.retain(|e| e.id != model_id);

        if entries.len() == initial_len {
            return Err(anyhow::anyhow!(
                "Custom model not found in catalog: {}",
                model_id
            ));
        }

        Self::write_user_catalog(&self.user_catalog_path, &entries)?;

        // 2. Remove files if requested
        if delete_files {
            // We use the existing logic but ignore error if files don't exist
            let _ = self.delete_model(model_id);
        }

        // 3. Remove from in-memory map
        {
            let mut models = self.available_models.lock().unwrap();
            models.remove(model_id);
        }

        // 4. Update download status (triggers refresh in frontend usually)
        self.update_download_status()?;

        Ok(())
    }

    fn is_stream_asr_dir_complete(dir: &Path) -> bool {
        dir.is_dir()
            && dir.join("cmvn.txt").exists()
            && dir.join("vocab.txt").exists()
            && dir.join("stream").join("encoder.mnn").exists()
    }

    fn record_download_failure(&self, model_id: &str, partial_path: &Path, err: &anyhow::Error) {
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
                model.partial_size = partial_path.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        let _ = self.app_handle.emit(
            "model-download-error",
            &serde_json::json!({
                "model_id": model_id,
                "error": format!("{}", err)
            }),
        );
    }

    async fn download_and_extract_stream_asr(
        &self,
        manifest_url: &str,
        partial_path: &Path,
        final_model_dir: &Path,
        model_id: &str,
    ) -> Result<()> {
        let client = crate::http_client::build_http_client(
            None,
            std::time::Duration::from_secs(300),
            reqwest::header::HeaderMap::new(),
        )
        .map_err(|e| anyhow::anyhow!(e))?;

        let manifest: Stt1ChunkManifest = client
            .get(manifest_url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        if manifest.magic != "STT1" || manifest.chunks.is_empty() || manifest.total_size == 0 {
            return Err(anyhow::anyhow!(
                "Invalid stream-asr chunk manifest from {}",
                manifest_url
            ));
        }

        let clean_url = manifest_url.split('?').next().unwrap_or(manifest_url);
        let base_url = clean_url
            .rsplit_once('/')
            .map(|(b, _)| b)
            .unwrap_or_else(|| clean_url.trim_end_matches('/'));

        let mut existing_len = if partial_path.exists() {
            partial_path.metadata()?.len()
        } else {
            0
        };
        if existing_len > manifest.total_size {
            let _ = fs::remove_file(partial_path);
            existing_len = 0;
        }

        let initial_progress = DownloadProgress {
            model_id: model_id.to_string(),
            downloaded: existing_len,
            total: manifest.total_size,
            percentage: (existing_len as f64 / manifest.total_size as f64) * 100.0,
        };
        let _ = self
            .app_handle
            .emit("model-download-progress", &initial_progress);

        for chunk in &manifest.chunks {
            let chunk_end = chunk.offset + chunk.size;
            if existing_len >= chunk_end {
                continue;
            }
            if existing_len != chunk.offset {
                // Align partial file cleanly to this chunk's offset before writing.
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .open(partial_path)?;
                file.set_len(chunk.offset)?;
                existing_len = chunk.offset;
            }

            let chunk_url = format!("{}/{}", base_url, chunk.name);
            let response = client.get(&chunk_url).send().await?.error_for_status()?;
            let mut stream = response.bytes_stream();
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(partial_path)?;

            let mut chunk_written = 0u64;
            while let Some(bytes) = stream.next().await {
                let bytes = bytes?;
                file.write_all(&bytes)?;
                chunk_written += bytes.len() as u64;
                existing_len += bytes.len() as u64;

                let progress = DownloadProgress {
                    model_id: model_id.to_string(),
                    downloaded: existing_len,
                    total: manifest.total_size,
                    percentage: (existing_len as f64 / manifest.total_size as f64) * 100.0,
                };
                let _ = self.app_handle.emit("model-download-progress", &progress);
            }
            file.flush()?;

            if chunk_written != chunk.size {
                return Err(anyhow::anyhow!(
                    "Chunk {} size mismatch: expected {}, got {}",
                    chunk.name,
                    chunk.size,
                    chunk_written
                ));
            }
        }

        let actual_size = partial_path.metadata()?.len();
        if actual_size != manifest.total_size {
            return Err(anyhow::anyhow!(
                "StreamASR container incomplete: expected {} bytes, got {}",
                manifest.total_size,
                actual_size
            ));
        }

        let _ = self.app_handle.emit("model-extraction-started", model_id);
        let temp_extract_dir = self.models_dir.join(format!(
            "{}.extracting",
            final_model_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("stream-asr")
        ));
        if temp_extract_dir.exists() {
            let _ = fs::remove_dir_all(&temp_extract_dir);
        }
        fs::create_dir_all(&temp_extract_dir)?;

        if let Err(e) = unpack_stt1_container(partial_path, &temp_extract_dir) {
            let _ = fs::remove_dir_all(&temp_extract_dir);
            let _ = fs::remove_file(partial_path);
            let error_msg = format!("Failed to extract StreamASR container: {}", e);
            let _ = self.app_handle.emit(
                "model-extraction-failed",
                &serde_json::json!({
                    "model_id": model_id,
                    "error": error_msg
                }),
            );
            return Err(anyhow::anyhow!(error_msg));
        }

        if final_model_dir.exists() {
            fs::remove_dir_all(final_model_dir)?;
        }
        fs::rename(&temp_extract_dir, final_model_dir)?;
        let _ = fs::remove_file(partial_path);
        let _ = self.app_handle.emit("model-extraction-completed", model_id);

        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct Stt1ChunkManifest {
    magic: String,
    #[serde(rename = "totalSize")]
    total_size: u64,
    chunks: Vec<Stt1ChunkEntry>,
}

#[derive(Debug, Deserialize)]
struct Stt1ChunkEntry {
    name: String,
    size: u64,
    offset: u64,
}

#[derive(Debug, Deserialize)]
struct Stt1FileTable {
    files: Vec<Stt1FileEntry>,
}

#[derive(Debug, Deserialize)]
struct Stt1FileEntry {
    path: String,
    offset: u64,
    size: u64,
}

/// Unpack a single `STT1` model bundle container into `dest_dir`.
fn unpack_stt1_container(bin_path: &Path, dest_dir: &Path) -> Result<()> {
    let mut file = File::open(bin_path)?;
    let mut header = [0u8; 8];
    file.read_exact(&mut header)?;

    if &header[..4] != b"STT1" {
        return Err(anyhow::anyhow!("Invalid STT1 container magic header"));
    }

    let manifest_len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    if manifest_len == 0 || manifest_len > 16 * 1024 * 1024 {
        return Err(anyhow::anyhow!(
            "Invalid STT1 manifest length: {}",
            manifest_len
        ));
    }

    let mut manifest_bytes = vec![0u8; manifest_len];
    file.read_exact(&mut manifest_bytes)?;
    let manifest: Stt1FileTable = serde_json::from_slice(&manifest_bytes)?;

    let aligned_manifest_len = (manifest_len as u64 + 7) & !7;
    let data_base_offset = 8 + aligned_manifest_len;

    for entry in manifest.files {
        let rel_path = Path::new(&entry.path);
        if rel_path.as_os_str().is_empty()
            || rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(anyhow::anyhow!(
                "Unsafe path inside STT1 container: {}",
                entry.path
            ));
        }

        let target_path = dest_dir.join(rel_path);
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }

        file.seek(SeekFrom::Start(data_base_offset + entry.offset))?;
        let mut out = File::create(&target_path)?;
        let copied = std::io::copy(&mut (&mut file).take(entry.size), &mut out)?;
        if copied != entry.size {
            return Err(anyhow::anyhow!(
                "Truncated entry '{}' in STT1 container: expected {}, got {}",
                entry.path,
                entry.size,
                copied
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_stt1_blob(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut files_json = Vec::new();
        let mut payload = Vec::new();
        for (path, data) in entries {
            files_json.push(serde_json::json!({
                "path": path,
                "offset": payload.len() as u64,
                "size": data.len() as u64,
            }));
            payload.extend_from_slice(data);
        }
        let manifest_bytes =
            serde_json::to_vec(&serde_json::json!({ "files": files_json })).unwrap();
        let manifest_len = manifest_bytes.len() as u32;
        let aligned_len = (manifest_bytes.len() + 7) & !7;

        let mut blob = Vec::new();
        blob.extend_from_slice(b"STT1");
        blob.extend_from_slice(&manifest_len.to_le_bytes());
        blob.extend_from_slice(&manifest_bytes);
        blob.resize(8 + aligned_len, 0);
        blob.extend_from_slice(&payload);
        blob
    }

    #[test]
    fn unpacks_valid_stt1_container_with_nested_paths() {
        let temp = tempfile::tempdir().unwrap();
        let bin_path = temp.path().join("model.bin");
        let dest_dir = temp.path().join("out");
        fs::create_dir_all(&dest_dir).unwrap();

        let blob = build_stt1_blob(&[
            ("cmvn.txt", b"0.1 0.2\n"),
            ("vocab.txt", b"<blk>\na\n"),
            ("stream/encoder.mnn", b"mnn-bytes"),
        ]);
        fs::write(&bin_path, blob).unwrap();

        unpack_stt1_container(&bin_path, &dest_dir).unwrap();
        assert_eq!(fs::read(dest_dir.join("cmvn.txt")).unwrap(), b"0.1 0.2\n");
        assert_eq!(fs::read(dest_dir.join("vocab.txt")).unwrap(), b"<blk>\na\n");
        assert_eq!(
            fs::read(dest_dir.join("stream").join("encoder.mnn")).unwrap(),
            b"mnn-bytes"
        );
    }

    #[test]
    fn rejects_stt1_path_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let bin_path = temp.path().join("bad.bin");
        let dest_dir = temp.path().join("out");
        fs::create_dir_all(&dest_dir).unwrap();

        let blob = build_stt1_blob(&[("../escape.txt", b"bad")]);
        fs::write(&bin_path, blob).unwrap();

        assert!(unpack_stt1_container(&bin_path, &dest_dir).is_err());
    }
}
