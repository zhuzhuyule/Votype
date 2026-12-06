use crate::settings::{SemanticRouterBackend, SemanticRouterConfig};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const EMBEDDING_SOFTMAX_TEMPERATURE: f32 = 0.08;
const ACTION_LABELS: [&str; 3] = ["pass_through", "lite_polish", "full_polish"];

type CentroidCacheKey = (String, String);
type CentroidMap = HashMap<String, Vec<f32>>;

/// Process-wide cache of L2-normalized class centroids keyed by `(resolved_embeddings_url, model_id)`.
static CENTROID_CACHE: Lazy<tokio::sync::Mutex<HashMap<CentroidCacheKey, CentroidMap>>> =
    Lazy::new(|| tokio::sync::Mutex::new(HashMap::new()));

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
pub struct SemanticScoreItem {
    pub label: String,
    pub probability: f32,
    pub raw_score: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
pub struct SemanticClassifyResult {
    pub top_label: String,
    pub confidence: f32,
    pub margin: f32,
    pub decided: bool,
    pub scores: Vec<SemanticScoreItem>,
    pub duration_ms: u64,
    pub backend: SemanticRouterBackend,
    pub fallback_reason: Option<String>,
}

/// High-quality bilingual (Chinese + English) multi-exemplar candidate dictionary
/// aligned strictly with `src-tauri/resources/prompts/system_smart_routing.md`.
pub fn default_action_candidates() -> HashMap<String, Vec<String>> {
    let mut map = HashMap::with_capacity(3);

    map.insert(
        "pass_through".to_string(),
        vec![
            "好的收到".to_string(),
            "谢谢，没问题".to_string(),
            "明天上午十点见".to_string(),
            "辛苦了，晚安".to_string(),
            "稍等我马上看".to_string(),
            "Sounds good, thanks!".to_string(),
            "Can you send me the doc?".to_string(),
            "Sure, I will be there in five minutes.".to_string(),
        ],
    );

    map.insert(
        "lite_polish".to_string(),
        vec![
            "嗯那个我们明天再聊吧".to_string(),
            "呃就是今天下午的会改到三点了".to_string(),
            "啊我刚才忘说了那个文件发你了".to_string(),
            "哦对了对了帮我把门关一下".to_string(),
            "让马特看一下八哥模型的输出结果".to_string(),
            "就是说我们这周可能来不及做完这个需求了".to_string(),
            "Um, I think we should maybe reschedule the meeting to tomorrow.".to_string(),
            "Uh, yeah, like, can you check that report real quick?".to_string(),
        ],
    );

    map.insert(
        "full_polish".to_string(),
        vec![
            "帮我把这个pr合到main然后部署到staging环境".to_string(),
            "这段代码在做异步初始化的时候会出现竞态条件需要加锁处理一下顺便把错误日志也补上"
                .to_string(),
            "我们需要把后端的接口从轮询改成WebSocket长连接同时做好断线重连和心跳检测机制"
                .to_string(),
            "关于下季度的产品路线图我建议先优先解决核心链路的性能瓶颈然后再推进商业化模块"
                .to_string(),
            "数据库迁移脚本在生产环境执行之前要先在预发环境跑一遍压测验证索引命中率".to_string(),
            "请帮我把这次复盘会议的结论整理成结构化的行动项明确每个模块的负责人和截止时间"
                .to_string(),
            "We need to refactor the authentication middleware to support OAuth2 token refresh and handle concurrent requests safely.".to_string(),
            "Let's benchmark the embedding latency across different batch sizes and cache the normalized centroids in memory.".to_string(),
        ],
    );

    map
}

/// Clear all cached embedding centroids (useful if callers ever want to force recomputation).
#[allow(dead_code)]
pub async fn clear_centroid_cache() {
    let mut cache = CENTROID_CACHE.lock().await;
    cache.clear();
}

/// L2-normalize a vector. Returns a zero vector of the same length when norm is near zero.
pub fn l2_normalize(vec: &[f32]) -> Vec<f32> {
    let norm_sq: f64 = vec.iter().map(|&x| (x as f64) * (x as f64)).sum();
    let norm = norm_sq.sqrt();
    if !norm.is_finite() || norm <= 1e-12 {
        return vec![0.0; vec.len()];
    }
    vec.iter().map(|&x| (x as f64 / norm) as f32).collect()
}

/// Cosine similarity between two equal-length vectors, clamped to `[-1.0, 1.0]`.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if !denom.is_finite() || denom <= 1e-12 {
        return 0.0;
    }
    (dot / denom).clamp(-1.0, 1.0) as f32
}

/// Compute the L2-normalized centroid of a non-empty batch of equal-dimension embeddings.
/// Individual vectors are L2-normalized prior to averaging so no single sample dominates.
pub fn compute_centroid(vectors: &[Vec<f32>]) -> Result<Vec<f32>, String> {
    if vectors.is_empty() {
        return Err("Cannot compute centroid of empty vector set".to_string());
    }
    let dim = vectors[0].len();
    if dim == 0 {
        return Err("Cannot compute centroid of zero-dimension vectors".to_string());
    }
    let mut sum = vec![0.0_f64; dim];
    for (idx, v) in vectors.iter().enumerate() {
        if v.len() != dim {
            return Err(format!(
                "Embedding dimension mismatch at index {}: expected {}, got {}",
                idx,
                dim,
                v.len()
            ));
        }
        let norm_v = l2_normalize(v);
        for (acc, &val) in sum.iter_mut().zip(norm_v.iter()) {
            *acc += val as f64;
        }
    }
    let count = vectors.len() as f64;
    let mean: Vec<f32> = sum.into_iter().map(|s| (s / count) as f32).collect();
    Ok(l2_normalize(&mean))
}

