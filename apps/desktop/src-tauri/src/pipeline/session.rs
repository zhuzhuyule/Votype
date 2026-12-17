//! Recording session lifecycle: start/stop/cancel orchestration, immediate `preview_stop`
//! cancellation for rolling previews, and local-ASR silence-timeout protection.

use crate::context_engine;
use crate::hotkey;
use crate::pipeline::asr::{
    resolve_selected_local_asr_path, run_live_streaming_preview, run_selected_asr_with_chunking,
    AsrFinalizeContext,
};
use crate::pipeline::context::{
    collect_active_vocabulary, freeze_capture_context, resolve_finish_policy_context,
    resolve_selection_for_finish, snapshot_rolling_asr_context, update_rolling_asr_context,
};
use crate::pipeline::delivery::{
    persist_history_and_deliver, schedule_session_capsule_hide, FinalizeDeliveryInput,
};
use crate::pipeline::polish::{
    execute_finish_polish, handle_screen_assistant_intent, handle_spoken_qa_intent,
    spawn_context_llm_prewarm,
};
use crate::pipeline::{
    emit_error, emit_state, CaptureIntent, DictationEventPayload, STATE_IDLE, STATE_PROCESSING,
    STATE_RECORDING,
};
use crate::popup_rewrite::{close_and_destroy_rewrite_popup, POPUP_WINDOW_LABEL};
use crate::state::DesktopAppState;
use chrono::Utc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use votype_core::audio::device_policy::resolve_effective_mic_device;
use votype_core::audio::enhancer::enhance_pcm_16k;
use votype_core::audio::recorder::{
    is_all_zero_silence, write_pcm16_wav, PcmChunkCallback, StartCaptureOptions,
    DEFAULT_TAIL_VOICE_PAD_MS,
};
use votype_core::intent::{
    detect_spoken_intent, looks_like_selection_instruction, UtteranceIntent,
};
use votype_core::registry::ModelRuntime;
use votype_core::sidecar::helpers::AppleSpeechStreamHandle;

/// Disables silence-timeout auto-stop when using local GGUF ASR models so cold-loading
/// weights never get cancelled mid-load and drop the user's speech.
pub(crate) fn effective_auto_stop_silence_ms(
    configured_silence_ms: u32,
    active_asr_runtime: ModelRuntime,
) -> u32 {
    if active_asr_runtime == ModelRuntime::LocalAsrGguf {
        0
    } else {
        configured_silence_ms
    }
}

pub fn trigger_toggle(app: AppHandle) {
    trigger_toggle_with_intent(app, CaptureIntent::Dictate);
}

pub fn trigger_toggle_with_intent(app: AppHandle, intent: CaptureIntent) {
    let state = app.state::<DesktopAppState>();
    match state.dictation.phase.load(Ordering::SeqCst) {
        STATE_IDLE => trigger_start_with_intent(app, intent),
        STATE_RECORDING => trigger_stop(app),
        _ => {}
    }
}

pub fn trigger_start(app: AppHandle) {
    trigger_start_with_intent(app, CaptureIntent::Dictate);
}

/// Immediately exits any active recording, polishing, floating overlay, or rewrite popup.
/// Returns `true` if something active was cancelled.
pub fn cancel_active_and_notify(app: &AppHandle) -> bool {
    let state = app.state::<DesktopAppState>();
    let popup_open = app.get_webview_window(POPUP_WINDOW_LABEL).is_some();
    if !state.dictation.has_active_session_or_overlay() && !popup_open {
        hotkey::disarm_escape_cancel_shortcut(app);
        return false;
    }

    hotkey::disarm_escape_cancel_shortcut(app);
    state.dictation.cancel_active();

    if popup_open {
        if let Ok(mut g) = state.popup_edit.lock() {
            *g = None;
        }
        close_and_destroy_rewrite_popup(app);
    }

    let (preroll, mic) = state
        .settings
        .read()
        .map(|s| (s.preroll_enabled, s.preferred_mic_device.clone()))
        .unwrap_or((true, None));
    state.dictation.sync_preroll(preroll, mic);

    state
        .active_session_force_local
        .store(false, Ordering::SeqCst);
    emit_state(
        app,
        DictationEventPayload::status("idle", None, "已按 Esc 退出当前模式"),
    );
    true
}

