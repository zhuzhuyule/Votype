//! Local ONNX semantic router powered by quantized BGE Chinese models
//! (`bge-small-zh-v1.5` ~23MB primary + optional `bge-base-zh-v1.5` ~98MB cascade).
//!
//! Uses the workspace's existing `ort` (`2.0.0-rc.12`) and `ndarray` dependencies
//! with a lightweight pure-Rust BERT Chinese WordPiece tokenizer.

use crate::semantic_router::{
    apply_decision_guards, compute_centroid, default_action_candidates, l2_normalize,
    rank_against_centroids, SemanticClassifyResult,
};
use crate::settings::{SemanticRouterBackend, SemanticRouterConfig};
use log::{info, warn};
use ndarray::Array2;
use once_cell::sync::Lazy;
use ort::inputs;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const MODEL_BGE_SMALL_ID: &str = "bge-small-zh-v1.5";
pub const MODEL_BGE_BASE_ID: &str = "bge-base-zh-v1.5";
const MAX_SEQ_LEN: usize = 256;
const LOCAL_SOFTMAX_TEMPERATURE: f32 = 0.08;
const MODEL_FILE_NAME: &str = "model_quantized.onnx";
const VOCAB_FILE_NAME: &str = "vocab.txt";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSemanticModelStatus {
    pub id: String,
    pub name: String,
    pub size_mb: u32,
    pub role: String,
    pub downloaded: bool,
    pub downloading: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalSemanticDownloadProgress {
    pub model_id: String,
    pub progress: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

struct ModelCatalogEntry {
    id: &'static str,
    name: &'static str,
    size_mb: u32,
    role: &'static str,
    hf_repo: &'static str,
}

const LOCAL_BGE_CATALOG: [ModelCatalogEntry; 2] = [
    ModelCatalogEntry {
        id: MODEL_BGE_SMALL_ID,
        name: "BGE Small ZH (int8)",
        size_mb: 23,
        role: "primary",
        hf_repo: "Xenova/bge-small-zh-v1.5",
    },
    ModelCatalogEntry {
        id: MODEL_BGE_BASE_ID,
        name: "BGE Base ZH (int8)",
        size_mb: 98,
        role: "cascade",
        hf_repo: "Xenova/bge-base-zh-v1.5",
    },
];

static DOWNLOADING_MODELS: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));

struct LoadedBgeEngine {
    session: Session,
    tokenizer: WordPieceTokenizer,
    has_token_type_ids: bool,
    action_centroids: HashMap<String, Vec<f32>>,
}

static ENGINE_CACHE: Lazy<Mutex<HashMap<String, LoadedBgeEngine>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Pure-Rust BERT Chinese WordPiece tokenizer (compatible with BGE `vocab.txt`).
pub struct WordPieceTokenizer {
    vocab: HashMap<String, i64>,
    cls_id: i64,
    sep_id: i64,
    unk_id: i64,
}

impl WordPieceTokenizer {
    pub fn from_vocab_file(path: &Path) -> Result<Self, String> {
        let content = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read vocab.txt at {:?}: {}", path, e))?;
        Ok(Self::from_vocab_str(&content))
    }

    pub fn from_vocab_str(content: &str) -> Self {
        let mut vocab = HashMap::new();
        for (idx, line) in content.lines().enumerate() {
            let token = line.trim_end_matches('\r');
            if !token.is_empty() {
                vocab.insert(token.to_string(), idx as i64);
            }
        }
        let cls_id = *vocab.get("[CLS]").unwrap_or(&101);
        let sep_id = *vocab.get("[SEP]").unwrap_or(&102);
        let unk_id = *vocab.get("[UNK]").unwrap_or(&100);
        Self {
            vocab,
            cls_id,
            sep_id,
            unk_id,
        }
    }

    pub fn encode(&self, text: &str, max_len: usize) -> (Vec<i64>, Vec<i64>, Vec<i64>) {
        let basic_tokens = Self::basic_tokenize(text);
        let max_body = max_len.saturating_sub(2);
        let mut ids = Vec::with_capacity(max_len.min(basic_tokens.len() + 2));
        ids.push(self.cls_id);

        for tok in basic_tokens {
            if ids.len() - 1 >= max_body {
                break;
            }
            for sub_id in self.wordpiece_tokenize(&tok) {
                if ids.len() - 1 >= max_body {
                    break;
                }
                ids.push(sub_id);
            }
        }

        ids.push(self.sep_id);
        let len = ids.len();
        let attention_mask = vec![1_i64; len];
        let token_type_ids = vec![0_i64; len];
        (ids, attention_mask, token_type_ids)
    }

