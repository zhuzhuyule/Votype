//! Foreground context, selection, and OCR snapshot freezing, plus strict
//! non-empty selection rewrite gating.

use crate::context_engine::{self, EffectivePromptPolicy, ScreenContextSnapshot};
use crate::pipeline::CaptureIntent;
use crate::state::DesktopAppState;
use votype_core::intent::detect_spoken_intent;
use votype_core::router::resolve_routed_llm_model;

#[cfg(target_os = "macos")]
use votype_core::paste::{macos::MacOsPasteBackend, PasteBackend};

pub(crate) struct ActiveCaptureMeta {
    pub origin_pid: i32,
    pub origin_app: String,
    pub intent: CaptureIntent,
    pub selected_text: Option<String>,
    pub screen_ctx: ScreenContextSnapshot,
}

pub fn probe_active_app() -> (i32, String) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(ctx) = MacOsPasteBackend.probe_focus() {
            return (ctx.pid, ctx.app_name);
        }
    }
    (0, String::new())
}

/// Captures and freezes foreground application metadata, AX screen context, dynamic hotwords,
/// and non-empty selected text at dictation start so focus changes never corrupt delivery.
pub(crate) fn freeze_capture_context(
    state: &DesktopAppState,
    intent: CaptureIntent,
) -> ActiveCaptureMeta {
    let (origin_pid, origin_app) = probe_active_app();
    state.remember_external_app(origin_pid, origin_app.clone());
    let (screen_vocab_enabled, disable_sel_fallback) = state
        .settings
        .read()
        .map(|s| {
            let policy = context_engine::resolve_app_prompt_policy(&s, &origin_app, None);
            (
                s.screen_vocab_enabled,
                policy.disable_selection_clipboard_fallback,
            )
        })
        .unwrap_or((true, false));

    let screen_ctx =
        context_engine::probe_screen_context(origin_pid, &origin_app, screen_vocab_enabled);
    let ax_sel_chars = screen_ctx
        .non_empty_selected_text()
        .map(|s| s.chars().count())
        .unwrap_or(0);

    let selected_text = if intent == CaptureIntent::SelectionRewrite {
        screen_ctx
            .non_empty_selected_text()
            .map(str::to_string)
            .or_else(|| {
                context_engine::capture_selection_for_rewrite(origin_pid, disable_sel_fallback)
                    .filter(|s| !s.trim().is_empty())
            })
    } else {
        screen_ctx.non_empty_selected_text().map(str::to_string)
    };

    let captured_sel_chars = selected_text
        .as_deref()
        .map(|s| s.trim().chars().count())
        .unwrap_or(0);
    eprintln!(
        "[Selection] start intent={intent:?} app={origin_app} pid={origin_pid} ax_chars={ax_sel_chars} captured_chars={captured_sel_chars}"
    );

    ActiveCaptureMeta {
        origin_pid,
        origin_app,
        intent,
        selected_text,
        screen_ctx,
    }
}

/// Strict selection rewrite gate:
/// returns `true` ONLY when `selected_text` contains actual non-whitespace characters.
/// Never triggers solely because `ScreenContextSnapshot` (app name / window title / focused body)
/// is populated.
pub(crate) fn should_route_selection_rewrite(
    intent: CaptureIntent,
    selected_text: Option<&str>,
    global_selection_rewrite_enabled: bool,
    instruction_like: bool,
    auto_rewrite_on_selection: bool,
) -> bool {
    let has_non_empty_selection = selected_text.map(|s| !s.trim().is_empty()).unwrap_or(false);
    if !has_non_empty_selection {
        return false;
    }
    intent == CaptureIntent::SelectionRewrite
        || (intent == CaptureIntent::Dictate
            && global_selection_rewrite_enabled
            && (instruction_like || auto_rewrite_on_selection))
}

/// Finalizes selection capture after hotkey release (allowing deferred safe-copy in
/// Chromium/Electron apps where AX does not expose `AXSelectedText`) and evaluates the
/// strict non-empty selection rewrite gate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_selection_for_finish(
    intent: CaptureIntent,
    initial_selected_text: Option<String>,
    origin_pid: i32,
    origin_app: &str,
    disable_clipboard_fallback: bool,
    global_selection_rewrite_enabled: bool,
    auto_rewrite_on_selection: bool,
    instruction_like: bool,
) -> (Option<String>, bool) {
    let mut selected_text = initial_selected_text.filter(|s| !s.trim().is_empty());

    // On-demand safe-copy selection capture when AX didn't expose selection (e.g. Electron/Chromium
    // apps like Antigravity/Cursor/Chrome) — runs after hotkey release so held modifiers never
    // interfere with Cmd+C and normal dictation has zero clipboard/beep overhead.
    if selected_text.is_none()
        && !disable_clipboard_fallback
        && (intent == CaptureIntent::SelectionRewrite
            || (intent == CaptureIntent::Dictate
                && global_selection_rewrite_enabled
                && instruction_like))
    {
        selected_text = context_engine::capture_selection_for_rewrite(origin_pid, false)
            .filter(|s| !s.trim().is_empty());
    }

    let is_selection_rewrite = should_route_selection_rewrite(
        intent,
        selected_text.as_deref(),
        global_selection_rewrite_enabled,
        instruction_like,
        auto_rewrite_on_selection,
    );

    eprintln!(
        "[Selection] finish intent={intent:?} app={origin_app} has_sel={} sel_chars={} instruction_like={instruction_like} route_rewrite={is_selection_rewrite}",
        selected_text.is_some(),
        selected_text
            .as_deref()
            .map(|s| s.trim().chars().count())
            .unwrap_or(0),
    );

    (selected_text, is_selection_rewrite)
}

