use crate::context_engine;
use crate::gateway::GatewayStatus;
use crate::hotkey::{sync_global_shortcuts, ShortcutStatus};
use crate::lifecycle::current_process_phys_footprint_mib;
use crate::permissions::{self, PermissionStatus};
use crate::pipeline::{self, CaptureIntent};
use crate::popup_rewrite::{close_and_destroy_rewrite_popup, open_rewrite_popup, PopupEditPayload};
use crate::state::DesktopAppState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use votype_core::db::history::HistoryEntry;
use votype_core::db::hotwords::{DailyVocabRecord, HotwordRecord};
use votype_core::db::learning::{LearningRule, PreferenceProfile};
use votype_core::downloader::{download_with_resume, DownloadSpec};
use votype_core::learning::{
    build_prompt_preference_context, confirm_preference_profile, record_profile_feedback,
    record_rule_feedback,
};
use votype_core::legacy_import::{import_from_legacy, LegacyImportReport};
use votype_core::redact::redact_sensitive_text;
use votype_core::registry::ResolvedModelEntry;
use votype_core::rewrite::ReviewSession;
use votype_core::screen_vocab::{extract_screen_hotwords, ScreenVocabInput, ScreenVocabResult};
use votype_core::settings::{AppSettings, KeyEntry, ProviderConfig};
use votype_core::sidecar::online_llm::{test_provider_connection, ProviderTestOutcome};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapState {
    pub version: String,
    pub settings: AppSettings,
    pub models: Vec<ResolvedModelEntry>,
    pub history_count: i64,
    pub hotwords_count: i64,
    pub daily_vocab_count: i64,
    pub legacy_available: bool,
    pub data_dir: String,
    pub rss_mib: f64,
    pub shortcut_status: ShortcutStatus,
    pub dictation_phase: String,
    pub permissions: PermissionStatus,
    pub gateway_status: GatewayStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningOverview {
    pub rules: Vec<LearningRule>,
    pub profiles: Vec<PreferenceProfile>,
    pub sample_count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactVocabPreview {
    pub redacted_text: String,
    pub screen_vocab: ScreenVocabResult,
    pub preference_context: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadEvent {
    pub model_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f64,
    pub resumed: bool,
    pub status: String,
    pub message: Option<String>,
}

#[tauri::command]
pub fn get_bootstrap_state(state: State<'_, DesktopAppState>) -> Result<BootstrapState, String> {
    let settings = state
        .settings
        .read()
        .map_err(|e| e.to_string())?
        .redacted_for_ui();
    let models = state
        .registry
        .read()
        .map_err(|e| e.to_string())?
        .resolve_all(&state.paths);
    let shortcut_status = state
        .shortcut_status
        .read()
        .map_err(|e| e.to_string())?
        .clone();
    Ok(BootstrapState {
        version: votype_core::version().to_string(),
        settings,
        models,
        history_count: state.db.count_history().map_err(|e| e.to_string())?,
        hotwords_count: state.db.count_hotwords().map_err(|e| e.to_string())?,
        daily_vocab_count: state
            .db
            .count_daily_vocabulary()
            .map_err(|e| e.to_string())?,
        legacy_available: state.paths.legacy_history_db().is_some(),
        data_dir: state.paths.data_dir.display().to_string(),
        rss_mib: current_process_phys_footprint_mib(),
        shortcut_status,
        dictation_phase: state.dictation.current_phase_label().to_string(),
        permissions: permissions::check_permissions(),
        gateway_status: state.gateway.current_status(),
    })
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    patch: AppSettings,
) -> Result<AppSettings, String> {
    let mut guard = state.settings.write().map_err(|e| e.to_string())?;
    let preserved_keys = guard.api_keys.clone();
    let preserved_local_key = guard.openai_api.access_key.clone();
    let preserved_win_w = guard.main_window_width;
    let preserved_win_h = guard.main_window_height;
    *guard = patch;
    guard.api_keys = preserved_keys;
    guard.main_window_width = preserved_win_w;
    guard.main_window_height = preserved_win_h;
    if guard.openai_api.access_key == "***configured***" {
        guard.openai_api.access_key = preserved_local_key;
    }
    state
        .lifecycle
        .set_close_destroys_webview(guard.close_destroys_webview);
    guard
        .save_atomic(&state.paths.settings_path())
        .map_err(|e| e.to_string())?;
    let cloned = guard.clone();
    drop(guard);

    state.refresh_registry();
    if let Ok(mut gc) = state.gesture_config.write() {
        gc.mouse_shake_enabled = cloned.mouse_shake_orb_enabled;
        gc.mouse_shake_sensitivity = cloned.mouse_shake_sensitivity;
        gc.ibeam_rapid_click_enabled = cloned.ibeam_rapid_click_enabled;
        gc.ibeam_rapid_click_count = cloned.ibeam_rapid_click_count;
    }
    state
        .dictation
        .sync_preroll(cloned.preroll_enabled, cloned.preferred_mic_device.clone());
    state.dictation.sync_capsule_appearance(
        &cloned.capsule_effect,
        &cloned.capsule_theme,
        &cloned.capsule_anchor,
    );
    state.sync_tray_menu_state(&cloned);
    let _ = sync_global_shortcuts(&app, &cloned);
    let _ =
        votype_core::autostart::sync_macos_autostart(cloned.autostart_enabled, cloned.start_hidden);
    let _ = state
        .remote_record
        .sync(app, cloned.remote_record_enabled, cloned.remote_record_port);
    if let Ok(reg) = state.registry.read() {
        let _ = state.gateway.sync(&cloned.openai_api, reg.clone());
    }
    Ok(cloned.redacted_for_ui())
}

#[tauri::command]
pub fn get_shortcut_status(state: State<'_, DesktopAppState>) -> Result<ShortcutStatus, String> {
    Ok(state
        .shortcut_status
        .read()
        .map_err(|e| e.to_string())?
        .clone())
}

#[tauri::command]
pub fn set_shortcut_recording_mode(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    active: bool,
) -> Result<(), String> {
    if let Ok(mut gc) = state.gesture_config.write() {
        gc.recording_shortcut = active;
    }
    if active {
        // Suspend registered global shortcuts while recording so existing bindings
        // (e.g. Option+Command+V / Control+Shift+V) never intercept key capture.
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let _ = app.global_shortcut().unregister_all();
    } else if let Ok(settings) = state.settings.read().map(|g| g.clone()) {
        let _ = sync_global_shortcuts(&app, &settings);
    }
    Ok(())
}

#[tauri::command]
pub fn get_gateway_status(state: State<'_, DesktopAppState>) -> GatewayStatus {
    state.gateway.current_status()
}

#[tauri::command]
pub fn toggle_dictation(app: AppHandle) -> Result<(), String> {
    pipeline::trigger_toggle(app);
    Ok(())
}

#[tauri::command]
pub fn trigger_screen_assistant(app: AppHandle) -> Result<(), String> {
    pipeline::trigger_toggle_with_intent(app, CaptureIntent::ScreenAssistant);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickInsertOutcome {
    pub pasted: bool,
    pub target_app: Option<String>,
    pub fallback_copied: bool,
}

#[tauri::command]
pub fn paste_last_dictation(app: AppHandle) -> bool {
    pipeline::paste_last_result(app)
}

/// Quickly switches back to the previously active external desktop application (the app active
/// immediately before switching into Votype) and safely inserts `text` at its cursor.
#[tauri::command]
pub async fn quick_insert_text_to_previous_app(
    app: AppHandle,
    text: String,
) -> Result<QuickInsertOutcome, String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Ok(QuickInsertOutcome {
            pasted: false,
            target_app: None,
            fallback_copied: false,
        });
    }

    let app_for_worker = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app_for_worker.state::<DesktopAppState>();
        let self_pid = std::process::id() as i32;

        #[cfg(target_os = "macos")]
        let target: Option<(i32, String)> = {
            use votype_core::paste::macos::MacOsPasteBackend;
            MacOsPasteBackend::find_previous_regular_app(self_pid).or_else(|| {
                let cached = state.last_external_app.lock().ok().and_then(|g| g.clone());
                cached.and_then(|(pid, _)| {
                    if pid != self_pid {
                        MacOsPasteBackend::is_regular_app_running(pid).map(|name| (pid, name))
                    } else {
                        None
                    }
                })
            })
        };
        #[cfg(not(target_os = "macos"))]
        let target: Option<(i32, String)> =
            state.last_external_app.lock().ok().and_then(|g| g.clone());

        let Some((target_pid, target_app)) = target else {
            #[cfg(target_os = "macos")]
            let copied = {
                use votype_core::paste::PasteBackend;
                votype_core::paste::macos::MacOsPasteBackend
                    .write_plain_text(&trimmed)
                    .is_ok()
            };
            #[cfg(not(target_os = "macos"))]
            let copied = false;
            return QuickInsertOutcome {
                pasted: false,
                target_app: None,
                fallback_copied: copied,
            };
        };

        state.remember_external_app(target_pid, target_app.clone());

        #[cfg(target_os = "macos")]
        {
            // Yield focus cooperatively while Votype is frontmost.
            let _ = votype_core::paste::macos::MacOsPasteBackend::activate_pid_now(target_pid);
        }
        let activated = pipeline::reactivate_origin_app(target_pid, self_pid);
        let pasted = if activated {
            pipeline::deliver_output_text_with_settings(
                &state,
                target_pid,
                self_pid,
                &target_app,
                &trimmed,
            )
        } else {
            false
        };

        if !pasted {
            #[cfg(target_os = "macos")]
            {
                use votype_core::paste::PasteBackend;
                let _ = votype_core::paste::macos::MacOsPasteBackend.write_plain_text(&trimmed);
            }
        }

        QuickInsertOutcome {
            pasted,
            target_app: Some(target_app),
            fallback_copied: !pasted,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_audio_input_devices() -> Vec<String> {
    votype_core::audio::recorder::list_input_devices()
}

#[tauri::command]
pub fn get_permission_status() -> PermissionStatus {
    permissions::check_permissions()
}

#[tauri::command]
pub fn request_macos_permission(kind: String) -> PermissionStatus {
    permissions::request_permission(&kind)
}

#[tauri::command]
pub fn open_macos_privacy_settings(pane: String) -> Result<(), String> {
    permissions::open_privacy_pane(&pane);
    Ok(())
}

// === Built-in Resumable Model Downloader ===

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    model_id: String,
    prefer_mirror: Option<String>,
) -> Result<String, String> {
    let desc = state
        .registry
        .read()
        .map_err(|e| e.to_string())?
        .get(&model_id)
        .cloned()
        .ok_or_else(|| format!("未找到模型：{model_id}"))?;
    let artifact = desc
        .artifact
        .ok_or_else(|| "该模型无需本地下载".to_string())?;
    if artifact.urls.is_empty() {
        return Err("该模型未配置公开下载地址，可放置到模型目录中自动识别".into());
    }

    let mut urls = artifact.urls.clone();
    if let Some(mirror) = prefer_mirror.as_deref() {
        if mirror == "china" {
            urls.sort_by_key(|u| {
                if u.contains("modelscope.cn") || u.contains("blob.handy.computer") {
                    0
                } else {
                    1
                }
            });
        } else if mirror == "global" {
            urls.sort_by_key(|u| if u.contains("huggingface.co") { 0 } else { 1 });
        }
    }

    let destination = state.paths.models_dir().join(&artifact.file_name);
    let spec = DownloadSpec {
        urls,
        destination: destination.clone(),
        expected_sha256: artifact.sha256.clone(),
    };

    let _ = app.emit(
        "model-download-progress",
        ModelDownloadEvent {
            model_id: model_id.clone(),
            downloaded_bytes: 0,
            total_bytes: Some(artifact.size_bytes),
            percent: 0.0,
            resumed: false,
            status: "downloading".into(),
            message: Some("开始连接镜像源（支持断点续传与 SHA256 校验）…".into()),
        },
    );

    let app_prog = app.clone();
    let mid_prog = model_id.clone();
    let fallback_total = artifact.size_bytes;
    let last_emit = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));

    let res = download_with_resume(&spec, move |p| {
        let total = p.total_bytes.unwrap_or(fallback_total).max(1);
        let pct = ((p.downloaded_bytes as f64 / total as f64) * 100.0).min(99.9);
        let bucket = (pct * 2.0) as u64;
        if last_emit.swap(bucket, std::sync::atomic::Ordering::Relaxed) != bucket {
            let _ = app_prog.emit(
                "model-download-progress",
                ModelDownloadEvent {
                    model_id: mid_prog.clone(),
                    downloaded_bytes: p.downloaded_bytes,
                    total_bytes: Some(total),
                    percent: pct,
                    resumed: p.resumed,
                    status: "downloading".into(),
                    message: None,
                },
            );
        }
    })
    .await;

    match res {
        Ok(done) => {
            let _ = app.emit(
                "model-download-progress",
                ModelDownloadEvent {
                    model_id,
                    downloaded_bytes: done.bytes,
                    total_bytes: Some(done.bytes),
                    percent: 100.0,
                    resumed: done.resumed,
                    status: "completed".into(),
                    message: Some("下载并校验通过".into()),
                },
            );
            Ok(done.path.display().to_string())
        }
        Err(err) => {
            let msg = err.to_string();
            let _ = app.emit(
                "model-download-progress",
                ModelDownloadEvent {
                    model_id,
                    downloaded_bytes: 0,
                    total_bytes: Some(artifact.size_bytes),
                    percent: 0.0,
                    resumed: false,
                    status: "error".into(),
                    message: Some(msg.clone()),
                },
            );
            Err(msg)
        }
    }
}

// === Provider & API Key CRUD + Connectivity Test ===

#[tauri::command]
pub fn upsert_provider(
    state: State<'_, DesktopAppState>,
    provider: ProviderConfig,
    api_key: Option<String>,
) -> Result<AppSettings, String> {
    state.mutate_settings(true, |s| {
        if let Some(existing) = s.providers.iter_mut().find(|p| p.id == provider.id) {
            *existing = provider.clone();
        } else {
            s.providers.push(provider.clone());
        }
        if let Some(raw_key) = api_key {
            let trimmed = raw_key.trim().to_string();
            if !trimmed.is_empty() && trimmed != "***configured***" {
                s.api_keys.0.insert(
                    provider.id,
                    vec![KeyEntry {
                        key: trimmed,
                        enabled: true,
                        label: Some("default".into()),
                    }],
                );
            }
        }
    })
}

#[tauri::command]
pub fn delete_provider(
    state: State<'_, DesktopAppState>,
    provider_id: String,
) -> Result<AppSettings, String> {
    state.mutate_settings(true, |s| {
        s.providers.retain(|p| p.id != provider_id);
        s.api_keys.0.remove(&provider_id);
    })
}

#[tauri::command]
pub async fn test_provider(
    state: State<'_, DesktopAppState>,
    provider_id: String,
    override_key: Option<String>,
) -> Result<ProviderTestOutcome, String> {
    let (provider, key) = {
        let guard = state.settings.read().map_err(|e| e.to_string())?;
        let prov = guard
            .providers
            .iter()
            .find(|p| p.id == provider_id)
            .cloned()
            .ok_or_else(|| format!("未找到服务商：{provider_id}"))?;
        let resolved_key = override_key
            .filter(|k| !k.trim().is_empty() && k.trim() != "***configured***")
            .or_else(|| guard.api_keys.active_key(&provider_id).map(String::from))
            .unwrap_or_default();
        (prov, resolved_key)
    };
    test_provider_connection(&provider, &key)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_local_api_key(
    state: State<'_, DesktopAppState>,
    access_key: String,
) -> Result<GatewayStatus, String> {
    let mut guard = state.settings.write().map_err(|e| e.to_string())?;
    guard.openai_api.access_key = access_key.trim().to_string();
    guard
        .save_atomic(&state.paths.settings_path())
        .map_err(|e| e.to_string())?;
    let api_cfg = guard.openai_api.clone();
    drop(guard);
    let reg = state.registry.read().map_err(|e| e.to_string())?.clone();
    Ok(state.gateway.sync(&api_cfg, reg))
}

// === Standalone Edit & Voice Secondary Rewrite Popup ("弹窗编辑模式") ===

#[tauri::command]
pub fn get_popup_edit_state(
    state: State<'_, DesktopAppState>,
) -> Result<Option<PopupEditPayload>, String> {
    Ok(state.popup_edit.lock().map_err(|e| e.to_string())?.clone())
}

#[tauri::command]
pub fn open_popup_edit_manual(
    app: AppHandle,
    source_text: String,
    polished_text: String,
    origin_app: Option<String>,
) -> Result<(), String> {
    let (pid, app_name) = pipeline::probe_active_app();
    let payload = PopupEditPayload::new(
        chrono::Utc::now().timestamp_millis() as u64,
        None,
        pid,
        origin_app.unwrap_or(app_name),
        source_text,
        polished_text,
    );
    open_rewrite_popup(&app, payload).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn popup_apply_rewrite_instruction(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    instruction: String,
    current_text: String,
) -> Result<PopupEditPayload, String> {
    let active_llm_id = state
        .settings
        .read()
        .map(|s| s.active_llm_model_id.clone())
        .unwrap_or_default();
    let origin_app = state
        .popup_edit
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.origin_app.clone()))
        .unwrap_or_else(|| "general".into());
    let revised = pipeline::run_selection_rewrite_llm(
        &state,
        &active_llm_id,
        &origin_app,
        &current_text,
        &instruction,
    )
    .await?;

    let updated = {
        let mut guard = state.popup_edit.lock().map_err(|e| e.to_string())?;
        let payload = guard
            .as_mut()
            .ok_or_else(|| "当前没有活跃的编辑弹窗会话".to_string())?;
        payload.active_text = current_text;
        payload.apply_revision(instruction, revised);
        payload.clone()
    };
    let _ = app.emit("popup-edit-update", updated.clone());
    Ok(updated)
}

#[tauri::command]
pub async fn popup_toggle_voice_instruction(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    stop: bool,
    current_text: String,
) -> Result<PopupEditPayload, String> {
    if !stop {
        let _ = pipeline::capture_and_transcribe_popup_instruction(&app, false).await?;
        let updated = {
            let mut guard = state.popup_edit.lock().map_err(|e| e.to_string())?;
            let payload = guard
                .as_mut()
                .ok_or_else(|| "当前没有活跃的编辑弹窗会话".to_string())?;
            payload.voice_recording = true;
            payload.active_text = current_text;
            payload.clone()
        };
        return Ok(updated);
    }

    let spoken_instruction = pipeline::capture_and_transcribe_popup_instruction(&app, true)
        .await?
        .unwrap_or_default();

    if spoken_instruction.trim().is_empty() {
        let mut guard = state.popup_edit.lock().map_err(|e| e.to_string())?;
        let payload = guard
            .as_mut()
            .ok_or_else(|| "当前没有活跃的编辑弹窗会话".to_string())?;
        payload.voice_recording = false;
        return Ok(payload.clone());
    }

    let active_llm_id = state
        .settings
        .read()
        .map(|s| s.active_llm_model_id.clone())
        .unwrap_or_default();
    let origin_app = state
        .popup_edit
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.origin_app.clone()))
        .unwrap_or_else(|| "general".into());
    let revised = pipeline::run_selection_rewrite_llm(
        &state,
        &active_llm_id,
        &origin_app,
        &current_text,
        &spoken_instruction,
    )
    .await?;

    let updated = {
        let mut guard = state.popup_edit.lock().map_err(|e| e.to_string())?;
        let payload = guard
            .as_mut()
            .ok_or_else(|| "当前没有活跃的编辑弹窗会话".to_string())?;
        payload.voice_recording = false;
        payload.active_text = current_text;
        payload.apply_revision(spoken_instruction, revised);
        payload.clone()
    };
    let _ = app.emit("popup-edit-update", updated.clone());
    Ok(updated)
}

