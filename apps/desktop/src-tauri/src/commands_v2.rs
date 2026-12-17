//! Extended Tauri IPC commands for media import, history actions, summary, rules, and system diagnostics.

use crate::pipeline;
use crate::remote_record::RemoteRecordStatus;
use crate::state::DesktopAppState;
use crate::summary_engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, State};
use votype_core::cleaner::clean_model_output;
use votype_core::db::history::HistoryEntry;
use votype_core::db::summary::SummarySnapshot;
use votype_core::registry::{
    probe_hardware_recommendation, HardwareRecommendation, ModelArtifact, ModelCapabilities,
    ModelDescriptor, ModelRole, ModelRuntime,
};
use votype_core::settings::{AppSettings, PerAppRule};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTranscribeOutcome {
    pub raw_text: String,
    pub final_text: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckOutcome {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_url: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomModelInput {
    pub id: String,
    pub display_name: String,
    pub role: String,    // "asr" | "llm"
    pub runtime: String, // "local_asr_gguf" | "local_llm_gguf" | "online_llm" | "online_asr"
    pub provider_id: String,
    pub local_path: Option<String>,
    pub description: Option<String>,
}

/// Native macOS file picker for importing external audio/video files.
#[tauri::command]
pub async fn pick_audio_file_dialog() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let out = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "try\nPOSIX path of (choose file with prompt \"选择要转写的音视频文件\" of type {\"public.audio\", \"public.movie\", \"wav\", \"mp3\", \"m4a\", \"mp4\", \"flac\", \"ogg\"})\non error\n\"\"\nend try",
            ])
            .output()
            .await
            .map_err(|e| format!("打开文件选择器失败: {e}"))?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            Ok(None)
        } else {
            Ok(Some(path))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(None)
    }
}

/// Imports an external audio/video file, decodes -> enhances -> chunks -> transcribes -> polishes -> saves to history.
#[tauri::command]
pub async fn import_and_transcribe_audio_file(
    app: AppHandle,
    file_path: String,
) -> Result<ImportTranscribeOutcome, String> {
    let src = PathBuf::from(file_path.trim());
    if !src.is_file() {
        return Err(format!("文件不存在：{}", src.display()));
    }
    let stem = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported")
        .to_string();
    let stored = format!("import-{}.wav", chrono::Utc::now().timestamp());
    let (raw_text, final_text, _) = pipeline::transcribe_and_insert_external_wav(
        &app,
        &src,
        &stored,
        &format!("文件导入:{stem}"),
        false,
    )
    .await?;
    Ok(ImportTranscribeOutcome {
        raw_text,
        final_text,
        file_name: stored,
    })
}

/// Resolves the recorded audio file for history entry `id` (checks next dir + zero-copy legacy fallback)
/// and returns a compact `data:audio/...;base64,...` URL for inline HTML5 `<audio>` playback.
#[tauri::command]
pub fn read_history_audio_data_url(
    state: State<'_, DesktopAppState>,
    id: i64,
) -> Result<Option<String>, String> {
    let Some(entry) = state.db.get_history_by_id(id).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let name = entry.file_name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let Some(asset) = state.paths.resolve_shared_asset("recordings", name) else {
        return Ok(None);
    };
    let bytes = std::fs::read(&asset.path).map_err(|e| format!("读取录音文件失败: {e}"))?;
    if bytes.is_empty() || bytes.len() > 24 * 1024 * 1024 {
        return Ok(None);
    }
    let mime = if name.ends_with(".flac") {
        "audio/flac"
    } else if name.ends_with(".mp3") {
        "audio/mpeg"
    } else if name.ends_with(".m4a") {
        "audio/mp4"
    } else {
        "audio/wav"
    };
    Ok(Some(format!(
        "data:{mime};base64,{}",
        encode_base64(&bytes)
    )))
}

