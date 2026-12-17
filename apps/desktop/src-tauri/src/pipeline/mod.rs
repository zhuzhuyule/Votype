//! End-to-end live dictation pipeline facade:
//! - `session`: recording start/stop/cancel lifecycle & finish orchestration
//! - `asr`: resident Metal rolling preview, multi-runtime ASR execution, chunking & external WAV import
//! - `context`: foreground context/selection/OCR freezing and strict selection rewrite gating
//! - `polish`: LLM prewarm, single/multi-model polish, selection rewrite, screen assistant
//! - `delivery`: history persistence, popup edit handoff, safe paste & recoverable raw-text fallback

mod asr;
mod context;
mod delivery;
mod polish;
mod session;

use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;
use votype_core::audio::media_mute::MediaMuteGuard;
use votype_core::audio::recorder::LiveMicrophoneRecorder;
use votype_core::sidecar::asr::AsrSidecarClient;
use votype_core::sidecar::helpers::AppleSpeechStreamHandle;
use votype_core::sidecar::llm::LlmSidecarClient;

#[cfg(target_os = "macos")]
use overlay_macos::{MacOverlayRenderer, OverlayActionEvent, RenderCommand};

pub use asr::{
    capture_and_transcribe_popup_instruction, prewarm_active_asr,
    transcribe_and_insert_external_wav,
};
pub use context::probe_active_app;
pub use delivery::{
    deliver_output_text, deliver_output_text_with_settings, paste_last_result,
    reactivate_origin_app,
};
pub use polish::{
    run_llm_with_model_id, run_selected_llm_polish, run_selection_rewrite_llm, POLISH_SYSTEM_HEAD,
    POLISH_TAIL_THINK_SKIP, SAYIT_SYSTEM_PROMPT,
};
pub use session::{
    cancel_active_and_notify, retranscribe_history_entry_audio, retry_last_recording,
    trigger_start, trigger_start_with_intent, trigger_stop, trigger_toggle,
    trigger_toggle_with_intent,
};