/// Convert raw similarity/logit scores into a sorted probability distribution via
/// temperature-scaled softmax. Results are sorted descending by probability.
pub fn softmax_with_temperature(
    raw_scores: &[(String, f32)],
    temperature: f32,
) -> Vec<SemanticScoreItem> {
    if raw_scores.is_empty() {
        return Vec::new();
    }
    let t = if temperature.is_finite() && temperature > 1e-6 {
        temperature as f64
    } else {
        EMBEDDING_SOFTMAX_TEMPERATURE as f64
    };

    let scaled: Vec<f64> = raw_scores
        .iter()
        .map(|(_, s)| {
            let v = if s.is_finite() { *s as f64 } else { 0.0 };
            v / t
        })
        .collect();

    let max_scaled = scaled.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let exps: Vec<f64> = scaled.iter().map(|&v| (v - max_scaled).exp()).collect();
    let sum_exp: f64 = exps.iter().sum();

    let mut items: Vec<SemanticScoreItem> = raw_scores
        .iter()
        .zip(exps.iter())
        .map(|((label, raw), &e)| SemanticScoreItem {
            label: label.clone(),
            probability: if sum_exp > 0.0 && sum_exp.is_finite() {
                (e / sum_exp) as f32
            } else {
                1.0 / (raw_scores.len() as f32)
            },
            raw_score: if raw.is_finite() { *raw } else { 0.0 },
        })
        .collect();

    sort_scores_desc(&mut items);
    items
}

fn sort_scores_desc(scores: &mut [SemanticScoreItem]) {
    scores.sort_by(|a, b| {
        b.probability
            .total_cmp(&a.probability)
            .then_with(|| b.raw_score.total_cmp(&a.raw_score))
            .then_with(|| a.label.cmp(&b.label))
    });
}

/// Rank a query embedding against class centroids using cosine similarity + temperature softmax.
pub fn rank_against_centroids(
    query_vec: &[f32],
    centroids: &HashMap<String, Vec<f32>>,
    temperature: f32,
) -> Vec<SemanticScoreItem> {
    let query_norm = l2_normalize(query_vec);
    let mut raw_scores = Vec::with_capacity(centroids.len());

    // Prefer deterministic label order for known action classes, then any extras.
    for label in ACTION_LABELS {
        if let Some(centroid) = centroids.get(label) {
            let sim = cosine_similarity(&query_norm, centroid);
            raw_scores.push((label.to_string(), sim));
        }
    }
    let mut extras: Vec<(&String, &Vec<f32>)> = centroids
        .iter()
        .filter(|(k, _)| !ACTION_LABELS.contains(&k.as_str()))
        .collect();
    extras.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (label, centroid) in extras {
        let sim = cosine_similarity(&query_norm, centroid);
        raw_scores.push((label.clone(), sim));
    }

    softmax_with_temperature(&raw_scores, temperature)
}

fn is_punctuation_or_space(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            ',' | '.'
                | '!'
                | '?'
                | ';'
                | ':'
                | '~'
                | '-'
                | '_'
                | '"'
                | '\''
                | '`'
                | '('
                | ')'
                | '['
                | ']'
                | '，'
                | '。'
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
        )
}

const ZH_FILLER_CHARS: [char; 5] = ['呃', '嗯', '哦', '啊', '额'];
const EN_FILLER_WORDS: [&str; 8] = ["um", "uh", "erm", "hmm", "hm", "uhh", "umm", "er"];
/// Non-filler Chinese words starting with '额' that should not be treated as a filler prefix.
const ZH_E_NON_FILLER_PREFIXES: [&str; 7] =
    ["额外", "额度", "额头", "额定", "额满", "额角", "额手"];

/// Conservative guard: detect pure Chinese/English filler utterances or short inputs
/// starting with filler words. Such inputs must never be directly classified as `pass_through`.
pub fn is_filler_guard_triggered(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let stripped = trimmed.trim_matches(is_punctuation_or_space);
    if stripped.is_empty() {
        return false;
    }

    // 1. Pure Chinese filler characters (e.g., "呃", "嗯嗯", "呃...", "嗯，啊")
    let non_punct_chars: Vec<char> = stripped
        .chars()
        .filter(|c| !is_punctuation_or_space(*c))
        .collect();
    if !non_punct_chars.is_empty() && non_punct_chars.iter().all(|c| ZH_FILLER_CHARS.contains(c)) {
        return true;
    }

    // 2. Pure English filler tokens (e.g., "um", "uh...", "um, uh")
    let tokens: Vec<String> = stripped
        .split(is_punctuation_or_space)
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if !tokens.is_empty() && tokens.iter().all(|t| EN_FILLER_WORDS.contains(&t.as_str())) {
        return true;
    }

    // 3. Short utterance starting with a Chinese filler character
    let char_len = stripped.chars().count();
    if char_len <= 30 {
        if let Some(first_ch) = stripped.chars().next() {
            if ZH_FILLER_CHARS.contains(&first_ch) {
                if first_ch == '额'
                    && ZH_E_NON_FILLER_PREFIXES
                        .iter()
                        .any(|prefix| stripped.starts_with(prefix))
                {
                    return false;
                }
                return true;
            }
        }
    }

    // 4. Short utterance starting with an English filler word on a word boundary
    if char_len <= 40 {
        if let Some(first_token) = tokens.first() {
            if EN_FILLER_WORDS.contains(&first_token.as_str()) {
                return true;
            }
        }
    }

    false
}

/// Programmatic zero-latency fast-path for ultra-short or filler-only inputs.
/// Avoids spending 2-3s on remote cascade classification for 1-4 char utterances
/// where semantic context is minimal.
pub fn try_fast_short_text_route(
    text: &str,
    backend: SemanticRouterBackend,
) -> Option<SemanticClassifyResult> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    if is_filler_guard_triggered(trimmed) {
        return Some(SemanticClassifyResult {
            top_label: "lite_polish".to_string(),
            confidence: 0.94,
            margin: 0.85,
            decided: true,
            scores: vec![
                SemanticScoreItem {
                    label: "lite_polish".to_string(),
                    probability: 0.94,
                    raw_score: 0.94,
                },
                SemanticScoreItem {
                    label: "pass_through".to_string(),
                    probability: 0.04,
                    raw_score: 0.04,
                },
                SemanticScoreItem {
                    label: "full_polish".to_string(),
                    probability: 0.02,
                    raw_score: 0.02,
                },
            ],
            duration_ms: 0,
            backend,
            fallback_reason: None,
        });
    }

    let stripped = trimmed.trim_matches(is_punctuation_or_space);
    if stripped.is_empty() {
        return None;
    }

    // Skip fast-path if input looks like code/path/symbol-heavy snippet
    if stripped
        .chars()
        .any(|c| matches!(c, '/' | '\\' | '=' | '{' | '}' | '<' | '>' | '`'))
    {
        return None;
    }

    let non_punct_count = stripped
        .chars()
        .filter(|c| !is_punctuation_or_space(*c))
        .count();

    let is_ultra_short = if stripped.is_ascii() {
        let word_count = stripped
            .split(is_punctuation_or_space)
            .filter(|w| !w.is_empty())
            .count();
        word_count <= 2 && non_punct_count <= 12
    } else {
        non_punct_count <= 4
    };

    if !is_ultra_short {
        return None;
    }

    Some(SemanticClassifyResult {
        top_label: "pass_through".to_string(),
        confidence: 0.96,
        margin: 0.85,
        decided: true,
        scores: vec![
            SemanticScoreItem {
                label: "pass_through".to_string(),
                probability: 0.96,
                raw_score: 0.96,
            },
            SemanticScoreItem {
                label: "lite_polish".to_string(),
                probability: 0.03,
                raw_score: 0.03,
            },
            SemanticScoreItem {
                label: "full_polish".to_string(),
                probability: 0.01,
                raw_score: 0.01,
            },
        ],
        duration_ms: 0,
        backend,
        fallback_reason: None,
    })
}

