//! LLM prewarm, single/multi-model polish, selection rewrite, translation,
//! and screen assistant / Q&A intent handling.

use crate::context_engine::{self, EffectivePromptPolicy, ScreenContextSnapshot};
use crate::gestures_mac;
use crate::hotkey;
use crate::pipeline::{emit_state, DictationEventPayload};
use crate::state::DesktopAppState;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use tauri::AppHandle;
use votype_core::cleaner::{clean_model_output, sanitize_polish_candidate};
use votype_core::intent::{detect_model_output_intent, IntentParseResult, UtteranceIntent};
use votype_core::redact::redact_sensitive_text;
use votype_core::registry::ModelRuntime;
use votype_core::rewrite::build_selection_rewrite_prompt;
use votype_core::settings::ProviderConfig;
use votype_core::sidecar::online_llm::run_online_llm;

pub const SAYIT_SYSTEM_PROMPT: &str =
    "你是听写整理引擎：把语音识别的口述原文整理成用户真正想输出的文本，只输出整理结果。";
pub const POLISH_SYSTEM_HEAD: &str = "<|im_start|>system\n你是听写整理引擎：把语音识别的口述原文整理成用户真正想输出的文本，只输出整理结果。<|im_end|>\n<|im_start|>user\n<scene>general</scene>\n";
pub const POLISH_TAIL_THINK_SKIP: &str =
    "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n";
const SAYIT_TAIL_DICTATE: &str =
    "</text><|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n<dictate>";
const SAYIT_TAIL_TRANSLATE: &str =
    "</text><|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n<translate>";
const SAYIT_TAIL_ADAPTIVE: &str = "</text><|im_end|>\n<|im_start|>assistant\n<think>\n";

pub(crate) struct PolishOutcome {
    pub final_text: String,
    pub polish_ms: Option<u64>,
    pub model_emitted_qa_intent: bool,
    pub polish_error: Option<String>,
}

fn is_sayit_polish_model(model_id: &str, path: &Path) -> bool {
    let id_l = model_id.to_ascii_lowercase();
    let name_l = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    id_l.contains("sayit") || name_l.contains("sayit-polish") || name_l.contains("sayit_polish")
}

fn sayit_scene_for_app(app_name: &str) -> &'static str {
    let lower = app_name.to_ascii_lowercase();
    if ["cursor", "code", "xcode", "zed", "idea"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "code"
    } else if [
        "cmux",
        "terminal",
        "iterm",
        "ghostty",
        "warp",
        "antigravity",
        "claude",
        "chatgpt",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        "assistant"
    } else if [
        "wechat", "weixin", "slack", "lark", "feishu", "discord", "telegram", "messages",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        "chat"
    } else if ["obsidian", "notion", "notes", "pages", "typora"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "writing"
    } else {
        "general"
    }
}

fn sayit_target_lang_zh(lang: &str) -> &'static str {
    match lang.trim().to_ascii_lowercase().as_str() {
        "en" | "english" | "英文" | "英语" => "英文",
        "ja" | "japanese" | "日文" | "日语" => "日文",
        "ko" | "korean" | "韩文" | "韩语" => "韩文",
        "fr" | "french" | "法文" | "法语" => "法文",
        "de" | "german" | "德文" | "德语" => "德文",
        "es" | "spanish" | "西班牙文" | "西班牙语" => "西班牙文",
        "zh" | "chinese" | "中文" => "中文",
        _ => "英文",
    }
}

fn plain_sayit_field(s: &str) -> String {
    s.replace("<|im_start|>", "").replace("<|im_end|>", "")
}

