//! ASR orchestration: resident Metal rolling preview with immediate `preview_stop`
//! cancellation, multi-runtime ASR execution (Apple Speech / Online / Local GGUF),
//! long-form VAD chunking, external WAV import, and popup instruction transcription.

use crate::context_engine;
use crate::pipeline::context::probe_active_app;
use crate::pipeline::delivery::deliver_output_text_with_settings;
use crate::pipeline::polish::run_selected_llm_polish;
use crate::pipeline::{
    emit_state, strip_asr_control_tokens, truncate_title, DictationEventPayload, STATE_RECORDING,
};
use crate::state::DesktopAppState;
use chrono::Utc;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use votype_core::audio::capture::decode_audio_to_16khz_mono;
use votype_core::audio::chunking::{
    split_long_audio_16k, stitch_chunk_transcripts, DEFAULT_CHUNK_MAX_SAMPLES,
};
use votype_core::audio::enhancer::enhance_pcm_16k;
use votype_core::audio::recorder::{
    is_all_zero_silence, write_pcm16_wav, StartCaptureOptions, DEFAULT_TAIL_VOICE_PAD_MS,
};
use votype_core::audio::vad::EnergyVad;
use votype_core::cleaner::{
    detect_prompt_echo, sanitize_polish_candidate, truncate_rolling_context_at_clause,
};
use votype_core::db::history::NewHistoryEntry;
use votype_core::registry::ModelRuntime;
use votype_core::sidecar::asr::AsrTranscribeOptions;
use votype_core::sidecar::helpers::AppleSpeechStreamHandle;

#[derive(Debug, Clone, Default)]
pub(crate) struct AsrFinalizeContext {
    pub vocabulary: Vec<String>,
    pub rolling_context: String,
    pub draft: Option<String>,
}

pub(crate) fn build_local_asr_options(ctx: &AsrFinalizeContext) -> AsrTranscribeOptions {
    let prompt = (!ctx.rolling_context.trim().is_empty())
        .then(|| truncate_rolling_context_at_clause(&ctx.rolling_context, 200))
        .filter(|s| !s.is_empty());
    AsrTranscribeOptions::default()
        .with_vocabulary(ctx.vocabulary.clone())
        .with_prompt(prompt)
        .with_draft(ctx.draft.clone())
}

pub(crate) fn build_echo_retry_asr_options(draft: Option<String>) -> AsrTranscribeOptions {
    AsrTranscribeOptions::default().with_draft(draft)
}

pub fn prewarm_active_asr(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        let (asr_client, llm_client, model_path, preroll_enabled, preferred_mic) = {
            let state = app.state::<DesktopAppState>();
            let (preroll, mic) = state
                .settings
                .read()
                .map(|s| (s.preroll_enabled, s.preferred_mic_device.clone()))
                .unwrap_or((true, None));
            (
                Arc::clone(&state.dictation.asr_client),
                Arc::clone(&state.dictation.llm_client),
                resolve_selected_local_asr_path(&state).map(|(_, p)| p),
                preroll,
                mic,
            )
        };
        app.state::<DesktopAppState>()
            .dictation
            .sync_preroll(preroll_enabled, preferred_mic);
        if let Some(path) = model_path {
            let _gpu_guard = llm_client.asr_gpu_turn();
            let _ = asr_client.ensure_model_loaded(&path).await;
        }
    });
}

fn preview_still_active(app: &AppHandle, session_id: u64) -> bool {
    let state = app.state::<DesktopAppState>();
    !state.dictation.preview_stop.load(Ordering::SeqCst)
        && state.dictation.phase.load(Ordering::SeqCst) == STATE_RECORDING
        && state.dictation.recording_session_id.load(Ordering::SeqCst) == session_id
}