pub(crate) struct FinishPolicyContext {
    pub polish_enabled: bool,
    pub active_llm_id: String,
    pub learning_enabled: bool,
    pub multi_intent_enabled: bool,
    pub global_selection_rewrite_enabled: bool,
    pub auto_rewrite_on_selection: bool,
    pub policy: EffectivePromptPolicy,
}

/// Resolves per-app prompt policy, routed LLM model, and finish-stage toggles from settings.
pub(crate) fn resolve_finish_policy_context(
    state: &DesktopAppState,
    origin_app: &str,
    window_title: Option<&str>,
    raw_text: &str,
) -> FinishPolicyContext {
    let s_guard = state.settings.read().ok();
    let r_guard = state.registry.read().ok();
    match (s_guard, r_guard) {
        (Some(s), Some(r)) => {
            let policy = context_engine::resolve_app_prompt_policy(&s, origin_app, window_title);
            let parsed_preview =
                detect_spoken_intent(raw_text, s.single_hotkey_multi_intent_enabled);
            let decision =
                resolve_routed_llm_model(&s, &r, &parsed_preview.payload, parsed_preview.intent);
            FinishPolicyContext {
                polish_enabled: s.polish_enabled,
                active_llm_id: decision.model_id,
                learning_enabled: s.learning_profiles_enabled,
                multi_intent_enabled: s.single_hotkey_multi_intent_enabled,
                global_selection_rewrite_enabled: s.global_selection_rewrite_enabled,
                auto_rewrite_on_selection: s.auto_rewrite_on_selection,
                policy,
            }
        }
        _ => FinishPolicyContext {
            polish_enabled: true,
            active_llm_id: String::new(),
            learning_enabled: true,
            multi_intent_enabled: false,
            global_selection_rewrite_enabled: true,
            auto_rewrite_on_selection: false,
            policy: context_engine::resolve_app_prompt_policy(
                &votype_core::settings::AppSettings::default(),
                origin_app,
                None,
            ),
        },
    }
}

/// Appends recent recognized dictation to the bounded, clause-aligned rolling ASR context buffer.
pub(crate) fn update_rolling_asr_context(state: &DesktopAppState, recent_text: &str) {
    let trimmed = recent_text.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut guard) = state.dictation.rolling_asr_context.lock() {
        if !guard.is_empty() {
            guard.push(' ');
        }
        guard.push_str(trimmed);
        *guard = votype_core::cleaner::truncate_rolling_context_at_clause(&guard, 200);
    }
}

pub(crate) fn snapshot_rolling_asr_context(state: &DesktopAppState) -> String {
    state
        .dictation
        .rolling_asr_context
        .lock()
        .ok()
        .map(|g| votype_core::cleaner::truncate_rolling_context_at_clause(&g, 200))
        .unwrap_or_default()
}

/// Collects active vocabulary terms (live screen hotwords + top DB hotwords) for ASR echo checks.
pub(crate) fn collect_active_vocabulary(
    state: &DesktopAppState,
    screen_ctx: &ScreenContextSnapshot,
) -> Vec<String> {
    let mut terms = Vec::new();
    for t in &screen_ctx.hotwords.all_terms {
        let trimmed = t.trim();
        if !trimmed.is_empty() && !terms.iter().any(|x: &String| x == trimmed) {
            terms.push(trimmed.to_string());
        }
    }
    if let Ok(hw) = state.db.list_hotwords(40) {
        for item in hw {
            let target = item.target.trim();
            if !target.is_empty() && !terms.iter().any(|x: &String| x == target) {
                terms.push(target.to_string());
            }
        }
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_rewrite_never_triggers_when_selected_text_is_none_or_blank() {
        assert!(!should_route_selection_rewrite(
            CaptureIntent::SelectionRewrite,
            None,
            true,
            true,
            true
        ));
        assert!(!should_route_selection_rewrite(
            CaptureIntent::SelectionRewrite,
            Some("   \n\t "),
            true,
            true,
            true
        ));
        assert!(!should_route_selection_rewrite(
            CaptureIntent::Dictate,
            Some(""),
            true,
            true,
            true
        ));
    }

    #[test]
    fn selection_rewrite_triggers_only_with_non_empty_selected_text_and_valid_intent() {
        assert!(should_route_selection_rewrite(
            CaptureIntent::SelectionRewrite,
            Some("hello world"),
            false,
            false,
            false
        ));
        assert!(should_route_selection_rewrite(
            CaptureIntent::Dictate,
            Some("hello world"),
            true,
            true,
            false
        ));
        assert!(should_route_selection_rewrite(
            CaptureIntent::Dictate,
            Some("hello world"),
            true,
            false,
            true
        ));
        assert!(!should_route_selection_rewrite(
            CaptureIntent::Dictate,
            Some("hello world"),
            true,
            false,
            false
        ));
        assert!(!should_route_selection_rewrite(
            CaptureIntent::Dictate,
            Some("hello world"),
            false,
            true,
            true
        ));
        assert!(!should_route_selection_rewrite(
            CaptureIntent::PopupEdit,
            Some("hello world"),
            true,
            true,
            true
        ));
    }
}