/// Builds the exact KV prefix head for the currently selected local LLM once foreground
/// context is frozen, so speculative prewarming matches the formal polish prefix.
fn build_prewarm_head(
    state: &DesktopAppState,
    model_id: &str,
    model_path: &Path,
    origin_app: &str,
    screen_ctx: &ScreenContextSnapshot,
) -> String {
    let (policy, learning_enabled, multi_intent_enabled) = state
        .settings
        .read()
        .map(|s| {
            let pol = context_engine::resolve_app_prompt_policy(
                &s,
                origin_app,
                screen_ctx.window_title.as_deref(),
            );
            (
                pol,
                s.learning_profiles_enabled,
                s.single_hotkey_multi_intent_enabled,
            )
        })
        .unwrap_or_else(|_| {
            (
                context_engine::resolve_app_prompt_policy(
                    &votype_core::settings::AppSettings::default(),
                    origin_app,
                    None,
                ),
                true,
                false,
            )
        });

    if is_sayit_polish_model(model_id, model_path) {
        let scene = sayit_scene_for_app(origin_app);
        let mut head = format!(
            "<|im_start|>system\n{SAYIT_SYSTEM_PROMPT}<|im_end|>\n<|im_start|>user\n<scene>{scene}</scene>\n"
        );
        if !screen_ctx.hotwords.all_terms.is_empty() {
            let joined: String = screen_ctx
                .hotwords
                .all_terms
                .iter()
                .take(32)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("、");
            if !joined.is_empty() {
                head.push_str(&format!(
                    "<hotwords>{}</hotwords>\n",
                    plain_sayit_field(&joined)
                ));
            }
        }
        if multi_intent_enabled {
            head.push_str("<target_lang>英文</target_lang>\n");
        }
        head.push_str("<text>");
        return head;
    }

    let enriched = context_engine::build_enriched_system_prompt(
        &policy,
        &state.db,
        origin_app,
        (!screen_ctx.hotwords.is_empty()).then_some(&screen_ctx.hotwords),
        learning_enabled,
        true,
    );
    format!("<|im_start|>system\n{enriched}<|im_end|>\n<|im_start|>user\n")
}

/// Parallel Press-to-Warm: triggers a `maxTokens: 0` head-only KV prewarm as soon as
/// foreground context is ready during recording (yields cleanly to Metal ASR via `asrGpu`).
pub(crate) fn spawn_context_llm_prewarm(
    state: &DesktopAppState,
    origin_app: &str,
    screen_ctx: &ScreenContextSnapshot,
) {
    let active_llm_id = state
        .settings
        .read()
        .map(|s| s.active_llm_model_id.clone())
        .unwrap_or_default();
    let Some(model_path) = resolve_selected_local_llm_path(state) else {
        return;
    };
    let llm_client = Arc::clone(&state.dictation.llm_client);
    let warm_head = build_prewarm_head(state, &active_llm_id, &model_path, origin_app, screen_ctx);
    tauri::async_runtime::spawn(async move {
        if llm_client
            .ensure_model_loaded(&model_path, true)
            .await
            .is_ok()
        {
            let _ = llm_client
                .warm_prefix_only(&warm_head, Some("live-dictation"))
                .await;
        }
    });
}

/// Runs Screen Assistant intent: Vision OCR + spoken question -> native floating Q&A card.
pub(crate) async fn handle_screen_assistant_intent(
    app: &AppHandle,
    origin_pid: i32,
    origin_app: &str,
    raw_text: String,
    asr_ms: u64,
    duration_ms: u64,
) {
    gestures_mac::run_screen_assistant(app, origin_pid, origin_app, &raw_text).await;
    let mut payload = DictationEventPayload::status(
        "done",
        Some(origin_app.to_string()),
        "看屏助手已生成回答浮窗",
    );
    payload.raw_text = Some(raw_text);
    payload.asr_ms = Some(asr_ms);
    payload.duration_ms = Some(duration_ms);
    emit_state(app, payload);
}