#[tauri::command]
pub async fn popup_confirm_insert(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    final_text: String,
) -> Result<bool, String> {
    let payload = state.popup_edit.lock().map_err(|e| e.to_string())?.take();

    if let Some(ref p) = payload {
        // Deterministic learning from manual/voice popup edits!
        let learn_on = state
            .settings
            .read()
            .map(|s| s.learning_profiles_enabled)
            .unwrap_or(true);
        if learn_on && p.polished_text.trim() != final_text.trim() {
            if let Some(notice) = context_engine::learn_from_user_edit(
                &state.db,
                p.history_id,
                &p.origin_app,
                &p.polished_text,
                &final_text,
                "popup_edit",
            ) {
                pipeline::flash_learned_notice(&app, notice);
            }
        }
    }

    let origin_pid = payload.map(|p| p.origin_pid).unwrap_or(0);
    let self_pid = std::process::id() as i32;
    state.dictation.remember_last_output(&final_text);

    // Yield macOS foreground focus to origin_pid *while* Votype is still active (macOS 14+
    // cooperative activation), then destroy the popup WebView and wait for frontmost handoff.
    #[cfg(target_os = "macos")]
    if origin_pid > 0 && origin_pid != self_pid {
        let _ = votype_core::paste::macos::MacOsPasteBackend::activate_pid_now(origin_pid);
    }
    close_and_destroy_rewrite_popup(&app);

    let text_to_paste = final_text.clone();
    let pasted = tokio::task::spawn_blocking(move || {
        // Pause for Cmd+Enter key release & popup teardown before verifying frontmost handoff
        std::thread::sleep(std::time::Duration::from_millis(85));
        let _ = pipeline::reactivate_origin_app(origin_pid, self_pid);
        pipeline::deliver_output_text(origin_pid, self_pid, &text_to_paste)
    })
    .await
    .unwrap_or(false);

    if !pasted {
        state
            .dictation
            .show_capsule_notice("已复制到剪贴板，可直接粘贴");
        let app_hide = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1400)).await;
            app_hide.state::<DesktopAppState>().dictation.hide_capsule();
        });
    }

    Ok(pasted)
}

