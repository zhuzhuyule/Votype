use serde::{Deserialize, Serialize};

/// Unified streaming transcription delta shared across all local/online/Apple ASR backends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDelta {
    /// UI-stable prefix that monotonically grows and will not flicker.
    pub committed: String,
    /// Revisable tail currently being decoded.
    pub tentative: String,
    /// Whether this delta closes the utterance.
    pub is_final: bool,
    /// Monotonic revision counter within a session.
    #[serde(default)]
    pub revision: u64,
    /// Optional detected language code (e.g. "zh", "en").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl TranscriptDelta {
    pub fn full_text(&self) -> String {
        if self.committed.is_empty() {
            return self.tentative.clone();
        }
        if self.tentative.is_empty() {
            return self.committed.clone();
        }
        let needs_space = self
            .committed
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric())
            && self
                .tentative
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        if needs_space {
            format!("{} {}", self.committed, self.tentative)
        } else {
            format!("{}{}", self.committed, self.tentative)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.committed.trim().is_empty() && self.tentative.trim().is_empty()
    }
}

/// Normalized Vision OCR text block in top-left origin [0, 1] coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrTextBlock {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub confidence: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisionOcrOutput {
    pub text: String,
    pub blocks: Vec<OcrTextBlock>,
    pub elapsed_ms: u64,
    pub backend: String,
}

/// JSONL response envelope from `votype-llm`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmRunOutcome {
    pub text: String,
    pub cancelled: bool,
    pub prompt_tokens: usize,
    pub prompt_evaluated: usize,
    pub output_tokens: usize,
    pub forward_passes: usize,
    pub prompt_ms: f64,
    pub generate_ms: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmPrefixOutcome {
    pub cancelled: bool,
    pub hit: bool,
    pub prefix_tokens: usize,
    pub elapsed_ms: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_delta_full_text_joins_cjk_and_ascii_cleanly() {
        let cjk = TranscriptDelta {
            committed: "今天天气".into(),
            tentative: "不错".into(),
            is_final: false,
            revision: 1,
            language: Some("zh".into()),
        };
        assert_eq!(cjk.full_text(), "今天天气不错");

        let en = TranscriptDelta {
            committed: "hello".into(),
            tentative: "world".into(),
            is_final: true,
            revision: 2,
            language: Some("en".into()),
        };
        assert_eq!(en.full_text(), "hello world");
    }
}