pub(crate) const STATE_IDLE: u8 = 0;
pub(crate) const STATE_RECORDING: u8 = 1;
pub(crate) const STATE_PROCESSING: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureIntent {
    Dictate,
    SelectionRewrite,
    PopupEdit,
    ScreenAssistant,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationEventPayload {
    pub phase: String,
    pub raw_text: Option<String>,
    pub final_text: Option<String>,
    pub asr_ms: Option<u64>,
    pub polish_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub app_name: Option<String>,
    pub pasted: bool,
    pub message: Option<String>,
}

impl DictationEventPayload {
    pub(crate) fn status(
        phase: impl Into<String>,
        app_name: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            phase: phase.into(),
            raw_text: None,
            final_text: None,
            asr_ms: None,
            polish_ms: None,
            duration_ms: None,
            app_name,
            pasted: false,
            message: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CachedRecording {
    pub wav_path: PathBuf,
    pub wav_name: String,
    pub samples_16k: Vec<f32>,
    pub duration_ms: u64,
    pub origin_pid: i32,
    pub origin_app: String,
    pub window_title: Option<String>,
}

#[cfg(target_os = "macos")]
type OverlayActionHook = Arc<Mutex<Option<Arc<dyn Fn(OverlayActionEvent) + Send + Sync>>>>;

pub struct DictationController {
    pub(crate) headless: bool,
    pub(crate) phase: AtomicU8,
    pub(crate) recording_session_id: AtomicU64,
    pub(crate) cancelled: AtomicBool,
    pub(crate) preview_stop: Arc<AtomicBool>,
    pub(crate) preview_stop_notify: Arc<Notify>,
    pub(crate) latest_preview_text: Mutex<Option<String>>,
    pub(crate) rolling_asr_context: Mutex<String>,
    pub(crate) skip_polish: AtomicBool,
    pub(crate) skip_polish_notify: Arc<Notify>,
    pub(crate) orb_visible: AtomicBool,
    pub(crate) last_orb_origin: Mutex<Option<(f32, f32)>>,
    pub(crate) pinned_capsule_origin: Mutex<Option<(f32, f32)>>,
    pub(crate) assistant_visible: AtomicBool,
    pub(crate) mic_monitor_active: AtomicBool,
    pub(crate) media_mute: MediaMuteGuard,
    pub(crate) recorder: LiveMicrophoneRecorder,
    #[cfg(target_os = "macos")]
    pub(crate) overlay: MacOverlayRenderer,
    pub(crate) llm_client: Arc<LlmSidecarClient>,
    pub(crate) asr_client: Arc<AsrSidecarClient>,
    pub(crate) apple_speech_bin: PathBuf,
    pub(crate) vision_ocr_bin: PathBuf,
    pub(crate) apple_speech_session: Mutex<Option<AppleSpeechStreamHandle>>,
    pub(crate) active_meta: Mutex<Option<context::ActiveCaptureMeta>>,
    pub(crate) last_output_text: Mutex<Option<String>>,
    pub(crate) last_recording: Mutex<Option<CachedRecording>>,
    #[cfg(target_os = "macos")]
    pub(crate) overlay_action_hook: OverlayActionHook,
}

impl DictationController {
    pub fn new(headless_overlay: bool) -> Self {
        Self::new_with_idle_timeout(headless_overlay, 300)
    }

    pub fn new_with_idle_timeout(headless_overlay: bool, idle_timeout_secs: u64) -> Self {
        let llm_bin = resolve_helper_binary("votype-llm");
        let asr_bin = resolve_helper_binary("votype-asr");
        let apple_speech_bin = resolve_helper_binary("VotypeAppleSpeech");
        let vision_ocr_bin = resolve_helper_binary("VotypeVisionOcr");
        let timeout = idle_timeout_secs.max(30);

        #[cfg(target_os = "macos")]
        let overlay_action_hook: OverlayActionHook = Arc::new(Mutex::new(None));

        #[cfg(target_os = "macos")]
        let overlay = {
            let hook_ref = Arc::clone(&overlay_action_hook);
            MacOverlayRenderer::spawn_with_handler(
                headless_overlay,
                2.0,
                Some(Arc::new(move |evt: OverlayActionEvent| {
                    if let Ok(guard) = hook_ref.lock() {
                        if let Some(ref cb) = *guard {
                            cb(evt);
                        }
                    }
                })),
            )
        };

        Self {
            headless: headless_overlay,
            phase: AtomicU8::new(STATE_IDLE),
            recording_session_id: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            preview_stop: Arc::new(AtomicBool::new(true)),
            preview_stop_notify: Arc::new(Notify::new()),
            latest_preview_text: Mutex::new(None),
            rolling_asr_context: Mutex::new(String::new()),
            skip_polish: AtomicBool::new(false),
            skip_polish_notify: Arc::new(Notify::new()),
            orb_visible: AtomicBool::new(false),
            last_orb_origin: Mutex::new(None),
            pinned_capsule_origin: Mutex::new(None),
            assistant_visible: AtomicBool::new(false),
            mic_monitor_active: AtomicBool::new(false),
            media_mute: MediaMuteGuard::new(),
            recorder: LiveMicrophoneRecorder::spawn(),
            #[cfg(target_os = "macos")]
            overlay,
            llm_client: Arc::new(LlmSidecarClient::new(llm_bin, timeout)),
            asr_client: Arc::new(AsrSidecarClient::with_idle_timeout(asr_bin, timeout)),
            apple_speech_bin,
            vision_ocr_bin,
            apple_speech_session: Mutex::new(None),
            active_meta: Mutex::new(None),
            last_output_text: Mutex::new(None),
            last_recording: Mutex::new(None),
            #[cfg(target_os = "macos")]
            overlay_action_hook,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn set_overlay_action_handler(
        &self,
        handler: Arc<dyn Fn(OverlayActionEvent) + Send + Sync>,
    ) {
        if let Ok(mut g) = self.overlay_action_hook.lock() {
            *g = Some(handler);
        }
    }

    pub fn current_phase_label(&self) -> &'static str {
        match self.phase.load(Ordering::SeqCst) {
            STATE_RECORDING => "recording",
            STATE_PROCESSING => "processing",
            _ => "idle",
        }
    }

    pub fn vision_ocr_binary(&self) -> &PathBuf {
        &self.vision_ocr_bin
    }

    pub fn llm_client(&self) -> Arc<LlmSidecarClient> {
        Arc::clone(&self.llm_client)
    }

    pub fn asr_client(&self) -> Arc<AsrSidecarClient> {
        Arc::clone(&self.asr_client)
    }

    pub fn sync_preroll(&self, enabled: bool, preferred_device: Option<String>) {
        if self.headless || self.mic_monitor_active.load(Ordering::SeqCst) {
            return;
        }
        if enabled {
            let _ = self.recorder.arm_preroll(preferred_device);
        } else {
            self.recorder.disarm_preroll();
        }
    }

    /// Starts a live microphone RMS monitor for the Settings VU meter without saving audio.
    pub fn start_mic_monitor(
        &self,
        app: AppHandle,
        preferred_device: Option<String>,
    ) -> Result<(), String> {
        if self.phase.load(Ordering::SeqCst) != STATE_IDLE {
            return Err("当前正在录音或识别中，请稍后再测试麦克风".into());
        }
        if self.mic_monitor_active.swap(false, Ordering::SeqCst) {
            let _ = self.recorder.stop_immediate();
        }
        self.mic_monitor_active.store(true, Ordering::SeqCst);

        let throttle = Arc::new(AtomicU64::new(0));
        let epoch = std::time::Instant::now();
        let app_emit = app;
        let level_cb = Arc::new(move |rms: f32| {
            use crate::state::DesktopAppState;
            use tauri::Manager;
            let st = app_emit.state::<DesktopAppState>();
            if !st.dictation.mic_monitor_active.load(Ordering::Relaxed)
                || st.dictation.phase.load(Ordering::Relaxed) != STATE_IDLE
            {
                return;
            }
            let now_ms = epoch.elapsed().as_millis() as u64;
            let prev = throttle.load(Ordering::Relaxed);
            if prev == 0 || now_ms.saturating_sub(prev) >= 32 {
                throttle.store(now_ms.max(1), Ordering::Relaxed);
                let _ = app_emit.emit("mic-level", rms);
            }
        });

        let opts = votype_core::audio::recorder::StartCaptureOptions {
            device_name: preferred_device,
            on_level: Some(level_cb),
            on_pcm_16k: None,
            auto_stop_silence_ms: 0,
            on_silence_stop: None,
        };
        if let Err(err) = self.recorder.start_with_options(opts) {
            self.mic_monitor_active.store(false, Ordering::SeqCst);
            return Err(format!("启动麦克风收音测试失败：{err}"));
        }
        Ok(())
    }

    /// Stops the live Settings VU meter and optionally restores 250ms preroll.
    pub fn stop_mic_monitor(&self, restore_preroll: bool, preferred_device: Option<String>) {
        if self.mic_monitor_active.swap(false, Ordering::SeqCst)
            && self.phase.load(Ordering::SeqCst) == STATE_IDLE
        {
            let _ = self.recorder.stop_immediate();
            if restore_preroll {
                self.sync_preroll(true, preferred_device);
            }
        }
    }

    /// Signals any active rolling preview task to abort immediately.
    pub(crate) fn signal_preview_stop(&self) {
        self.preview_stop.store(true, Ordering::SeqCst);
        self.preview_stop_notify.notify_waiters();
    }

    pub(crate) fn reset_preview_state(&self) {
        self.preview_stop.store(false, Ordering::SeqCst);
        if let Ok(mut g) = self.latest_preview_text.lock() {
            *g = None;
        }
    }

    pub(crate) fn update_latest_preview(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut g) = self.latest_preview_text.lock() {
            *g = Some(trimmed.to_string());
        }
    }

    pub(crate) fn take_latest_preview(&self) -> Option<String> {
        self.latest_preview_text
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .filter(|s| !s.trim().is_empty())
    }

    /// Triggered when user left-clicks the polishing capsule.
    pub fn request_skip_polish(&self) {
        if self.phase.load(Ordering::SeqCst) == STATE_PROCESSING {
            self.skip_polish.store(true, Ordering::SeqCst);
            self.skip_polish_notify.notify_waiters();
        }
    }

    pub fn has_active_session_or_overlay(&self) -> bool {
        self.phase.load(Ordering::SeqCst) != STATE_IDLE
            || self.orb_visible.load(Ordering::SeqCst)
            || self.assistant_visible.load(Ordering::SeqCst)
    }

    /// Triggered when user right-clicks the active capsule or presses Esc.
    pub fn cancel_active(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.signal_preview_stop();
        self.recording_session_id.fetch_add(1, Ordering::SeqCst);
        self.skip_polish.store(true, Ordering::SeqCst);
        self.skip_polish_notify.notify_waiters();
        self.media_mute.release();
        let _ = self.recorder.stop_immediate();
        if let Ok(mut g) = self.apple_speech_session.lock() {
            let _ = g.take();
        }
        if let Ok(mut g) = self.active_meta.lock() {
            let _ = g.take();
        }
        if let Ok(mut g) = self.latest_preview_text.lock() {
            *g = None;
        }
        self.hide_capsule();
        self.hide_orb();
        self.hide_assistant();
        self.phase.store(STATE_IDLE, Ordering::SeqCst);
    }

    pub fn remember_last_output(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut g) = self.last_output_text.lock() {
            *g = Some(trimmed.to_string());
        }
    }

    pub fn last_output_snapshot(&self) -> Option<String> {
        self.last_output_text
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn remember_last_recording(&self, cached: CachedRecording) {
        if let Ok(mut g) = self.last_recording.lock() {
            *g = Some(cached);
        }
    }

    pub fn snapshot_last_recording(&self) -> Option<CachedRecording> {
        self.last_recording.lock().ok().and_then(|g| g.clone())
    }

    fn effective_capsule_origin(&self) -> (f32, f32) {
        self.pinned_capsule_origin
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or((-1.0, -1.0))
    }

    /// Pins the active recording capsule directly over the mouse-shake orb's coordinates so
    /// clicking the orb expands into an in-place interactive recording pill right under the pointer.
    pub fn pin_capsule_at_orb(&self) {
        let orb_pos = self.last_orb_origin.lock().ok().and_then(|g| *g);
        if let Some((orb_x, orb_y)) = orb_pos {
            let cap_x = orb_x + overlay_core::orb::ORB_DIAMETER * 0.5
                - overlay_core::capsule::CAPSULE_CANVAS_W * 0.5;
            let cap_y = orb_y + overlay_core::orb::ORB_DIAMETER * 0.5
                - overlay_core::capsule::CAPSULE_CANVAS_H * 0.5;
            if let Ok(mut g) = self.pinned_capsule_origin.lock() {
                *g = Some((cap_x, cap_y));
            }
        }
    }

    pub fn show_capsule_listening(&self, target_pid: i32) {
        let (origin_x, origin_y) = self.effective_capsule_origin();
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleListening {
            origin_x,
            origin_y,
            target_pid,
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (target_pid, origin_x, origin_y);
    }

    pub(crate) fn push_capsule_level(&self, rms: f32) {
        let (origin_x, origin_y) = self.effective_capsule_origin();
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleLevel {
            rms,
            origin_x,
            origin_y,
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (rms, origin_x, origin_y);
    }

    pub fn show_capsule_transcript(&self, committed: &str, tentative: &str) {
        let (origin_x, origin_y) = self.effective_capsule_origin();
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleTranscript {
            committed: committed.to_string(),
            tentative: tentative.to_string(),
            origin_x,
            origin_y,
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (committed, tentative, origin_x, origin_y);
    }

    pub fn show_capsule_polishing(&self) {
        let (origin_x, origin_y) = self.effective_capsule_origin();
        #[cfg(target_os = "macos")]
        self.overlay
            .send(RenderCommand::CapsulePolishing { origin_x, origin_y });
        #[cfg(not(target_os = "macos"))]
        let _ = (origin_x, origin_y);
    }

    pub fn show_capsule_notice(&self, msg: &str) {
        let (origin_x, origin_y) = self.effective_capsule_origin();
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleNotice {
            message: msg.to_string(),
            origin_x,
            origin_y,
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (msg, origin_x, origin_y);
    }

    pub fn hide_capsule(&self) {
        if let Ok(mut g) = self.pinned_capsule_origin.lock() {
            *g = None;
        }
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleHide);
    }

    pub fn sync_capsule_appearance(&self, effect: &str, theme: &str, anchor: &str) {
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::CapsuleAppearance {
            effect: effect.to_string(),
            theme: theme.to_string(),
            anchor: anchor.to_string(),
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (effect, theme, anchor);
    }

    pub fn show_orb_at(&self, x: f32, y: f32) {
        self.orb_visible.store(true, Ordering::SeqCst);
        if let Ok(mut g) = self.last_orb_origin.lock() {
            *g = Some((x, y));
        }
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::OrbShow { x, y });
        #[cfg(not(target_os = "macos"))]
        let _ = (x, y);
    }

    pub fn hide_orb(&self) {
        self.orb_visible.store(false, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::OrbHide);
    }

    pub fn show_assistant_answer(
        &self,
        app_context: &str,
        question: &str,
        answer: &str,
        x: f32,
        y: f32,
    ) {
        self.assistant_visible.store(true, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::AssistantAnswer {
            app_context: app_context.to_string(),
            question: question.to_string(),
            answer: answer.to_string(),
            x,
            y,
        });
        #[cfg(not(target_os = "macos"))]
        let _ = (app_context, question, answer, x, y);
    }

    pub fn hide_assistant(&self) {
        self.assistant_visible.store(false, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        self.overlay.send(RenderCommand::AssistantHide);
    }
}

pub fn resolve_helper_binary(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(macos_dir) = exe.parent() {
            for rel in ["../Helpers", "."] {
                let candidate = macos_dir.join(rel).join(name);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for candidate in [
        manifest_root.join("target/release").join(name),
        manifest_root.join("target/debug").join(name),
        manifest_root.join("macos-helpers/bin").join(name),
    ] {
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(name)
}

pub(crate) fn emit_state(app: &AppHandle, payload: DictationEventPayload) {
    let _ = app.emit("dictation-state", payload);
}

pub(crate) fn emit_error(app: &AppHandle, origin_app: &str, msg: String) {
    emit_state(
        app,
        DictationEventPayload::status("error", Some(origin_app.to_string()), msg),
    );
}

/// Gently flashes a brief "learned new word / punctuation habit" toast inside the native capsule
/// ONLY when no dictation session is active, then auto-hides cleanly without stealing focus.
pub fn flash_learned_notice(app: &AppHandle, notice: String) {
    use crate::state::DesktopAppState;
    use tauri::Manager;

    let trimmed = notice.trim();
    if trimmed.is_empty() {
        return;
    }
    let state = app.state::<DesktopAppState>();
    if state.dictation.phase.load(Ordering::SeqCst) != STATE_IDLE {
        return;
    }
    let expected_session = state.dictation.recording_session_id.load(Ordering::SeqCst);
    state.dictation.show_capsule_notice(trimmed);
    let _ = app.emit("learning-feedback", trimmed.to_string());
    let app_hide = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1800)).await;
        let st = app_hide.state::<DesktopAppState>();
        if st.dictation.phase.load(Ordering::SeqCst) == STATE_IDLE
            && st.dictation.recording_session_id.load(Ordering::SeqCst) == expected_session
        {
            st.dictation.hide_capsule();
        }
    });
}

/// Strips stray model-internal `<|...|>` control tags so live capsule previews stay clean.
pub fn strip_asr_control_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("<|") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("|>") {
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

pub fn truncate_title(text: &str) -> String {
    let t: String = text.chars().take(18).collect();
    if text.chars().count() > 18 {
        format!("{t}…")
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_asr_control_tokens_cleanly() {
        assert_eq!(
            strip_asr_control_tokens("<|zh|><|NEUTRAL|><|Speech|>今天天气不错"),
            "今天天气不错"
        );
        assert_eq!(strip_asr_control_tokens("普通文本"), "普通文本");
    }

    #[test]
    fn preview_stop_flag_toggles_on_reset_signal_and_cancel() {
        let controller = DictationController::new(true);
        assert!(controller.preview_stop.load(Ordering::SeqCst));

        controller.reset_preview_state();
        assert!(!controller.preview_stop.load(Ordering::SeqCst));
        controller.update_latest_preview("  你好预览  ");
        assert_eq!(
            controller.take_latest_preview().as_deref(),
            Some("你好预览")
        );

        controller.signal_preview_stop();
        assert!(controller.preview_stop.load(Ordering::SeqCst));

        controller.reset_preview_state();
        controller.update_latest_preview("待取消预览");
        controller.cancel_active();
        assert!(controller.preview_stop.load(Ordering::SeqCst));
        assert_eq!(controller.take_latest_preview(), None);
    }
}