/// Updates edited text for a history entry and feeds the manual correction into learning.
#[tauri::command]
pub fn update_history_text(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    id: i64,
    new_text: String,
) -> Result<Option<HistoryEntry>, String> {
    let trimmed = new_text.trim();
    let learn_on = state
        .settings
        .read()
        .map(|s| s.learning_profiles_enabled)
        .unwrap_or(true);
    if learn_on {
        if let Ok(Some(prev)) = state.db.get_history_by_id(id) {
            let prev_effective = prev
                .post_processed_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(prev.transcription_text.trim());
            let app_name = prev.app_name.as_deref().unwrap_or("");
            if prev_effective != trimmed {
                if let Some(notice) = crate::context_engine::learn_from_user_edit(
                    &state.db,
                    Some(id),
                    app_name,
                    prev_effective,
                    trimmed,
                    "history_edit",
                ) {
                    pipeline::flash_learned_notice(&app, notice);
                }
            }
        }
    }
    state
        .db
        .update_history_text(id, trimmed, None)
        .map_err(|e| e.to_string())
}

/// Re-runs LLM polish on a history entry using the specified (or currently active) model.
#[tauri::command]
pub async fn repolish_history_entry(
    state: State<'_, DesktopAppState>,
    id: i64,
    model_id: Option<String>,
) -> Result<Option<HistoryEntry>, String> {
    let entry = state
        .db
        .get_history_by_id(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "未找到该历史记录".to_string())?;
    let target_model = model_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            state
                .settings
                .read()
                .map(|s| s.active_llm_model_id.clone())
                .unwrap_or_else(|_| "sayit-polish-1.7b-q5".into())
        });
    let sys = "你是中文语音听写润色助手。请删除口语填充词和卡壳重复，修正明显同音错字与标点，完整保留原文全部意思，直接输出润色后的纯文本。";
    let raw_out =
        pipeline::run_llm_with_model_id(&state, &target_model, sys, &entry.transcription_text)
            .await?;
    let cleaned = clean_model_output(&raw_out);
    if cleaned.is_empty() {
        return Err("模型未返回有效润色文本".into());
    }
    let app_name = entry.app_name.as_deref().unwrap_or("");
    let final_fixed =
        crate::context_engine::apply_deterministic_glossary(&state.db, app_name, &cleaned);
    state
        .db
        .update_history_text(id, &final_fixed, Some(&target_model))
        .map_err(|e| e.to_string())
}

/// Re-runs active ASR + polish on the saved audio file of a history entry (zero re-speaking).
#[tauri::command]
pub async fn retranscribe_history_entry(
    state: State<'_, DesktopAppState>,
    id: i64,
) -> Result<Option<HistoryEntry>, String> {
    pipeline::retranscribe_history_entry_audio(&state, id).await
}

/// One-click retry on the most recently cached recording after an ASR/network failure.
#[tauri::command]
pub async fn retry_last_recording(app: AppHandle) -> Result<String, String> {
    pipeline::retry_last_recording(app).await
}

/// Toggles favorite/saved status on a history entry.
#[tauri::command]
pub fn toggle_history_saved(state: State<'_, DesktopAppState>, id: i64) -> Result<bool, String> {
    state.db.toggle_history_saved(id).map_err(|e| e.to_string())
}

/// Soft-deletes a history entry.
#[tauri::command]
pub fn delete_history_entry(state: State<'_, DesktopAppState>, id: i64) -> Result<(), String> {
    state.db.delete_history_entry(id).map_err(|e| e.to_string())
}

/// Checks for application updates cleanly with short timeout and graceful offline fallback.
#[tauri::command]
pub async fn check_app_update() -> Result<UpdateCheckOutcome, String> {
    let current = votype_core::version().to_string();
    let endpoint = std::env::var("VOTYPE_UPDATE_URL").unwrap_or_else(|_| {
        "https://api.github.com/repos/zhuzhuyule/Votype/releases/latest".into()
    });
    let client = reqwest::Client::builder()
        .user_agent(format!("VotypeNext/{current}"))
        .connect_timeout(std::time::Duration::from_secs(4))
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .map_err(|e| e.to_string())?;

    match client.get(&endpoint).send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                let tag = val
                    .get("tag_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current)
                    .trim_start_matches('v')
                    .to_string();
                let url = val
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let has_update = tag != current && !tag.is_empty();
                return Ok(UpdateCheckOutcome {
                    current_version: current.clone(),
                    latest_version: tag.clone(),
                    has_update,
                    release_url: url,
                    message: if has_update {
                        format!("发现新版本 v{tag}（当前 v{current}）")
                    } else {
                        format!("当前已是最新版本 v{current}")
                    },
                });
            }
            Ok(UpdateCheckOutcome {
                current_version: current.clone(),
                latest_version: current.clone(),
                has_update: false,
                release_url: None,
                message: format!("当前运行本地构建版 v{current}，已是最新"),
            })
        }
        _ => Ok(UpdateCheckOutcome {
            current_version: current.clone(),
            latest_version: current.clone(),
            has_update: false,
            release_url: None,
            message: format!("当前运行本地自签构建版 v{current}（暂无远端新版本发布）"),
        }),
    }
}