    fn is_cjk(c: char) -> bool {
        let cp = c as u32;
        (0x4E00..=0x9FFF).contains(&cp)
            || (0x3400..=0x4DBF).contains(&cp)
            || (0x20000..=0x2A6DF).contains(&cp)
            || (0x2A700..=0x2B73F).contains(&cp)
            || (0x2B740..=0x2B81F).contains(&cp)
            || (0x2B820..=0x2CEAF).contains(&cp)
            || (0xF900..=0xFAFF).contains(&cp)
            || (0x2F800..=0x2FA1F).contains(&cp)
    }

    fn is_punctuation(c: char) -> bool {
        let cp = c as u32;
        (33..=47).contains(&cp)
            || (58..=64).contains(&cp)
            || (91..=96).contains(&cp)
            || (123..=126).contains(&cp)
            || matches!(
                c,
                '，' | '。'
                    | '！'
                    | '？'
                    | '；'
                    | '：'
                    | '、'
                    | '…'
                    | '—'
                    | '～'
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
                    | '（'
                    | '）'
                    | '【'
                    | '】'
                    | '《'
                    | '》'
            )
    }

    fn basic_tokenize(text: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();

        for ch in text.chars() {
            if ch.is_whitespace() || ch.is_control() {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            } else if Self::is_cjk(ch) || Self::is_punctuation(ch) {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
                tokens.push(ch.to_string());
            } else {
                for lower in ch.to_lowercase() {
                    current.push(lower);
                }
            }
        }
        if !current.is_empty() {
            tokens.push(current);
        }
        tokens
    }

    fn wordpiece_tokenize(&self, token: &str) -> Vec<i64> {
        if let Some(&id) = self.vocab.get(token) {
            return vec![id];
        }
        let chars: Vec<char> = token.chars().collect();
        if chars.len() > 100 {
            return vec![self.unk_id];
        }

        let mut output_ids = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let mut end = chars.len();
            let mut found_id = None;
            while start < end {
                let mut substr: String = chars[start..end].iter().collect();
                if start > 0 {
                    substr = format!("##{}", substr);
                }
                if let Some(&id) = self.vocab.get(&substr) {
                    found_id = Some(id);
                    break;
                }
                end -= 1;
            }
            match found_id {
                Some(id) => {
                    output_ids.push(id);
                    start = end;
                }
                None => return vec![self.unk_id],
            }
        }
        output_ids
    }
}

pub fn semantic_models_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app_data_dir: {}", e))?
        .join("models")
        .join("semantic-router");
    Ok(dir)
}

fn model_dir(root: &Path, model_id: &str) -> PathBuf {
    root.join(model_id)
}

pub fn is_model_downloaded(root: &Path, model_id: &str) -> bool {
    let dir = model_dir(root, model_id);
    dir.join(MODEL_FILE_NAME).is_file() && dir.join(VOCAB_FILE_NAME).is_file()
}

pub fn list_local_models_status(app: &AppHandle) -> Result<Vec<LocalSemanticModelStatus>, String> {
    let root = semantic_models_root(app)?;
    let downloading = DOWNLOADING_MODELS
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    Ok(LOCAL_BGE_CATALOG
        .iter()
        .map(|entry| LocalSemanticModelStatus {
            id: entry.id.to_string(),
            name: entry.name.to_string(),
            size_mb: entry.size_mb,
            role: entry.role.to_string(),
            downloaded: is_model_downloaded(&root, entry.id),
            downloading: downloading.contains(entry.id),
        })
        .collect())
}