/// Runs single-hotkey Define / Ask Q&A intent directly to the native floating answer card.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_spoken_qa_intent(
    app: &AppHandle,
    state: &DesktopAppState,
    origin_pid: i32,
    origin_app: &str,
    active_llm_id: &str,
    raw_text: String,
    spoken_intent: &IntentParseResult,
    asr_ms: u64,
    duration_ms: u64,
) {
    let sys = if spoken_intent.intent == UtteranceIntent::Define {
        "你是精准的技术与百科释义助手，用 2~4 句简洁清晰的中文解释用户询问的概念，不要废话。"
    } else {
        "你是简洁高效的桌面问答助手，直接给出准确、可落地的中文回答（控制在 3~5 句内），不要废话。"
    };
    let answer =
        match run_llm_with_model_id(state, active_llm_id, sys, &spoken_intent.payload).await {
            Ok(ans) if !ans.trim().is_empty() => ans,
            Ok(_) => "未生成有效回答，请尝试换种说法。".into(),
            Err(err) => format!("智能问答失败：{err}"),
        };
    if let Ok(mut guard) = state.last_assistant_answer.lock() {
        *guard = Some((origin_pid, answer.clone()));
    }
    state.dictation.hide_capsule();
    hotkey::arm_escape_cancel_shortcut(app);
    state
        .dictation
        .show_assistant_answer(origin_app, &spoken_intent.payload, &answer, -1.0, -1.0);
    let mut payload = DictationEventPayload::status(
        "done",
        Some(origin_app.to_string()),
        "已识别为问答/释义意图，结果已展示在悬浮卡片",
    );
    payload.raw_text = Some(raw_text);
    payload.final_text = Some(answer);
    payload.asr_ms = Some(asr_ms);
    payload.duration_ms = Some(duration_ms);
    emit_state(app, payload);
}