/// Returns LAN mobile remote recording server status & address.
#[tauri::command]
pub fn get_remote_record_status(
    state: State<'_, DesktopAppState>,
) -> Result<RemoteRecordStatus, String> {
    let port = state
        .settings
        .read()
        .map(|s| s.remote_record_port)
        .unwrap_or(33179);
    Ok(state.remote_record.status(port))
}

/// Returns real Mac RAM hardware recommendation for local model tiers.
#[tauri::command]
pub fn get_hardware_recommendation() -> HardwareRecommendation {
    probe_hardware_recommendation()
}

/// Adds or updates a custom local GGUF or online model in settings + live ModelRegistry.
#[tauri::command]
pub fn upsert_custom_model(
    state: State<'_, DesktopAppState>,
    input: CustomModelInput,
) -> Result<AppSettings, String> {
    let id = input.id.trim().to_string();
    let display_name = input.display_name.trim().to_string();
    if id.is_empty() || display_name.is_empty() {
        return Err("模型 ID 与显示名称不能为空".into());
    }
    let role = if input.role.eq_ignore_ascii_case("asr") {
        ModelRole::Asr
    } else {
        ModelRole::Llm
    };
    let runtime = match input.runtime.as_str() {
        "local_asr_gguf" => ModelRuntime::LocalAsrGguf,
        "online_asr" => ModelRuntime::OnlineAsr,
        "online_llm" => ModelRuntime::OnlineLlm,
        _ => ModelRuntime::LocalLlmGguf,
    };
    let artifact = input
        .local_path
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .map(|file_name| ModelArtifact {
            file_name,
            size_bytes: 0,
            sha256: None,
            urls: Vec::new(),
            is_directory: false,
        });

    let desc = ModelDescriptor {
        id: id.clone(),
        display_name,
        provider_id: input.provider_id.trim().to_string(),
        role,
        runtime,
        tier: if matches!(runtime, ModelRuntime::OnlineAsr | ModelRuntime::OnlineLlm) {
            "cloud".into()
        } else {
            "custom-local".into()
        },
        description: input.description.unwrap_or_else(|| "用户自定义模型".into()),
        artifact,
        capabilities: ModelCapabilities {
            supports_streaming: true,
            supports_intent_tags: false,
            adaptive_think: false,
            multi_task: true,
            local_only: matches!(
                runtime,
                ModelRuntime::LocalAsrGguf | ModelRuntime::LocalLlmGguf
            ),
            handles_routing_natively: matches!(runtime, ModelRuntime::LocalLlmGguf),
            languages: vec!["zh".into(), "en".into()],
        },
    };

    state.mutate_settings(true, |s| {
        if let Some(existing) = s.custom_models.iter_mut().find(|m| m.id == id) {
            *existing = desc;
        } else {
            s.custom_models.push(desc);
        }
    })
}

/// Removes a custom model by ID.
#[tauri::command]
pub fn delete_custom_model(
    state: State<'_, DesktopAppState>,
    model_id: String,
) -> Result<AppSettings, String> {
    state.mutate_settings(true, |s| {
        s.custom_models.retain(|m| m.id != model_id);
    })
}

/// Reads persisted summary report, task clusters, and app distribution for a day/week/month.
#[tauri::command]
pub fn get_summary_snapshot(
    state: State<'_, DesktopAppState>,
    period_kind: String,
    period_key: Option<String>,
) -> Result<SummarySnapshot, String> {
    summary_engine::load_summary_snapshot(&state, &period_kind, period_key.as_deref())
}

/// Generates (or regenerates) AI work summary & task clusters for a day/week/month.
#[tauri::command]
pub async fn generate_summary(
    state: State<'_, DesktopAppState>,
    period_kind: String,
    period_key: Option<String>,
) -> Result<SummarySnapshot, String> {
    summary_engine::generate_summary_for_period(&state, &period_kind, period_key.as_deref()).await
}