fn encode_with_session(
    session: &mut Session,
    tokenizer: &WordPieceTokenizer,
    has_token_type_ids: bool,
    text: &str,
) -> Result<Vec<f32>, String> {
    let (ids, mask, type_ids) = tokenizer.encode(text, MAX_SEQ_LEN);
    let seq_len = ids.len();

    let ids_arr = Array2::from_shape_vec((1, seq_len), ids)
        .map_err(|e| format!("Failed to build input_ids tensor: {}", e))?;
    let mask_arr = Array2::from_shape_vec((1, seq_len), mask)
        .map_err(|e| format!("Failed to build attention_mask tensor: {}", e))?;
    let ids_tensor = TensorRef::from_array_view(ids_arr.view())
        .map_err(|e| format!("Failed to wrap input_ids tensor: {}", e))?;
    let mask_tensor = TensorRef::from_array_view(mask_arr.view())
        .map_err(|e| format!("Failed to wrap attention_mask tensor: {}", e))?;

    let outputs = if has_token_type_ids {
        let type_arr = Array2::from_shape_vec((1, seq_len), type_ids)
            .map_err(|e| format!("Failed to build token_type_ids tensor: {}", e))?;
        let type_tensor = TensorRef::from_array_view(type_arr.view())
            .map_err(|e| format!("Failed to wrap token_type_ids tensor: {}", e))?;
        session
            .run(inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor,
                "token_type_ids" => type_tensor
            ])
            .map_err(|e| format!("Local BGE ONNX inference failed: {}", e))?
    } else {
        session
            .run(inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor
            ])
            .map_err(|e| format!("Local BGE ONNX inference failed: {}", e))?
    };

    let arr = outputs[0]
        .try_extract_array::<f32>()
        .map_err(|e| format!("Failed to extract BGE embedding output: {}", e))?;
    let shape = arr.shape();
    let slice = arr
        .as_slice()
        .ok_or_else(|| "BGE output tensor is not contiguous".to_string())?;

    // BGE uses [CLS] token pooling (index 0) + L2 normalization
    let cls_vec: Vec<f32> = if shape.len() == 3 && shape[0] >= 1 && shape[1] >= 1 {
        let hidden = shape[2];
        slice[..hidden].to_vec()
    } else if shape.len() == 2 && shape[0] >= 1 {
        let hidden = shape[1];
        slice[..hidden].to_vec()
    } else {
        return Err(format!("Unexpected BGE output tensor shape: {:?}", shape));
    };

    Ok(l2_normalize(&cls_vec))
}

fn load_or_get_engine<'a>(
    cache: &'a mut HashMap<String, LoadedBgeEngine>,
    root: &Path,
    model_id: &str,
) -> Result<&'a mut LoadedBgeEngine, String> {
    if !cache.contains_key(model_id) {
        let dir = model_dir(root, model_id);
        let onnx_path = dir.join(MODEL_FILE_NAME);
        let vocab_path = dir.join(VOCAB_FILE_NAME);
        if !onnx_path.is_file() || !vocab_path.is_file() {
            return Err(format!("Local BGE model '{}' is not downloaded.", model_id));
        }

        let load_start = Instant::now();
        let mut session = Session::builder()
            .map_err(|e| format!("Failed to create ORT session builder: {}", e))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("Failed to set ORT optimization level: {}", e))?
            .with_intra_threads(2)
            .map_err(|e| format!("Failed to set ORT intra threads: {}", e))?
            .commit_from_file(&onnx_path)
            .map_err(|e| format!("Failed to load ONNX model '{}': {}", model_id, e))?;

        let has_token_type_ids = session
            .inputs()
            .iter()
            .any(|inp| inp.name() == "token_type_ids");

        let tokenizer = WordPieceTokenizer::from_vocab_file(&vocab_path)?;

        // Precompute class centroids for default action candidates once per loaded model
        let candidates = default_action_candidates();
        let mut action_centroids = HashMap::with_capacity(candidates.len());
        for (label, samples) in &candidates {
            let mut vecs = Vec::with_capacity(samples.len());
            for s in samples {
                vecs.push(encode_with_session(
                    &mut session,
                    &tokenizer,
                    has_token_type_ids,
                    s,
                )?);
            }
            action_centroids.insert(label.clone(), compute_centroid(&vecs)?);
        }

        info!(
            "[SemanticRouter:LocalBGE] Loaded '{}' and built {} centroids in {} ms",
            model_id,
            action_centroids.len(),
            load_start.elapsed().as_millis()
        );

        cache.insert(
            model_id.to_string(),
            LoadedBgeEngine {
                session,
                tokenizer,
                has_token_type_ids,
                action_centroids,
            },
        );
    }

    cache
        .get_mut(model_id)
        .ok_or_else(|| format!("Engine cache missing '{}'", model_id))
}