/// Executes the finish-stage LLM polish / selection rewrite / translation with user skip support
/// and explicit error reporting so `delivery` can trigger recoverable raw-text fallback on failure.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_finish_polish(
    app: &AppHandle,
    state: &DesktopAppState,
    origin_app: &str,
    active_llm_id: &str,
    raw_text: &str,
    selected_text: Option<&str>,
    screen_ctx: &ScreenContextSnapshot,
    policy: &EffectivePromptPolicy,
    spoken_intent: &IntentParseResult,
    is_selection_rewrite: bool,
    polish_enabled: bool,
    learning_enabled: bool,
    multi_intent_enabled: bool,
    instruction_like: bool,
    pause_count: usize,
    asr_ms: u64,
    duration_ms: u64,
) -> PolishOutcome {
    let mut final_text = raw_text.to_string();
    let mut polish_ms: Option<u64> = None;
    let mut model_emitted_qa_intent = false;
    let mut polish_error: Option<String> = None;

    let quick_translate_lang = state
        .settings
        .read()
        .map(|s| s.quick_translate_target_lang.trim().to_ascii_lowercase())
        .unwrap_or_else(|_| "off".into());
    let quick_translate_active = !is_selection_rewrite
        && spoken_intent.intent == UtteranceIntent::Dictate
        && !quick_translate_lang.is_empty()
        && quick_translate_lang != "off";

    let should_run = (polish_enabled
        || is_selection_rewrite
        || quick_translate_active
        || spoken_intent.intent == UtteranceIntent::Translate)
        && !state.dictation.skip_polish.load(Ordering::SeqCst);

    if !should_run {
        return PolishOutcome {
            final_text,
            polish_ms,
            model_emitted_qa_intent,
            polish_error,
        };
    }

    let status_msg = if is_selection_rewrite {
        "正在按语音指令改写选中文本…".to_string()
    } else if spoken_intent.intent == UtteranceIntent::Translate {
        "正在按单热键多意图自动翻译…".to_string()
    } else if quick_translate_active {
        format!(
            "正在实时翻译为{}…",
            sayit_target_lang_zh(&quick_translate_lang)
        )
    } else {
        "正在智能润色（左键点胶囊可跳过直出原文）…".to_string()
    };
    let mut payload =
        DictationEventPayload::status("polishing", Some(origin_app.to_string()), status_msg);
    payload.raw_text = Some(raw_text.to_string());
    payload.asr_ms = Some(asr_ms);
    payload.duration_ms = Some(duration_ms);
    emit_state(app, payload);

    let is_local_small_llm = state
        .registry
        .read()
        .ok()
        .and_then(|r| r.get(active_llm_id).map(|m| m.runtime))
        .unwrap_or(ModelRuntime::LocalLlmGguf)
        == ModelRuntime::LocalLlmGguf;

    let t_pol = Instant::now();
    let skip_notify = Arc::clone(&state.dictation.skip_polish_notify);
    let polish_fut = async {
        if is_selection_rewrite {
            run_selection_rewrite_llm(
                state,
                active_llm_id,
                origin_app,
                selected_text.unwrap_or(""),
                raw_text,
            )
            .await
        } else if spoken_intent.intent == UtteranceIntent::Translate {
            let lang = spoken_intent
                .target_language
                .as_deref()
                .unwrap_or("English");
            run_translate_llm(
                state,
                active_llm_id,
                origin_app,
                &spoken_intent.payload,
                lang,
            )
            .await
        } else if quick_translate_active {
            run_translate_llm(
                state,
                active_llm_id,
                origin_app,
                raw_text,
                &quick_translate_lang,
            )
            .await
        } else {
            let mut enriched = context_engine::build_enriched_system_prompt(
                policy,
                &state.db,
                origin_app,
                (!screen_ctx.hotwords.is_empty()).then_some(&screen_ctx.hotwords),
                learning_enabled,
                is_local_small_llm,
            );
            if pause_count >= 1 && !is_local_small_llm {
                enriched.push_str(&format!(
                    "\n【口述停顿节拍提示】本次较长语音中检测到 {pause_count} 处超过 0.85 秒的明显语义停顿；若内容包含多个要点或话题切换，请按语义自然分段换行，绝不编造未说出的信息。"
                ));
            }
            let mut merged_hotwords = screen_ctx.hotwords.all_terms.clone();
            for term in context_engine::collect_recent_same_app_hotwords(&state.db, origin_app) {
                if !merged_hotwords.contains(&term) {
                    merged_hotwords.push(term);
                }
            }
            run_dictate_polish_llm(
                state,
                active_llm_id,
                origin_app,
                &enriched,
                raw_text,
                &merged_hotwords,
                multi_intent_enabled && !instruction_like,
            )
            .await
        }
    };

    tokio::select! {
        res = polish_fut => {
            match res {
                Ok(polished_raw) => {
                    let emitted_intent = detect_model_output_intent(&polished_raw);
                    if multi_intent_enabled
                        && matches!(
                            emitted_intent,
                            Some(UtteranceIntent::Ask | UtteranceIntent::Define)
                        )
                    {
                        model_emitted_qa_intent = true;
                    }
                    let valid_polished = if is_selection_rewrite
                        || quick_translate_active
                        || spoken_intent.intent == UtteranceIntent::Translate
                        || emitted_intent == Some(UtteranceIntent::Translate)
                        || model_emitted_qa_intent
                    {
                        let c = clean_model_output(&polished_raw);
                        (!c.is_empty()).then_some(c)
                    } else {
                        sanitize_polish_candidate(raw_text, &polished_raw)
                    };
                    if let Some(valid) = valid_polished {
                        let polished_fixed = context_engine::apply_deterministic_glossary(
                            &state.db,
                            origin_app,
                            &valid,
                        );
                        if !polished_fixed.is_empty() {
                            final_text = polished_fixed;
                        }
                    } else if is_selection_rewrite {
                        polish_error = Some("改写模型未返回有效文本".into());
                    }
                    polish_ms = Some(t_pol.elapsed().as_millis() as u64);
                }
                Err(err) => {
                    polish_error = Some(err);
                    final_text = raw_text.to_string();
                }
            }
        }
        _ = skip_notify.notified() => {
            final_text = raw_text.to_string();
        }
    }

    PolishOutcome {
        final_text,
        polish_ms,
        model_emitted_qa_intent,
        polish_error,
    }
}