/// Apply conservative confidence, margin, and filler-word guards to produce the final decision.
pub fn apply_decision_guards(
    text: &str,
    mut scores: Vec<SemanticScoreItem>,
    explicit_margin: Option<f32>,
    backend_decided: Option<bool>,
    config: &SemanticRouterConfig,
    duration_ms: u64,
    backend: SemanticRouterBackend,
) -> SemanticClassifyResult {
    sort_scores_desc(&mut scores);

    let top_label = scores
        .first()
        .map(|s| s.label.clone())
        .unwrap_or_else(|| "full_polish".to_string());
    let confidence = scores.first().map(|s| s.probability).unwrap_or(0.0);
    let computed_margin = if scores.len() >= 2 {
        (scores[0].probability - scores[1].probability).max(0.0)
    } else {
        confidence
    };
    let margin = match explicit_margin {
        Some(m) if m.is_finite() && m >= 0.0 => m,
        _ => computed_margin,
    };

    let (decided, fallback_reason) =
        if top_label == "pass_through" && is_filler_guard_triggered(text) {
            (false, Some("filler_word_guard".to_string()))
        } else if !ACTION_LABELS.contains(&top_label.as_str()) {
            (false, Some("unknown_label".to_string()))
        } else if backend_decided == Some(false) {
            (false, Some("backend_undecided".to_string()))
        } else if confidence < config.min_confidence {
            (false, Some("low_confidence".to_string()))
        } else if margin < config.min_margin {
            (false, Some("low_margin".to_string()))
        } else {
            (true, None)
        };

    SemanticClassifyResult {
        top_label,
        confidence,
        margin,
        decided,
        scores,
        duration_ms,
        backend,
        fallback_reason,
    }
}

/// Resolve the full OpenAI-compatible embeddings endpoint URL.
/// Appends `/embeddings` if the URL does not already end with `/embeddings`.
pub fn resolve_embeddings_url(endpoint_url: &str) -> Result<String, String> {
    let trimmed = endpoint_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Embeddings endpoint URL is empty.".to_string());
    }
    if trimmed.ends_with("/embeddings") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("{}/embeddings", trimmed))
    }
}

fn effective_timeout(timeout_ms: u64) -> Duration {
    let ms = if timeout_ms == 0 {
        3500
    } else {
        timeout_ms.max(100)
    };
    Duration::from_millis(ms)
}

#[derive(Debug, Clone)]
struct ParsedClassifyHttp {
    scores: Vec<SemanticScoreItem>,
    explicit_margin: Option<f32>,
    backend_decided: Option<bool>,
}

/// Tolerantly parse various JSON payload shapes returned by custom `/classify` endpoints.
///
/// Supported keys:
/// - `top_label` / `label`
/// - `confidence` / `score` / `top_confidence_percent` / `confidence_percent`
/// - `margin`
/// - `decided`
/// - `scores` / `probabilities` / `rankings` (either array of objects or map of label -> number)
/// - Optional wrapper object under `data`
fn parse_classify_http_response(value: &serde_json::Value) -> Result<ParsedClassifyHttp, String> {
    let root = if value.get("top_label").is_some()
        || value.get("label").is_some()
        || value.get("scores").is_some()
        || value.get("probabilities").is_some()
        || value.get("rankings").is_some()
    {
        value
    } else if let Some(data) = value.get("data").filter(|d| d.is_object()) {
        data
    } else {
        value
    };

    let top_label_opt = root
        .get("top_label")
        .or_else(|| root.get("label"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let confidence_opt = root
        .get("confidence")
        .or_else(|| root.get("score"))
        .and_then(|v| v.as_f64())
        .map(|v| {
            let f = v as f32;
            if f > 1.0 && f <= 100.0 {
                f / 100.0
            } else {
                f
            }
        })
        .or_else(|| {
            root.get("top_confidence_percent")
                .or_else(|| root.get("confidence_percent"))
                .and_then(|v| v.as_f64())
                .map(|v| ((v as f32) / 100.0).clamp(0.0, 1.0))
        });

    let explicit_margin = root
        .get("margin")
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);

    let backend_decided = root.get("decided").and_then(|v| v.as_bool());

    let mut scores: Vec<SemanticScoreItem> = Vec::new();
    let scores_val = root
        .get("scores")
        .or_else(|| root.get("probabilities"))
        .or_else(|| root.get("rankings"));

    if let Some(sv) = scores_val {
        if let Some(arr) = sv.as_array() {
            for item in arr {
                let label = item
                    .get("label")
                    .or_else(|| item.get("class"))
                    .or_else(|| item.get("name"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let raw = item
                    .get("raw_score")
                    .or_else(|| item.get("similarity"))
                    .or_else(|| item.get("score"))
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32);
                let prob = item
                    .get("probability")
                    .or_else(|| item.get("prob"))
                    .or_else(|| item.get("confidence"))
                    .or_else(|| item.get("score"))
                    .and_then(|v| v.as_f64())
                    .map(|v| {
                        let f = v as f32;
                        if f > 1.0 && f <= 100.0 {
                            f / 100.0
                        } else {
                            f
                        }
                    })
                    .or_else(|| {
                        item.get("confidence_percent")
                            .or_else(|| item.get("prob_percent"))
                            .or_else(|| item.get("score_percent"))
                            .and_then(|v| v.as_f64())
                            .map(|v| ((v as f32) / 100.0).clamp(0.0, 1.0))
                    })
                    .or_else(|| raw.map(|sim| ((sim + 1.0) / 2.0).clamp(0.0, 1.0)));

                if let (Some(label), Some(probability)) = (label, prob) {
                    scores.push(SemanticScoreItem {
                        label,
                        probability,
                        raw_score: raw.unwrap_or(probability),
                    });
                }
            }
        } else if let Some(map) = sv.as_object() {
            for (label, val) in map {
                if let Some(prob) = val.as_f64().map(|v| v as f32) {
                    scores.push(SemanticScoreItem {
                        label: label.clone(),
                        probability: prob,
                        raw_score: prob,
                    });
                } else if let Some(obj) = val.as_object() {
                    let prob = obj
                        .get("probability")
                        .or_else(|| obj.get("score"))
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32);
                    let raw = obj
                        .get("raw_score")
                        .or_else(|| obj.get("score"))
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32);
                    if let Some(probability) = prob {
                        scores.push(SemanticScoreItem {
                            label: label.clone(),
                            probability,
                            raw_score: raw.unwrap_or(probability),
                        });
                    }
                }
            }
        }
    }

    // Fallback: construct single score item from top_label + confidence when `scores` is absent
    if scores.is_empty() {
        let Some(top_label) = top_label_opt else {
            return Err("Classify HTTP response missing both `scores` and `top_label`".to_string());
        };
        let conf = confidence_opt.unwrap_or(0.0);
        scores.push(SemanticScoreItem {
            label: top_label,
            probability: conf,
            raw_score: conf,
        });
    } else {
        sort_scores_desc(&mut scores);
        // If backend explicitly supplied `top_label` + `confidence` and it's not yet in `scores`, insert it.
        if let Some(top_label) = top_label_opt {
            if !scores.iter().any(|s| s.label == top_label) {
                let conf = confidence_opt.unwrap_or(0.0);
                scores.push(SemanticScoreItem {
                    label: top_label,
                    probability: conf,
                    raw_score: conf,
                });
                sort_scores_desc(&mut scores);
            }
        }
    }

    Ok(ParsedClassifyHttp {
        scores,
        explicit_margin,
        backend_decided,
    })
}

