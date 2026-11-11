//! Bundled ASR model catalog (`@handy-computer/models` schema v2).

use std::collections::{BTreeSet, HashMap};

use once_cell::sync::Lazy;
use serde::Deserialize;

use crate::managers::model::{canonical_language_code, EngineType, ModelInfo};

const SCHEMA: u32 = 2;
const MIRRORS: &[&str] = &["https://blob.handy.computer"];
const KNOWN_DISPLAY_LANGS: &[&str] = &["zh", "yue", "en", "ja", "ko", "de", "es", "fr", "ru"];

const RECOMMENDED_IDS: &[&str] = &[
    "parakeet-unified-en-0.6b",
    "nemotron-3.5-asr-streaming-0.6b",
    "canary-180m-flash",
    "cohere-transcribe-03-2026",
    "whisper-medium",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogRoot {
    schema: u32,
    models: Vec<CatalogModel>,
    #[serde(default)]
    language_detector: Option<String>,
    #[serde(default)]
    results: HashMap<String, ModelResults>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogModel {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    repository: String,
    revision: String,
    family: String,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    capabilities: CatalogCaps,
    quant: String,
    role: String,
    #[serde(default)]
    files: HashMap<String, CatalogFile>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogCaps {
    #[serde(default)]
    streaming: bool,
    #[serde(default)]
    translate: bool,
    #[serde(default)]
    language_detection: bool,
    #[serde(default)]
    timestamps: bool,
}

#[derive(Deserialize)]
struct CatalogFile {
    filename: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize, Default)]
struct ModelResults {
    #[serde(default)]
    accuracy: HashMap<String, AccuracyCell>,
    #[serde(default)]
    performance: Performance,
}

#[derive(Deserialize)]
struct AccuracyCell {
    error: f64,
}

#[derive(Deserialize, Default)]
struct Performance {
    accelerated: Option<f64>,
    cpu: Option<f64>,
}

static ROOT: Lazy<CatalogRoot> = Lazy::new(|| {
    let root: CatalogRoot = serde_json::from_str(include_str!("catalog.json"))
        .expect("bundled catalog.json must be valid JSON");
    assert_eq!(root.schema, SCHEMA, "unsupported catalog schema");
    root
});

pub struct LanguageDetectorFile {
    pub repo_id: String,
    pub revision: String,
    pub filename: String,
    pub sha256: String,
    pub labels: Vec<String>,
}

pub static LANGUAGE_DETECTOR: Lazy<Option<LanguageDetectorFile>> = Lazy::new(|| {
    let id = ROOT.language_detector.as_deref()?;
    let model = ROOT
        .models
        .iter()
        .find(|m| m.id == id && m.role == "langid")?;
    let file = model.files.get(&model.quant)?;
    Some(LanguageDetectorFile {
        repo_id: model.repository.clone(),
        revision: model.revision.clone(),
        filename: file.filename.clone(),
        sha256: file.sha256.clone(),
        labels: model.languages.clone(),
    })
});

pub struct MirrorFile {
    pub url: String,
    pub sha256: String,
}

fn build_mirror_urls(
    repository: &str,
    revision: &str,
    filename: &str,
    sha256: &str,
) -> Vec<MirrorFile> {
    MIRRORS
        .iter()
        .map(|base| MirrorFile {
            url: format!(
                "{}/{}/{}/{}",
                base.trim_end_matches('/'),
                repository,
                revision,
                filename
            ),
            sha256: sha256.to_string(),
        })
        .collect()
}

pub fn mirror_fallbacks(model_id: &str) -> Vec<MirrorFile> {
    let Some(m) = ROOT
        .models
        .iter()
        .find(|m| m.id == model_id && m.role == "asr")
    else {
        return Vec::new();
    };
    let Some(file) = pick_file(m) else {
        return Vec::new();
    };
    build_mirror_urls(&m.repository, &m.revision, &file.filename, &file.sha256)
}

pub fn language_detector_download_urls() -> Vec<MirrorFile> {
    let Some(d) = LANGUAGE_DETECTOR.as_ref() else {
        return Vec::new();
    };
    let mut urls = vec![MirrorFile {
        url: format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            d.repo_id, d.revision, d.filename
        ),
        sha256: d.sha256.clone(),
    }];
    urls.extend(build_mirror_urls(
        &d.repo_id,
        &d.revision,
        &d.filename,
        &d.sha256,
    ));
    urls
}

const SPEED_SCALE: f64 = 8.0;
const ACCURACY_SCALE: f64 = 15.0;
const SPEED_FLOOR: f64 = 10.0;

fn speed_score(results: Option<&ModelResults>) -> f32 {
    let rtf = results.and_then(|r| r.performance.accelerated.or(r.performance.cpu));
    let score = match rtf {
        Some(rtf) if rtf > 0.0 => 100.0 * (1.0 - (-rtf / SPEED_SCALE).exp()),
        _ => SPEED_FLOOR,
    };
    (score.round() as f32 / 100.0).clamp(0.0, 1.0)
}

fn accuracy_score(model: &CatalogModel, results: Option<&ModelResults>) -> f32 {
    let Some(results) = results else {
        return 0.0;
    };
    let headline = std::iter::once("en".to_string())
        .chain(
            model
                .languages
                .first()
                .map(|l| canonical_language_code(&l.to_ascii_lowercase()).to_string()),
        )
        .find_map(|language| results.accuracy.get(&language));
    headline
        .map(|cell| {
            ((100.0 * (-cell.error / ACCURACY_SCALE).exp()).round() as f32 / 100.0).clamp(0.0, 1.0)
        })
        .unwrap_or(0.0)
}

fn pick_file(model: &CatalogModel) -> Option<&CatalogFile> {
    if !model.quant.is_empty() {
        if let Some(file) = model
            .files
            .get(&model.quant)
            .filter(|f| f.filename.ends_with(".gguf") && !f.filename.contains('/'))
        {
            return Some(file);
        }
    }

    model
        .files
        .values()
        .filter(|f| f.filename.ends_with(".gguf") && !f.filename.contains('/'))
        .min_by_key(|f| f.size)
}

fn generated_description(model: &CatalogModel) -> String {
    let mut features = Vec::new();
    if model.capabilities.translate {
        features.push("translation");
    }
    if model.capabilities.language_detection {
        features.push("auto language detection");
    }
    if model.capabilities.streaming {
        features.push("streaming");
    }
    if model.capabilities.timestamps {
        features.push("timestamps");
    }

    let languages: BTreeSet<String> = model
        .languages
        .iter()
        .map(|l| canonical_language_code(&l.to_ascii_lowercase()).to_string())
        .collect();
    let base = if languages.len() > 1 {
        format!("{}-language speech-to-text", languages.len())
    } else {
        let name = match languages.iter().next().map(String::as_str) {
            None | Some("en") => "English",
            Some("ar") => "Arabic",
            Some("ja") => "Japanese",
            Some("ko") => "Korean",
            Some("ru") => "Russian",
            Some("uk") => "Ukrainian",
            Some("vi") => "Vietnamese",
            Some("zh") => "Chinese",
            Some(other) => other,
        };
        format!("{name} speech-to-text")
    };

    if features.is_empty() {
        format!("{base}.")
    } else {
        format!("{base} with {}.", features.join(", "))
    }
}

fn to_model_info(model: &CatalogModel) -> Option<ModelInfo> {
    if model.role != "asr" || model.id.is_empty() || model.repository.is_empty() {
        return None;
    }

    let file = pick_file(model)?;
    let url = format!(
        "https://huggingface.co/{}/resolve/{}/{}",
        model.repository, model.revision, file.filename
    );
    let size_mb = ((file.size as f64) / (1024.0 * 1024.0)).round() as u64;

    let mut tags: Vec<String> = Vec::new();
    if RECOMMENDED_IDS.contains(&model.id.as_str()) {
        tags.push("recommended".to_string());
    }
    if !model.family.is_empty() && !tags.contains(&model.family) {
        tags.push(model.family.clone());
    }
    for lang in &model.languages {
        let canonical = canonical_language_code(&lang.to_ascii_lowercase()).to_string();
        if KNOWN_DISPLAY_LANGS.contains(&canonical.as_str()) && !tags.contains(&canonical) {
            tags.push(canonical);
        }
    }
    if model.capabilities.streaming && !tags.iter().any(|t| t == "streaming") {
        tags.push("streaming".to_string());
    }
    let tags = if tags.is_empty() { None } else { Some(tags) };

    let results = ROOT.results.get(&model.id);
    let description = if model.description.is_empty() {
        generated_description(model)
    } else {
        model.description.clone()
    };

    Some(ModelInfo {
        id: model.id.clone(),
        name: if model.name.is_empty() {
            model.id.clone()
        } else {
            model.name.clone()
        },
        description,
        filename: file.filename.clone(),
        url: Some(url),
        size_mb,
        is_downloaded: false,
        is_downloading: false,
        partial_size: 0,
        is_directory: false,
        engine_type: EngineType::TranscribeCpp,
        accuracy_score: accuracy_score(model, results),
        speed_score: speed_score(results),
        tags,
        is_default: true,
        sha256: (!file.sha256.is_empty()).then(|| file.sha256.clone()),
        supports_streaming: model.capabilities.streaming,
        supported_languages: model.languages.clone(),
        supports_language_detection: model.capabilities.language_detection,
        supports_translation: model.capabilities.translate,
    })
}

/// Build the built-in model library from the embedded `@handy-computer/models` catalog.
pub fn catalog_models() -> Vec<ModelInfo> {
    ROOT.models.iter().filter_map(to_model_info).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_parses_and_exposes_language_detector() {
        let models = catalog_models();
        assert!(!models.is_empty(), "catalog must parse");
        assert!(models.iter().all(|m| m.sha256.is_some()));

        let detector = LANGUAGE_DETECTOR
            .as_ref()
            .expect("catalog names a language detector");
        assert!(detector.filename.ends_with(".gguf"));
        assert!(detector.labels.iter().any(|l| l == "en"));
        assert!(detector.labels.iter().any(|l| l == "zh"));
    }

    #[test]
    fn recommended_models_exist_and_have_mirrors() {
        let models = catalog_models();
        for id in RECOMMENDED_IDS {
            assert!(
                models.iter().any(|m| m.id == *id),
                "missing recommended model {id}"
            );
            assert!(
                !mirror_fallbacks(id).is_empty(),
                "missing mirror fallbacks for {id}"
            );
        }
    }
}