/// Merges two task clusters into one.
#[tauri::command]
pub fn merge_task_clusters(
    state: State<'_, DesktopAppState>,
    source_id: i64,
    target_id: i64,
    new_title: Option<String>,
) -> Result<(), String> {
    state
        .db
        .merge_task_clusters(source_id, target_id, new_title.as_deref())
        .map_err(|e| e.to_string())
}

/// Deletes a task cluster.
#[tauri::command]
pub fn delete_task_cluster(state: State<'_, DesktopAppState>, id: i64) -> Result<(), String> {
    state.db.delete_task_cluster(id).map_err(|e| e.to_string())
}

/// Lists installed macOS application names from `/Applications` & `/System/Applications`.
#[tauri::command]
pub fn list_installed_macos_apps() -> Vec<String> {
    let mut names = BTreeSet::new();
    for dir in [
        "/Applications",
        "/System/Applications",
        "/System/Applications/Utilities",
    ] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("app") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.insert(stem.to_string());
                    }
                }
            }
        }
    }
    names.into_iter().collect()
}

/// Detects current OS platform, physical keyboard form-factor (ANSI/ISO/JIS),
/// and active national keyboard keycap legends (QWERTY/QWERTZ/AZERTY/JIS).
#[tauri::command]
pub fn get_keyboard_layout_info() -> crate::keyboard_layout::KeyboardLayoutInfo {
    crate::keyboard_layout::detect_keyboard_layout()
}

/// Returns the latest pending recovery card if a dictation failed to auto-insert (e.g. focus drifted).
#[tauri::command]
pub fn get_pending_recovery(
    state: State<'_, DesktopAppState>,
) -> Option<crate::state::PendingRecovery> {
    state.pending_recovery.lock().ok().and_then(|g| g.clone())
}

/// Reactivates the original application window and retries inserting the preserved recovery text.
#[tauri::command]
pub fn retry_recovery_insert(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
) -> Result<bool, String> {
    let rec = state
        .pending_recovery
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "当前没有待恢复的听写内容".to_string())?;
    let self_pid = std::process::id() as i32;
    let activated = pipeline::reactivate_origin_app(rec.origin_pid, self_pid);
    if !activated {
        return Ok(false);
    }
    let pasted = pipeline::deliver_output_text_with_settings(
        &state,
        rec.origin_pid,
        self_pid,
        &rec.origin_app,
        &rec.text,
    );
    if pasted {
        if let Ok(mut guard) = state.pending_recovery.lock() {
            *guard = None;
        }
        let _ = app.emit("dictation-recovery-cleared", ());
    }
    Ok(pasted)
}

/// Dismisses the pending recovery card without losing the history entry or clipboard copy.
#[tauri::command]
pub fn dismiss_pending_recovery(app: AppHandle, state: State<'_, DesktopAppState>) {
    if let Ok(mut guard) = state.pending_recovery.lock() {
        *guard = None;
    }
    let _ = app.emit("dictation-recovery-cleared", ());
}

/// Returns whether the next dictation session is armed to run strictly locally (one-shot).
#[tauri::command]
pub fn get_force_local_once(state: State<'_, DesktopAppState>) -> bool {
    state
        .force_local_once
        .load(std::sync::atomic::Ordering::SeqCst)
}

/// Arms or disarms one-shot local-only execution for the next dictation without mutating settings.
#[tauri::command]
pub fn set_force_local_once(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    enabled: bool,
) -> bool {
    state
        .force_local_once
        .store(enabled, std::sync::atomic::Ordering::SeqCst);
    let _ = app.emit("force-local-once-changed", enabled);
    enabled
}

/// Resolves cached native macOS application icons as `data:image/png;base64,...` URLs
/// for sidebar Top-N source apps in a single batch IPC call.
#[tauri::command]
pub fn get_app_icons(app_names: Vec<String>) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for name in app_names.into_iter().take(12) {
        let trimmed = name.trim();
        if trimmed.is_empty() || out.contains_key(trimmed) {
            continue;
        }
        if let Some(url) = overlay_macos::extract_app_icon_by_name_png_data_url(trimmed) {
            out.insert(trimmed.to_string(), url);
        }
    }
    out
}

