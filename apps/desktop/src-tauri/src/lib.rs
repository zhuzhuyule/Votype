pub mod commands;
pub mod commands_v2;
pub mod context_engine;
pub mod gateway;
pub mod gestures_mac;
pub mod hotkey;
pub mod keyboard_layout;
pub mod lifecycle;
pub mod permissions;
pub mod pipeline;
pub mod popup_rewrite;
pub mod remote_record;
pub mod state;
pub mod summary_engine;

use lifecycle::{
    current_process_phys_footprint_mib, current_process_rss_mib, reclaim_freed_memory,
};
use state::DesktopAppState;
use std::path::PathBuf;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use votype_core::paths::AppPaths;

#[cfg(target_os = "macos")]
fn set_macos_accessory_policy(app: &AppHandle, accessory: bool) {
    let policy = if accessory {
        tauri::ActivationPolicy::Accessory
    } else {
        tauri::ActivationPolicy::Regular
    };
    let _ = app.set_activation_policy(policy);
}

#[cfg(not(target_os = "macos"))]
fn set_macos_accessory_policy(_app: &AppHandle, _accessory: bool) {}

/// Creates or focuses the main workbench WebView on demand.
/// Toggles the main workbench window via global shortcut: focuses/opens if hidden or unfocused,
/// or closes (destroying WebView when configured) if already frontmost and focused.
pub fn toggle_main_workbench_window(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("main") {
            let visible = win.is_visible().unwrap_or(false);
            let focused = win.is_focused().unwrap_or(false);
            if visible && focused {
                let destroy = app_handle
                    .state::<DesktopAppState>()
                    .lifecycle
                    .close_destroys_webview();
                if destroy {
                    let _ = win.clear_all_browsing_data();
                    let _ = win.destroy();
                    set_macos_accessory_policy(&app_handle, true);
                } else {
                    let _ = win.hide();
                }
                return;
            }
        }
        let (front_pid, front_app) = pipeline::probe_active_app();
        app_handle
            .state::<DesktopAppState>()
            .remember_external_app(front_pid, front_app);
        #[cfg(target_os = "macos")]
        {
            let _ = votype_core::paste::macos::MacOsPasteBackend::activate_pid_now(
                std::process::id() as i32,
            );
        }
        let _ = open_or_focus_main_window(&app_handle, true);
    });
}

fn resolved_main_window_size(app: &AppHandle) -> (f64, f64) {
    let state = app.state::<DesktopAppState>();
    let (w, h) = state
        .settings
        .read()
        .ok()
        .map(|s| {
            (
                s.main_window_width.unwrap_or(1080.0),
                s.main_window_height.unwrap_or(720.0),
            )
        })
        .unwrap_or((1080.0, 720.0));
    let w = if w.is_finite() {
        w.clamp(840.0, 3200.0)
    } else {
        1080.0
    };
    let h = if h.is_finite() {
        h.clamp(580.0, 2200.0)
    } else {
        720.0
    };
    (w, h)
}

fn record_main_window_size_in_memory(app: &AppHandle, logical_w: f64, logical_h: f64) {
    if !logical_w.is_finite() || !logical_h.is_finite() || logical_w < 840.0 || logical_h < 580.0 {
        return;
    }
    let w = logical_w.round().clamp(840.0, 3200.0);
    let h = logical_h.round().clamp(580.0, 2200.0);
    let state = app.state::<DesktopAppState>();
    if let Ok(mut guard) = state.settings.write() {
        guard.main_window_width = Some(w);
        guard.main_window_height = Some(h);
    };
}

fn persist_main_window_size_if_dirty(app: &AppHandle) {
    let state = app.state::<DesktopAppState>();
    if let Ok(guard) = state.settings.read() {
        if guard.main_window_width.is_some() && guard.main_window_height.is_some() {
            let _ = guard.save_atomic(&state.paths.settings_path());
        }
    };
}