pub fn trigger_start_with_intent(app: AppHandle, intent: CaptureIntent) {
    let state = app.state::<DesktopAppState>();
    if state
        .dictation
        .phase
        .compare_exchange(
            STATE_IDLE,
            STATE_RECORDING,
            Ordering::SeqCst,
            Ordering::SeqCst,
        )
        .is_err()
    {
        return;
    }

    // Tear down any active Settings VU monitor cleanly before taking over the microphone.
    if state
        .dictation
        .mic_monitor_active
        .swap(false, Ordering::SeqCst)
    {
        let _ = state.dictation.recorder.stop_immediate();
    }

    state.dictation.cancelled.store(false, Ordering::SeqCst);
    state.dictation.skip_polish.store(false, Ordering::SeqCst);
    state.dictation.reset_preview_state();
    let session_id = state
        .dictation
        .recording_session_id
        .fetch_add(1, Ordering::SeqCst)
        + 1;

    let force_local_this_session = state.force_local_once.swap(false, Ordering::SeqCst);
    state
        .active_session_force_local
        .store(force_local_this_session, Ordering::SeqCst);
    if force_local_this_session {
        let _ = app.emit("force-local-once-changed", false);
    }

    let captured_meta = freeze_capture_context(&state, intent);
    let origin_pid = captured_meta.origin_pid;
    let origin_app = captured_meta.origin_app.clone();
    let screen_ctx_for_warm = captured_meta.screen_ctx.clone();

    if let Ok(mut meta) = state.dictation.active_meta.lock() {
        *meta = Some(captured_meta);
    }

    let settings = state.settings.read().map(|s| s.clone()).unwrap_or_default();
    let active_asr_runtime = state
        .registry
        .read()
        .ok()
        .and_then(|r| r.get(&settings.active_asr_model_id).map(|m| m.runtime))
        .unwrap_or(ModelRuntime::LocalAsrGguf);

    let auto_stop_silence_ms =
        effective_auto_stop_silence_ms(settings.auto_stop_silence_ms, active_asr_runtime);
    if settings.auto_stop_silence_ms > 0 && auto_stop_silence_ms == 0 {
        tracing::debug!(
            configured_silence_ms = settings.auto_stop_silence_ms,
            "silence auto-stop disabled for local ASR model to prevent mid-load cutoff"
        );
    }

    let effective_mic = resolve_effective_mic_device(
        settings.preferred_mic_device.as_deref(),
        settings.clamshell_mic_device.as_deref(),
        settings.airpods_mode_enabled,
    )
    .or(settings.preferred_mic_device);

    if settings.sound_feedback_enabled && !state.dictation.headless {
        play_feedback_cue_with_style(true, &settings.sound_theme, settings.sound_volume);
    }

    if !state.dictation.headless {
        let policy = votype_core::audio::media_mute::MediaAudioPolicy::from_settings(
            &settings.media_audio_policy,
            settings.mute_media_while_recording,
        );
        state.dictation.media_mute.engage_with_policy(policy);
    }

    hotkey::arm_escape_cancel_shortcut(&app);
    state.dictation.show_capsule_listening(origin_pid);

    let pcm_callback = maybe_start_apple_speech_stream(
        &app,
        &state,
        active_asr_runtime,
        &settings.asr_language,
        session_id,
        &origin_app,
    );

    // Throttled RMS level push (~30 Hz) — use a fresh per-session timestamp atomic so a
    // previous longer recording never blocks level updates at the start of the next session!
    let app_for_lvl = app.clone();
    let throttle = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let epoch = Instant::now();
    let level_cb = Arc::new(move |rms: f32| {
        let now_ms = epoch.elapsed().as_millis() as u64;
        let prev = throttle.load(Ordering::Relaxed);
        if prev == 0 || now_ms.saturating_sub(prev) >= 32 {
            throttle.store(now_ms.max(1), Ordering::Relaxed);
            app_for_lvl
                .state::<DesktopAppState>()
                .dictation
                .push_capsule_level(rms);
        }
    });

    // Optional VAD silence auto-stop callback (strictly disabled for local ASR models)
    let on_silence_stop = if auto_stop_silence_ms >= 400 {
        let app_for_stop = app.clone();
        Some(Arc::new(move || {
            trigger_stop(app_for_stop.clone());
        })
            as votype_core::audio::recorder::SilenceAutoStopCallback)
    } else {
        None
    };

    if let Err(err) = state
        .dictation
        .recorder
        .start_with_options(StartCaptureOptions {
            device_name: effective_mic,
            on_level: Some(level_cb),
            on_pcm_16k: pcm_callback,
            auto_stop_silence_ms,
            on_silence_stop,
        })
    {
        state.dictation.signal_preview_stop();
        state.dictation.media_mute.release();
        state.dictation.phase.store(STATE_IDLE, Ordering::SeqCst);
        state.dictation.hide_capsule();
        emit_error(&app, &origin_app, err.to_string());
        return;
    }

    emit_state(
        &app,
        DictationEventPayload::status(
            "recording",
            Some(origin_app.clone()),
            "正在听写，实时转写中，再次按快捷键结束并上屏",
        ),
    );

    // Parallel Press-to-Warm #1: pre-warm the enriched KV prefix as soon as context is ready
    spawn_context_llm_prewarm(&state, &origin_app, &screen_ctx_for_warm);

    // Parallel Press-to-Warm #2: when NOT streaming via Apple Speech, run fast resident Metal rolling previews
    let using_apple_speech = state
        .dictation
        .apple_speech_session
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if !using_apple_speech {
        if let Some((_asr_id, asr_model_path)) = resolve_selected_local_asr_path(&state) {
            let app_stream = app.clone();
            let live_wav = state.paths.recordings_dir().join(".live-stream.wav");
            tauri::async_runtime::spawn(async move {
                run_live_streaming_preview(
                    app_stream,
                    session_id,
                    asr_model_path,
                    live_wav,
                    origin_app,
                )
                .await;
            });
        }
    }
}