fn classify_with_single_model(
    root: &Path,
    model_id: &str,
    text: &str,
    config: &SemanticRouterConfig,
    start: Instant,
) -> Result<SemanticClassifyResult, String> {
    let mut cache = ENGINE_CACHE
        .lock()
        .map_err(|_| "Local BGE engine cache lock poisoned".to_string())?;
    let engine = load_or_get_engine(&mut cache, root, model_id)?;
    let query_vec = encode_with_session(
        &mut engine.session,
        &engine.tokenizer,
        engine.has_token_type_ids,
        text,
    )?;
    let scores = rank_against_centroids(
        &query_vec,
        &engine.action_centroids,
        LOCAL_SOFTMAX_TEMPERATURE,
    );
    let duration_ms = start.elapsed().as_millis() as u64;
    Ok(apply_decision_guards(
        text,
        scores,
        None,
        None,
        config,
        duration_ms,
        SemanticRouterBackend::LocalOnnx,
    ))
}

/// Classify text using local quantized BGE ONNX model(s):
/// - If `bge-small-zh-v1.5` is downloaded: run fast Stage 1 (~15-40ms).
/// - If Stage 1 is undecided and `bge-base-zh-v1.5` is also downloaded: automatically
///   cascade to Stage 2 (~60-110ms) for higher precision.
/// - If only `bge-base-zh-v1.5` is downloaded: run it directly.
pub fn classify_local_onnx(
    root: &Path,
    text: &str,
    config: &SemanticRouterConfig,
    start: Instant,
) -> Result<SemanticClassifyResult, String> {
    let has_small = is_model_downloaded(root, MODEL_BGE_SMALL_ID);
    let has_base = is_model_downloaded(root, MODEL_BGE_BASE_ID);

    if !has_small && !has_base {
        return Err(
            "Local BGE model is not downloaded yet. Download BGE Small ZH (23 MB) in Intent Routing Engine settings."
                .to_string(),
        );
    }

    if has_small {
        let stage1 = classify_with_single_model(root, MODEL_BGE_SMALL_ID, text, config, start)?;
        if stage1.decided || !has_base {
            return Ok(stage1);
        }
        info!(
            "[SemanticRouter:LocalBGE] Stage 1 ({}) undecided ({:?}), cascading to {}",
            MODEL_BGE_SMALL_ID, stage1.fallback_reason, MODEL_BGE_BASE_ID
        );
        return classify_with_single_model(root, MODEL_BGE_BASE_ID, text, config, start);
    }

    classify_with_single_model(root, MODEL_BGE_BASE_ID, text, config, start)
}

async fn download_file_with_fallback(
    client: &reqwest::Client,
    urls: &[String],
    dest_path: &Path,
    app: &AppHandle,
    model_id: &str,
    emit_progress: bool,
) -> Result<(), String> {
    let mut last_err = String::new();
    for url in urls {
        match download_single_url(client, url, dest_path, app, model_id, emit_progress).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                warn!(
                    "[SemanticRouter:LocalBGE] Download failed from {}: {}",
                    url, e
                );
                last_err = e;
            }
        }
    }
    Err(format!("All download mirrors failed: {}", last_err))
}

