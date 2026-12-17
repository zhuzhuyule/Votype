//! Native macOS global mouse-shake orb, I-Beam rapid-click trigger,
//! and Screen Assistant Vision OCR + LLM Q&A workflow.

use crate::context_engine;
use crate::hotkey;
use crate::pipeline;
use crate::state::DesktopAppState;
use serde::Serialize;
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Manager};
use votype_core::redact::redact_sensitive_text;
use votype_core::shortcut_tap::NativeBindingsConfig;
use votype_core::sidecar::helpers::VisionOcrClient;

#[derive(Debug, Clone)]
pub struct GestureRuntimeConfig {
    pub mouse_shake_enabled: bool,
    pub mouse_shake_sensitivity: f32,
    pub ibeam_rapid_click_enabled: bool,
    pub ibeam_rapid_click_count: u8,
    pub native_shortcuts: NativeBindingsConfig,
    pub recording_shortcut: bool,
}

impl Default for GestureRuntimeConfig {
    fn default() -> Self {
        Self {
            mouse_shake_enabled: true,
            mouse_shake_sensitivity: 1.0,
            ibeam_rapid_click_enabled: true,
            ibeam_rapid_click_count: 3,
            native_shortcuts: NativeBindingsConfig::default(),
            recording_shortcut: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeShortcutCaptureEvent {
    /// "modifier_down" | "modifier_tap" | "commit" | "cancel"
    pub kind: String,
    pub shortcut: Option<String>,
    pub modifier: Option<String>,
    pub active_modifiers: Vec<String>,
}

/// Runs the full Screen Assistant workflow:
/// silent `screencapture` -> native Swift `VotypeVisionOcr` -> redacted context + spoken question
/// -> unified LLM answer -> native `AssistantFloatModel` overlay card with Copy/Insert/Close!
pub async fn run_screen_assistant(
    app: &AppHandle,
    origin_pid: i32,
    origin_app: &str,
    raw_question: &str,
) {
    let state = app.state::<DesktopAppState>();
    let ocr_bin = state.dictation.vision_ocr_binary().clone();
    let tmp_png = state.paths.recordings_dir().join(format!(
        ".screen-assist-{}.png",
        chrono::Utc::now().timestamp_millis()
    ));

    // 1. Capture screen silently (-x suppresses shutter sound; zero focus steal)
    let mut screen_text = String::new();
    #[cfg(target_os = "macos")]
    {
        let status = tokio::process::Command::new("screencapture")
            .arg("-x")
            .arg("-t")
            .arg("png")
            .arg(&tmp_png)
            .status()
            .await;
        if status.map(|s| s.success()).unwrap_or(false) && tmp_png.is_file() {
            let client = VisionOcrClient::new(ocr_bin);
            if let Ok(ocr) = client.recognize_image(&tmp_png).await {
                screen_text = ocr.text;
            }
            let _ = std::fs::remove_file(&tmp_png);
        }
    }

    // 2. Merge bounded AX context as backup/complement and redact sensitive secrets
    let ax_ctx = context_engine::probe_screen_context(origin_pid, origin_app, false);
    let combined_ctx = if !screen_text.trim().is_empty() {
        screen_text
    } else {
        ax_ctx.focused_body
    };
    let safe_ctx: String = redact_sensitive_text(&combined_ctx)
        .chars()
        .take(2400)
        .collect();
    let safe_q = redact_sensitive_text(raw_question);

    let sys_prompt = "你是 macOS 桌面看屏助手。请结合当前屏幕上下文，用简洁、直接、准确的中文回答用户的语音提问（控制在 3~5 句内，不要废话）。";
    let user_payload = if safe_ctx.trim().is_empty() {
        format!("当前应用：{origin_app}\n用户问题：{safe_q}")
    } else {
        format!("当前应用：{origin_app}\n屏幕识别内容：\n{safe_ctx}\n\n用户问题：{safe_q}")
    };

    let answer = match pipeline::run_selected_llm_polish(&state, sys_prompt, &user_payload).await {
        Ok(ans) if !ans.trim().is_empty() => ans,
        Ok(_) => "未生成有效回答，请尝试说得更具体一些。".into(),
        Err(err) => format!("看屏助手调用失败：{err}"),
    };

    if let Ok(mut guard) = state.last_assistant_answer.lock() {
        *guard = Some((origin_pid, answer.clone()));
    }
    state.dictation.hide_capsule();
    hotkey::arm_escape_cancel_shortcut(app);
    state
        .dictation
        .show_assistant_answer(origin_app, raw_question, &answer, -1.0, -1.0);
}

/// Spawns the background macOS listen-only `CGEventTap` for (mouse-shake orb)
/// and (I-Beam rapid-click start). Safe & non-blocking; respects live settings toggles.
pub fn spawn_global_gesture_monitor(app: AppHandle, config: Arc<RwLock<GestureRuntimeConfig>>) {
    #[cfg(target_os = "macos")]
    macos_tap::spawn_tap_thread(app, config);

    #[cfg(not(target_os = "macos"))]
    let _ = (app, config);
}

#[cfg(target_os = "macos")]
mod macos_tap {
    use super::{GestureRuntimeConfig, NativeShortcutCaptureEvent};
    use crate::hotkey;
    use crate::pipeline::{self, CaptureIntent};
    use crate::state::DesktopAppState;
    use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRunLoop};
    use objc2_core_graphics::{
        CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation,
        CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType, CGMainDisplayID,
    };
    use std::ffi::c_void;
    use std::ptr::{null_mut, NonNull};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, RwLock};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter, Manager};
    use votype_core::gesture::{
        InputEditability, MouseShakeDetector, PointerSample, RapidClickDetector,
    };
    use votype_core::paste::macos::MacOsPasteBackend;
    use votype_core::shortcut_tap::{
        ActiveModifiers, ModifierKey, NativeShortcutAction, NativeShortcutEngine,
    };