fn maybe_start_apple_speech_stream(
    app: &AppHandle,
    state: &DesktopAppState,
    active_asr_runtime: ModelRuntime,
    asr_language: &str,
    session_id: u64,
    origin_app: &str,
) -> Option<PcmChunkCallback> {
    if active_asr_runtime != ModelRuntime::AppleSpeech {
        return None;
    }
    let app_for_apple = app.clone();
    let origin_for_apple = origin_app.to_string();
    let apple_locale = match asr_language {
        "en" => "en-US",
        "ja" => "ja-JP",
        "ko" => "ko-KR",
        _ => "zh-CN",
    };
    match AppleSpeechStreamHandle::spawn(
        &state.dictation.apple_speech_bin,
        apple_locale,
        move |delta| {
            let st = app_for_apple.state::<DesktopAppState>();
            if st.dictation.preview_stop.load(Ordering::SeqCst)
                || st.dictation.phase.load(Ordering::SeqCst) != STATE_RECORDING
                || st.dictation.recording_session_id.load(Ordering::SeqCst) != session_id
            {
                return;
            }
            if !delta.committed.is_empty() || !delta.tentative.is_empty() {
                let full = delta.full_text();
                st.dictation.update_latest_preview(&full);
                st.dictation
                    .show_capsule_transcript(&delta.committed, &delta.tentative);
                let mut payload = DictationEventPayload::status(
                    "recording",
                    Some(origin_for_apple.clone()),
                    "Apple Speech 端侧实时听写中…",
                );
                payload.raw_text = Some(full);
                emit_state(&app_for_apple, payload);
            }
        },
    ) {
        Ok(handle) => {
            if let Ok(mut slot) = state.dictation.apple_speech_session.lock() {
                *slot = Some(handle);
            }
            let app_for_pcm = app.clone();
            Some(Arc::new(move |chunk: &[f32]| {
                let st = app_for_pcm.state::<DesktopAppState>();
                if let Ok(g) = st.dictation.apple_speech_session.lock() {
                    if let Some(ref sess) = *g {
                        sess.feed_f32(chunk);
                    }
                };
            }))
        }
        Err(err) => {
            tracing::warn!("Apple Speech helper unavailable, falling back to local GGUF: {err}");
            None
        }
    }
}

pub fn trigger_stop(app: AppHandle) {
    let state = app.state::<DesktopAppState>();
    if state
        .dictation
        .phase
        .compare_exchange(
            STATE_RECORDING,
            STATE_PROCESSING,
            Ordering::SeqCst,
            Ordering::SeqCst,
        )
        .is_err()
    {
        return;
    }

    // Abort stale preview ASR loop immediately before running final ASR
    state.dictation.signal_preview_stop();

    let stop_session_id = state
        .dictation
        .recording_session_id
        .fetch_add(1, Ordering::SeqCst)
        + 1;

    state.dictation.media_mute.release();

    let (sound_enabled, sound_theme, sound_volume) = state
        .settings
        .read()
        .map(|s| {
            (
                s.sound_feedback_enabled,
                s.sound_theme.clone(),
                s.sound_volume,
            )
        })
        .unwrap_or_else(|_| (true, "crisp".into(), 0.75));
    if sound_enabled && !state.dictation.headless {
        play_feedback_cue_with_style(false, &sound_theme, sound_volume);
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        run_finish_pipeline(&app_handle, stop_session_id).await;
        let st = app_handle.state::<DesktopAppState>();
        if st.dictation.recording_session_id.load(Ordering::SeqCst) == stop_session_id {
            st.active_session_force_local.store(false, Ordering::SeqCst);
            st.dictation.phase.store(STATE_IDLE, Ordering::SeqCst);
            if !st.dictation.has_active_session_or_overlay()
                && app_handle.get_webview_window(POPUP_WINDOW_LABEL).is_none()
            {
                hotkey::disarm_escape_cancel_shortcut(&app_handle);
            }
            let (preroll, mic) = st
                .settings
                .read()
                .map(|s| (s.preroll_enabled, s.preferred_mic_device.clone()))
                .unwrap_or((true, None));
            st.dictation.sync_preroll(preroll, mic);
        }
    });
}