async fn download_single_url(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    app: &AppHandle,
    model_id: &str,
    emit_progress: bool,
) -> Result<(), String> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .map_err(|e| format!("HTTP request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP status {}", resp.status().as_u16()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let tmp_path = dest_path.with_extension("part");
    let mut file =
        fs::File::create(&tmp_path).map_err(|e| format!("Failed to create temp file: {}", e))?;

    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut stream = resp;

    while let Some(chunk) = stream
        .chunk()
        .await
        .map_err(|e| format!("Stream read failed: {}", e))?
    {
        file.write_all(&chunk)
            .map_err(|e| format!("Write failed: {}", e))?;
        downloaded += chunk.len() as u64;

        if emit_progress && last_emit.elapsed() >= Duration::from_millis(120) {
            let progress = if total_bytes > 0 {
                (downloaded as f64 / total_bytes as f64 * 100.0).min(99.5)
            } else {
                0.0
            };
            let _ = app.emit(
                "semantic-model-download-progress",
                LocalSemanticDownloadProgress {
                    model_id: model_id.to_string(),
                    progress,
                    downloaded_bytes: downloaded,
                    total_bytes,
                },
            );
            last_emit = Instant::now();
        }
    }

    file.flush().map_err(|e| format!("Flush failed: {}", e))?;
    drop(file);

    if downloaded < 1024 {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Downloaded file too small ({} bytes)", downloaded));
    }

    fs::rename(&tmp_path, dest_path)
        .map_err(|e| format!("Failed to finalize downloaded file: {}", e))?;

    if emit_progress {
        let _ = app.emit(
            "semantic-model-download-progress",
            LocalSemanticDownloadProgress {
                model_id: model_id.to_string(),
                progress: 100.0,
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.max(downloaded),
            },
        );
    }

    Ok(())
}

pub async fn download_local_model(
    app: &AppHandle,
    model_id: &str,
    proxy_url: Option<&str>,
) -> Result<LocalSemanticModelStatus, String> {
    let entry = LOCAL_BGE_CATALOG
        .iter()
        .find(|e| e.id == model_id)
        .ok_or_else(|| format!("Unknown local semantic model '{}'", model_id))?;

    {
        let mut set = DOWNLOADING_MODELS
            .lock()
            .map_err(|_| "Download state lock poisoned".to_string())?;
        if !set.insert(model_id.to_string()) {
            return Err(format!("Model '{}' is already downloading", model_id));
        }
    }

    let root = semantic_models_root(app)?;
    let dir = model_dir(&root, model_id);
    if let Err(e) = fs::create_dir_all(&dir) {
        if let Ok(mut set) = DOWNLOADING_MODELS.lock() {
            set.remove(model_id);
        }
        return Err(format!("Failed to create model directory: {}", e));
    }

    let result = async {
        let client = crate::http_client::get_shared_client(proxy_url)?;

        let vocab_urls = vec![
            format!(
                "https://hf-mirror.com/{}/resolve/main/vocab.txt",
                entry.hf_repo
            ),
            format!(
                "https://huggingface.co/{}/resolve/main/vocab.txt",
                entry.hf_repo
            ),
        ];
        download_file_with_fallback(
            &client,
            &vocab_urls,
            &dir.join(VOCAB_FILE_NAME),
            app,
            model_id,
            false,
        )
        .await?;

        let onnx_urls = vec![
            format!(
                "https://hf-mirror.com/{}/resolve/main/onnx/model_quantized.onnx",
                entry.hf_repo
            ),
            format!(
                "https://huggingface.co/{}/resolve/main/onnx/model_quantized.onnx",
                entry.hf_repo
            ),
        ];
        download_file_with_fallback(
            &client,
            &onnx_urls,
            &dir.join(MODEL_FILE_NAME),
            app,
            model_id,
            true,
        )
        .await?;

        if let Ok(mut cache) = ENGINE_CACHE.lock() {
            cache.remove(model_id);
        }

        Ok::<(), String>(())
    }
    .await;

    if let Ok(mut set) = DOWNLOADING_MODELS.lock() {
        set.remove(model_id);
    }

    result?;

    Ok(LocalSemanticModelStatus {
        id: entry.id.to_string(),
        name: entry.name.to_string(),
        size_mb: entry.size_mb,
        role: entry.role.to_string(),
        downloaded: true,
        downloading: false,
    })
}

pub fn delete_local_model(app: &AppHandle, model_id: &str) -> Result<(), String> {
    if !LOCAL_BGE_CATALOG.iter().any(|e| e.id == model_id) {
        return Err(format!("Unknown local semantic model '{}'", model_id));
    }
    if let Ok(mut cache) = ENGINE_CACHE.lock() {
        cache.remove(model_id);
    }
    let root = semantic_models_root(app)?;
    let dir = model_dir(&root, model_id);
    if dir.exists() {
        fs::remove_dir_all(&dir)
            .map_err(|e| format!("Failed to delete model '{}': {}", model_id, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordpiece_tokenizer_splits_cjk_english_and_subwords() {
        let vocab = "[PAD]\n[UNK]\n[CLS]\n[SEP]\n帮\n我\n合\n并\npr\nmain\n##ing\ntest\n";
        let tok = WordPieceTokenizer::from_vocab_str(vocab);
        let (ids, mask, types) = tok.encode("帮我合并 PR testing", 32);
        // [CLS]=2, 帮=4, 我=5, 合=6, 并=7, pr=8, test=11, ##ing=10, [SEP]=3
        assert_eq!(ids, vec![2, 4, 5, 6, 7, 8, 11, 10, 3]);
        assert_eq!(mask, vec![1; 9]);
        assert_eq!(types, vec![0; 9]);
    }

    #[test]
    fn wordpiece_tokenizer_respects_max_len() {
        let vocab = "[PAD]\n[UNK]\n[CLS]\n[SEP]\n你\n好\n世\n界\n";
        let tok = WordPieceTokenizer::from_vocab_str(vocab);
        let (ids, _, _) = tok.encode("你好世界", 4);
        assert_eq!(ids, vec![2, 4, 5, 3]);
    }
}
