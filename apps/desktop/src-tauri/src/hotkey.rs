//! Global shortcut registration & normalization (`tauri-plugin-global-shortcut`).
//! Wires Dictate, Selection Rewrite, Popup Edit Mode, and Screen Assistant.

use crate::pipeline::{self, CaptureIntent};
use crate::state::DesktopAppState;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use votype_core::settings::AppSettings;
use votype_core::shortcut_tap::{
    parse_native_shortcut, DictateActivationMode, NativeBindingsConfig,
};

#[cfg(target_os = "macos")]
fn is_native_tap_ready() -> bool {
    votype_core::paste::macos::MacOsPasteBackend::is_accessibility_trusted()
}

#[cfg(not(target_os = "macos"))]
fn is_native_tap_ready() -> bool {
    false
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub dictate_shortcut: String,
    pub dictate_registered: bool,
    pub dictate_error: Option<String>,
    pub rewrite_shortcut: String,
    pub rewrite_registered: bool,
    pub popup_edit_shortcut: String,
    pub popup_edit_registered: bool,
    pub assistant_shortcut: String,
    pub assistant_registered: bool,
    pub paste_last_shortcut: String,
    pub paste_last_registered: bool,
    pub open_workbench_shortcut: String,
    pub open_workbench_registered: bool,
    pub activation_mode: String,
}