async fn run_finish_pipeline(app: &AppHandle, stop_session_id: u64) {
    let state = app.state::<DesktopAppState>();
    let meta = state
        .dictation
        .active_meta
        .lock()
        .ok()
        .and_then(|mut g| g.take());
    let origin_pid = meta.as_ref().map(|m| m.origin_pid).unwrap_or(0);
    let origin_app = meta
        .as_ref()
        .map(|m| m.origin_app.clone())
        .unwrap_or_default();
    let intent = meta
        .as_ref()
        .map(|m| m.intent)
        .unwrap_or(CaptureIntent::Dictate);
    let initial_selected_text = meta.as_ref().and_then(|m| m.selected_text.clone());
    let screen_ctx = meta
        .as_ref()
        .map(|m| m.screen_ctx.clone())
        .unwrap_or_default();

    let preview_draft = state.dictation.take_latest_preview();

    let apple_session = state
        .dictation
        .apple_speech_session
        .lock()
        .ok()
        .and_then(|mut g| g.take());

    let rec = match state
        .dictation
        .recorder
        .stop_with_tail_pad(Duration::from_millis(DEFAULT_TAIL_VOICE_PAD_MS))
    {
        Ok(r) => r,
        Err(err) => {
            state.dictation.hide_capsule();
            emit_error(app, &origin_app, format!("停止录音失败: {err}"));
            return;
        }
    };
    if rec.tail_pad_ms > 0 {
        tracing::debug!(
            tail_pad_ms = rec.tail_pad_ms,
            "applied dynamic tail-voice pad on stop"
        );
    }

    let _ = std::fs::remove_file(state.paths.recordings_dir().join(".live-stream.wav"));

    if state.dictation.cancelled.load(Ordering::SeqCst) {
        state.dictation.hide_capsule();
        return;
    }

    // Surface clear macOS mic-permission warning BEFORE short-audio check when PCM is all-zero.
    if rec.all_zero_audio || is_all_zero_silence(&rec.samples_16k) {
        tracing::warn!(
            samples = rec.samples_16k.len(),
            duration_ms = rec.duration_ms,
            "captured all-zero silence; likely macOS microphone permission denied or muted input"
        );
        state
            .dictation
            .show_capsule_notice("未采集到麦克风声音，请检查 macOS 麦克风权限或输入设备");
        schedule_session_capsule_hide(app, stop_session_id, 3200);
        let mut payload = DictationEventPayload::status(
            "error",
            Some(origin_app),
            "未采集到有效音频（全零静音），请在「系统设置 → 隐私与安全性 → 麦克风」中允许 Votype 访问麦克风，或切换有效输入设备",
        );
        payload.duration_ms = Some(rec.duration_ms);
        emit_state(app, payload);
        return;
    }

    if rec.samples_16k.len() < 1600 {
        state.dictation.hide_capsule();
        let mut payload =
            DictationEventPayload::status("idle", Some(origin_app), "录音时长过短，已忽略");
        payload.duration_ms = Some(rec.duration_ms);
        emit_state(app, payload);
        return;
    }

    let (enhance_on, chunking_on, asr_lang_label) = state
        .settings
        .read()
        .map(|s| {
            (
                s.audio_auto_enhance_enabled,
                s.long_form_chunking_enabled,
                s.asr_language.clone(),
            )
        })
        .unwrap_or_else(|_| (true, true, "auto".into()));

    let processed_samples = if enhance_on {
        enhance_pcm_16k(&rec.samples_16k)
    } else {
        rec.samples_16k.clone()
    };

    let ts = Utc::now().timestamp();
    let wav_name = format!("votype-{ts}.wav");
    let wav_path = state.paths.recordings_dir().join(&wav_name);
    if let Err(err) = write_pcm16_wav(&wav_path, &processed_samples) {
        state.dictation.hide_capsule();
        emit_error(app, &origin_app, format!("保存录音失败: {err}"));
        return;
    }

    // Cache this recording immediately BEFORE ASR so network/model errors can be retried
    // with one click without requiring the user to re-speak. Keep only <=30s PCM in RAM so
    // long dictations never bloat resident memory; longer recordings reload from `wav_path`.
    let cached_samples = if processed_samples.len() <= 16_000 * 30 {
        processed_samples.clone()
    } else {
        Vec::new()
    };
    state
        .dictation
        .remember_last_recording(crate::pipeline::CachedRecording {
            wav_path: wav_path.clone(),
            wav_name: wav_name.clone(),
            samples_16k: cached_samples,
            duration_ms: rec.duration_ms,
            origin_pid,
            origin_app: origin_app.clone(),
            window_title: screen_ctx.window_title.clone(),
        });

    state.dictation.show_capsule_polishing();

    let mut transcribing_payload = DictationEventPayload::status(
        "transcribing",
        Some(origin_app.clone()),
        "正在完成最终识别…",
    );
    transcribing_payload.duration_ms = Some(rec.duration_ms);
    emit_state(app, transcribing_payload);

    let finalize_ctx = AsrFinalizeContext {
        vocabulary: collect_active_vocabulary(&state, &screen_ctx),
        rolling_context: snapshot_rolling_asr_context(&state),
        draft: preview_draft,
    };

    let t_asr = Instant::now();
    let (asr_model_id, raw_asr_text) = match run_selected_asr_with_chunking(
        &state,
        &wav_path,
        &processed_samples,
        chunking_on,
        apple_session,
        Some(&finalize_ctx),
    )
    .await
    {
        Ok(pair) => pair,
        Err(err) => {
            state.dictation.hide_capsule();
            emit_error(app, &origin_app, err);
            return;
        }
    };
    let raw_text =
        context_engine::apply_deterministic_glossary(&state.db, &origin_app, &raw_asr_text);
    let asr_ms = t_asr.elapsed().as_millis() as u64;

    if state.dictation.cancelled.load(Ordering::SeqCst) {
        state.dictation.hide_capsule();
        return;
    }

    if raw_text.is_empty() {
        state.dictation.hide_capsule();
        let mut payload =
            DictationEventPayload::status("idle", Some(origin_app), "未识别到有效语音内容");
        payload.raw_text = Some(String::new());
        payload.final_text = Some(String::new());
        payload.asr_ms = Some(asr_ms);
        payload.duration_ms = Some(rec.duration_ms);
        emit_state(app, payload);
        return;
    }

    update_rolling_asr_context(&state, &raw_text);

    if intent == CaptureIntent::ScreenAssistant {
        handle_screen_assistant_intent(
            app,
            origin_pid,
            &origin_app,
            raw_text,
            asr_ms,
            rec.duration_ms,
        )
        .await;
        return;
    }

    let finish_ctx = resolve_finish_policy_context(
        &state,
        &origin_app,
        screen_ctx.window_title.as_deref(),
        &raw_text,
    );
    let polish_enabled = finish_ctx.polish_enabled;
    let active_llm_id = finish_ctx.active_llm_id;
    let learning_enabled = finish_ctx.learning_enabled;
    let multi_intent_enabled = finish_ctx.multi_intent_enabled;
    let global_selection_rewrite_enabled = finish_ctx.global_selection_rewrite_enabled;
    let auto_rewrite_on_selection = finish_ctx.auto_rewrite_on_selection;
    let policy = finish_ctx.policy;

    let spoken_intent = if intent == CaptureIntent::Dictate {
        detect_spoken_intent(&raw_text, multi_intent_enabled)
    } else {
        detect_spoken_intent(&raw_text, false)
    };

    let instruction_like = looks_like_selection_instruction(&raw_text);
    let (selected_text, is_selection_rewrite) = resolve_selection_for_finish(
        intent,
        initial_selected_text,
        origin_pid,
        &origin_app,
        policy.disable_selection_clipboard_fallback,
        global_selection_rewrite_enabled,
        auto_rewrite_on_selection,
        instruction_like,
    );

    if intent == CaptureIntent::SelectionRewrite && selected_text.is_none() {
        state
            .dictation
            .show_capsule_notice("未检测到选中文本，请先选中内容再语音改写");
        schedule_session_capsule_hide(app, stop_session_id, 1400);
        let mut payload = DictationEventPayload::status(
            "done",
            Some(origin_app),
            "未检测到选中文本，已取消改写（请先选中目标文本）",
        );
        payload.raw_text = Some(raw_text);
        payload.asr_ms = Some(asr_ms);
        payload.duration_ms = Some(rec.duration_ms);
        emit_state(app, payload);
        return;
    }

    if intent == CaptureIntent::Dictate
        && matches!(
            spoken_intent.intent,
            UtteranceIntent::Define | UtteranceIntent::Ask
        )
    {
        handle_spoken_qa_intent(
            app,
            &state,
            origin_pid,
            &origin_app,
            &active_llm_id,
            raw_text,
            &spoken_intent,
            asr_ms,
            rec.duration_ms,
        )
        .await;
        return;
    }

    let pause_count = if rec.duration_ms >= 5000 {
        votype_core::audio::vad::detect_long_pauses(&processed_samples, 850).len()
    } else {
        0
    };

    let polish_outcome = execute_finish_polish(
        app,
        &state,
        &origin_app,
        &active_llm_id,
        &raw_text,
        selected_text.as_deref(),
        &screen_ctx,
        &policy,
        &spoken_intent,
        is_selection_rewrite,
        polish_enabled,
        learning_enabled,
        multi_intent_enabled,
        instruction_like,
        pause_count,
        asr_ms,
        rec.duration_ms,
    )
    .await;

    if state.dictation.cancelled.load(Ordering::SeqCst) {
        state.dictation.hide_capsule();
        return;
    }

    let final_text = polish_outcome.final_text;
    let polish_ms = polish_outcome.polish_ms;

    if polish_outcome.model_emitted_qa_intent {
        if let Ok(mut guard) = state.last_assistant_answer.lock() {
            *guard = Some((origin_pid, final_text.clone()));
        }
        state.dictation.hide_capsule();
        hotkey::arm_escape_cancel_shortcut(app);
        state
            .dictation
            .show_assistant_answer(&origin_app, &raw_text, &final_text, -1.0, -1.0);
        return;
    }

    persist_history_and_deliver(
        app,
        &state,
        FinalizeDeliveryInput {
            stop_session_id,
            intent,
            origin_pid,
            origin_app: &origin_app,
            window_title: screen_ctx.window_title.clone(),
            wav_name,
            timestamp: ts,
            duration_ms: rec.duration_ms,
            asr_ms,
            polish_ms,
            asr_model_id,
            asr_lang_label,
            active_llm_id,
            prompt_id: policy.prompt_id.clone(),
            review_policy: &policy.review_policy,
            raw_text,
            final_text,
            is_selection_rewrite,
            polish_error: polish_outcome.polish_error,
            learning_enabled,
        },
    );
}