async fn classify_via_http(
    text: &str,
    config: &SemanticRouterConfig,
    proxy_url: Option<&str>,
    start: Instant,
) -> Result<SemanticClassifyResult, String> {
    let endpoint = config.effective_endpoint_url();
    if endpoint.is_empty() {
        return Err("Classify HTTP endpoint URL is empty.".to_string());
    }

    let client = crate::http_client::get_shared_client(proxy_url)?;
    let candidates = default_action_candidates();
    let payload = serde_json::json!({
        "text": text,
        "candidates": candidates,
    });

    let mut req = client
        .post(endpoint)
        .timeout(effective_timeout(config.timeout_ms))
        .json(&payload);

    let api_key = config.effective_api_key();
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }

    let resp = req.send().await.map_err(|e| {
        format!(
            "Classify HTTP request failed: {}",
            crate::llm_client::format_reqwest_error(&e)
        )
    })?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read classify HTTP response body: {}", e))?;

    if !status.is_success() {
        let preview: String = body_text.chars().take(240).collect();
        return Err(format!(
            "Classify HTTP endpoint returned status {}: {}",
            status.as_u16(),
            preview
        ));
    }

    let json_val: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("Failed to parse classify HTTP JSON response: {}", e))?;
    let parsed = parse_classify_http_response(&json_val)?;

    let duration_ms = start.elapsed().as_millis() as u64;
    Ok(apply_decision_guards(
        text,
        parsed.scores,
        parsed.explicit_margin,
        parsed.backend_decided,
        config,
        duration_ms,
        SemanticRouterBackend::ClassifyHttp,
    ))
}

#[derive(Deserialize)]
struct OpenAiEmbeddingItem {
    #[serde(default)]
    index: Option<usize>,
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
struct OpenAiEmbeddingsResponse {
    data: Vec<OpenAiEmbeddingItem>,
}

async fn request_openai_embeddings(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    model_id: &str,
    inputs: &[String],
    timeout: Duration,
) -> Result<Vec<Vec<f32>>, String> {
    let payload = if inputs.len() == 1 {
        serde_json::json!({
            "model": model_id,
            "input": &inputs[0],
        })
    } else {
        serde_json::json!({
            "model": model_id,
            "input": inputs,
        })
    };

    let mut req = client.post(url).timeout(timeout).json(&payload);
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }

    let resp = req.send().await.map_err(|e| {
        format!(
            "Embeddings HTTP request failed: {}",
            crate::llm_client::format_reqwest_error(&e)
        )
    })?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read embeddings response body: {}", e))?;

    if !status.is_success() {
        let preview: String = body_text.chars().take(240).collect();
        return Err(format!(
            "Embeddings endpoint returned status {}: {}",
            status.as_u16(),
            preview
        ));
    }

    let parsed: OpenAiEmbeddingsResponse = serde_json::from_str(&body_text)
        .map_err(|e| format!("Failed to parse embeddings JSON response: {}", e))?;

    if parsed.data.len() != inputs.len() {
        return Err(format!(
            "Embeddings count mismatch: sent {}, received {}",
            inputs.len(),
            parsed.data.len()
        ));
    }

    // Reorder according to `index` if supplied by the API
    let mut ordered: Vec<(usize, Vec<f32>)> = parsed
        .data
        .into_iter()
        .enumerate()
        .map(|(pos, item)| (item.index.unwrap_or(pos), item.embedding))
        .collect();
    ordered.sort_by_key(|(idx, _)| *idx);

    Ok(ordered.into_iter().map(|(_, emb)| emb).collect())
}