    const KVK_ESCAPE: i64 = 53;

    // Apple IOKit device-dependent left/right modifier flag bits in lower 16 bits of CGEventFlags
    const NX_DEVICELCTLKEYMASK: u64 = 0x0000_0001;
    const NX_DEVICELSHIFTKEYMASK: u64 = 0x0000_0002;
    const NX_DEVICERSHIFTKEYMASK: u64 = 0x0000_0004;
    const NX_DEVICELCMDKEYMASK: u64 = 0x0000_0008;
    const NX_DEVICERCMDKEYMASK: u64 = 0x0000_0010;
    const NX_DEVICELALTKEYMASK: u64 = 0x0000_0020;
    const NX_DEVICERALTKEYMASK: u64 = 0x0000_0040;
    const NX_DEVICERCTLKEYMASK: u64 = 0x0000_2000;

    fn keycode_to_modifier(kc: i64) -> Option<ModifierKey> {
        match kc {
            // 63 = standard kVK_Function; 179 = Apple Silicon / modern Globe key HID mapping
            63 | 179 => Some(ModifierKey::Fn),
            59 => Some(ModifierKey::LeftControl),
            62 => Some(ModifierKey::RightControl),
            58 => Some(ModifierKey::LeftOption),
            61 => Some(ModifierKey::RightOption),
            55 => Some(ModifierKey::LeftCommand),
            54 => Some(ModifierKey::RightCommand),
            56 => Some(ModifierKey::LeftShift),
            60 => Some(ModifierKey::RightShift),
            _ => None,
        }
    }

    fn resolve_changed_modifier(
        kc: i64,
        prev: ActiveModifiers,
        curr: ActiveModifiers,
    ) -> Option<ModifierKey> {
        if let Some(m) = keycode_to_modifier(kc) {
            return Some(m);
        }
        // Fallback for third-party / Apple Silicon Globe keyboards whose Fn key reports an
        // uncommon keycode while cleanly toggling only the SecondaryFn flag bit.
        if prev.fn_key != curr.fn_key
            && prev.control == curr.control
            && prev.option == curr.option
            && prev.command == curr.command
            && prev.shift == curr.shift
        {
            return Some(ModifierKey::Fn);
        }
        None
    }