/// Re-runs ASR + polish on the most recently cached recording without making the user speak again.
pub async fn retry_last_recording(app: AppHandle) -> Result<String, String> {
    let state = app.state::<DesktopAppState>();
    let cached = state
        .dictation
        .snapshot_last_recording()
        .ok_or_else(|| "暂无可重试的最近录音缓存".to_string())?;

    if state
        .dictation
        .phase
        .compare_exchange(
            STATE_IDLE,
            STATE_PROCESSING,
            Ordering::SeqCst,
            Ordering::SeqCst,
        )
        .is_err()
    {
        return Err("当前正在录音或识别中，请稍后重试".into());
    }
    struct RetryPhaseGuard(AppHandle);
    impl Drop for RetryPhaseGuard {
        fn drop(&mut self) {
            self.0
                .state::<DesktopAppState>()
                .dictation
                .phase
                .store(STATE_IDLE, Ordering::SeqCst);
        }
    }
    let _phase_reset = RetryPhaseGuard(app.clone());
    state.dictation.cancelled.store(false, Ordering::SeqCst);
    state.dictation.skip_polish.store(false, Ordering::SeqCst);
    let session_id = state.dictation.recording_session_id.load(Ordering::SeqCst);

    state.dictation.show_capsule_polishing();
    let mut transcribing_payload = DictationEventPayload::status(
        "transcribing",
        Some(cached.origin_app.clone()),
        "正在复用缓存音频重新识别（免重说）…",
    );
    transcribing_payload.duration_ms = Some(cached.duration_ms);
    emit_state(&app, transcribing_payload);

    let (chunking_on, asr_lang_label) = state
        .settings
        .read()
        .map(|s| (s.long_form_chunking_enabled, s.asr_language.clone()))
        .unwrap_or_else(|_| (true, "auto".into()));

    let screen_ctx = context_engine::ScreenContextSnapshot {
        app_name: cached.origin_app.clone(),
        window_title: cached.window_title.clone(),
        ..Default::default()
    };
    let finalize_ctx = AsrFinalizeContext {
        vocabulary: collect_active_vocabulary(&state, &screen_ctx),
        rolling_context: snapshot_rolling_asr_context(&state),
        draft: None,
    };

    let samples_for_retry = if cached.samples_16k.is_empty() {
        votype_core::audio::capture::decode_audio_to_16khz_mono(&cached.wav_path)
            .map_err(|e| format!("读取缓存录音文件失败: {e}"))?
    } else {
        cached.samples_16k.clone()
    };

    let t_asr = Instant::now();
    let (asr_model_id, raw_asr_text) = match run_selected_asr_with_chunking(
        &state,
        &cached.wav_path,
        &samples_for_retry,
        chunking_on,
        None,
        Some(&finalize_ctx),
    )
    .await
    {
        Ok(pair) => pair,
        Err(err) => {
            state.dictation.hide_capsule();
            emit_error(&app, &cached.origin_app, err.clone());
            return Err(err);
        }
    };
    let raw_text =
        context_engine::apply_deterministic_glossary(&state.db, &cached.origin_app, &raw_asr_text);
    let asr_ms = t_asr.elapsed().as_millis() as u64;
    if raw_text.is_empty() {
        state.dictation.hide_capsule();
        emit_error(
            &app,
            &cached.origin_app,
            "重跑未识别到有效语音内容".to_string(),
        );
        return Err("重跑未识别到有效语音内容".into());
    }

    let finish_ctx = resolve_finish_policy_context(
        &state,
        &cached.origin_app,
        cached.window_title.as_deref(),
        &raw_text,
    );
    let spoken_intent = detect_spoken_intent(&raw_text, finish_ctx.multi_intent_enabled);
    let pause_count = if cached.duration_ms >= 5000 {
        votype_core::audio::vad::detect_long_pauses(&samples_for_retry, 850).len()
    } else {
        0
    };
    let polish_outcome = execute_finish_polish(
        &app,
        &state,
        &cached.origin_app,
        &finish_ctx.active_llm_id,
        &raw_text,
        None,
        &screen_ctx,
        &finish_ctx.policy,
        &spoken_intent,
        false,
        finish_ctx.polish_enabled,
        finish_ctx.learning_enabled,
        finish_ctx.multi_intent_enabled,
        false,
        pause_count,
        asr_ms,
        cached.duration_ms,
    )
    .await;

    let final_text = polish_outcome.final_text.clone();
    persist_history_and_deliver(
        &app,
        &state,
        FinalizeDeliveryInput {
            stop_session_id: session_id,
            intent: CaptureIntent::Dictate,
            origin_pid: cached.origin_pid,
            origin_app: &cached.origin_app,
            window_title: cached.window_title.clone(),
            wav_name: cached.wav_name.clone(),
            timestamp: Utc::now().timestamp(),
            duration_ms: cached.duration_ms,
            asr_ms,
            polish_ms: polish_outcome.polish_ms,
            asr_model_id,
            asr_lang_label,
            active_llm_id: finish_ctx.active_llm_id,
            prompt_id: finish_ctx.policy.prompt_id.clone(),
            review_policy: &finish_ctx.policy.review_policy,
            raw_text,
            final_text: final_text.clone(),
            is_selection_rewrite: false,
            polish_error: polish_outcome.polish_error,
            learning_enabled: finish_ctx.learning_enabled,
        },
    );
    Ok(final_text)
}