async fn get_or_build_centroids(
    client: &reqwest::Client,
    resolved_url: &str,
    api_key: &str,
    model_id: &str,
    timeout: Duration,
) -> Result<CentroidMap, String> {
    let cache_key = (resolved_url.to_string(), model_id.to_string());
    {
        let cache = CENTROID_CACHE.lock().await;
        if let Some(existing) = cache.get(&cache_key) {
            return Ok(existing.clone());
        }
    }

    let candidates = default_action_candidates();
    let mut flat_inputs: Vec<String> = Vec::new();
    let mut slices: Vec<(String, usize, usize)> = Vec::with_capacity(ACTION_LABELS.len());

    for label in ACTION_LABELS {
        if let Some(samples) = candidates.get(label) {
            let start_idx = flat_inputs.len();
            flat_inputs.extend(samples.iter().cloned());
            let end_idx = flat_inputs.len();
            slices.push((label.to_string(), start_idx, end_idx));
        }
    }

    let all_embeddings = request_openai_embeddings(
        client,
        resolved_url,
        api_key,
        model_id,
        &flat_inputs,
        timeout,
    )
    .await?;

    let mut centroids: CentroidMap = HashMap::with_capacity(slices.len());
    for (label, start_idx, end_idx) in slices {
        let centroid = compute_centroid(&all_embeddings[start_idx..end_idx])?;
        centroids.insert(label, centroid);
    }

    {
        let mut cache = CENTROID_CACHE.lock().await;
        cache.insert(cache_key, centroids.clone());
    }

    Ok(centroids)
}

async fn classify_via_openai_embeddings(
    text: &str,
    config: &SemanticRouterConfig,
    proxy_url: Option<&str>,
    start: Instant,
) -> Result<SemanticClassifyResult, String> {
    let resolved_url = resolve_embeddings_url(config.effective_endpoint_url())?;
    let model_id = config.model_id.trim();
    if model_id.is_empty() {
        return Err("Embeddings model_id is required for OpenAI Embeddings backend.".to_string());
    }

    let client = crate::http_client::get_shared_client(proxy_url)?;
    let timeout = effective_timeout(config.timeout_ms);
    let api_key = config.effective_api_key();

    let centroids =
        get_or_build_centroids(&client, &resolved_url, api_key, model_id, timeout).await?;

    let single_input = vec![text.to_string()];
    let query_embs = request_openai_embeddings(
        &client,
        &resolved_url,
        api_key,
        model_id,
        &single_input,
        timeout,
    )
    .await?;

    let query_vec = query_embs
        .into_iter()
        .next()
        .ok_or_else(|| "Embeddings response contained no vector for input text".to_string())?;

    let scores = rank_against_centroids(&query_vec, &centroids, EMBEDDING_SOFTMAX_TEMPERATURE);
    let duration_ms = start.elapsed().as_millis() as u64;

    Ok(apply_decision_guards(
        text,
        scores,
        None,
        None,
        config,
        duration_ms,
        SemanticRouterBackend::OpenAiEmbeddings,
    ))
}

/// Unified semantic action classification entry point.
///
/// Classifies ASR text into `pass_through`, `lite_polish`, or `full_polish` using the configured
/// backend, applying conservative confidence, margin, and filler-word guards.
pub async fn classify_action(
    text: &str,
    config: &SemanticRouterConfig,
    proxy_url: Option<&str>,
) -> Result<SemanticClassifyResult, String> {
    classify_action_with_local_root(text, config, proxy_url, None).await
}

