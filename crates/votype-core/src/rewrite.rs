//! Global selection voice in-place rewrite & On-demand Review workbench state machines.

use crate::cleaner::clean_model_output;
use crate::redact::redact_sensitive_text;
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};

pub const FALLBACK_CLIPBOARD_NOTICE: &str = "已复制改写结果，请手动粘贴";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewritePhase {
    Idle,
    CapturingSelection,
    RecordingInstruction,
    Rewriting,
    VerifyingTarget,
    ApplyingReplacement,
    Replaced,
    FallbackCopied,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewriteFallbackReason {
    FocusChanged,
    SecureInputField,
    ReadOnlyElement,
    AxReplaceUnsupported,
    AppBlacklisted,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSnapshot {
    pub pid: i32,
    pub app_name: String,
    pub element_hash: u64,
    pub is_secure: bool,
    pub is_editable: bool,
    pub is_blacklisted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewriteApplyOutcome {
    pub phase: RewritePhase,
    pub final_text: String,
    pub fallback_reason: Option<RewriteFallbackReason>,
    pub notice: Option<String>,
}

/// Verifies whether in-place replacement is safe or must gracefully fall back to clipboard copy.
pub fn verify_inplace_replacement(
    origin: &TargetSnapshot,
    current: &TargetSnapshot,
) -> Result<(), RewriteFallbackReason> {
    if current.is_secure {
        return Err(RewriteFallbackReason::SecureInputField);
    }
    if current.is_blacklisted {
        return Err(RewriteFallbackReason::AppBlacklisted);
    }
    if origin.pid != current.pid || origin.element_hash != current.element_hash {
        return Err(RewriteFallbackReason::FocusChanged);
    }
    if !current.is_editable {
        return Err(RewriteFallbackReason::ReadOnlyElement);
    }
    Ok(())
}

/// Applies voice rewrite in-place via `replace_fn`, falling back cleanly to `copy_fn` on any failure.
pub fn apply_global_rewrite<FReplace, FCopy>(
    origin: &TargetSnapshot,
    current: &TargetSnapshot,
    raw_model_output: &str,
    replace_fn: FReplace,
    copy_fn: FCopy,
) -> RewriteApplyOutcome
where
    FReplace: FnOnce(&str) -> bool,
    FCopy: FnOnce(&str),
{
    let cleaned = clean_model_output(raw_model_output);
    match verify_inplace_replacement(origin, current) {
        Ok(()) => {
            if replace_fn(&cleaned) {
                RewriteApplyOutcome {
                    phase: RewritePhase::Replaced,
                    final_text: cleaned,
                    fallback_reason: None,
                    notice: None,
                }
            } else {
                copy_fn(&cleaned);
                RewriteApplyOutcome {
                    phase: RewritePhase::FallbackCopied,
                    final_text: cleaned,
                    fallback_reason: Some(RewriteFallbackReason::AxReplaceUnsupported),
                    notice: Some(FALLBACK_CLIPBOARD_NOTICE.into()),
                }
            }
        }
        Err(reason) => {
            copy_fn(&cleaned);
            RewriteApplyOutcome {
                phase: RewritePhase::FallbackCopied,
                final_text: cleaned,
                fallback_reason: Some(reason),
                notice: Some(FALLBACK_CLIPBOARD_NOTICE.into()),
            }
        }
    }
}

/// Builds a redacted prompt payload for selection voice rewrite.
pub fn build_selection_rewrite_prompt(selected_text: &str, voice_instruction: &str) -> String {
    let safe_sel = redact_sensitive_text(selected_text);
    let safe_ins = redact_sensitive_text(voice_instruction);
    format!(
        "请根据用户的语音指令改写以下选中文本，仅输出改写后的最终文本，不要解释。\n\n[选中文本]\n{safe_sel}\n\n[改写指令]\n{safe_ins}"
    )
}

// === On-demand Review Window (Diff Editing + Multi-Model Compare + In-Window Voice Rewrite) ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffChunkKind {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffChunk {
    pub kind: DiffChunkKind,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCandidate {
    pub model_id: String,
    pub model_label: String,
    pub output_text: String,
    pub latency_ms: u64,
    pub diff_chunks: Vec<DiffChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSession {
    pub history_id: Option<i64>,
    pub source_text: String,
    pub active_text: String,
    pub candidates: Vec<ReviewCandidate>,
    pub rewrite_turns: Vec<(String, String)>,
}

pub fn compute_diff_chunks(source: &str, revised: &str) -> Vec<DiffChunk> {
    let diff = TextDiff::from_chars(source, revised);
    let mut out: Vec<DiffChunk> = Vec::new();
    for ch in diff.iter_all_changes() {
        let kind = match ch.tag() {
            ChangeTag::Equal => DiffChunkKind::Equal,
            ChangeTag::Delete => DiffChunkKind::Delete,
            ChangeTag::Insert => DiffChunkKind::Insert,
        };
        if let Some(last) = out.last_mut() {
            if last.kind == kind {
                last.text.push_str(ch.value());
                continue;
            }
        }
        out.push(DiffChunk {
            kind,
            text: ch.value().to_string(),
        });
    }
    out
}

impl ReviewSession {
    pub fn new(
        history_id: Option<i64>,
        source_text: String,
        candidates: Vec<(String, String, String, u64)>,
    ) -> Self {
        let built: Vec<ReviewCandidate> = candidates
            .into_iter()
            .map(|(model_id, model_label, raw_out, latency_ms)| {
                let output_text = clean_model_output(&raw_out);
                let diff_chunks = compute_diff_chunks(&source_text, &output_text);
                ReviewCandidate {
                    model_id,
                    model_label,
                    output_text,
                    latency_ms,
                    diff_chunks,
                }
            })
            .collect();
        let active_text = built
            .first()
            .map(|c| c.output_text.clone())
            .unwrap_or_else(|| source_text.clone());
        Self {
            history_id,
            source_text,
            active_text,
            candidates: built,
            rewrite_turns: Vec::new(),
        }
    }

    pub fn apply_in_window_voice_rewrite(&mut self, instruction: String, new_output: String) {
        let cleaned = clean_model_output(&new_output);
        self.rewrite_turns.push((instruction, cleaned.clone()));
        self.active_text = cleaned;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn global_rewrite_replaces_when_safe_and_falls_back_to_clipboard_on_focus_drift() {
        let origin = TargetSnapshot {
            pid: 100,
            app_name: "Cursor".into(),
            element_hash: 42,
            is_secure: false,
            is_editable: true,
            is_blacklisted: false,
        };

        let copied = RefCell::new(String::new());
        let ok = apply_global_rewrite(
            &origin,
            &origin,
            "<think>ok</think><edit>更清晰的版本</edit>",
            |txt| txt == "更清晰的版本",
            |txt| *copied.borrow_mut() = txt.to_string(),
        );
        assert_eq!(ok.phase, RewritePhase::Replaced);
        assert!(copied.borrow().is_empty());

        let drifted = TargetSnapshot {
            pid: 200,
            ..origin.clone()
        };
        let fb = apply_global_rewrite(
            &origin,
            &drifted,
            "<edit>回退剪贴板内容</edit>",
            |_| true,
            |txt| *copied.borrow_mut() = txt.to_string(),
        );
        assert_eq!(fb.phase, RewritePhase::FallbackCopied);
        assert_eq!(
            fb.fallback_reason,
            Some(RewriteFallbackReason::FocusChanged)
        );
        assert_eq!(copied.borrow().as_str(), "回退剪贴板内容");
    }

    #[test]
    fn review_session_computes_diffs_and_tracks_in_window_rewrites() {
        let mut s = ReviewSession::new(
            Some(1),
            "今天去开会".into(),
            vec![
                (
                    "sayit-polish-1.7b-q5".into(),
                    "SayIt 1.7B".into(),
                    "<dictate>今天去参加会议。</dictate>".into(),
                    180,
                ),
                (
                    "openai::gpt-4.1-mini".into(),
                    "GPT-4.1".into(),
                    "今天要去开会。".into(),
                    620,
                ),
            ],
        );
        assert_eq!(s.candidates.len(), 2);
        assert_eq!(s.active_text, "今天去参加会议。");
        s.apply_in_window_voice_rewrite(
            "改得更正式".into(),
            "<edit>今日将出席项目会议。</edit>".into(),
        );
        assert_eq!(s.active_text, "今日将出席项目会议。");
        assert_eq!(s.rewrite_turns.len(), 1);
    }
}