/// Re-runs the currently active ASR engine + polish on a saved history recording WAV
/// (supports both next `recordings/` and zero-copy shared legacy `recordings/`).
pub async fn retranscribe_history_entry_audio(
    state: &DesktopAppState,
    id: i64,
) -> Result<Option<votype_core::db::history::HistoryEntry>, String> {
    let entry = state
        .db
        .get_history_by_id(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "未找到该历史记录".to_string())?;
    let file_name = entry.file_name.trim();
    if file_name.is_empty() {
        return Err("该历史记录没有关联的音频文件".into());
    }
    let asset = state
        .paths
        .resolve_shared_asset("recordings", file_name)
        .ok_or_else(|| "找不到该记录的原录音文件（可能已清理）".to_string())?;
    let samples_16k = votype_core::audio::capture::decode_audio_to_16khz_mono(&asset.path)
        .map_err(|e| format!("解码音频文件失败: {e}"))?;
    let (chunking_on, polish_enabled, active_llm_id, learning_enabled) = state
        .settings
        .read()
        .map(|s| {
            (
                s.long_form_chunking_enabled,
                s.polish_enabled,
                s.active_llm_model_id.clone(),
                s.learning_profiles_enabled,
            )
        })
        .unwrap_or_else(|_| (true, true, "sayit-polish-1.7b-q5".into(), true));

    let origin_app = entry.app_name.clone().unwrap_or_default();
    let screen_ctx = context_engine::ScreenContextSnapshot {
        app_name: origin_app.clone(),
        window_title: entry.window_title.clone(),
        ..Default::default()
    };
    let finalize_ctx = AsrFinalizeContext {
        vocabulary: collect_active_vocabulary(state, &screen_ctx),
        rolling_context: String::new(),
        draft: None,
    };

    let t_asr = Instant::now();
    let (asr_model_id, raw_asr) = run_selected_asr_with_chunking(
        state,
        &asset.path,
        &samples_16k,
        chunking_on,
        None,
        Some(&finalize_ctx),
    )
    .await?;
    let asr_ms = t_asr.elapsed().as_millis() as i64;
    let raw_text = context_engine::apply_deterministic_glossary(&state.db, &origin_app, &raw_asr);
    if raw_text.is_empty() {
        return Err("重新识别未得到有效文字".into());
    }

    let (polished_opt, used_llm) = if polish_enabled {
        let policy = state
            .settings
            .read()
            .map(|s| {
                context_engine::resolve_app_prompt_policy(
                    &s,
                    &origin_app,
                    entry.window_title.as_deref(),
                )
            })
            .unwrap_or_else(|_| {
                context_engine::resolve_app_prompt_policy(
                    &votype_core::settings::AppSettings::default(),
                    &origin_app,
                    None,
                )
            });
        let is_local = state
            .registry
            .read()
            .ok()
            .and_then(|r| r.get(&active_llm_id).map(|m| m.runtime))
            .unwrap_or(ModelRuntime::LocalLlmGguf)
            == ModelRuntime::LocalLlmGguf;
        let enriched = context_engine::build_enriched_system_prompt(
            &policy,
            &state.db,
            &origin_app,
            None,
            learning_enabled,
            is_local,
        );
        match crate::pipeline::polish::run_llm_with_model_id(
            state,
            &active_llm_id,
            &enriched,
            &raw_text,
        )
        .await
        {
            Ok(out) => {
                let cleaned = votype_core::cleaner::clean_model_output(&out);
                let fixed =
                    context_engine::apply_deterministic_glossary(&state.db, &origin_app, &cleaned);
                if !fixed.is_empty() {
                    (Some(fixed), Some(active_llm_id))
                } else {
                    (Some(raw_text.clone()), None)
                }
            }
            Err(_) => (Some(raw_text.clone()), None),
        }
    } else {
        (None, None)
    };

    state
        .db
        .update_history_retranscribed(
            id,
            &raw_text,
            polished_opt.as_deref(),
            &asr_model_id,
            used_llm.as_deref(),
            asr_ms,
        )
        .map_err(|e| e.to_string())
}