pub fn open_or_focus_main_window(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    if visible {
        let (front_pid, front_app) = pipeline::probe_active_app();
        app.state::<DesktopAppState>()
            .remember_external_app(front_pid, front_app);
    }
    if let Some(win) = app.get_webview_window("main") {
        if visible {
            set_macos_accessory_policy(app, false);
            let _ = win.show();
            let _ = win.set_focus();
        }
        return Ok(());
    }

    if visible {
        set_macos_accessory_policy(app, false);
    }

    let (init_w, init_h) = resolved_main_window_size(app);
    let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Votype")
        .inner_size(init_w, init_h)
        .min_inner_size(840.0, 580.0)
        .resizable(true)
        .visible(visible)
        .focused(visible)
        .build()?;

    let app_handle = app.clone();
    let state = app.state::<DesktopAppState>();
    state.lifecycle.mark_window_created();

    win.on_window_event(move |event| match event {
        WindowEvent::Resized(phys_size) => {
            if let Some(w) = app_handle.get_webview_window("main") {
                let scale = w.scale_factor().unwrap_or(1.0).max(0.5);
                let logical = phys_size.to_logical::<f64>(scale);
                record_main_window_size_in_memory(&app_handle, logical.width, logical.height);
            }
        }
        WindowEvent::Focused(false) => {
            persist_main_window_size_if_dirty(&app_handle);
            let app_probe = app_handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let (pid, name) = pipeline::probe_active_app();
                app_probe
                    .state::<DesktopAppState>()
                    .remember_external_app(pid, name);
            });
        }
        WindowEvent::CloseRequested { api, .. } => {
            if let Some(w) = app_handle.get_webview_window("main") {
                if let (Ok(phys), Ok(scale)) = (w.inner_size(), w.scale_factor()) {
                    let logical = phys.to_logical::<f64>(scale.max(0.5));
                    record_main_window_size_in_memory(&app_handle, logical.width, logical.height);
                }
            }
            persist_main_window_size_if_dirty(&app_handle);
            let st = app_handle.state::<DesktopAppState>();
            if st.lifecycle.close_destroys_webview() {
                api.prevent_close();
                if let Some(w) = app_handle.get_webview_window("main") {
                    let _ = w.clear_all_browsing_data();
                    let _ = w.destroy();
                }
                st.lifecycle.mark_window_destroyed();
                st.db.shrink_memory();
                if st.lifecycle.should_switch_to_accessory() {
                    set_macos_accessory_policy(&app_handle, true);
                }
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(400));
                    reclaim_freed_memory();
                });
            }
        }
        _ => {}
    });

    Ok(())
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .try_init()
        .ok();

    let args: Vec<String> = std::env::args().collect();
    let verify_destroy = args.iter().any(|a| a == "--verify-webview-destroy");
    let start_hidden_arg = args.iter().any(|a| a == "--start-hidden");
    let custom_data_dir = args
        .windows(2)
        .find(|w| w[0] == "--data-dir")
        .map(|w| PathBuf::from(&w[1]));

    let paths = match custom_data_dir {
        Some(dir) => AppPaths::new(dir, None),
        None => AppPaths::system_default(),
    };

    let app_state =
        DesktopAppState::init(paths, verify_destroy).expect("failed to initialize Votype state");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_state,
            commands::update_settings,
            commands::get_shortcut_status,
            commands::set_shortcut_recording_mode,
            commands::get_gateway_status,
            commands::toggle_dictation,
            commands::trigger_screen_assistant,
            commands::paste_last_dictation,
            commands::quick_insert_text_to_previous_app,
            commands::list_audio_input_devices,
            commands::get_permission_status,
            commands::request_macos_permission,
            commands::open_macos_privacy_settings,
            commands::download_model,
            commands::upsert_provider,
            commands::delete_provider,
            commands::test_provider,
            commands::update_local_api_key,
            commands::get_popup_edit_state,
            commands::open_popup_edit_manual,
            commands::popup_apply_rewrite_instruction,
            commands::popup_toggle_voice_instruction,
            commands::popup_confirm_insert,
            commands::popup_cancel_edit,
            commands::popup_resize_window,
            commands::list_history,
            commands::list_hotwords,
            commands::list_daily_vocab,
            commands::get_learning_overview,
            commands::confirm_profile,
            commands::submit_learning_feedback,
            commands::preview_redaction_and_screen_vocab,
            commands::open_review_session,
            commands::apply_review_voice_rewrite,
            commands::run_legacy_import,
            commands::destroy_main_webview,
            commands_v2::pick_audio_file_dialog,
            commands_v2::import_and_transcribe_audio_file,
            commands_v2::read_history_audio_data_url,
            commands_v2::update_history_text,
            commands_v2::repolish_history_entry,
            commands_v2::retranscribe_history_entry,
            commands_v2::retry_last_recording,
            commands_v2::toggle_history_saved,
            commands_v2::delete_history_entry,
            commands_v2::check_app_update,
            commands_v2::get_remote_record_status,
            commands_v2::get_hardware_recommendation,
            commands_v2::upsert_custom_model,
            commands_v2::delete_custom_model,
            commands_v2::get_summary_snapshot,
            commands_v2::generate_summary,
            commands_v2::merge_task_clusters,
            commands_v2::delete_task_cluster,
            commands_v2::list_installed_macos_apps,
            commands_v2::get_app_icons,
            commands_v2::get_keyboard_layout_info,
            commands_v2::get_pending_recovery,
            commands_v2::retry_recovery_insert,
            commands_v2::dismiss_pending_recovery,
            commands_v2::get_force_local_once,
            commands_v2::set_force_local_once,
            commands_v2::upsert_per_app_rule,
            commands_v2::delete_per_app_rule,
            commands_v2::get_usage_analytics,
            commands_v2::start_mic_monitor,
            commands_v2::stop_mic_monitor,
            commands_v2::fetch_macos_contact_names,
            commands_v2::batch_upsert_hotwords,
        ])
        .setup(move |app| {
            let handle = app.handle();

            // Always start hidden/accessory in headless verification mode so ZERO windows or Dock icons pop up.
            if verify_destroy {
                set_macos_accessory_policy(handle, true);
            }

            // Build persistent system tray icon & live-checked quick-toggle menu (zero WebView overhead)
            let initial_settings = handle
                .state::<DesktopAppState>()
                .settings
                .read()
                .map(|g| g.clone())
                .unwrap_or_default();
            let init_lang = initial_settings
                .quick_translate_target_lang
                .trim()
                .to_ascii_lowercase();

            let open_item =
                MenuItem::with_id(handle, "open_workbench", "打开工作台", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(handle)?;
            let toggle_polish_item = CheckMenuItem::with_id(
                handle,
                "toggle_polish",
                "启用智能润色",
                true,
                initial_settings.polish_enabled,
                None::<&str>,
            )?;
            let qt_off = CheckMenuItem::with_id(
                handle,
                "quick_trans_off",
                "关闭（默认润色）",
                true,
                init_lang.is_empty() || init_lang == "off",
                None::<&str>,
            )?;
            let qt_en = CheckMenuItem::with_id(
                handle,
                "quick_trans_en",
                "英文（English）",
                true,
                init_lang == "en",
                None::<&str>,
            )?;
            let qt_ja = CheckMenuItem::with_id(
                handle,
                "quick_trans_ja",
                "日文（日本語）",
                true,
                init_lang == "ja",
                None::<&str>,
            )?;
            let qt_ko = CheckMenuItem::with_id(
                handle,
                "quick_trans_ko",
                "韩文（한국어）",
                true,
                init_lang == "ko",
                None::<&str>,
            )?;
            let qt_zh = CheckMenuItem::with_id(
                handle,
                "quick_trans_zh",
                "中文（简体）",
                true,
                init_lang == "zh",
                None::<&str>,
            )?;
            let quick_trans_menu = Submenu::with_items(
                handle,
                "快捷语音翻译",
                true,
                &[&qt_off, &qt_en, &qt_ja, &qt_ko, &qt_zh],
            )?;
            if let Ok(mut slot) = handle.state::<DesktopAppState>().tray_controls.lock() {
                *slot = Some(state::TrayMenuControls {
                    polish: toggle_polish_item.clone(),
                    qt_off,
                    qt_en,
                    qt_ja,
                    qt_ko,
                    qt_zh,
                });
            }
            let sep2 = PredefinedMenuItem::separator(handle)?;
            let quit_item =
                MenuItem::with_id(handle, "quit_votype", "退出 Votype", true, None::<&str>)?;
            let menu = Menu::with_items(
                handle,
                &[
                    &open_item,
                    &sep1,
                    &toggle_polish_item,
                    &quick_trans_menu,
                    &sep2,
                    &quit_item,
                ],
            )?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Votype")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open_workbench" => {
                        let _ = open_or_focus_main_window(app, true);
                    }
                    "toggle_polish" => {
                        let state = app.state::<DesktopAppState>();
                        let (notice, snapshot) = if let Ok(mut guard) = state.settings.write() {
                            guard.polish_enabled = !guard.polish_enabled;
                            let _ = guard.save_atomic(&state.paths.settings_path());
                            let _ = app.emit("settings-changed", guard.redacted_for_ui());
                            let msg = if guard.polish_enabled {
                                "已开启智能润色".to_string()
                            } else {
                                "已暂停智能润色（直出原文）".to_string()
                            };
                            (msg, Some(guard.clone()))
                        } else {
                            (String::new(), None)
                        };
                        if let Some(s) = snapshot {
                            state.sync_tray_menu_state(&s);
                        }
                        pipeline::flash_learned_notice(app, notice);
                    }
                    id if id.starts_with("quick_trans_") => {
                        let lang = id.trim_start_matches("quick_trans_");
                        let label = match lang {
                            "en" => "快捷语音翻译：英文",
                            "ja" => "快捷语音翻译：日文",
                            "ko" => "快捷语音翻译：韩文",
                            "zh" => "快捷语音翻译：中文",
                            _ => "快捷语音翻译：已关闭",
                        };
                        let state = app.state::<DesktopAppState>();
                        let snapshot = if let Ok(mut guard) = state.settings.write() {
                            guard.quick_translate_target_lang = lang.to_string();
                            let _ = guard.save_atomic(&state.paths.settings_path());
                            let _ = app.emit("settings-changed", guard.redacted_for_ui());
                            Some(guard.clone())
                        } else {
                            None
                        };
                        if let Some(s) = snapshot {
                            state.sync_tray_menu_state(&s);
                        }
                        pipeline::flash_learned_notice(app, label.to_string());
                    }
                    "quit_votype" => {
                        app.state::<DesktopAppState>()
                            .lifecycle
                            .request_explicit_quit();
                        app.exit(0);
                    }
                    _ => {}
                });
            #[cfg(target_os = "macos")]
            {
                if let Ok(tray_img) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
                {
                    tray_builder = tray_builder.icon_templated(tray_img);
                } else if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            if !verify_destroy {
                let settings_snapshot = handle
                    .state::<DesktopAppState>()
                    .settings
                    .read()
                    .map(|g| g.clone())
                    .ok();
                if let Some(s) = settings_snapshot {
                    let _ = hotkey::sync_global_shortcuts(handle, &s);
                    let _ = handle.state::<DesktopAppState>().remote_record.sync(
                        handle.clone(),
                        s.remote_record_enabled,
                        s.remote_record_port,
                    );
                    if let Ok(reg) = handle.state::<DesktopAppState>().registry.read() {
                        let _ = handle
                            .state::<DesktopAppState>()
                            .gateway
                            .sync(&s.openai_api, reg.clone());
                    }
                    // Background pruning of expired recordings inside the v2 data dir
                    let db_prune = handle.state::<DesktopAppState>().db.clone();
                    let next_rec_dir = handle.state::<DesktopAppState>().paths.recordings_dir();
                    let limit = s.history_limit;
                    let ret_days = s.recording_retention_days;
                    std::thread::spawn(move || {
                        let now = chrono::Utc::now().timestamp();
                        if let Ok((_, expired)) = db_prune
                            .prune_history_and_collect_expired_recordings(limit, ret_days, now)
                        {
                            for fname in expired {
                                let p = next_rec_dir.join(&fname);
                                if p.is_file() {
                                    let _ = std::fs::remove_file(p);
                                }
                            }
                        }
                    });
                }
                #[cfg(target_os = "macos")]
                {
                    let lifecycle_for_overlay =
                        std::sync::Arc::clone(&handle.state::<DesktopAppState>().lifecycle);
                    overlay_macos::register_interaction_listener(std::sync::Arc::new(
                        move |evt: overlay_macos::OverlayInteractionEvent| match evt {
                            overlay_macos::OverlayInteractionEvent::PointerDown => {
                                lifecycle_for_overlay.mark_overlay_interaction_started(
                                    lifecycle::DEFAULT_REOPEN_SUPPRESS_DURATION,
                                );
                            }
                            overlay_macos::OverlayInteractionEvent::DragMoved => {
                                lifecycle_for_overlay.suppress_reopen_for(
                                    lifecycle::DEFAULT_REOPEN_SUPPRESS_DURATION,
                                );
                            }
                            overlay_macos::OverlayInteractionEvent::PointerUp => {
                                lifecycle_for_overlay.mark_overlay_interaction_ended(
                                    lifecycle::DEFAULT_REOPEN_SUPPRESS_DURATION,
                                );
                            }
                        },
                    ));

                    let app_for_overlay = handle.clone();
                    handle
                        .state::<DesktopAppState>()
                        .dictation
                        .set_overlay_action_handler(std::sync::Arc::new(
                            move |evt: overlay_macos::OverlayActionEvent| {
                                let st = app_for_overlay.state::<DesktopAppState>();
                                match evt {
                                    overlay_macos::OverlayActionEvent::CapsuleFinishRecording => {
                                        pipeline::trigger_stop(app_for_overlay.clone());
                                    }
                                    overlay_macos::OverlayActionEvent::CapsuleSkipPolish => {
                                        st.dictation.request_skip_polish();
                                    }
                                    overlay_macos::OverlayActionEvent::CapsuleCancel => {
                                        pipeline::cancel_active_and_notify(&app_for_overlay);
                                    }
                                    overlay_macos::OverlayActionEvent::OrbToggleRecord => {
                                        st.dictation.pin_capsule_at_orb();
                                        st.dictation.hide_orb();
                                        pipeline::trigger_toggle(app_for_overlay.clone());
                                    }
                                    overlay_macos::OverlayActionEvent::OrbSelectionRewrite => {
                                        st.dictation.pin_capsule_at_orb();
                                        st.dictation.hide_orb();
                                        pipeline::trigger_toggle_with_intent(
                                            app_for_overlay.clone(),
                                            pipeline::CaptureIntent::SelectionRewrite,
                                        );
                                    }
                                    overlay_macos::OverlayActionEvent::OrbDismiss => {
                                        st.dictation.hide_orb();
                                        if !st.dictation.has_active_session_or_overlay() {
                                            hotkey::disarm_escape_cancel_shortcut(&app_for_overlay);
                                        }
                                    }
                                    overlay_macos::OverlayActionEvent::AssistantClose => {
                                        st.dictation.hide_assistant();
                                        if !st.dictation.has_active_session_or_overlay() {
                                            hotkey::disarm_escape_cancel_shortcut(&app_for_overlay);
                                        }
                                    }
                                    overlay_macos::OverlayActionEvent::AssistantCopy => {
                                        st.dictation.hide_assistant();
                                        if !st.dictation.has_active_session_or_overlay() {
                                            hotkey::disarm_escape_cancel_shortcut(&app_for_overlay);
                                        }
                                        if let Ok(g) = st.last_assistant_answer.lock() {
                                            if let Some((_, ref ans)) = *g {
                                                let _ = pipeline::deliver_output_text(0, 0, ans);
                                            }
                                        }
                                    }
                                    overlay_macos::OverlayActionEvent::AssistantInsert => {
                                        st.dictation.hide_assistant();
                                        if !st.dictation.has_active_session_or_overlay() {
                                            hotkey::disarm_escape_cancel_shortcut(&app_for_overlay);
                                        }
                                        if let Ok(g) = st.last_assistant_answer.lock() {
                                            if let Some((pid, ref ans)) = *g {
                                                let self_pid = std::process::id() as i32;
                                                let ans_owned = ans.clone();
                                                std::thread::spawn(move || {
                                                    let _ = pipeline::reactivate_origin_app(
                                                        pid, self_pid,
                                                    );
                                                    let _ = pipeline::deliver_output_text(
                                                        pid, self_pid, &ans_owned,
                                                    );
                                                });
                                            }
                                        }
                                    }
                                }
                            },
                        ));
                }
                gestures_mac::spawn_global_gesture_monitor(
                    handle.clone(),
                    std::sync::Arc::clone(&handle.state::<DesktopAppState>().gesture_config),
                );
                pipeline::prewarm_active_asr(handle.clone());
            }

            if verify_destroy {
                // Silent offscreen WebView create -> destroy -> memory verification workflow
                let rss_before_webview = current_process_rss_mib();
                let fp_before_webview = current_process_phys_footprint_mib();
                open_or_focus_main_window(handle, false)?;
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(900));
                    let rss_with_webview = current_process_rss_mib();
                    let fp_with_webview = current_process_phys_footprint_mib();
                    let h_destroy = h.clone();
                    let _ = h.run_on_main_thread(move || {
                        if let Some(w) = h_destroy.get_webview_window("main") {
                            let _ = w.clear_all_browsing_data();
                            let _ = w.destroy();
                        }
                        let st = h_destroy.state::<DesktopAppState>();
                        st.lifecycle.mark_window_destroyed();
                        st.db.shrink_memory();
                        set_macos_accessory_policy(&h_destroy, true);
                    });
                    std::thread::sleep(Duration::from_millis(600));
                    reclaim_freed_memory();
                    std::thread::sleep(Duration::from_millis(1200));
                    reclaim_freed_memory();
                    let rss_after_destroy = current_process_rss_mib();
                    let fp_after_destroy = current_process_phys_footprint_mib();
                    let webview_still_exists = h.get_webview_window("main").is_some();
                    // macOS Activity Monitor measures `phys_footprint` (dirty + compressed private memory);
                    // also verify total RSS stays lean after WebView teardown.
                    let passed = !webview_still_exists && fp_after_destroy < 100.0;
                    println!(
                        "{}",
                        serde_json::json!({
                            "verify": "webview-destroy",
                            "webviewDestroyed": !webview_still_exists,
                            "physFootprintBeforeWebviewMiB": fp_before_webview,
                            "physFootprintWithWebviewMiB": fp_with_webview,
                            "physFootprintAfterDestroyMiB": fp_after_destroy,
                            "rssBeforeWebviewMiB": rss_before_webview,
                            "rssWithHiddenWebviewMiB": rss_with_webview,
                            "rssAfterDestroyMiB": rss_after_destroy,
                            "thresholdMiB": 100.0,
                            "passed": passed
                        })
                    );
                    h.state::<DesktopAppState>()
                        .lifecycle
                        .request_explicit_quit();
                    h.exit(if passed { 0 } else { 2 });
                });
            } else {
                let start_hidden = start_hidden_arg
                    || handle
                        .state::<DesktopAppState>()
                        .settings
                        .read()
                        .map(|s| s.start_hidden)
                        .unwrap_or(false);
                if start_hidden {
                    set_macos_accessory_policy(handle, true);
                } else {
                    open_or_focus_main_window(handle, true)?;
                }
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error building Votype Tauri application");

    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            persist_main_window_size_if_dirty(app_handle);
            let st = app_handle.state::<DesktopAppState>();
            if st.lifecycle.should_prevent_exit() {
                api.prevent_exit();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let st = app_handle.state::<DesktopAppState>();
            let (mouse_pos, dock_rect) = overlay_macos::query_mouse_and_dock_rect();
            let overlay_frames: Vec<lifecycle::ScreenRect> = overlay_macos::active_overlay_frames()
                .into_iter()
                .map(|(x, y, w, h)| lifecycle::ScreenRect::new(x, y, w, h))
                .collect();
            let mouse_pt = mouse_pos.map(|(x, y)| lifecycle::ScreenPoint::new(x, y));
            let dock = dock_rect.map(|(x, y, w, h)| lifecycle::ScreenRect::new(x, y, w, h));
            if st
                .lifecycle
                .should_suppress_reopen(mouse_pt, &overlay_frames, dock)
            {
                tracing::debug!(
                    ?mouse_pt,
                    overlay_count = overlay_frames.len(),
                    ?dock,
                    "suppressed spurious macOS Reopen during/after native overlay interaction"
                );
            } else {
                let _ = open_or_focus_main_window(app_handle, true);
            }
        }
        _ => {}
    });
}