/// Creates or updates a per-app rule (with window title sub-rules).
#[tauri::command]
pub fn upsert_per_app_rule(
    state: State<'_, DesktopAppState>,
    rule: PerAppRule,
) -> Result<AppSettings, String> {
    if rule.name.trim().is_empty() || rule.apps.is_empty() {
        return Err("规则名称与关联应用列表不能为空".into());
    }
    state.mutate_settings(false, |s| {
        if let Some(existing) = s.per_app_rules.iter_mut().find(|r| r.id == rule.id) {
            *existing = rule;
        } else {
            s.per_app_rules.push(rule);
        }
    })
}

/// Returns daily activity series, 24h distribution, top apps, and typing time saved.
#[tauri::command]
pub fn get_usage_analytics(
    state: State<'_, DesktopAppState>,
    days: Option<u32>,
) -> Result<votype_core::db::history::UsageAnalytics, String> {
    state
        .db
        .query_usage_analytics(days.unwrap_or(30))
        .map_err(|e| e.to_string())
}

/// Deletes a per-app rule by ID.
#[tauri::command]
pub fn delete_per_app_rule(
    state: State<'_, DesktopAppState>,
    rule_id: String,
) -> Result<AppSettings, String> {
    state.mutate_settings(false, |s| {
        s.per_app_rules.retain(|r| r.id != rule_id);
    })
}

/// Starts a live microphone VU monitor in Settings so the user sees instant RMS feedback.
#[tauri::command]
pub fn start_mic_monitor(
    app: AppHandle,
    state: State<'_, DesktopAppState>,
    device_name: Option<String>,
) -> Result<(), String> {
    let preferred = device_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            state
                .settings
                .read()
                .ok()
                .and_then(|s| s.preferred_mic_device.clone())
        });
    state.dictation.start_mic_monitor(app, preferred)
}

/// Stops the live microphone VU monitor and restores preroll if enabled.
#[tauri::command]
pub fn stop_mic_monitor(state: State<'_, DesktopAppState>) -> Result<(), String> {
    let (preroll, preferred) = state
        .settings
        .read()
        .map(|s| (s.preroll_enabled, s.preferred_mic_device.clone()))
        .unwrap_or((true, None));
    state.dictation.stop_mic_monitor(preroll, preferred);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactsFetchOutcome {
    pub ok: bool,
    pub names: Vec<String>,
    pub error: Option<String>,
}

/// Invokes the read-only `VotypeContacts` macOS helper to extract contact full names & nicknames.
#[tauri::command]
pub async fn fetch_macos_contact_names() -> Result<ContactsFetchOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let bin = pipeline::resolve_helper_binary("VotypeContacts");
        let out = tokio::process::Command::new(&bin)
            .output()
            .await
            .map_err(|e| format!("无法启动通讯录读取助手 ({}): {e}", bin.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: ContactsFetchOutcome = serde_json::from_str(stdout.trim()).map_err(|e| {
            format!(
                "解析通讯录助手返回失败：{e}（原始输出：{}）",
                stdout.chars().take(120).collect::<String>()
            )
        })?;
        Ok(parsed)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(ContactsFetchOutcome {
            ok: false,
            names: Vec::new(),
            error: Some("仅支持在 macOS 上读取系统通讯录".into()),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotwordImportItem {
    pub target: String,
    #[serde(default)]
    pub originals: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub force_replace: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotwordBatchImportResult {
    pub imported: usize,
    pub skipped: usize,
}

/// Batch-imports deduplicated hotwords (from Contacts or CSV/text preview) into SQLite.
#[tauri::command]
pub fn batch_upsert_hotwords(
    state: State<'_, DesktopAppState>,
    items: Vec<HotwordImportItem>,
) -> Result<HotwordBatchImportResult, String> {
    let now_ts = chrono::Utc::now().timestamp();
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut seen = BTreeSet::new();

    for item in items {
        let target = item.target.trim().to_string();
        if target.chars().count() < 2 || target.chars().count() > 48 {
            skipped += 1;
            continue;
        }
        if !seen.insert(target.to_lowercase()) {
            skipped += 1;
            continue;
        }
        let originals: Vec<String> = item
            .originals
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != &target)
            .collect();
        let category = if item.category.trim().is_empty() {
            "imported".to_string()
        } else {
            item.category.trim().to_string()
        };
        state
            .db
            .upsert_hotword(&target, &originals, &category, item.force_replace, now_ts)
            .map_err(|e| e.to_string())?;
        imported += 1;
    }

    Ok(HotwordBatchImportResult { imported, skipped })
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