/// Plays a subtle non-blocking macOS system sound cue with configurable theme & volume.
fn play_feedback_cue_with_style(is_start: bool, theme: &str, volume: f32) {
    #[cfg(target_os = "macos")]
    {
        let sound_file = match (theme, is_start) {
            ("soft", true) => "/System/Library/Sounds/Morse.aiff",
            ("soft", false) => "/System/Library/Sounds/Bottle.aiff",
            ("glass", true) => "/System/Library/Sounds/Glass.aiff",
            ("glass", false) => "/System/Library/Sounds/Blow.aiff",
            (_, true) => "/System/Library/Sounds/Tink.aiff",
            (_, false) => "/System/Library/Sounds/Pop.aiff",
        };
        let vol = (volume.clamp(0.05, 1.0) * 0.55).to_string();
        if std::path::Path::new(sound_file).is_file() {
            let _ = std::process::Command::new("afplay")
                .arg("-v")
                .arg(vol)
                .arg(sound_file)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (is_start, theme, volume);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disables_silence_auto_stop_for_local_asr_models() {
        assert_eq!(
            effective_auto_stop_silence_ms(1800, ModelRuntime::LocalAsrGguf),
            0
        );
        assert_eq!(
            effective_auto_stop_silence_ms(1800, ModelRuntime::OnlineAsr),
            1800
        );
        assert_eq!(
            effective_auto_stop_silence_ms(1800, ModelRuntime::AppleSpeech),
            1800
        );
    }
}
