//! Single-hotkey multi-intent detection and routing:
//! Automatically routes a single dictation hotkey across:
//! - `<dictate>` (polish & insert)
//! - `<translate>` (translate & insert)
//! - `<define>` (explain term in native floating answer card)
//! - `<ask>` (answer question in native floating answer card)

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UtteranceIntent {
    Dictate,
    Translate,
    Define,
    Ask,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentParseResult {
    pub intent: UtteranceIntent,
    /// Stripped payload when a spoken prefix triggered the intent (e.g. "翻译成英文：今天开会" -> "今天开会").
    pub payload: String,
    pub target_language: Option<String>,
}

/// Detects explicit spoken multi-intent triggers before LLM invocation when
/// `single_hotkey_multi_intent_enabled` is enabled.
pub fn detect_spoken_intent(raw_text: &str, enabled: bool) -> IntentParseResult {
    let trimmed = raw_text.trim();
    if !enabled || trimmed.is_empty() {
        return IntentParseResult {
            intent: UtteranceIntent::Dictate,
            payload: trimmed.to_string(),
            target_language: None,
        };
    }

    // 1. Translation triggers
    for (prefix, lang) in [
        ("翻译成英文", "English"),
        ("翻译为英文", "English"),
        ("帮我翻译成英文", "English"),
        ("翻成英文", "English"),
        ("翻译成中文", "简体中文"),
        ("翻译为中文", "简体中文"),
        ("翻译成日文", "日本語"),
        ("翻译成日语", "日本語"),
        ("translate to english", "English"),
    ] {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with(prefix) {
            let rest = trimmed[prefix.len()..].trim_start_matches(['：', ':', '，', ',', ' ']);
            if rest.chars().count() >= 2 {
                return IntentParseResult {
                    intent: UtteranceIntent::Translate,
                    payload: rest.to_string(),
                    target_language: Some(lang.to_string()),
                };
            }
        }
    }

    // 2. Define / Explain term triggers
    for prefix in [
        "解释一下什么是",
        "解释一下",
        "什么是",
        "名词解释",
        "帮我解释",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let body = rest.trim_start_matches(['：', ':', ' ']);
            if body.chars().count() >= 2 && body.chars().count() <= 36 {
                return IntentParseResult {
                    intent: UtteranceIntent::Define,
                    payload: body.to_string(),
                    target_language: None,
                };
            }
        }
    }

    // 3. Direct Q&A triggers
    for prefix in ["问一下", "请问一下", "帮我查一下", "直接回答"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let body = rest.trim_start_matches(['：', ':', '，', ',', ' ']);
            if body.chars().count() >= 3 {
                return IntentParseResult {
                    intent: UtteranceIntent::Ask,
                    payload: body.to_string(),
                    target_language: None,
                };
            }
        }
    }

    IntentParseResult {
        intent: UtteranceIntent::Dictate,
        payload: trimmed.to_string(),
        target_language: None,
    }
}