/// Continuously snapshots rolling 16kHz audio during recording and runs ultra-fast
/// resident Metal ASR previews (~40–80ms) to stream real-time text inside the 500px capsule.
/// Aborts immediately when `preview_stop` is set on stop or cancel.
pub(crate) async fn run_live_streaming_preview(
    app: AppHandle,
    session_id: u64,
    asr_model_path: PathBuf,
    live_wav: PathBuf,
    origin_app: String,
) {
    let (asr_client, llm_client, preview_stop_notify) = {
        let state = app.state::<DesktopAppState>();
        (
            Arc::clone(&state.dictation.asr_client),
            Arc::clone(&state.dictation.llm_client),
            Arc::clone(&state.dictation.preview_stop_notify),
        )
    };

    if !preview_still_active(&app, session_id) {
        return;
    }

    {
        let _gpu_guard = llm_client.asr_gpu_turn();
        if let Err(err) = asr_client.ensure_model_loaded(&asr_model_path).await {
            tracing::warn!("live streaming ASR preload failed: {err}");
            return;
        }
    }

    let mut last_sample_len = 0usize;
    let mut prev_preview = String::new();
    let mut noise_floor: f32 = 0.00015;
    let mut ever_detected_speech = false;

    loop {
        if !preview_still_active(&app, session_id) {
            break;
        }

        let sleep_ms = if last_sample_len > 16_000 * 12 {
            380
        } else {
            260
        };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(sleep_ms)) => {}
            _ = preview_stop_notify.notified() => {
                break;
            }
        }

        if !preview_still_active(&app, session_id) {
            break;
        }

        let samples = {
            let state = app.state::<DesktopAppState>();
            match state.dictation.recorder.snapshot_16k() {
                Ok(s) => s,
                Err(_) => continue,
            }
        };

        if samples.len() < 7_200 || samples.len() < last_sample_len + 4_000 {
            continue;
        }

        let tail = &samples[last_sample_len..];
        let tail_rms = EnergyVad::frame_rms(tail);
        let tail_peak = tail.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        let speech_threshold = (noise_floor * 1.5).max(0.00018);
        let is_speech = tail_rms >= speech_threshold || tail_peak >= 0.0008;
        if is_speech {
            ever_detected_speech = true;
        } else {
            noise_floor = noise_floor * 0.85 + tail_rms * 0.15;
            if !ever_detected_speech || samples.len() < last_sample_len + 16_000 {
                last_sample_len = samples.len();
                continue;
            }
        }

        if !preview_still_active(&app, session_id) {
            break;
        }
        if write_pcm16_wav(&live_wav, &samples).is_err() {
            continue;
        }
        last_sample_len = samples.len();

        let lang_hint = {
            let state = app.state::<DesktopAppState>();
            resolve_asr_language_hint(&state)
        };
        if !preview_still_active(&app, session_id) {
            break;
        }

        let delta = {
            let _gpu_guard = llm_client.asr_gpu_turn();
            match asr_client
                .transcribe_wav_loaded(&live_wav, lang_hint.as_deref(), false)
                .await
            {
                Ok(d) => d,
                Err(err) => {
                    tracing::debug!("live streaming preview sweep skipped: {err}");
                    continue;
                }
            }
        };

        if !preview_still_active(&app, session_id) {
            break;
        }

        let cleaned = strip_asr_control_tokens(delta.full_text().trim());
        if cleaned.is_empty() || cleaned == prev_preview {
            continue;
        }

        let (committed, tentative) = split_committed_tentative(&prev_preview, &cleaned);
        prev_preview = cleaned.clone();

        {
            let state = app.state::<DesktopAppState>();
            state.dictation.update_latest_preview(&cleaned);
            state
                .dictation
                .show_capsule_transcript(&committed, &tentative);
        }

        let mut payload =
            DictationEventPayload::status("recording", Some(origin_app.clone()), "实时流式识别中…");
        payload.raw_text = Some(cleaned);
        payload.duration_ms = Some((samples.len() as u64 * 1000) / 16_000);
        emit_state(&app, payload);
    }
}