/// Normalizes user-facing shortcut strings (e.g. `option+space`, `cmd+shift+k`)
/// into the canonical accelerator syntax accepted by `tauri-plugin-global-shortcut`.
pub fn normalize_shortcut(raw: &str) -> String {
    raw.split('+')
        .map(|part| {
            let trimmed = part.trim();
            match trimmed.to_ascii_lowercase().as_str() {
                "opt" | "option" | "alt" | "⌥" => "Alt".to_string(),
                "cmd" | "command" | "meta" | "super" | "⌘" => "Super".to_string(),
                "ctrl" | "control" | "⌃" => "Control".to_string(),
                "shift" | "⇧" => "Shift".to_string(),
                "space" | "spacebar" | " " => "Space".to_string(),
                "esc" | "escape" => "Escape".to_string(),
                "enter" | "return" => "Enter".to_string(),
                "tab" => "Tab".to_string(),
                other if other.len() == 1 => other.to_ascii_uppercase(),
                other => {
                    let mut chars = other.chars();
                    match chars.next() {
                        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                        None => String::new(),
                    }
                }
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

/// Re-registers all configured global shortcuts dynamically whenever settings change.
pub fn sync_global_shortcuts(app: &AppHandle, settings: &AppSettings) -> ShortcutStatus {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let mut status = ShortcutStatus {
        dictate_shortcut: settings.dictate_shortcut.clone(),
        rewrite_shortcut: settings.rewrite_shortcut.clone(),
        popup_edit_shortcut: settings.popup_edit_shortcut.clone(),
        assistant_shortcut: settings.assistant_shortcut.clone(),
        paste_last_shortcut: settings.paste_last_shortcut.clone(),
        open_workbench_shortcut: settings.open_workbench_shortcut.clone(),
        activation_mode: settings.activation_mode.clone(),
        ..Default::default()
    };

    let mut used = std::collections::HashSet::<String>::new();
    let dictate_mode = DictateActivationMode::parse(&settings.activation_mode);
    let mut native_cfg = NativeBindingsConfig {
        dictate_mode,
        hold_threshold_ms: settings.hold_threshold_ms.clamp(120, 1200) as u64,
        ..Default::default()
    };
    let tap_ready = is_native_tap_ready();

    // 1. Primary Dictation Shortcut (supports native Fn / solo modifier / double-tap OR global combo)
    if let Some(spec) = parse_native_shortcut(&settings.dictate_shortcut) {
        native_cfg.dictate = Some(spec);
        status.dictate_registered = tap_ready;
        if !tap_ready {
            status.dictate_error = Some("单修饰键 / Fn / 双击热键需要授予「辅助功能」权限".into());
        }
    } else {
        let dictate_norm = normalize_shortcut(&settings.dictate_shortcut);
        if !dictate_norm.is_empty() {
            let hold_threshold_ms = settings.hold_threshold_ms.clamp(120, 1200) as u128;
            let press_started =
                std::sync::Arc::new(std::sync::Mutex::new(None::<std::time::Instant>));
            let smart_stopped_on_press =
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            match gs.on_shortcut(dictate_norm.as_str(), move |app_handle, _sc, event| {
                match event.state {
                    ShortcutState::Pressed => match dictate_mode {
                        DictateActivationMode::Smart => {
                            let is_rec = app_handle
                                .state::<DesktopAppState>()
                                .dictation
                                .current_phase_label()
                                == "recording";
                            if is_rec {
                                smart_stopped_on_press
                                    .store(true, std::sync::atomic::Ordering::SeqCst);
                                if let Ok(mut g) = press_started.lock() {
                                    *g = None;
                                }
                                pipeline::trigger_stop(app_handle.clone());
                            } else {
                                smart_stopped_on_press
                                    .store(false, std::sync::atomic::Ordering::SeqCst);
                                if let Ok(mut g) = press_started.lock() {
                                    *g = Some(std::time::Instant::now());
                                }
                                pipeline::trigger_start_with_intent(
                                    app_handle.clone(),
                                    CaptureIntent::Dictate,
                                );
                            }
                        }
                        DictateActivationMode::Hold => {
                            if let Ok(mut g) = press_started.lock() {
                                *g = Some(std::time::Instant::now());
                            }
                            pipeline::trigger_start_with_intent(
                                app_handle.clone(),
                                CaptureIntent::Dictate,
                            );
                        }
                        DictateActivationMode::Toggle => {
                            pipeline::trigger_toggle_with_intent(
                                app_handle.clone(),
                                CaptureIntent::Dictate,
                            );
                        }
                    },
                    ShortcutState::Released => match dictate_mode {
                        DictateActivationMode::Smart => {
                            if smart_stopped_on_press
                                .swap(false, std::sync::atomic::Ordering::SeqCst)
                            {
                                return;
                            }
                            if let Some(started) =
                                press_started.lock().ok().and_then(|mut g| g.take())
                            {
                                if started.elapsed().as_millis() >= hold_threshold_ms {
                                    pipeline::trigger_stop(app_handle.clone());
                                }
                                // Short tap (< hold_threshold_ms) keeps recording hands-free!
                            }
                        }
                        DictateActivationMode::Hold => {
                            let held_ms = press_started
                                .lock()
                                .ok()
                                .and_then(|mut g| g.take())
                                .map(|t| t.elapsed().as_millis())
                                .unwrap_or(hold_threshold_ms);
                            if held_ms < hold_threshold_ms {
                                pipeline::cancel_active_and_notify(app_handle);
                            } else {
                                pipeline::trigger_stop(app_handle.clone());
                            }
                        }
                        DictateActivationMode::Toggle => {}
                    },
                }
            }) {
                Ok(()) => {
                    status.dictate_registered = true;
                    used.insert(dictate_norm);
                }
                Err(err) => {
                    status.dictate_error = Some(err.to_string());
                }
            }
        }
    }

    // 2. Global Selection Voice Rewrite Shortcut
    if let Some(spec) = parse_native_shortcut(&settings.rewrite_shortcut) {
        native_cfg.rewrite = Some(spec);
        status.rewrite_registered = tap_ready;
    } else {
        let rewrite_norm = normalize_shortcut(&settings.rewrite_shortcut);
        if !rewrite_norm.is_empty()
            && !used.contains(&rewrite_norm)
            && gs
                .on_shortcut(rewrite_norm.as_str(), move |app_handle, _sc, event| {
                    if event.state == ShortcutState::Pressed {
                        pipeline::trigger_toggle_with_intent(
                            app_handle.clone(),
                            CaptureIntent::SelectionRewrite,
                        );
                    }
                })
                .is_ok()
        {
            status.rewrite_registered = true;
            used.insert(rewrite_norm);
        }
    }

    // 3. Standalone Popup Edit & Voice Secondary Rewrite Shortcut
    if let Some(spec) = parse_native_shortcut(&settings.popup_edit_shortcut) {
        native_cfg.popup_edit = Some(spec);
        status.popup_edit_registered = tap_ready;
    } else {
        let popup_norm = normalize_shortcut(&settings.popup_edit_shortcut);
        if !popup_norm.is_empty()
            && !used.contains(&popup_norm)
            && gs
                .on_shortcut(popup_norm.as_str(), move |app_handle, _sc, event| {
                    if event.state == ShortcutState::Pressed {
                        pipeline::trigger_toggle_with_intent(
                            app_handle.clone(),
                            CaptureIntent::PopupEdit,
                        );
                    }
                })
                .is_ok()
        {
            status.popup_edit_registered = true;
            used.insert(popup_norm);
        }
    }

    // 4. Screen Assistant Vision OCR + Voice Q&A Shortcut
    if let Some(spec) = parse_native_shortcut(&settings.assistant_shortcut) {
        native_cfg.assistant = Some(spec);
        status.assistant_registered = tap_ready;
    } else {
        let asst_norm = normalize_shortcut(&settings.assistant_shortcut);
        if !asst_norm.is_empty()
            && !used.contains(&asst_norm)
            && gs
                .on_shortcut(asst_norm.as_str(), move |app_handle, _sc, event| {
                    if event.state == ShortcutState::Pressed {
                        pipeline::trigger_toggle_with_intent(
                            app_handle.clone(),
                            CaptureIntent::ScreenAssistant,
                        );
                    }
                })
                .is_ok()
        {
            status.assistant_registered = true;
            used.insert(asst_norm);
        }
    }

    // 5. Quick Paste Last Dictation Result Shortcut (default Control+Shift+V)
    if let Some(spec) = parse_native_shortcut(&settings.paste_last_shortcut) {
        native_cfg.paste_last = Some(spec);
        status.paste_last_registered = tap_ready;
    } else {
        let paste_last_norm = normalize_shortcut(&settings.paste_last_shortcut);
        if !paste_last_norm.is_empty()
            && !used.contains(&paste_last_norm)
            && gs
                .on_shortcut(paste_last_norm.as_str(), move |app_handle, _sc, event| {
                    if event.state == ShortcutState::Pressed {
                        pipeline::paste_last_result(app_handle.clone());
                    }
                })
                .is_ok()
        {
            status.paste_last_registered = true;
            used.insert(paste_last_norm);
        }
    }

    // 6. Toggle / Open Main Workbench Window Shortcut (default Option+Command+V)
    if let Some(spec) = parse_native_shortcut(&settings.open_workbench_shortcut) {
        native_cfg.open_workbench = Some(spec);
        status.open_workbench_registered = tap_ready;
    } else {
        let wb_norm = normalize_shortcut(&settings.open_workbench_shortcut);
        if !wb_norm.is_empty()
            && !used.contains(&wb_norm)
            && gs
                .on_shortcut(wb_norm.as_str(), move |app_handle, _sc, event| {
                    if event.state == ShortcutState::Pressed {
                        crate::toggle_main_workbench_window(app_handle);
                    }
                })
                .is_ok()
        {
            status.open_workbench_registered = true;
        }
    }

    let state = app.state::<DesktopAppState>();
    if let Ok(mut gc) = state.gesture_config.write() {
        gc.native_shortcuts = native_cfg;
    }
    if let Ok(mut guard) = state.shortcut_status.write() {
        *guard = status.clone();
    }

    status
}

/// Temporarily registers global `Escape` ONLY while a dictation / polishing / overlay
/// session is active so pressing Esc exits immediately without leaking into background apps.
pub fn arm_escape_cancel_shortcut(app: &AppHandle) {
    let gs = app.global_shortcut();
    if gs.is_registered("Escape") {
        return;
    }
    let _ = gs.on_shortcut("Escape", |app_handle, _sc, event| {
        if event.state == ShortcutState::Pressed {
            pipeline::cancel_active_and_notify(app_handle);
        }
    });
}

/// Unregisters the temporary global `Escape` shortcut as soon as Votype returns to idle.
pub fn disarm_escape_cancel_shortcut(app: &AppHandle) {
    let gs = app.global_shortcut();
    if gs.is_registered("Escape") {
        let _ = gs.unregister("Escape");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_macos_friendly_shortcuts() {
        assert_eq!(normalize_shortcut("option+space"), "Alt+Space");
        assert_eq!(normalize_shortcut("Option+Shift+Space"), "Alt+Shift+Space");
        assert_eq!(normalize_shortcut("cmd+shift+v"), "Super+Shift+V");
        assert_eq!(normalize_shortcut("ctrl+k"), "Control+K");
    }
}