#[tauri::command]
pub fn popup_cancel_edit(app: AppHandle, state: State<'_, DesktopAppState>) -> Result<(), String> {
    let origin_pid = state
        .popup_edit
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .map(|p| p.origin_pid)
        .unwrap_or(0);
    close_and_destroy_rewrite_popup(&app);
    let self_pid = std::process::id() as i32;
    if origin_pid > 0 && origin_pid != self_pid {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            let _ = pipeline::reactivate_origin_app(origin_pid, self_pid);
        });
    }
    Ok(())
}

#[tauri::command]
pub fn popup_resize_window(
    app: AppHandle,
    desired_width: f64,
    desired_height: f64,
) -> Result<(), String> {
    crate::popup_rewrite::resize_rewrite_popup_for_content(&app, desired_width, desired_height)
        .map_err(|e| e.to_string())
}

// === History, Hotwords, Learning & Legacy Import ===

#[tauri::command]
pub fn list_history(
    state: State<'_, DesktopAppState>,
    limit: Option<usize>,
    query: Option<String>,
    start_ts: Option<i64>,
    end_ts: Option<i64>,
) -> Result<Vec<HistoryEntry>, String> {
    state
        .db
        .list_recent_history_filtered(limit.unwrap_or(50), query.as_deref(), start_ts, end_ts)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_hotwords(
    state: State<'_, DesktopAppState>,
    limit: Option<usize>,
) -> Result<Vec<HotwordRecord>, String> {
    state
        .db
        .list_hotwords(limit.unwrap_or(100))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_daily_vocab(
    state: State<'_, DesktopAppState>,
    limit: Option<usize>,
) -> Result<Vec<DailyVocabRecord>, String> {
    state
        .db
        .list_daily_vocabulary(limit.unwrap_or(60))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_learning_overview(
    state: State<'_, DesktopAppState>,
) -> Result<LearningOverview, String> {
    Ok(LearningOverview {
        rules: state
            .db
            .list_learning_rules(None)
            .map_err(|e| e.to_string())?,
        profiles: state
            .db
            .list_preference_profiles()
            .map_err(|e| e.to_string())?,
        sample_count: state
            .db
            .count_learning_samples()
            .map_err(|e| e.to_string())?,
    })
}

#[tauri::command]
pub fn confirm_profile(state: State<'_, DesktopAppState>, app_scope: String) -> Result<(), String> {
    confirm_preference_profile(&state.db, &app_scope).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn submit_learning_feedback(
    state: State<'_, DesktopAppState>,
    rule_id: Option<i64>,
    profile_scope: Option<String>,
    positive: bool,
) -> Result<(), String> {
    if let Some(id) = rule_id {
        record_rule_feedback(&state.db, id, positive).map_err(|e| e.to_string())?;
    }
    if let Some(scope) = profile_scope {
        record_profile_feedback(&state.db, &scope, positive).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn preview_redaction_and_screen_vocab(
    state: State<'_, DesktopAppState>,
    app_name: String,
    window_title: String,
    selection_text: String,
    body_text: String,
) -> Result<RedactVocabPreview, String> {
    let redacted_text = redact_sensitive_text(&body_text);
    let screen_vocab = extract_screen_hotwords(&ScreenVocabInput {
        app_name: Some(app_name.clone()),
        window_title: Some(window_title),
        selection_text: (!selection_text.is_empty()).then_some(selection_text),
        screen_body_text: body_text,
    });
    let preference_context =
        build_prompt_preference_context(&state.db, &app_name).map_err(|e| e.to_string())?;
    Ok(RedactVocabPreview {
        redacted_text,
        screen_vocab,
        preference_context,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenReviewInput {
    pub history_id: Option<i64>,
    pub source_text: String,
    pub primary_output: String,
    pub secondary_output: Option<String>,
}

#[tauri::command]
pub fn open_review_session(
    state: State<'_, DesktopAppState>,
    input: OpenReviewInput,
) -> Result<ReviewSession, String> {
    let mut candidates = vec![(
        "sayit-polish-1.7b-q5".to_string(),
        "SayIt-Polish 1.7B（本地 Metal）".to_string(),
        input.primary_output,
        104,
    )];
    if let Some(sec) = input.secondary_output {
        candidates.push((
            "online-peer".to_string(),
            "在线对比模型".to_string(),
            sec,
            220,
        ));
    }
    let session = ReviewSession::new(input.history_id, input.source_text, candidates);
    let mut guard = state.review_session.lock().map_err(|e| e.to_string())?;
    *guard = Some(session.clone());
    Ok(session)
}

#[tauri::command]
pub async fn apply_review_voice_rewrite(
    state: State<'_, DesktopAppState>,
    instruction: String,
    revised_text: String,
) -> Result<ReviewSession, String> {
    let active_text = {
        let guard = state.review_session.lock().map_err(|e| e.to_string())?;
        guard
            .as_ref()
            .map(|s| s.active_text.clone())
            .ok_or_else(|| "no active review session".to_string())?
    };

    // Use real unified LLM rewrite if caller passed the same text (real voice/text instruction!)
    let final_revised = if revised_text.trim().is_empty() || revised_text == active_text {
        let active_llm_id = state
            .settings
            .read()
            .map(|s| s.active_llm_model_id.clone())
            .unwrap_or_default();
        pipeline::run_selection_rewrite_llm(
            &state,
            &active_llm_id,
            "general",
            &active_text,
            &instruction,
        )
        .await
        .unwrap_or(active_text)
    } else {
        revised_text
    };

    let mut guard = state.review_session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "no active review session".to_string())?;
    session.apply_in_window_voice_rewrite(instruction, final_revised);
    Ok(session.clone())
}

#[tauri::command]
pub fn run_legacy_import(state: State<'_, DesktopAppState>) -> Result<LegacyImportReport, String> {
    let mut settings = state.settings.write().map_err(|e| e.to_string())?;
    let report =
        import_from_legacy(&state.paths, &state.db, &mut settings).map_err(|e| e.to_string())?;
    drop(settings);
    state.db.bump_vocab_version();
    state.refresh_registry();
    Ok(report)
}

#[tauri::command]
pub fn destroy_main_webview(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.destroy().map_err(|e| e.to_string())?;
    }
    Ok(())
}