/// Runs unified LLM polish / rewrite / assistant generation using the active selected model.
pub async fn run_selected_llm_polish(
    state: &DesktopAppState,
    system_prompt: &str,
    user_text: &str,
) -> Result<String, String> {
    let active_id = state
        .settings
        .read()
        .map(|s| s.active_llm_model_id.clone())
        .unwrap_or_default();
    run_llm_with_model_id(state, &active_id, system_prompt, user_text).await
}

fn resolve_sayit_local_path(state: &DesktopAppState, model_id: &str) -> Option<PathBuf> {
    let runtime = state
        .registry
        .read()
        .ok()
        .and_then(|r| r.get(model_id).map(|m| m.runtime))
        .unwrap_or(ModelRuntime::LocalLlmGguf);
    if runtime != ModelRuntime::LocalLlmGguf {
        return None;
    }
    let path = resolve_local_llm_path_for_id(state, model_id)?;
    is_sayit_polish_model(model_id, &path).then_some(path)
}

#[allow(clippy::too_many_arguments)]
async fn invoke_local_llm(
    state: &DesktopAppState,
    llm_path: &Path,
    head: &str,
    body: &str,
    tail: &str,
    source: &str,
    max_tokens: usize,
    prefix_key: Option<&str>,
) -> Result<String, String> {
    state
        .dictation
        .llm_client
        .ensure_model_loaded(llm_path, true)
        .await
        .map_err(|e| e.to_string())?;
    let out = state
        .dictation
        .llm_client
        .run_polish(head, body, tail, source, "", max_tokens, prefix_key)
        .await
        .map_err(|e| e.to_string())?;
    Ok(out.text)
}

/// Runs selection voice rewrite across both official SayIt-Polish `<selection>/<text>/<edit>`
/// local protocol and generic/online LLMs (`build_selection_rewrite_prompt`).
pub async fn run_selection_rewrite_llm(
    state: &DesktopAppState,
    model_id: &str,
    app_name: &str,
    selected_text: &str,
    instruction: &str,
) -> Result<String, String> {
    if let Some(llm_path) = resolve_sayit_local_path(state, model_id) {
        let privacy_redact = state
            .settings
            .read()
            .map(|s| s.privacy_redaction_enabled)
            .unwrap_or(true);
        let safe_sel = if privacy_redact {
            redact_sensitive_text(selected_text)
        } else {
            selected_text.to_string()
        };
        let safe_ins = if privacy_redact {
            redact_sensitive_text(instruction)
        } else {
            instruction.to_string()
        };
        let scene = sayit_scene_for_app(app_name);
        let target_lang = if safe_ins.contains("日文") || safe_ins.contains("日语") {
            "日文"
        } else if safe_ins.contains("韩文") || safe_ins.contains("韩语") {
            "韩文"
        } else if safe_ins.contains("中文") {
            "中文"
        } else {
            "英文"
        };
        let head = format!(
            "<|im_start|>system\n{SAYIT_SYSTEM_PROMPT}<|im_end|>\n<|im_start|>user\n\
             <scene>{scene}</scene>\n<selection>{}</selection>\n<target_lang>{target_lang}</target_lang>\n<text>",
            plain_sayit_field(&safe_sel),
        );
        let body = plain_sayit_field(safe_ins.trim());
        let max_tokens = (safe_sel.chars().count() * 2 + 192).clamp(256, 1536);
        let text = invoke_local_llm(
            state,
            &llm_path,
            &head,
            &body,
            SAYIT_TAIL_ADAPTIVE,
            "",
            max_tokens,
            Some("sayit-selection-edit"),
        )
        .await?;
        return Ok(clean_model_output(&text));
    }

    let sys = "你是精准的文本改写助手，严格按照用户的语音指令改写选中文本，只输出改写后的正文，不加解释。";
    let prompt = build_selection_rewrite_prompt(selected_text, instruction);
    run_llm_with_model_id(state, model_id, sys, &prompt).await
}