/// Same as [`classify_action`], with an optional local semantic models directory for `LocalOnnx`.
pub async fn classify_action_with_local_root(
    text: &str,
    config: &SemanticRouterConfig,
    proxy_url: Option<&str>,
    local_models_root: Option<&std::path::Path>,
) -> Result<SemanticClassifyResult, String> {
    let start = Instant::now();

    match config.backend {
        SemanticRouterBackend::Off => Err("Semantic router is disabled.".to_string()),
        SemanticRouterBackend::LocalOnnx => {
            if text.trim().is_empty() {
                return Err("Input text is empty.".to_string());
            }
            if let Some(fast) = try_fast_short_text_route(text, SemanticRouterBackend::LocalOnnx) {
                return Ok(fast);
            }
            let Some(root) = local_models_root else {
                return Err(
                    "Local ONNX semantic router model is not downloaded yet (Stage 2 reserved)."
                        .to_string(),
                );
            };
            let root_owned = root.to_path_buf();
            let text_owned = text.to_string();
            let cfg_owned = config.clone();
            tokio::task::spawn_blocking(move || {
                crate::semantic_router_local::classify_local_onnx(
                    &root_owned,
                    &text_owned,
                    &cfg_owned,
                    start,
                )
            })
            .await
            .map_err(|e| format!("Local BGE inference task panicked: {}", e))?
        }
        SemanticRouterBackend::ClassifyHttp => {
            if text.trim().is_empty() {
                return Err("Input text is empty.".to_string());
            }
            if let Some(fast) = try_fast_short_text_route(text, SemanticRouterBackend::ClassifyHttp)
            {
                return Ok(fast);
            }
            classify_via_http(text, config, proxy_url, start).await
        }
        SemanticRouterBackend::OpenAiEmbeddings => {
            if text.trim().is_empty() {
                return Err("Input text is empty.".to_string());
            }
            if let Some(fast) =
                try_fast_short_text_route(text, SemanticRouterBackend::OpenAiEmbeddings)
            {
                return Ok(fast);
            }
            classify_via_openai_embeddings(text, config, proxy_url, start).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(backend: SemanticRouterBackend) -> SemanticRouterConfig {
        SemanticRouterConfig {
            backend,
            endpoint_url: "http://127.0.0.1:9999".to_string(),
            api_key: String::new(),
            model_id: "text-embedding-3-small".to_string(),
            min_confidence: 0.55,
            min_margin: 0.08,
            timeout_ms: 1500,
            ..Default::default()
        }
    }

    #[test]
    fn default_candidates_cover_all_three_actions_with_bilingual_samples() {
        let candidates = default_action_candidates();
        assert_eq!(candidates.len(), 3);
        for key in ACTION_LABELS {
            let samples = candidates
                .get(key)
                .unwrap_or_else(|| panic!("Missing key {}", key));
            assert!(
                (7..=9).contains(&samples.len()),
                "Expected 7..=9 samples for {}, got {}",
                key,
                samples.len()
            );
            assert!(
                samples.iter().any(|s| s.is_ascii()),
                "Expected at least one English sample for {}",
                key
            );
            assert!(
                samples.iter().any(|s| !s.is_ascii()),
                "Expected at least one Chinese sample for {}",
                key
            );
        }
    }

    #[test]
    fn cosine_similarity_handles_identical_orthogonal_opposite_and_zero() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((cosine_similarity(&[2.0, 0.0], &[5.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert!((cosine_similarity(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    }

    #[test]
    fn softmax_with_temperature_sums_to_one_and_sorts_descending() {
        let raw = vec![
            ("lite_polish".to_string(), 0.62_f32),
            ("pass_through".to_string(), 0.78_f32),
            ("full_polish".to_string(), 0.51_f32),
        ];
        let scores = softmax_with_temperature(&raw, 0.08);
        assert_eq!(scores.len(), 3);
        assert_eq!(scores[0].label, "pass_through");
        assert_eq!(scores[1].label, "lite_polish");
        assert_eq!(scores[2].label, "full_polish");

        let sum: f32 = scores.iter().map(|s| s.probability).sum();
        assert!((sum - 1.0).abs() < 1e-5, "softmax sum was {}", sum);
        assert!(scores[0].probability > scores[1].probability);
        assert!(scores[1].probability > scores[2].probability);
        assert!((scores[0].raw_score - 0.78).abs() < 1e-6);
    }

    #[test]
    fn centroid_construction_normalizes_and_ranks_correctly() {
        let pt_centroid = compute_centroid(&[vec![10.0, 0.0, 0.0], vec![0.9, 0.1, 0.0]]).unwrap();
        let lp_centroid = compute_centroid(&[vec![0.0, 1.0, 0.0], vec![0.1, 0.9, 0.0]]).unwrap();
        let fp_centroid = compute_centroid(&[vec![0.0, 0.0, 1.0], vec![0.0, 0.1, 0.9]]).unwrap();

        // Centroids must be unit length
        let norm: f32 = pt_centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);

        let mut centroids = HashMap::new();
        centroids.insert("pass_through".to_string(), pt_centroid);
        centroids.insert("lite_polish".to_string(), lp_centroid);
        centroids.insert("full_polish".to_string(), fp_centroid);

        let scores = rank_against_centroids(&[0.95, 0.05, 0.0], &centroids, 0.08);
        assert_eq!(scores[0].label, "pass_through");
        assert!(scores[0].probability > 0.9);
    }

    #[test]
    fn filler_word_guard_blocks_pass_through_for_fillers_and_allows_normal_text() {
        // Pure fillers and filler-prefixed short utterances
        for filler in [
            "呃",
            "嗯",
            "哦",
            "啊",
            "额",
            "嗯嗯...",
            "呃，好的",
            "嗯那个我们明天聊",
            "哦，今天的会改到三点了",
            "um",
            "uh...",
            "Um, sounds good",
            "Uh sure",
        ] {
            assert!(
                is_filler_guard_triggered(filler),
                "Expected filler guard to trigger for {:?}",
                filler
            );
        }

        // Normal clean sentences and non-filler words starting with 额 / um-prefix
        for clean in [
            "好的收到",
            "谢谢，没问题",
            "Can you send me the doc?",
            "额外再加两个测试用例",
            "umbrella is on the table",
        ] {
            assert!(
                !is_filler_guard_triggered(clean),
                "Did not expect filler guard to trigger for {:?}",
                clean
            );
        }

        // Guard flips pass_through to undecided with filler_word_guard, but keeps lite_polish decided
        let cfg = test_config(SemanticRouterBackend::OpenAiEmbeddings);
        let pt_scores = vec![
            SemanticScoreItem {
                label: "pass_through".to_string(),
                probability: 0.92,
                raw_score: 0.85,
            },
            SemanticScoreItem {
                label: "lite_polish".to_string(),
                probability: 0.05,
                raw_score: 0.60,
            },
            SemanticScoreItem {
                label: "full_polish".to_string(),
                probability: 0.03,
                raw_score: 0.55,
            },
        ];
        let blocked = apply_decision_guards(
            "呃",
            pt_scores.clone(),
            None,
            None,
            &cfg,
            12,
            SemanticRouterBackend::OpenAiEmbeddings,
        );
        assert!(!blocked.decided);
        assert_eq!(
            blocked.fallback_reason.as_deref(),
            Some("filler_word_guard")
        );

        let allowed_clean = apply_decision_guards(
            "好的收到",
            pt_scores,
            None,
            None,
            &cfg,
            12,
            SemanticRouterBackend::OpenAiEmbeddings,
        );
        assert!(allowed_clean.decided);
        assert_eq!(allowed_clean.fallback_reason, None);
    }

    #[test]
    fn low_confidence_and_low_margin_trigger_conservative_fallback() {
        let cfg = test_config(SemanticRouterBackend::OpenAiEmbeddings);

        // High confidence (>= 0.55) but tiny margin (< 0.08) -> low_margin
        let low_margin_scores = vec![
            SemanticScoreItem {
                label: "lite_polish".to_string(),
                probability: 0.56,
                raw_score: 0.72,
            },
            SemanticScoreItem {
                label: "full_polish".to_string(),
                probability: 0.50,
                raw_score: 0.71,
            },
        ];
        let res_margin = apply_decision_guards(
            "测试一下这句话",
            low_margin_scores,
            None,
            None,
            &cfg,
            10,
            SemanticRouterBackend::OpenAiEmbeddings,
        );
        assert!(!res_margin.decided);
        assert_eq!(res_margin.fallback_reason.as_deref(), Some("low_margin"));

        // Low confidence (< 0.55) -> low_confidence
        let low_conf_scores = vec![
            SemanticScoreItem {
                label: "full_polish".to_string(),
                probability: 0.45,
                raw_score: 0.61,
            },
            SemanticScoreItem {
                label: "lite_polish".to_string(),
                probability: 0.30,
                raw_score: 0.58,
            },
            SemanticScoreItem {
                label: "pass_through".to_string(),
                probability: 0.25,
                raw_score: 0.56,
            },
        ];
        let res_conf = apply_decision_guards(
            "请帮我优化这段代码",
            low_conf_scores,
            None,
            None,
            &cfg,
            10,
            SemanticRouterBackend::OpenAiEmbeddings,
        );
        assert!(!res_conf.decided);
        assert_eq!(res_conf.fallback_reason.as_deref(), Some("low_confidence"));
    }

    #[test]
    fn parse_classify_http_response_supports_multiple_json_shapes() {
        // 1. Array of score objects
        let array_json = serde_json::json!({
            "top_label": "pass_through",
            "confidence": 0.88,
            "margin": 0.79,
            "decided": true,
            "scores": [
                {"label": "lite_polish", "probability": 0.09, "raw_score": 0.61},
                {"label": "pass_through", "probability": 0.88, "raw_score": 0.84},
                {"label": "full_polish", "probability": 0.03, "raw_score": 0.52}
            ]
        });
        let parsed = parse_classify_http_response(&array_json).unwrap();
        assert_eq!(parsed.scores.len(), 3);
        assert_eq!(parsed.scores[0].label, "pass_through");
        assert_eq!(parsed.backend_decided, Some(true));
        assert!((parsed.explicit_margin.unwrap() - 0.79).abs() < 1e-6);

        // 2. Map `probabilities`
        let map_json = serde_json::json!({
            "label": "full_polish",
            "probabilities": {
                "pass_through": 0.05,
                "lite_polish": 0.15,
                "full_polish": 0.80
            }
        });
        let parsed = parse_classify_http_response(&map_json).unwrap();
        assert_eq!(parsed.scores.len(), 3);
        assert_eq!(parsed.scores[0].label, "full_polish");
        assert!((parsed.scores[0].probability - 0.80).abs() < 1e-6);

        // 3. Minimal payload without `scores` -> constructs single score item
        let minimal_json = serde_json::json!({
            "label": "lite_polish",
            "score": 0.76,
            "margin": 0.22
        });
        let parsed = parse_classify_http_response(&minimal_json).unwrap();
        assert_eq!(parsed.scores.len(), 1);
        assert_eq!(parsed.scores[0].label, "lite_polish");
        assert!((parsed.scores[0].probability - 0.76).abs() < 1e-6);
        assert!((parsed.explicit_margin.unwrap() - 0.22).abs() < 1e-6);

        // 4. Wrapped inside `data`
        let wrapped_json = serde_json::json!({
            "data": {
                "top_label": "pass_through",
                "confidence": 0.91,
                "decided": false
            }
        });
        let parsed = parse_classify_http_response(&wrapped_json).unwrap();
        assert_eq!(parsed.scores[0].label, "pass_through");
        assert_eq!(parsed.backend_decided, Some(false));
    }

    #[test]
    fn resolve_embeddings_url_appends_path_when_missing() {
        assert_eq!(
            resolve_embeddings_url("https://api.example.com/v1").unwrap(),
            "https://api.example.com/v1/embeddings"
        );
        assert_eq!(
            resolve_embeddings_url("https://api.example.com/v1/").unwrap(),
            "https://api.example.com/v1/embeddings"
        );
        assert_eq!(
            resolve_embeddings_url("https://api.example.com/v1/embeddings").unwrap(),
            "https://api.example.com/v1/embeddings"
        );
        assert!(resolve_embeddings_url("   ").is_err());
    }

    #[test]
    fn off_and_local_onnx_backends_return_clear_messages() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let off_cfg = test_config(SemanticRouterBackend::Off);
        let off_err = rt
            .block_on(classify_action("好的收到", &off_cfg, None))
            .unwrap_err();
        assert_eq!(off_err, "Semantic router is disabled.");

        let onnx_cfg = test_config(SemanticRouterBackend::LocalOnnx);
        let onnx_err = rt
            .block_on(classify_action(
                "帮我把这段异步逻辑重构一下",
                &onnx_cfg,
                None,
            ))
            .unwrap_err();
        assert_eq!(
            onnx_err,
            "Local ONNX semantic router model is not downloaded yet (Stage 2 reserved)."
        );
    }

    #[test]
    fn openai_embeddings_end_to_end_caches_centroids_and_classifies() {
        use axum::{extract::State, routing::post, Json, Router};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let call_count = Arc::new(AtomicUsize::new(0));
            let batch_calls = Arc::new(AtomicUsize::new(0));

            async fn handler(
                State((calls, batches)): State<(Arc<AtomicUsize>, Arc<AtomicUsize>)>,
                Json(body): Json<serde_json::Value>,
            ) -> Json<serde_json::Value> {
                calls.fetch_add(1, Ordering::SeqCst);
                let inputs: Vec<String> = match body.get("input") {
                    Some(serde_json::Value::Array(arr)) => {
                        batches.fetch_add(1, Ordering::SeqCst);
                        arr.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    }
                    Some(serde_json::Value::String(s)) => vec![s.clone()],
                    _ => Vec::new(),
                };

                // Map sentences deterministically to 3 orthogonal subspaces so centroids separate cleanly.
                let candidates = default_action_candidates();
                let data: Vec<serde_json::Value> = inputs
                    .iter()
                    .enumerate()
                    .map(|(i, text)| {
                        let emb = if candidates["pass_through"].iter().any(|s| s == text)
                            || text == "好的收到我马上看一下"
                        {
                            vec![0.98_f32, 0.02, 0.0]
                        } else if candidates["lite_polish"].iter().any(|s| s == text)
                            || text.starts_with("嗯")
                        {
                            vec![0.02_f32, 0.98, 0.0]
                        } else {
                            vec![0.0_f32, 0.02, 0.98]
                        };
                        serde_json::json!({ "index": i, "embedding": emb })
                    })
                    .collect();

                Json(serde_json::json!({ "data": data }))
            }

            let app = Router::new()
                .route("/v1/embeddings", post(handler))
                .with_state((call_count.clone(), batch_calls.clone()));

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });

            let cfg = SemanticRouterConfig {
                backend: SemanticRouterBackend::OpenAiEmbeddings,
                endpoint_url: format!("http://{}/v1", addr),
                api_key: "test-key".to_string(),
                model_id: "test-embed-v1".to_string(),
                min_confidence: 0.55,
                min_margin: 0.08,
                timeout_ms: 1500,
                ..Default::default()
            };

            // First call: 1 batch call for centroids + 1 single query call = 2 calls
            let res1 = classify_action("好的收到我马上看一下", &cfg, None)
                .await
                .unwrap();
            assert_eq!(res1.top_label, "pass_through");
            assert!(res1.decided);
            assert_eq!(res1.scores.len(), 3);
            let sum1: f32 = res1.scores.iter().map(|s| s.probability).sum();
            assert!((sum1 - 1.0).abs() < 1e-4);
            assert_eq!(batch_calls.load(Ordering::SeqCst), 1);
            assert_eq!(call_count.load(Ordering::SeqCst), 2);

            // Second call: centroids cached -> only 1 single query call = 3 total calls
            let res2 = classify_action("帮我重构一下异步锁逻辑", &cfg, None)
                .await
                .unwrap();
            assert_eq!(res2.top_label, "full_polish");
            assert!(res2.decided);
            assert_eq!(batch_calls.load(Ordering::SeqCst), 1);
            assert_eq!(call_count.load(Ordering::SeqCst), 3);

            server.abort();
        });
    }

    #[test]
    fn classify_http_end_to_end_and_timeout_error_path() {
        use axum::{http::HeaderMap, routing::post, Json, Router};

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            async fn classify_handler(
                headers: HeaderMap,
                Json(body): Json<serde_json::Value>,
            ) -> Json<serde_json::Value> {
                assert_eq!(
                    headers.get("authorization").and_then(|v| v.to_str().ok()),
                    Some("Bearer secret-token")
                );
                assert!(body.get("text").and_then(|v| v.as_str()).is_some());
                assert!(body.get("candidates").and_then(|v| v.as_object()).is_some());

                Json(serde_json::json!({
                    "top_label": "pass_through",
                    "confidence": 0.91,
                    "margin": 0.85,
                    "decided": true,
                    "scores": [
                        { "label": "pass_through", "probability": 0.91, "raw_score": 0.87 },
                        { "label": "lite_polish", "probability": 0.06, "raw_score": 0.55 },
                        { "label": "full_polish", "probability": 0.03, "raw_score": 0.42 }
                    ]
                }))
            }

            async fn slow_handler() -> Json<serde_json::Value> {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Json(serde_json::json!({ "top_label": "pass_through", "confidence": 0.9 }))
            }

            let app = Router::new()
                .route("/classify", post(classify_handler))
                .route("/slow", post(slow_handler));

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });

            let ok_cfg = SemanticRouterConfig {
                backend: SemanticRouterBackend::ClassifyHttp,
                endpoint_url: format!("http://{}/classify", addr),
                api_key: "secret-token".to_string(),
                model_id: String::new(),
                min_confidence: 0.55,
                min_margin: 0.08,
                timeout_ms: 1500,
                ..Default::default()
            };

            let res = classify_action("帮我把这段代码提交到主分支并跑一下测试", &ok_cfg, None)
                .await
                .unwrap();
            assert_eq!(res.top_label, "pass_through");
            assert!(res.decided);
            assert_eq!(res.backend, SemanticRouterBackend::ClassifyHttp);

            // Timeout triggers clean Err for silent fallback in routing.rs
            let slow_cfg = SemanticRouterConfig {
                endpoint_url: format!("http://{}/slow", addr),
                timeout_ms: 120,
                ..ok_cfg
            };
            let err = classify_action("帮我把这段代码提交到主分支并跑一下测试", &slow_cfg, None)
                .await
                .unwrap_err();
            assert!(
                err.contains("Classify HTTP request failed"),
                "unexpected error: {}",
                err
            );

            server.abort();
        });
    }

    #[test]
    fn fast_short_text_route_handles_ultra_short_and_fillers_at_zero_latency() {
        let short = try_fast_short_text_route("开始", SemanticRouterBackend::ClassifyHttp).unwrap();
        assert!(short.decided);
        assert_eq!(short.top_label, "pass_through");
        assert_eq!(short.duration_ms, 0);

        let en_short =
            try_fast_short_text_route("ok", SemanticRouterBackend::ClassifyHttp).unwrap();
        assert!(en_short.decided);
        assert_eq!(en_short.top_label, "pass_through");

        let filler =
            try_fast_short_text_route("嗯那个明天", SemanticRouterBackend::ClassifyHttp).unwrap();
        assert!(filler.decided);
        assert_eq!(filler.top_label, "lite_polish");

        assert!(try_fast_short_text_route(
            "帮我把PR合到main并排查异步竞态",
            SemanticRouterBackend::ClassifyHttp
        )
        .is_none());
    }

    #[test]
    fn parse_classify_http_response_supports_rankings_and_confidence_percent() {
        let payload = serde_json::json!({
            "mode": "decision",
            "text": "帮我把PR合到main并排查异步竞态",
            "engine_used": "bge-small-zh (24M)",
            "top_label": "full_polish",
            "top_confidence_percent": 86.5,
            "margin": 0.1499,
            "decided": true,
            "action_recommendation": "EXECUTE",
            "rankings": [
                {"label": "full_polish", "similarity": 0.7309, "confidence_percent": 86.5},
                {"label": "lite_polish", "similarity": 0.581, "confidence_percent": 79.0},
                {"label": "pass_through", "similarity": 0.5132, "confidence_percent": 75.7}
            ],
            "total_ms": 318.94
        });

        let parsed = parse_classify_http_response(&payload).unwrap();
        assert_eq!(parsed.scores.len(), 3);
        assert_eq!(parsed.scores[0].label, "full_polish");
        assert!((parsed.scores[0].probability - 0.865).abs() < 1e-4);
        assert!((parsed.scores[0].raw_score - 0.7309).abs() < 1e-4);
        assert_eq!(parsed.scores[1].label, "lite_polish");
        assert!((parsed.scores[1].probability - 0.790).abs() < 1e-4);
        assert_eq!(parsed.scores[2].label, "pass_through");
        assert!((parsed.scores[2].probability - 0.757).abs() < 1e-4);
        assert!((parsed.explicit_margin.unwrap() - 0.1499).abs() < 1e-4);
        assert_eq!(parsed.backend_decided, Some(true));

        let decision = apply_decision_guards(
            "帮我把PR合到main并排查异步竞态",
            parsed.scores,
            parsed.explicit_margin,
            parsed.backend_decided,
            &test_config(SemanticRouterBackend::ClassifyHttp),
            319,
            SemanticRouterBackend::ClassifyHttp,
        );
        assert!(decision.decided);
        assert_eq!(decision.top_label, "full_polish");
        assert!((decision.confidence - 0.865).abs() < 1e-4);
        assert!((decision.margin - 0.1499).abs() < 1e-4);
        assert_eq!(decision.fallback_reason, None);
    }
}