/// Resolves optional language hint: returns `None` when `"auto"` so multi-lingual
/// ASR models can auto-detect English / Chinese / Japanese / Korean cleanly.
pub(crate) fn resolve_asr_language_hint(state: &DesktopAppState) -> Option<String> {
    let (lang, auto_detect) = state
        .settings
        .read()
        .map(|s| (s.asr_language.clone(), s.auto_detect_language))
        .unwrap_or_else(|_| ("auto".into(), true));
    let trimmed = lang.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || (auto_detect && trimmed == "auto")
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Executes ASR with automatic long-form VAD chunking for audio longer than 28 seconds.
pub(crate) async fn run_selected_asr_with_chunking(
    state: &DesktopAppState,
    wav_path: &std::path::Path,
    samples_16k: &[f32],
    chunking_enabled: bool,
    apple_session: Option<AppleSpeechStreamHandle>,
    finalize_ctx: Option<&AsrFinalizeContext>,
) -> Result<(String, String), String> {
    if !chunking_enabled
        || apple_session.is_some()
        || samples_16k.len() <= DEFAULT_CHUNK_MAX_SAMPLES
    {
        return run_selected_asr(state, wav_path, apple_session, finalize_ctx).await;
    }

    let chunks = split_long_audio_16k(samples_16k);
    if chunks.len() <= 1 {
        return run_selected_asr(state, wav_path, None, finalize_ctx).await;
    }

    let mut pieces = Vec::with_capacity(chunks.len());
    let mut model_id = String::new();
    for (idx, chunk) in chunks.iter().enumerate() {
        let chunk_wav = state
            .paths
            .recordings_dir()
            .join(format!(".chunk-{idx}.wav"));
        write_pcm16_wav(&chunk_wav, chunk).map_err(|e| format!("写入分段音频失败: {e}"))?;
        let chunk_ctx = finalize_ctx.map(|c| AsrFinalizeContext {
            vocabulary: c.vocabulary.clone(),
            rolling_context: c.rolling_context.clone(),
            draft: None,
        });
        let res = run_selected_asr(state, &chunk_wav, None, chunk_ctx.as_ref()).await;
        let _ = std::fs::remove_file(&chunk_wav);
        let (mid, txt) = res?;
        model_id = mid;
        if !txt.trim().is_empty() {
            pieces.push(txt);
        }
    }
    Ok((model_id, stitch_chunk_transcripts(&pieces)))
}

/// Executes ASR across all 3 runtimes: Apple Speech stream, Online cloud ASR,
/// and resident local Metal GGUF ASR (with prompt-echo detection & single clean retry).
pub(crate) async fn run_selected_asr(
    state: &DesktopAppState,
    wav_path: &std::path::Path,
    apple_session: Option<AppleSpeechStreamHandle>,
    finalize_ctx: Option<&AsrFinalizeContext>,
) -> Result<(String, String), String> {
    if let Some(sess) = apple_session {
        let delta = sess.finish().await;
        let text = strip_asr_control_tokens(delta.full_text().trim());
        if !text.is_empty() {
            return Ok(("apple-speech-live".into(), text));
        }
    }

    let lang_hint = resolve_asr_language_hint(state);

    if let Some((model_id, endpoint, api_key, remote_model)) = resolve_selected_online_asr(state) {
        let delta = state
            .dictation
            .asr_client
            .transcribe_online(
                &endpoint,
                &api_key,
                &remote_model,
                wav_path,
                lang_hint.as_deref(),
            )
            .await
            .map_err(|e| format!("在线语音识别失败: {e}"))?;
        return Ok((model_id, strip_asr_control_tokens(delta.full_text().trim())));
    }

    let (asr_model_id, asr_model_path) =
        resolve_selected_local_asr_path(state).ok_or_else(|| {
            "未找到已安装的本地 ASR 模型文件（请下载模型、确认旧库共享或切换在线/Apple Speech）"
                .to_string()
        })?;

    // Hold RAII AsrGpuGuard across local Metal ASR inference (and any echo retry)
    // so speculative LLM prefill yields cleanly in 64-token chunks.
    let _gpu_guard = state.dictation.llm_client.asr_gpu_turn();

    let mut text = if let Some(ctx) = finalize_ctx {
        let opts = build_local_asr_options(ctx);
        let delta = state
            .dictation
            .asr_client
            .transcribe_file_with_options(&asr_model_path, wav_path, lang_hint.as_deref(), &opts)
            .await
            .map_err(|e| format!("语音识别失败: {e}"))?;
        let first_text = strip_asr_control_tokens(delta.full_text().trim());

        if let Some(reason) = detect_prompt_echo(&first_text, &ctx.vocabulary, &ctx.rolling_context)
        {
            tracing::warn!(
                model_id = %asr_model_id,
                reason = %reason,
                raw_chars = first_text.chars().count(),
                "local ASR prompt/vocabulary echo detected; retrying once with empty vocabulary and empty rolling context"
            );
            eprintln!(
                "[ASR][PromptEcho] model={asr_model_id} reason={reason} -> retrying once with empty vocab & rolling context"
            );
            let retry_opts = build_echo_retry_asr_options(ctx.draft.clone());
            match state
                .dictation
                .asr_client
                .transcribe_file_with_options(
                    &asr_model_path,
                    wav_path,
                    lang_hint.as_deref(),
                    &retry_opts,
                )
                .await
            {
                Ok(retry_delta) => strip_asr_control_tokens(retry_delta.full_text().trim()),
                Err(err) => {
                    tracing::warn!(
                        model_id = %asr_model_id,
                        "prompt-echo clean retry failed, keeping initial transcript: {err}"
                    );
                    first_text
                }
            }
        } else {
            first_text
        }
    } else {
        let delta = state
            .dictation
            .asr_client
            .transcribe_file(&asr_model_path, wav_path, lang_hint.as_deref())
            .await
            .map_err(|e| format!("语音识别失败: {e}"))?;
        strip_asr_control_tokens(delta.full_text().trim())
    };

    text = text.trim().to_string();
    Ok((asr_model_id, text))
}

/// Shared pipeline for external audio/video file import and LAN remote mobile recording.
pub async fn transcribe_and_insert_external_wav(
    app: &AppHandle,
    source_path: &PathBuf,
    stored_file_name: &str,
    source_label: &str,
    insert_into_foreground: bool,
) -> Result<(String, String, bool), String> {
    let state = app.state::<DesktopAppState>();

    let mut pcm_16k = match decode_audio_to_16khz_mono(source_path) {
        Ok(samples) if !samples.is_empty() => samples,
        _ => {
            #[cfg(target_os = "macos")]
            {
                let tmp_wav = state
                    .paths
                    .recordings_dir()
                    .join(format!(".import-{}.wav", Utc::now().timestamp_millis()));
                let status = tokio::process::Command::new("afconvert")
                    .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
                    .arg(source_path)
                    .arg(&tmp_wav)
                    .status()
                    .await
                    .map_err(|e| format!("调用 macOS afconvert 解码失败: {e}"))?;
                if !status.success() {
                    return Err("无法解码该音视频文件，请确认为常见音频或视频格式".into());
                }
                let decoded = decode_audio_to_16khz_mono(&tmp_wav)
                    .map_err(|e| format!("音频读取失败: {e}"))?;
                let _ = std::fs::remove_file(&tmp_wav);
                decoded
            }
            #[cfg(not(target_os = "macos"))]
            {
                return Err("无法解码该音频文件".into());
            }
        }
    };

    let (enhance_on, chunking_on, polish_enabled, active_llm_id, asr_lang) = state
        .settings
        .read()
        .map(|s| {
            (
                s.audio_auto_enhance_enabled,
                s.long_form_chunking_enabled,
                s.polish_enabled,
                s.active_llm_model_id.clone(),
                s.asr_language.clone(),
            )
        })
        .unwrap_or_else(|_| (true, true, true, String::new(), "auto".into()));

    if enhance_on {
        pcm_16k = enhance_pcm_16k(&pcm_16k);
    }

    let duration_ms = ((pcm_16k.len() as u64) * 1000) / 16_000;
    let normalized_wav = state.paths.recordings_dir().join(stored_file_name);
    write_pcm16_wav(&normalized_wav, &pcm_16k).map_err(|e| format!("写入标准化音频失败: {e}"))?;

    let t_asr = Instant::now();
    let (asr_model_id, raw_asr) =
        run_selected_asr_with_chunking(&state, &normalized_wav, &pcm_16k, chunking_on, None, None)
            .await?;
    let raw_text = context_engine::apply_deterministic_glossary(&state.db, source_label, &raw_asr);
    let asr_ms = t_asr.elapsed().as_millis() as u64;

    if raw_text.is_empty() {
        return Err("音频中未识别到有效语音内容".into());
    }

    let mut final_text = raw_text.clone();
    let mut polish_used = false;
    if polish_enabled {
        let sys = "你是中文语音听写润色助手。请删除口语填充词和卡壳重复，修正明显同音错字与标点，完整保留原文全部意思，直接输出润色后的纯文本。";
        if let Ok(pol) = run_selected_llm_polish(&state, sys, &raw_text).await {
            if let Some(valid) = sanitize_polish_candidate(&raw_text, &pol) {
                let fixed =
                    context_engine::apply_deterministic_glossary(&state.db, source_label, &valid);
                if !fixed.is_empty() {
                    final_text = fixed;
                    polish_used = true;
                }
            }
        }
    }

    state.dictation.remember_last_output(&final_text);
    let _ = state.db.insert_history(&NewHistoryEntry {
        file_name: stored_file_name.to_string(),
        timestamp: Utc::now().timestamp(),
        title: truncate_title(&final_text),
        transcription_text: raw_text.clone(),
        post_processed_text: Some(final_text.clone()),
        post_process_prompt_id: Some("default_polish".into()),
        post_process_model: polish_used.then_some(active_llm_id),
        asr_model: Some(asr_model_id),
        language: Some(asr_lang),
        duration_ms: Some(duration_ms as i64),
        transcription_ms: Some(asr_ms as i64),
        app_name: Some(source_label.to_string()),
        window_title: None,
    });

    let pasted = if insert_into_foreground {
        let (front_pid, front_app) = probe_active_app();
        let self_pid = std::process::id() as i32;
        deliver_output_text_with_settings(&state, front_pid, self_pid, &front_app, &final_text)
    } else {
        false
    };

    Ok((raw_text, final_text, pasted))
}

/// Records a short voice instruction inside the Edit Popup, transcribes it with the
/// active ASR engine, and returns the recognized instruction string.
pub async fn capture_and_transcribe_popup_instruction(
    app: &AppHandle,
    stop: bool,
) -> Result<Option<String>, String> {
    let state = app.state::<DesktopAppState>();
    if !stop {
        let preferred_mic = state
            .settings
            .read()
            .ok()
            .and_then(|s| s.preferred_mic_device.clone());
        state
            .dictation
            .recorder
            .start_with_options(StartCaptureOptions {
                device_name: preferred_mic,
                ..Default::default()
            })
            .map_err(|e| e.to_string())?;
        return Ok(None);
    }

    let rec = state
        .dictation
        .recorder
        .stop_with_tail_pad(Duration::from_millis(DEFAULT_TAIL_VOICE_PAD_MS))
        .map_err(|e| e.to_string())?;
    if rec.all_zero_audio || is_all_zero_silence(&rec.samples_16k) {
        return Err("未采集到麦克风声音（全零静音），请检查 macOS 麦克风权限或输入设备".into());
    }
    if rec.samples_16k.len() < 1600 {
        return Ok(Some(String::new()));
    }
    let wav_path = state.paths.recordings_dir().join(".popup-instruction.wav");
    write_pcm16_wav(&wav_path, &rec.samples_16k).map_err(|e| e.to_string())?;
    let (_, text) = run_selected_asr(&state, &wav_path, None, None).await?;
    let _ = std::fs::remove_file(&wav_path);
    Ok(Some(text))
}

pub(crate) fn resolve_selected_online_asr(
    state: &DesktopAppState,
) -> Option<(String, String, String, String)> {
    if state.is_session_forcing_local() {
        return None;
    }
    let settings = state.settings.read().ok()?;
    let active_id = settings.active_asr_model_id.clone();
    let reg = state.registry.read().ok()?;
    let desc = reg.get(&active_id)?;
    if desc.runtime != ModelRuntime::OnlineAsr {
        return None;
    }
    let provider = settings
        .providers
        .iter()
        .find(|p| p.id == desc.provider_id)?;
    let api_key = settings.api_keys.active_key(&provider.id)?.to_string();
    let base = provider.base_url.trim_end_matches('/');
    let endpoint = format!("{base}/audio/transcriptions");
    let model_name = active_id
        .split_once("::")
        .map(|(_, m)| m)
        .filter(|m| !m.is_empty() && *m != "asr")
        .unwrap_or("whisper-1")
        .to_string();
    Some((active_id, endpoint, api_key, model_name))
}

pub(crate) fn resolve_selected_local_asr_path(
    state: &DesktopAppState,
) -> Option<(String, PathBuf)> {
    let active_id = state.settings.read().ok()?.active_asr_model_id.clone();
    let reg = state.registry.read().ok()?;
    if let Some(entry) = reg.resolve_by_id(&active_id, &state.paths) {
        if entry.descriptor.runtime == ModelRuntime::LocalAsrGguf {
            if let Some(p) = entry.resolved_path {
                return Some((entry.descriptor.id, p));
            }
        }
    }
    for preferred in [
        "qwen3-asr-0.6b-q8",
        "fun-asr-nano-2512-q8",
        "sensevoice-small-q8",
    ] {
        if let Some(entry) = reg.resolve_by_id(preferred, &state.paths) {
            if entry.installed {
                if let Some(p) = entry.resolved_path {
                    return Some((entry.descriptor.id, p));
                }
            }
        }
    }
    reg.resolve_all(&state.paths).into_iter().find_map(|e| {
        (e.descriptor.runtime == ModelRuntime::LocalAsrGguf && e.installed)
            .then(|| e.resolved_path.map(|p| (e.descriptor.id, p)))
            .flatten()
    })
}

/// Splits a rolling streaming preview into `(committed, tentative)` using the stable
/// longest common character prefix from the previous sweep.
pub(crate) fn split_committed_tentative(prev: &str, curr: &str) -> (String, String) {
    if prev.is_empty() {
        return (String::new(), curr.to_string());
    }
    let mut split_byte = 0usize;
    for ((idx, c1), c2) in curr.char_indices().zip(prev.chars()) {
        if c1 == c2 {
            split_byte = idx + c1.len_utf8();
        } else {
            break;
        }
    }
    (
        curr[..split_byte].to_string(),
        curr[split_byte..].to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_stable_prefix_as_committed_and_tail_as_tentative() {
        assert_eq!(
            split_committed_tentative("", "你好世界"),
            ("".to_string(), "你好世界".to_string())
        );
        assert_eq!(
            split_committed_tentative("你好世", "你好世界欢迎使用"),
            ("你好世".to_string(), "界欢迎使用".to_string())
        );
        assert_eq!(
            split_committed_tentative("你好世界欢迎", "你好世界很高兴"),
            ("你好世界".to_string(), "很高兴".to_string())
        );
    }

    #[test]
    fn builds_finalize_and_echo_retry_asr_options_cleanly() {
        let ctx = AsrFinalizeContext {
            vocabulary: vec!["Votype".into(), "Qwen3".into()],
            rolling_context: "我们刚才在讨论本地推理引擎的优化方案。".into(),
            draft: Some("今天测试草稿校验".into()),
        };
        let opts = build_local_asr_options(&ctx);
        assert_eq!(opts.vocabulary, vec!["Votype", "Qwen3"]);
        assert!(opts
            .prompt
            .as_deref()
            .is_some_and(|p| p.contains("本地推理引擎")));
        assert_eq!(opts.draft.as_deref(), Some("今天测试草稿校验"));

        let retry = build_echo_retry_asr_options(ctx.draft);
        assert!(retry.vocabulary.is_empty());
        assert!(retry.prompt.is_none());
        assert_eq!(retry.draft.as_deref(), Some("今天测试草稿校验"));
    }
}