/// Runs dictation polishing with official SayIt-Polish `<scene>/<hotwords>/<text>/<dictate>`
/// protocol when using a local SayIt-Polish GGUF model, or generic/online LLM otherwise.
pub(crate) async fn run_dictate_polish_llm(
    state: &DesktopAppState,
    model_id: &str,
    app_name: &str,
    generic_system_prompt: &str,
    raw_text: &str,
    hotwords: &[String],
    multi_intent_enabled: bool,
) -> Result<String, String> {
    if let Some(llm_path) = resolve_sayit_local_path(state, model_id) {
        let scene = sayit_scene_for_app(app_name);
        let mut head = format!(
            "<|im_start|>system\n{SAYIT_SYSTEM_PROMPT}<|im_end|>\n<|im_start|>user\n<scene>{scene}</scene>\n"
        );
        if !hotwords.is_empty() {
            let joined: String = hotwords
                .iter()
                .take(32)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("、");
            if !joined.is_empty() {
                head.push_str(&format!(
                    "<hotwords>{}</hotwords>\n",
                    plain_sayit_field(&joined)
                ));
            }
        }
        if multi_intent_enabled {
            head.push_str("<target_lang>英文</target_lang>\n");
        }
        head.push_str("<text>");
        let body = plain_sayit_field(raw_text.trim());
        let tail = if multi_intent_enabled {
            SAYIT_TAIL_ADAPTIVE
        } else {
            SAYIT_TAIL_DICTATE
        };
        let max_tokens = (body.chars().count() * 2 + 160).clamp(256, 1536);
        return invoke_local_llm(
            state,
            &llm_path,
            &head,
            &body,
            tail,
            &body,
            max_tokens,
            Some("live-dictation"),
        )
        .await;
    }

    run_llm_with_model_id(state, model_id, generic_system_prompt, raw_text).await
}

/// Runs voice translation using official SayIt `<target_lang>/<text>/<translate>` for local
/// SayIt-Polish models, or natural-language translation prompt for online/generic LLMs.
async fn run_translate_llm(
    state: &DesktopAppState,
    model_id: &str,
    app_name: &str,
    payload: &str,
    target_lang: &str,
) -> Result<String, String> {
    if let Some(llm_path) = resolve_sayit_local_path(state, model_id) {
        let scene = sayit_scene_for_app(app_name);
        let lang_zh = sayit_target_lang_zh(target_lang);
        let head = format!(
            "<|im_start|>system\n{SAYIT_SYSTEM_PROMPT}<|im_end|>\n<|im_start|>user\n\
             <scene>{scene}</scene>\n<target_lang>{lang_zh}</target_lang>\n<text>"
        );
        let body = plain_sayit_field(payload.trim());
        let max_tokens = (body.chars().count() * 2 + 192).clamp(256, 1536);
        let text = invoke_local_llm(
            state,
            &llm_path,
            &head,
            &body,
            SAYIT_TAIL_TRANSLATE,
            "",
            max_tokens,
            Some("sayit-translate"),
        )
        .await?;
        return Ok(clean_model_output(&text));
    }

    let sys = format!(
        "你是专业实时语音翻译助手。清理口癖并将输入准确翻译为自然地道的 {target_lang}，仅输出最终译文纯文本。"
    );
    run_llm_with_model_id(state, model_id, &sys, payload).await
}