/// Detects whether a spoken utterance is a concise command intended to rewrite,
/// translate, polish, or summarize already-selected text (e.g. "翻译成英文。", "改得更正式一点",
/// "总结成三点") rather than standalone dictation content.
pub fn looks_like_selection_instruction(raw_text: &str) -> bool {
    let trimmed = raw_text
        .trim()
        .trim_end_matches(['。', '.', '！', '!', '？', '?', '，', ',']);
    let char_count = trimmed.chars().count();
    if !(2..=36).contains(&char_count) {
        return false;
    }

    // If the user explicitly provided a standalone body after a translate prefix
    // (e.g. "翻译成英文：明天开会"), that is standalone translation, not a bare selection command.
    if detect_spoken_intent(trimmed, true).intent == UtteranceIntent::Translate {
        return false;
    }

    let lower = trimmed.to_ascii_lowercase();

    // Direct translation commands targeting selected text
    const TRANSLATE_EXACT_OR_PREFIX: &[&str] = &[
        "翻译成英文",
        "翻译为英文",
        "翻成英文",
        "转成英文",
        "翻译成英语",
        "翻译成中文",
        "翻译为中文",
        "翻成中文",
        "转成中文",
        "翻译成日文",
        "翻译成日语",
        "翻译成韩文",
        "翻译成韩语",
        "翻译一下",
        "帮我翻译",
        "把这段翻译",
        "把这个翻译",
        "把选中的翻译",
        "translate to english",
        "translate into english",
        "translate this",
        "translate to chinese",
        "translate into chinese",
    ];
    if TRANSLATE_EXACT_OR_PREFIX
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return true;
    }

    // Rewrite / polish / summarize / tone commands targeting selected text
    const EDIT_PREFIXES: &[&str] = &[
        "帮我改",
        "帮我润色",
        "帮我优化",
        "帮我精简",
        "帮我缩写",
        "帮我扩写",
        "帮我总结",
        "帮我概括",
        "帮我重写",
        "帮我整理",
        "把这段",
        "把这句",
        "把上面",
        "把选中",
        "润色一下",
        "润色这段",
        "优化一下",
        "优化这段",
        "改得",
        "改成",
        "改为",
        "改写",
        "重写",
        "精简",
        "缩写",
        "扩写",
        "总结",
        "概括",
        "整理一下",
        "修复语法",
        "纠正语法",
        "加上标点",
        "转成书面",
        "转成口语",
        "polish",
        "rewrite",
        "summarize",
        "shorten",
        "expand this",
        "fix grammar",
    ];
    EDIT_PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// Also inspects native SayIt-Polish XML intent tags emitted by the local model
/// (`<translate>`, `<define>`, `<ask>`) before tag stripping.
pub fn detect_model_output_intent(raw_model_output: &str) -> Option<UtteranceIntent> {
    let lower = raw_model_output.to_ascii_lowercase();
    if lower.contains("<define>") {
        Some(UtteranceIntent::Define)
    } else if lower.contains("<ask>") {
        Some(UtteranceIntent::Ask)
    } else if lower.contains("<translate>") {
        Some(UtteranceIntent::Translate)
    } else if lower.contains("<dictate>") {
        Some(UtteranceIntent::Dictate)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_spoken_translate_define_and_ask_intents() {
        let tr = detect_spoken_intent("翻译成英文：明天下午三点发布新版", true);
        assert_eq!(tr.intent, UtteranceIntent::Translate);
        assert_eq!(tr.payload, "明天下午三点发布新版");
        assert_eq!(tr.target_language.as_deref(), Some("English"));

        let def = detect_spoken_intent("什么是 KV Cache", true);
        assert_eq!(def.intent, UtteranceIntent::Define);
        assert_eq!(def.payload, "KV Cache");

        let ask = detect_spoken_intent("问一下 macOS 怎么查看端口占用", true);
        assert_eq!(ask.intent, UtteranceIntent::Ask);

        let dict = detect_spoken_intent("今天下午三点评审一下架构", true);
        assert_eq!(dict.intent, UtteranceIntent::Dictate);
    }

    #[test]
    fn distinguishes_selection_instructions_from_normal_dictation() {
        assert!(looks_like_selection_instruction("翻译成英文。"));
        assert!(looks_like_selection_instruction("帮我翻译成英文"));
        assert!(looks_like_selection_instruction("把这段翻译成日文"));
        assert!(looks_like_selection_instruction("改得更正式专业一点。"));
        assert!(looks_like_selection_instruction("润色一下"));
        assert!(looks_like_selection_instruction("总结成三点"));
        assert!(looks_like_selection_instruction("translate into english"));

        assert!(!looks_like_selection_instruction("今天下午三点开会"));
        assert!(!looks_like_selection_instruction(
            "翻译成英文：今天下午三点开会"
        ));
        assert!(!looks_like_selection_instruction(
            "我选中了内容，但是得到的结果只是把我说过的话翻译成了英文"
        ));
    }
}