    fn keycode_to_regular_key(kc: i64) -> Option<&'static str> {
        Some(match kc {
            0 => "a",
            11 => "b",
            8 => "c",
            2 => "d",
            14 => "e",
            3 => "f",
            5 => "g",
            4 => "h",
            34 => "i",
            38 => "j",
            40 => "k",
            37 => "l",
            46 => "m",
            45 => "n",
            31 => "o",
            35 => "p",
            12 => "q",
            15 => "r",
            1 => "s",
            17 => "t",
            32 => "u",
            9 => "v",
            13 => "w",
            7 => "x",
            16 => "y",
            6 => "z",
            29 => "0",
            18 => "1",
            19 => "2",
            20 => "3",
            21 => "4",
            23 => "5",
            22 => "6",
            26 => "7",
            28 => "8",
            25 => "9",
            49 => "space",
            36 | 76 => "enter",
            48 => "tab",
            51 => "backspace",
            53 => "escape",
            122 => "f1",
            120 => "f2",
            99 => "f3",
            118 => "f4",
            96 => "f5",
            97 => "f6",
            98 => "f7",
            100 => "f8",
            101 => "f9",
            109 => "f10",
            103 => "f11",
            111 => "f12",
            105 => "f13",
            107 => "f14",
            113 => "f15",
            106 => "f16",
            64 => "f17",
            79 => "f18",
            80 => "f19",
            90 => "f20",
            102 => "eisuu",
            104 => "kana",
            123 => "left",
            124 => "right",
            125 => "down",
            126 => "up",
            _ => return None,
        })
    }

    fn flags_to_active_modifiers(flags: CGEventFlags) -> ActiveModifiers {
        let raw = flags.0;
        let control = flags.contains(CGEventFlags::MaskControl);
        let option = flags.contains(CGEventFlags::MaskAlternate);
        let command = flags.contains(CGEventFlags::MaskCommand);
        let shift = flags.contains(CGEventFlags::MaskShift);
        ActiveModifiers {
            fn_key: flags.contains(CGEventFlags::MaskSecondaryFn),
            control,
            option,
            command,
            shift,
            left_control: control && (raw & NX_DEVICELCTLKEYMASK) != 0,
            right_control: control && (raw & NX_DEVICERCTLKEYMASK) != 0,
            left_option: option && (raw & NX_DEVICELALTKEYMASK) != 0,
            right_option: option && (raw & NX_DEVICERALTKEYMASK) != 0,
            left_command: command && (raw & NX_DEVICELCMDKEYMASK) != 0,
            right_command: command && (raw & NX_DEVICERCMDKEYMASK) != 0,
            left_shift: shift && (raw & NX_DEVICELSHIFTKEYMASK) != 0,
            right_shift: shift && (raw & NX_DEVICERSHIFTKEYMASK) != 0,
        }
    }

    enum TapDispatchCommand {
        Native(NativeShortcutAction),
        CancelActive,
        RapidClickTrigger,
    }

    struct TapState {
        app: AppHandle,
        config: Arc<RwLock<GestureRuntimeConfig>>,
        dispatch_tx: Sender<TapDispatchCommand>,
        shake: MouseShakeDetector,
        shake_sensitivity: f32,
        rapid_click: RapidClickDetector,
        rapid_clicks_req: u8,
        shortcut_engine: NativeShortcutEngine,
        rec_prev_mods: ActiveModifiers,
        rec_solo_mod: Option<(ModifierKey, bool)>,
        tap_port: Option<NonNull<CFMachPort>>,
        can_swallow: bool,
        /// Anchors hardware `CGEvent::timestamp` nanoseconds to monotonic `Instant` so hold
        /// durations reflect physical key timings rather than callback wake-up jitter.
        time_anchor: Option<(u64, Instant)>,
    }

    impl TapState {
        fn event_instant(&mut self, event: &CGEvent) -> Instant {
            let ts = CGEvent::timestamp(Some(event));
            if ts == 0 {
                return Instant::now();
            }
            match self.time_anchor {
                Some((base_ts, base_inst)) if ts >= base_ts => {
                    base_inst + Duration::from_nanos(ts - base_ts)
                }
                _ => {
                    let now = Instant::now();
                    self.time_anchor = Some((ts, now));
                    now
                }
            }
        }
    }

    fn execute_dispatch_command(app: &AppHandle, cmd: TapDispatchCommand) {
        match cmd {
            TapDispatchCommand::Native(act) => match act {
                NativeShortcutAction::DictateToggle => {
                    pipeline::trigger_toggle_with_intent(app.clone(), CaptureIntent::Dictate);
                }
                NativeShortcutAction::DictateHoldStart => {
                    pipeline::trigger_start_with_intent(app.clone(), CaptureIntent::Dictate);
                }
                NativeShortcutAction::DictateHoldStop => {
                    pipeline::trigger_stop(app.clone());
                }
                NativeShortcutAction::DictateHoldCancel => {
                    let _ = pipeline::cancel_active_and_notify(app);
                }
                NativeShortcutAction::RewriteToggle => {
                    pipeline::trigger_toggle_with_intent(
                        app.clone(),
                        CaptureIntent::SelectionRewrite,
                    );
                }
                NativeShortcutAction::PopupEditToggle => {
                    pipeline::trigger_toggle_with_intent(app.clone(), CaptureIntent::PopupEdit);
                }
                NativeShortcutAction::AssistantToggle => {
                    pipeline::trigger_toggle_with_intent(
                        app.clone(),
                        CaptureIntent::ScreenAssistant,
                    );
                }
                NativeShortcutAction::PasteLast => {
                    pipeline::paste_last_result(app.clone());
                }
                NativeShortcutAction::OpenWorkbench => {
                    crate::toggle_main_workbench_window(app);
                }
            },
            TapDispatchCommand::CancelActive => {
                let _ = pipeline::cancel_active_and_notify(app);
            }
            TapDispatchCommand::RapidClickTrigger => {
                let st = app.state::<DesktopAppState>();
                match st.dictation.current_phase_label() {
                    "idle" => pipeline::trigger_start(app.clone()),
                    "recording" => pipeline::trigger_stop(app.clone()),
                    _ => {}
                }
            }
        }
    }

    fn enqueue_native_actions(tx: &Sender<TapDispatchCommand>, actions: Vec<NativeShortcutAction>) {
        for act in actions {
            let _ = tx.send(TapDispatchCommand::Native(act));
        }
    }

    unsafe extern "C-unwind" fn tap_callback(
        _proxy: CGEventTapProxy,
        event_type: CGEventType,
        event: NonNull<CGEvent>,
        user_info: *mut c_void,
    ) -> *mut CGEvent {
        if user_info.is_null() {
            return event.as_ptr();
        }
        let state = unsafe { &mut *(user_info as *mut TapState) };

        // Auto re-enable if macOS temporarily disabled the tap after sleep/load, and clear
        // modifier tracking so no missed KeyUp leaves `Fn` stuck down.
        if event_type == CGEventType::TapDisabledByTimeout
            || event_type == CGEventType::TapDisabledByUserInput
        {
            if let Some(port_ptr) = state.tap_port {
                let port = unsafe { port_ptr.as_ref() };
                CGEvent::tap_enable(port, true);
            }
            state.shortcut_engine.reset();
            state.rec_prev_mods = ActiveModifiers::default();
            state.rec_solo_mod = None;
            return event.as_ptr();
        }

        let cfg = state.config.read().map(|g| g.clone()).unwrap_or_default();

        // 1. Native shortcut recording mode (captures Fn, solo modifiers, double-tap, and combos)
        if cfg.recording_shortcut {
            match event_type {
                CGEventType::FlagsChanged => {
                    let kc = CGEvent::integer_value_field(
                        Some(unsafe { event.as_ref() }),
                        CGEventField::KeyboardEventKeycode,
                    );
                    let flags = CGEvent::flags(Some(unsafe { event.as_ref() }));
                    let new_mods = flags_to_active_modifiers(flags);
                    let prev_mods = state.rec_prev_mods;
                    state.rec_prev_mods = new_mods;

                    if let Some(mod_key) = resolve_changed_modifier(kc, prev_mods, new_mods) {
                        let was_down = prev_mods.is_down(mod_key);
                        let is_down = new_mods.is_down(mod_key);
                        if !was_down && is_down {
                            if prev_mods.count() == 0 && new_mods.count() == 1 {
                                state.rec_solo_mod = Some((mod_key, false));
                            } else if let Some((_, ref mut dirty)) = state.rec_solo_mod {
                                *dirty = true;
                            }
                            let _ = state.app.emit(
                                "shortcut-capture-event",
                                NativeShortcutCaptureEvent {
                                    kind: "modifier_down".into(),
                                    shortcut: None,
                                    modifier: Some(mod_key.as_token().into()),
                                    active_modifiers: new_mods
                                        .to_tokens()
                                        .into_iter()
                                        .map(str::to_string)
                                        .collect(),
                                },
                            );
                        } else if was_down && !is_down {
                            if let Some((tracked, dirty)) = state.rec_solo_mod.take() {
                                if tracked == mod_key && !dirty {
                                    let _ = state.app.emit(
                                        "shortcut-capture-event",
                                        NativeShortcutCaptureEvent {
                                            kind: "modifier_tap".into(),
                                            shortcut: Some(mod_key.as_token().into()),
                                            modifier: Some(mod_key.as_token().into()),
                                            active_modifiers: vec![],
                                        },
                                    );
                                    return event.as_ptr();
                                }
                            }
                            // Sync remaining held modifiers so live keycap preview updates cleanly on release
                            let _ = state.app.emit(
                                "shortcut-capture-event",
                                NativeShortcutCaptureEvent {
                                    kind: "modifier_down".into(),
                                    shortcut: None,
                                    modifier: None,
                                    active_modifiers: new_mods
                                        .to_tokens()
                                        .into_iter()
                                        .map(str::to_string)
                                        .collect(),
                                },
                            );
                        }
                    }
                    return event.as_ptr();
                }
                CGEventType::KeyDown => {
                    let kc = CGEvent::integer_value_field(
                        Some(unsafe { event.as_ref() }),
                        CGEventField::KeyboardEventKeycode,
                    );
                    let flags = CGEvent::flags(Some(unsafe { event.as_ref() }));
                    let mods = flags_to_active_modifiers(flags);
                    state.rec_prev_mods = mods;
                    if let Some((_, ref mut dirty)) = state.rec_solo_mod {
                        *dirty = true;
                    }
                    if kc == KVK_ESCAPE && mods.count() == 0 {
                        let _ = state.app.emit(
                            "shortcut-capture-event",
                            NativeShortcutCaptureEvent {
                                kind: "cancel".into(),
                                shortcut: None,
                                modifier: None,
                                active_modifiers: vec![],
                            },
                        );
                        return if state.can_swallow {
                            null_mut()
                        } else {
                            event.as_ptr()
                        };
                    }
                    if let Some(key_name) = keycode_to_regular_key(kc) {
                        let is_fn_key = key_name.starts_with('f')
                            && key_name.len() >= 2
                            && key_name[1..].chars().all(|c| c.is_ascii_digit());
                        let is_solo_special =
                            votype_core::shortcut_tap::is_native_solo_key(key_name);
                        // Ignore spurious MaskSecondaryFn attached by macOS to arrows/F-keys
                        let mut parts: Vec<String> = Vec::new();
                        if mods.fn_key
                            && !is_fn_key
                            && !is_solo_special
                            && !matches!(key_name, "left" | "right" | "up" | "down")
                        {
                            parts.push("fn".into());
                        }
                        if mods.command {
                            parts.push("command".into());
                        }
                        if mods.control {
                            parts.push("control".into());
                        }
                        if mods.option {
                            parts.push("option".into());
                        }
                        if mods.shift {
                            parts.push("shift".into());
                        }
                        if !parts.is_empty() || is_fn_key || is_solo_special {
                            parts.push(key_name.into());
                            let combo = parts.join("+");
                            let _ = state.app.emit(
                                "shortcut-capture-event",
                                NativeShortcutCaptureEvent {
                                    kind: "commit".into(),
                                    shortcut: Some(combo),
                                    modifier: None,
                                    active_modifiers: vec![],
                                },
                            );
                            return if state.can_swallow {
                                null_mut()
                            } else {
                                event.as_ptr()
                            };
                        }
                    }
                    return event.as_ptr();
                }
                CGEventType::KeyUp => {
                    return event.as_ptr();
                }
                _ => {}
            }
        } else if state.rec_solo_mod.is_some() {
            state.rec_solo_mod = None;
        }

        // 2. Native keyboard events: Esc cancel + solo/double-tap modifier + Fn shortcuts
        match event_type {
            CGEventType::FlagsChanged => {
                if cfg.native_shortcuts.has_any() {
                    let ev_ref = unsafe { event.as_ref() };
                    let kc = CGEvent::integer_value_field(
                        Some(ev_ref),
                        CGEventField::KeyboardEventKeycode,
                    );
                    let flags = CGEvent::flags(Some(ev_ref));
                    let new_mods = flags_to_active_modifiers(flags);
                    let changed_key = resolve_changed_modifier(
                        kc,
                        state.shortcut_engine.last_modifiers(),
                        new_mods,
                    );
                    let is_recording = state
                        .app
                        .state::<DesktopAppState>()
                        .dictation
                        .current_phase_label()
                        == "recording";
                    let ev_time = state.event_instant(ev_ref);
                    let actions = state.shortcut_engine.on_modifier_changed(
                        ev_time,
                        changed_key,
                        new_mods,
                        is_recording,
                        &cfg.native_shortcuts,
                    );
                    if !actions.is_empty() {
                        enqueue_native_actions(&state.dispatch_tx, actions);
                    }
                }
                return event.as_ptr();
            }
            CGEventType::KeyDown => {
                let ev_ref = unsafe { event.as_ref() };
                let keycode =
                    CGEvent::integer_value_field(Some(ev_ref), CGEventField::KeyboardEventKeycode);
                let flags = CGEvent::flags(Some(ev_ref));
                if keycode == KVK_ESCAPE {
                    let has_mods = flags.intersects(
                        CGEventFlags::MaskCommand
                            | CGEventFlags::MaskControl
                            | CGEventFlags::MaskAlternate
                            | CGEventFlags::MaskShift,
                    );
                    if !has_mods {
                        let st = state.app.state::<DesktopAppState>();
                        let has_active = st.dictation.has_active_session_or_overlay()
                            || state
                                .app
                                .get_webview_window(crate::popup_rewrite::POPUP_WINDOW_LABEL)
                                .is_some();
                        if has_active {
                            let _ = state.dispatch_tx.send(TapDispatchCommand::CancelActive);
                            if state.can_swallow {
                                return null_mut();
                            }
                        }
                    }
                }
                if cfg.native_shortcuts.has_any() {
                    let mut mods = flags_to_active_modifiers(flags);
                    let key_name = keycode_to_regular_key(keycode).unwrap_or("other");
                    // macOS sets synthetic MaskSecondaryFn on arrow, navigation, and F-keys even
                    // when physical Fn is not held; honor physical Fn state from FlagsChanged.
                    let is_fn_row = key_name.starts_with('f')
                        && key_name.len() >= 2
                        && key_name[1..].chars().all(|c| c.is_ascii_digit());
                    if (is_fn_row || matches!(key_name, "left" | "right" | "up" | "down" | "other"))
                        && !state.shortcut_engine.last_modifiers().fn_key
                    {
                        mods.fn_key = false;
                    }
                    let is_recording = state
                        .app
                        .state::<DesktopAppState>()
                        .dictation
                        .current_phase_label()
                        == "recording";
                    let ev_time = state.event_instant(ev_ref);
                    let actions = state.shortcut_engine.on_regular_key_down(
                        ev_time,
                        key_name,
                        mods,
                        is_recording,
                        &cfg.native_shortcuts,
                    );
                    if !actions.is_empty() {
                        enqueue_native_actions(&state.dispatch_tx, actions);
                        if state.can_swallow {
                            return null_mut();
                        }
                    }
                }
                return event.as_ptr();
            }
            CGEventType::KeyUp => {
                if cfg.native_shortcuts.has_any() {
                    let ev_ref = unsafe { event.as_ref() };
                    let keycode = CGEvent::integer_value_field(
                        Some(ev_ref),
                        CGEventField::KeyboardEventKeycode,
                    );
                    if let Some(key_name) = keycode_to_regular_key(keycode) {
                        let ev_time = state.event_instant(ev_ref);
                        let actions = state.shortcut_engine.on_regular_key_up(
                            ev_time,
                            key_name,
                            &cfg.native_shortcuts,
                        );
                        if !actions.is_empty() {
                            enqueue_native_actions(&state.dispatch_tx, actions);
                        }
                    }
                }
                return event.as_ptr();
            }
            _ => {}
        }

        if !cfg.mouse_shake_enabled && !cfg.ibeam_rapid_click_enabled {
            return event.as_ptr();
        }

        let loc = CGEvent::location(Some(unsafe { event.as_ref() }));
        let sample = PointerSample {
            x: loc.x,
            y: loc.y,
            at: Instant::now(),
        };

        match event_type {
            CGEventType::MouseMoved if cfg.mouse_shake_enabled => {
                if (state.shake_sensitivity - cfg.mouse_shake_sensitivity).abs() > 0.05 {
                    state.shake_sensitivity = cfg.mouse_shake_sensitivity;
                    state.shake = MouseShakeDetector::new(cfg.mouse_shake_sensitivity);
                }
                if let Some((sx, sy)) = state.shake.push_move(sample) {
                    let main_h = CGDisplayBounds(CGMainDisplayID()).size.height;
                    let orb_x = (sx + 18.0) as f32;
                    let orb_y = (main_h - sy - 24.0).max(20.0) as f32;
                    let st = state.app.state::<DesktopAppState>();
                    if st.dictation.current_phase_label() == "idle" {
                        hotkey::arm_escape_cancel_shortcut(&state.app);
                        st.dictation.show_orb_at(orb_x, orb_y);
                    }
                }
            }
            CGEventType::LeftMouseDown if cfg.ibeam_rapid_click_enabled => {
                let req = cfg.ibeam_rapid_click_count.clamp(2, 6);
                if state.rapid_clicks_req != req {
                    state.rapid_clicks_req = req;
                    state.rapid_click = RapidClickDetector::new(req);
                }
                state.rapid_click.on_left_down(sample);
            }
            CGEventType::LeftMouseUp if cfg.ibeam_rapid_click_enabled => {
                let click_state = CGEvent::integer_value_field(
                    Some(unsafe { event.as_ref() }),
                    CGEventField::MouseEventClickState,
                );
                let ax_verdict = if MacOsPasteBackend::is_secure_event_input_enabled() {
                    InputEditability::SecureBlocked
                } else {
                    InputEditability::Unknown
                };
                let cursor_is_ibeam = click_state >= 2;
                if state
                    .rapid_click
                    .on_left_up(sample, ax_verdict, cursor_is_ibeam)
                    .is_some()
                {
                    let _ = state
                        .dispatch_tx
                        .send(TapDispatchCommand::RapidClickTrigger);
                }
            }
            _ => {}
        }

        event.as_ptr()
    }

    pub fn spawn_tap_thread(app: AppHandle, config: Arc<RwLock<GestureRuntimeConfig>>) {
        let _ = std::thread::Builder::new()
            .name("votype-gesture-tap".into())
            .spawn(move || {
                loop {
                    if MacOsPasteBackend::is_accessibility_trusted() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }

                let mask: CGEventMask = (1u64 << CGEventType::MouseMoved.0)
                    | (1u64 << CGEventType::LeftMouseDown.0)
                    | (1u64 << CGEventType::LeftMouseUp.0)
                    | (1u64 << CGEventType::KeyDown.0)
                    | (1u64 << CGEventType::KeyUp.0)
                    | (1u64 << CGEventType::FlagsChanged.0);

                let (dispatch_tx, dispatch_rx) = mpsc::channel::<TapDispatchCommand>();
                let app_for_dispatch = app.clone();
                let _ = std::thread::Builder::new()
                    .name("votype-shortcut-dispatch".into())
                    .spawn(move || {
                        while let Ok(cmd) = dispatch_rx.recv() {
                            execute_dispatch_command(&app_for_dispatch, cmd);
                        }
                    });

                let init_cfg = config.read().map(|g| g.clone()).unwrap_or_default();
                let boxed = Box::new(TapState {
                    app,
                    config,
                    dispatch_tx,
                    shake: MouseShakeDetector::new(init_cfg.mouse_shake_sensitivity),
                    shake_sensitivity: init_cfg.mouse_shake_sensitivity,
                    rapid_click: RapidClickDetector::new(init_cfg.ibeam_rapid_click_count),
                    rapid_clicks_req: init_cfg.ibeam_rapid_click_count,
                    shortcut_engine: NativeShortcutEngine::new(),
                    rec_prev_mods: ActiveModifiers::default(),
                    rec_solo_mod: None,
                    tap_port: None,
                    can_swallow: true,
                    time_anchor: None,
                });
                let user_ptr = Box::into_raw(boxed) as *mut c_void;

                // Prefer DefaultTap so Esc consumed while active does not leak to background apps;
                // fall back to ListenOnly if restricted.
                let mut tap = unsafe {
                    CGEvent::tap_create(
                        CGEventTapLocation::SessionEventTap,
                        CGEventTapPlacement::HeadInsertEventTap,
                        CGEventTapOptions::Default,
                        mask,
                        Some(tap_callback),
                        user_ptr,
                    )
                };
                if tap.is_none() {
                    unsafe {
                        (*(user_ptr as *mut TapState)).can_swallow = false;
                    }
                    tap = unsafe {
                        CGEvent::tap_create(
                            CGEventTapLocation::SessionEventTap,
                            CGEventTapPlacement::HeadInsertEventTap,
                            CGEventTapOptions::ListenOnly,
                            mask,
                            Some(tap_callback),
                            user_ptr,
                        )
                    };
                }

                let Some(port) = tap else {
                    unsafe { drop(Box::from_raw(user_ptr as *mut TapState)) };
                    tracing::info!("global mouse/key gesture tap not created (needs Input Monitoring / Accessibility)");
                    return;
                };

                unsafe {
                    (*(user_ptr as *mut TapState)).tap_port =
                        NonNull::new((&*port as *const CFMachPort) as *mut CFMachPort);
                }

                let Some(source) = CFMachPort::new_run_loop_source(None, Some(&port), 0) else {
                    unsafe { drop(Box::from_raw(user_ptr as *mut TapState)) };
                    return;
                };

                if let Some(rl) = CFRunLoop::current() {
                    rl.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
                    CGEvent::tap_enable(&port, true);
                    CFRunLoop::run();
                }
            });
    }
}