/// Runs unified LLM generation explicitly targeting `model_id` (supports length routing & re-polish).
pub async fn run_llm_with_model_id(
    state: &DesktopAppState,
    model_id: &str,
    system_prompt: &str,
    user_text: &str,
) -> Result<String, String> {
    let privacy_redact = state
        .settings
        .read()
        .map(|s| s.privacy_redaction_enabled)
        .unwrap_or(true);

    let runtime = state
        .registry
        .read()
        .ok()
        .and_then(|r| r.get(model_id).map(|m| m.runtime))
        .unwrap_or(ModelRuntime::LocalLlmGguf);

    if runtime == ModelRuntime::OnlineLlm {
        if let Some((provider, api_key, remote_model)) = resolve_online_llm_target(state, model_id)
        {
            let payload_text = if privacy_redact {
                redact_sensitive_text(user_text)
            } else {
                user_text.to_string()
            };
            let out = run_online_llm(
                &provider,
                &api_key,
                &remote_model,
                system_prompt,
                &payload_text,
            )
            .await
            .map_err(|e| e.to_string())?;
            return Ok(out.text);
        }
    }

    if let Some(llm_path) = resolve_local_llm_path_for_id(state, model_id) {
        let head = format!("<|im_start|>system\n{system_prompt}<|im_end|>\n<|im_start|>user\n");
        let max_tokens = (user_text.chars().count() * 2 + 160).clamp(256, 1536);
        let draft_src = if user_text.contains("[改写指令]") {
            ""
        } else {
            user_text
        };
        let text = invoke_local_llm(
            state,
            &llm_path,
            &head,
            user_text,
            POLISH_TAIL_THINK_SKIP,
            draft_src,
            max_tokens,
            Some("live-dictation"),
        )
        .await?;
        return Ok(clean_model_output(&text));
    }

    Err("当前未安装本地润色模型且未配置可用在线模型".into())
}

fn resolve_local_llm_path_for_id(state: &DesktopAppState, model_id: &str) -> Option<PathBuf> {
    state
        .registry
        .read()
        .ok()
        .and_then(|r| r.resolve_by_id(model_id, &state.paths))
        .filter(|e| e.descriptor.runtime == ModelRuntime::LocalLlmGguf && e.installed)
        .and_then(|e| e.resolved_path)
        .or_else(|| resolve_selected_local_llm_path(state))
}

pub(crate) fn resolve_selected_local_llm_path(state: &DesktopAppState) -> Option<PathBuf> {
    let active_id = state.settings.read().ok()?.active_llm_model_id.clone();
    let reg = state.registry.read().ok()?;
    if let Some(entry) = reg.resolve_by_id(&active_id, &state.paths) {
        if entry.descriptor.runtime == ModelRuntime::LocalLlmGguf && entry.installed {
            return entry.resolved_path;
        }
    }
    if state.is_session_forcing_local() {
        for preferred in ["sayit-polish-1.7b-q5", "sayit-polish-4b-q4"] {
            if let Some(entry) = reg.resolve_by_id(preferred, &state.paths) {
                if entry.installed {
                    if let Some(p) = entry.resolved_path {
                        return Some(p);
                    }
                }
            }
        }
        return reg.resolve_all(&state.paths).into_iter().find_map(|e| {
            (e.descriptor.runtime == ModelRuntime::LocalLlmGguf && e.installed)
                .then_some(e.resolved_path)
                .flatten()
        });
    }
    None
}

fn resolve_online_llm_target(
    state: &DesktopAppState,
    active_id: &str,
) -> Option<(ProviderConfig, String, String)> {
    if state.is_session_forcing_local() {
        return None;
    }
    let settings = state.settings.read().ok()?;
    let (prov_id, raw_model) = active_id.split_once("::")?;
    let provider = settings.providers.iter().find(|p| p.id == prov_id)?.clone();
    let api_key = settings.api_keys.active_key(prov_id)?.to_string();
    let model_name = if raw_model == "default" || raw_model.is_empty() {
        default_remote_llm_name(&provider)
    } else {
        raw_model.to_string()
    };
    Some((provider, api_key, model_name))
}

fn default_remote_llm_name(provider: &ProviderConfig) -> String {
    let lower = provider.id.to_lowercase();
    if lower.contains("deepseek") {
        "deepseek-chat".into()
    } else if lower.contains("dashscope") || lower.contains("qwen") || lower.contains("aliyun") {
        "qwen-plus".into()
    } else if lower.contains("anthropic") || lower.contains("claude") {
        "claude-3-5-haiku-latest".into()
    } else if lower.contains("groq") {
        "llama-3.3-70b-versatile".into()
    } else {
        "gpt-4o-mini".into()
    }
}
