use crate::managers::history::{
    HistoryDashboardStats, HistoryEntry, HistoryManager, PaginatedHistoryResult,
};
use crate::managers::transcription::TranscriptionManager;
use log::{debug, error, info};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

fn extract_online_asr_status(detail: &str) -> Option<u16> {
    let marker = "remote transcription failed (";
    let start = detail.find(marker)? + marker.len();
    let digits: String = detail[start..]
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    if digits.len() == 3 {
        digits.parse::<u16>().ok()
    } else {
        None
    }
}

fn classify_online_asr_attempt_error(detail: &str) -> crate::provider_gateway::AttemptError {
    use crate::provider_gateway::{AttemptError, AttemptErrorKind};

    if let Some(status) = extract_online_asr_status(detail) {
        return match status {
            401 | 403 => AttemptError::Fatal {
                status: Some(status),
                detail: detail.to_string(),
                kind: AttemptErrorKind::Http,
            },
            429 | 500..=599 => AttemptError::Retryable {
                status: Some(status),
                detail: detail.to_string(),
                kind: AttemptErrorKind::Http,
            },
            _ => AttemptError::Fatal {
                status: Some(status),
                detail: detail.to_string(),
                kind: AttemptErrorKind::Http,
            },
        };
    }

    let lower = detail.to_ascii_lowercase();
    if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("failed to send transcription request")
        || lower.contains("connection")
    {
        return AttemptError::Retryable {
            status: None,
            detail: detail.to_string(),
            kind: AttemptErrorKind::Network,
        };
    }

    AttemptError::Retryable {
        status: None,
        detail: detail.to_string(),
        kind: AttemptErrorKind::Other,
    }
}

#[tauri::command]
pub async fn get_history_entries(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<Vec<HistoryEntry>, String> {
    history_manager
        .get_history_entries()
        .await
        .map_err(|e| e.to_string())
}

/// Get paginated history entries with optional timestamp filtering
#[tauri::command]
pub async fn get_history_entries_paginated(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    offset: usize,
    limit: usize,
    start_timestamp: Option<i64>,
    end_timestamp: Option<i64>,
) -> Result<PaginatedHistoryResult, String> {
    let (entries, total_count) = history_manager
        .get_history_entries_paginated(offset, limit, start_timestamp, end_timestamp)
        .await
        .map_err(|e| e.to_string())?;

    Ok(PaginatedHistoryResult {
        entries,
        total_count,
        offset,
        limit,
    })
}

/// Batch lookup of history entries by id. Order matches the DB (id ascending);
/// callers should reorder by timestamp if they want chronological output.
#[tauri::command]
pub async fn get_history_entries_by_ids(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    ids: Vec<i64>,
) -> Result<Vec<HistoryEntry>, String> {
    history_manager
        .get_entries_by_ids(&ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn toggle_history_entry_saved(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .toggle_saved_status(id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_audio_file_path(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<String, String> {
    let path = history_manager.get_audio_file_path(&file_name);
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
pub async fn get_audio_file_bytes(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<Vec<u8>, String> {
    let path = history_manager.get_audio_file_path(&file_name);
    if !path.exists() {
        return Err(format!("Audio file not found: {}", file_name));
    }

    let file_bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| format!("Failed to read audio file: {}", e))?;

    // Attempt peak normalization for 16-bit PCM WAV so recordings are always comfortably audible
    if let Ok(mut reader) = hound::WavReader::new(std::io::Cursor::new(&file_bytes)) {
        let spec = reader.spec();
        if spec.sample_format == hound::SampleFormat::Int && spec.bits_per_sample == 16 {
            let samples: Vec<i16> = reader.samples::<i16>().filter_map(|s| s.ok()).collect();
            if !samples.is_empty() {
                let max_amp = samples.iter().map(|&s| (s as i32).abs()).max().unwrap_or(0);
                if max_amp > 0 && max_amp < 20000 {
                    let target = 26000.0f32;
                    let gain = (target / max_amp as f32).min(300.0);
                    let mut cursor = std::io::Cursor::new(Vec::with_capacity(file_bytes.len()));
                    let write_ok = {
                        if let Ok(mut writer) = hound::WavWriter::new(&mut cursor, spec) {
                            for sample in samples {
                                let scaled = (sample as f32 * gain)
                                    .clamp(i16::MIN as f32, i16::MAX as f32)
                                    as i16;
                                let _ = writer.write_sample(scaled);
                            }
                            writer.finalize().is_ok()
                        } else {
                            false
                        }
                    };
                    if write_ok {
                        return Ok(cursor.into_inner());
                    }
                }
            }
        }
        return Ok(file_bytes);
    }

    // For FLAC (or other archived formats), transparently decode and peak-normalize
    // into 16-bit PCM WAV bytes so every WebView / Web Audio decoder plays cleanly.
    let path_for_decode = path.clone();
    if let Ok(Ok(wav_bytes)) = tokio::task::spawn_blocking(move || {
        let samples = crate::audio_toolkit::audio::read_archived_audio(&path_for_decode)?;
        crate::audio_toolkit::audio::encode_normalized_wav_bytes(&samples)
    })
    .await
    {
        return Ok(wav_bytes);
    }

    Ok(file_bytes)
}

#[tauri::command]
#[specta::specta]
pub async fn get_audio_path_by_history_id(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    history_id: i64,
) -> Result<String, String> {
    let entry = history_manager
        .get_entry_by_id(history_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("History entry not found: {}", history_id))?;
    let path = history_manager.get_audio_file_path(&entry.file_name);
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
pub async fn delete_history_entry(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    task_clusters: State<'_, Arc<crate::managers::task_clusters::TaskClustersManager>>,
    id: i64,
) -> Result<(), String> {
    // Capture duration before deletion so we can subtract it from any task
    // clusters that referenced this history row.
    let duration_ms = history_manager
        .get_entry_by_id(id)
        .await
        .map_err(|e| e.to_string())?
        .and_then(|entry| entry.duration_ms)
        .unwrap_or(0);

    history_manager
        .delete_entry(id)
        .await
        .map_err(|e| e.to_string())?;

    // Cascade: drop the deleted id from every task cluster's
    // source_history_ids and decrement their counts/durations. Failures here
    // are non-fatal — they leave stale ids in cluster JSON that the next
    // regenerate will overwrite. Only log; never propagate.
    if let Err(e) = task_clusters.remove_history_id_from_all_clusters(id, duration_ms) {
        log::warn!(
            "[cascade] Failed to clean task_clusters for deleted history id={}: {}",
            id,
            e
        );
    }

    Ok(())
}

#[tauri::command]
pub async fn get_history_dashboard_stats(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    days: Option<u32>,
) -> Result<HistoryDashboardStats, String> {
    history_manager
        .get_dashboard_stats(days.unwrap_or(30))
        .await
        .map_err(|e| e.to_string())
}

/// Update a history entry's text field (transcription_text, streaming_text, post_processed_text)
/// or a specific step in post_process_history (when field is "post_process_history_step")
/// The app_name is used to scope vocabulary corrections to specific applications.
#[tauri::command]
pub async fn update_history_entry_text(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
    field: String,
    text: String,
    step_index: Option<usize>,
    app_name: Option<String>,
) -> Result<(), String> {
    history_manager
        .update_history_entry_text(id, &field, text, step_index, app_name)
        .await
        .map_err(|e| e.to_string())?;

    // Emit event to refresh UI
    let _ = app.emit("history-updated", ());

    Ok(())
}

#[tauri::command]
pub async fn update_history_limit(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    limit: usize,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.history_limit = limit;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn update_recording_retention_period(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    period: String,
) -> Result<(), String> {
    use crate::settings::RecordingRetentionPeriod;

    let retention_period = match period.as_str() {
        "never" => RecordingRetentionPeriod::Never,
        "preserve_limit" => RecordingRetentionPeriod::PreserveLimit,
        "days3" => RecordingRetentionPeriod::Days3,
        "weeks2" => RecordingRetentionPeriod::Weeks2,
        "months3" => RecordingRetentionPeriod::Months3,
        _ => return Err(format!("Invalid retention period: {}", period)),
    };

    let mut settings = crate::settings::get_settings(&app);
    settings.recording_retention_period = retention_period;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn retranscribe_history_entry(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
    id: i64,
) -> Result<(), String> {
    use crate::managers::history::{RECORDING_STATUS_FAILED_RECOVERABLE, RECORDING_STATUS_PENDING};
    use crate::settings::get_settings;

    info!("[retranscribe] Starting retranscribe for entry id={}", id);

    let entry = history_manager
        .get_entry_by_id(id)
        .await
        .map_err(|e| {
            error!("[retranscribe] Failed to query history entry {}: {}", id, e);
            e.to_string()
        })?
        .ok_or_else(|| {
            error!("[retranscribe] History entry not found: {}", id);
            format!("History entry not found: {}", id)
        })?;

    let was_recoverable = entry.status == RECORDING_STATUS_PENDING
        || entry.status == RECORDING_STATUS_FAILED_RECOVERABLE;

    let file_path = history_manager.get_audio_file_path(&entry.file_name);
    info!(
        "[retranscribe] Audio file: {:?}, exists: {}, status: {}",
        file_path,
        file_path.exists(),
        entry.status
    );
    let path_for_read = file_path.clone();
    let samples = tokio::task::spawn_blocking(move || {
        crate::audio_toolkit::audio::read_archived_audio(&path_for_read)
    })
    .await
    .map_err(|e| format!("Audio decode task failed: {}", e))?
    .map_err(|e| {
        error!(
            "[retranscribe] Failed to read archived audio file {:?}: {}",
            file_path, e
        );
        e.to_string()
    })?;
    info!(
        "[retranscribe] Loaded {} samples ({:.1}s)",
        samples.len(),
        samples.len() as f64 / 16000.0
    );

    // Ensure we have a valid duration even if missing in original entry
    let duration_ms = (samples.len() as f64 / 16000.0 * 1000.0) as i64;

    let settings = get_settings(&app);
    let (transcription_text, model_id, elapsed, resolved_language) =
        match transcribe_samples_for_history(
            &app,
            Arc::clone(&transcription_manager),
            &settings,
            samples,
            "retranscribe",
        )
        .await
        {
            Ok(res) => res,
            Err(err) => {
                if was_recoverable {
                    if let Err(mark_err) = history_manager
                        .mark_recording_failed_recoverable(id, err.clone())
                        .await
                    {
                        error!(
                            "[retranscribe] Failed to update failed_recoverable status for {}: {}",
                            id, mark_err
                        );
                    }
                }
                return Err(err);
            }
        };
    info!(
        "[retranscribe] Transcription completed in {}ms, text length={}",
        elapsed,
        transcription_text.len()
    );

    let char_count = transcription_text.chars().count() as i64;

    // Update the existing entry using the manager method (also transitions status -> 'completed')
    let resolved_language_for_post = resolved_language.clone();
    history_manager
        .update_transcription_content(
            id,
            transcription_text.clone(),
            model_id,
            resolved_language,
            duration_ms,
            elapsed,
            char_count,
        )
        .await
        .map_err(|e| e.to_string())?;

    // Emit event to refresh UI for the raw transcription
    let _ = app.emit("history-updated", ());

    // --- Post-processing ---
    if settings.post_process_enabled {
        use crate::actions::post_process::{
            maybe_convert_chinese_variant_with_language, maybe_post_process_transcription,
        };

        // 1. Try Chinese variant conversion first
        if let Some(converted) = maybe_convert_chinese_variant_with_language(
            &settings,
            &transcription_text,
            Some(resolved_language_for_post.as_str()),
        )
        .await
        {
            history_manager
                .update_transcription_post_processing(
                    id,
                    converted,
                    String::new(),
                    "OpenCC".to_string(),
                    None,
                    Some("OpenCC".to_string()),
                    None,
                    None,
                )
                .await
                .map_err(|e| e.to_string())?;
        } else {
            // 2. Try LLM post-processing (capped by global deadline #2407)
            // For re-transcription, we don't have a separate streaming result, so we pass None.
            let (llm_result, used_model, prompt_id, _, _, _, _, _, _, _) =
                match tokio::time::timeout(
                    std::time::Duration::from_secs(60),
                    maybe_post_process_transcription(
                        &app,
                        &settings,
                        &transcription_text,
                        None,
                        false,
                        None,
                        entry.app_name,
                        entry.window_title,
                        None,
                        None,
                        Some(id),
                        false, // skill_mode
                        false, // review_editor_active
                        None,  // selected_text
                        None,  // review_document_text
                        None,  // cursor_context
                        false, // skip_smart_routing
                    ),
                )
                .await
                {
                    Ok(res) => res,
                    Err(_) => {
                        log::warn!(
                            "[HistoryRetranscribe] Post-processing exceeded 60s global deadline; skipping"
                        );
                        (None, None, None, false, None, None, None, None, None, None)
                    }
                };

            if let Some(processed) = llm_result {
                let mut post_process_prompt_text = String::new();
                let mut post_process_prompt_name = String::new();

                // Find the prompt text to save
                if let Some(pid) = &prompt_id {
                    if let Some(prompt) =
                        settings.post_process_prompts.iter().find(|p| &p.id == pid)
                    {
                        post_process_prompt_text = prompt.instructions.clone();
                        post_process_prompt_name = prompt.name.clone();
                    }
                }

                history_manager
                    .update_transcription_post_processing(
                        id,
                        processed,
                        post_process_prompt_text,
                        post_process_prompt_name,
                        prompt_id,
                        used_model,
                        None,
                        Some(1),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn reprocess_history_entry(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
    prompt_id: String,
    input_text: Option<String>,
) -> Result<(), String> {
    use crate::actions::post_process::post_process_text_with_prompt;
    use crate::settings::get_settings;

    debug!(
        "Command reprocess_history_entry called for ID: {}, Prompt: {}",
        id, prompt_id
    );

    let entry = history_manager
        .get_entry_by_id(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("History entry not found: {}", id))?;

    let settings = get_settings(&app);

    // Find the specified prompt
    let prompt = settings
        .post_process_prompts
        .iter()
        .find(|p| p.id == prompt_id)
        .ok_or_else(|| format!("Prompt not found: {}", prompt_id))?;

    // Use provided input_text or fallback to the original transcription
    let text_to_process = input_text
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| entry.transcription_text.clone());

    let (llm_result, used_model, used_prompt_id, _, _) = post_process_text_with_prompt(
        &app,
        &settings,
        &text_to_process,
        entry.streaming_text.as_deref(),
        prompt,
        false,
        None,
        None,
        Some(id),
    )
    .await;

    if let Some(text) = llm_result {
        history_manager
            .update_transcription_post_processing(
                id,
                text,
                prompt.instructions.clone(),
                prompt.name.clone(),
                used_prompt_id,
                used_model,
                None,
                Some(1),
            )
            .await
            .map_err(|e| e.to_string())?;

        // CRITICAL: Emit event to refresh the UI
        let _ = app.emit("history-updated", ());
        info!(
            "History entry {} successfully reprocessed and UI updated",
            id
        );
    } else {
        return Err(
            "Post-processing failed to return a result. Check logs for API errors.".to_string(),
        );
    }

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn reject_post_process_result(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .reject_post_process_result(id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn cascade_reject_post_process(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_text: String,
    post_processed_text: String,
) -> Result<usize, String> {
    history_manager
        .cascade_reject_post_process(&transcription_text, &post_processed_text)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_model_speed_stats(
    _app: AppHandle,
    llm_metrics: State<'_, Arc<crate::managers::llm_metrics::LlmMetricsManager>>,
) -> Result<Vec<crate::managers::llm_metrics::ModelSpeedStats>, String> {
    llm_metrics
        .get_all_model_speed_stats()
        .map_err(|e| e.to_string())
}

/// Aggregate ASR model usage (call count + last-used) from transcription history.
#[tauri::command]
pub async fn get_asr_model_usage(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<Vec<crate::managers::history::AsrModelUsage>, String> {
    history_manager
        .get_asr_model_usage()
        .await
        .map_err(|e| e.to_string())
}

/// Get the latest recorded error per (model_id, provider).
#[tauri::command]
pub async fn get_model_last_errors(
    _app: AppHandle,
    llm_metrics: State<'_, Arc<crate::managers::llm_metrics::LlmMetricsManager>>,
) -> Result<Vec<crate::managers::llm_metrics::ModelLastError>, String> {
    llm_metrics.get_last_errors().map_err(|e| e.to_string())
}

/// Get aggregated LLM usage stats (call count + token total).
/// Optional `since_timestamp` filters to entries after that unix timestamp.
#[tauri::command]
pub async fn get_llm_usage_stats(
    _app: AppHandle,
    llm_metrics: State<'_, Arc<crate::managers::llm_metrics::LlmMetricsManager>>,
    since_timestamp: Option<i64>,
    until_timestamp: Option<i64>,
) -> Result<crate::managers::llm_metrics::LlmUsageStats, String> {
    llm_metrics
        .get_usage_stats(since_timestamp, until_timestamp)
        .map_err(|e| e.to_string())
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileTranscriptionProgress {
    pub current: usize,
    pub total: usize,
    pub file_name: String,
    pub path: String,
    pub stage: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileTranscriptionItemResult {
    pub path: String,
    pub file_name: String,
    pub history_id: Option<i64>,
    pub text: Option<String>,
    pub error: Option<String>,
}

/// Shared transcription helper for history commands (re-transcribe & file import),
/// supporting both online ASR failover and local engine execution.
async fn transcribe_samples_for_history(
    app: &AppHandle,
    transcription_manager: Arc<TranscriptionManager>,
    settings: &crate::settings::AppSettings,
    samples: Vec<f32>,
    log_tag: &str,
) -> Result<(String, String, i64, String), String> {
    let model_id = if settings.online_asr_enabled {
        settings
            .selected_asr_model
            .as_ref()
            .map(|c| c.primary_id.clone())
            .unwrap_or_else(|| "online".to_string())
    } else {
        settings.selected_model.clone()
    };
    info!(
        "[{}] online_asr_enabled={}, model_id={}",
        log_tag, settings.online_asr_enabled, model_id
    );

    let start_time = std::time::Instant::now();
    let (transcription_text, detected_language) = if settings.online_asr_enabled {
        let cached_model = settings
            .cached_models
            .iter()
            .find(|m| m.id == model_id)
            .ok_or_else(|| format!("Online ASR model not found in cached models: {}", model_id))?;
        let provider = settings
            .post_process_providers
            .iter()
            .find(|p| p.id == cached_model.provider_id)
            .cloned()
            .ok_or_else(|| format!("Provider not found: {}", cached_model.provider_id))?;
        let language = settings.selected_language.clone();
        let max_attempts = settings
            .post_process_api_keys
            .get(&provider.id)
            .map(|keys| {
                keys.iter()
                    .filter(|entry| entry.enabled && !entry.key.is_empty())
                    .count()
                    .clamp(1, 3)
            })
            .unwrap_or(1);

        let outcome = crate::provider_gateway::execute_with_failover(
            app,
            settings,
            crate::provider_gateway::ExecutionPlan {
                provider_id: provider.id.clone(),
                cached_model_id: cached_model.id.clone(),
                remote_model_id: cached_model.model_id.clone(),
                max_attempts,
            },
            {
                let provider = provider.clone();
                let remote_model_id = cached_model.model_id.clone();
                let samples = Arc::new(samples);
                move |api_key| {
                    let provider = provider.clone();
                    let remote_model_id = remote_model_id.clone();
                    let samples = samples.clone();
                    let language = language.clone();
                    let api_key = api_key.to_string();

                    async move {
                        let result = tokio::task::spawn_blocking(move || {
                            let client = crate::online_asr::OnlineAsrClient::new(
                                16000,
                                std::time::Duration::from_secs(120),
                            );
                            let lang = if language == "auto" {
                                None
                            } else {
                                Some(language.as_str())
                            };
                            client.transcribe(
                                &provider,
                                Some(api_key),
                                &remote_model_id,
                                lang,
                                samples.as_slice(),
                            )
                        })
                        .await;

                        match result {
                            Ok(Ok(text)) => Ok(text),
                            Ok(Err(err)) => {
                                Err(classify_online_asr_attempt_error(&err.to_string()))
                            }
                            Err(err) => Err(crate::provider_gateway::AttemptError::Retryable {
                                status: None,
                                detail: format!("Online ASR task failed: {}", err),
                                kind: crate::provider_gateway::AttemptErrorKind::Other,
                            }),
                        }
                    }
                }
            },
        )
        .await;

        match outcome {
            crate::provider_gateway::ExecutionOutcome::Success(text) => {
                let text = crate::managers::hotword::apply_force_replacements_via_state(app, text);
                let detected = crate::audio_toolkit::lang_id::detect_output_language(&text, &[]);
                (text, detected)
            }
            crate::provider_gateway::ExecutionOutcome::Fatal { detail, .. } => {
                return Err(detail);
            }
            crate::provider_gateway::ExecutionOutcome::Exhausted { last_error, .. } => {
                let detail = match last_error {
                    crate::provider_gateway::AttemptError::Retryable { detail, .. }
                    | crate::provider_gateway::AttemptError::Fatal { detail, .. } => detail,
                };
                return Err(detail);
            }
        }
    } else {
        let model_id_for_block = model_id.clone();
        let tag_for_block = log_tag.to_string();
        tokio::task::spawn_blocking(move || {
            info!(
                "[{}] Loading local model: {}",
                tag_for_block, model_id_for_block
            );
            transcription_manager
                .load_model(&model_id_for_block)
                .map_err(|e| {
                    error!(
                        "[{}] Failed to load local model '{}': {}",
                        tag_for_block, model_id_for_block, e
                    );
                    e.to_string()
                })?;
            info!(
                "[{}] Model loaded, starting transcription...",
                tag_for_block
            );
            let result = transcription_manager.transcribe(samples).map_err(|e| {
                error!("[{}] Local transcription failed: {}", tag_for_block, e);
                e.to_string()
            })?;
            let detected = transcription_manager.last_resolved_language();
            info!(
                "[{}] Local transcription succeeded: {} chars",
                tag_for_block,
                result.chars().count()
            );
            Ok::<(String, Option<String>), String>((result, detected))
        })
        .await
        .map_err(|e| format!("Transcription task failed: {}", e))??
    };

    let resolved_language = crate::managers::transcription::resolved_history_language(
        &settings.selected_language,
        detected_language,
    );
    let elapsed = start_time.elapsed().as_millis() as i64;
    Ok((transcription_text, model_id, elapsed, resolved_language))
}

/// Decode and transcribe external audio/video files directly into history without touching clipboard or pasting.
#[tauri::command]
pub async fn transcribe_audio_files(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
    paths: Vec<String>,
) -> Result<Vec<FileTranscriptionItemResult>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    crate::notices::clear(&app, crate::notices::NoticeSource::File);
    let settings = crate::settings::get_settings(&app);
    let total = paths.len();
    let mut results = Vec::with_capacity(total);

    for (idx, raw_path) in paths.into_iter().enumerate() {
        let path_buf = std::path::PathBuf::from(&raw_path);
        let file_name = path_buf
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| raw_path.clone());

        let _ = app.emit(
            "file-transcription-progress",
            FileTranscriptionProgress {
                current: idx + 1,
                total,
                file_name: file_name.clone(),
                path: raw_path.clone(),
                stage: "reading".to_string(),
            },
        );

        let decode_path = path_buf.clone();
        let decoded = tokio::task::spawn_blocking(move || {
            crate::audio_toolkit::audio::decode_audio_file(&decode_path)
        })
        .await;

        let samples = match decoded {
            Ok(Ok(s)) if !s.is_empty() => s,
            Ok(Ok(_)) => {
                results.push(FileTranscriptionItemResult {
                    path: raw_path,
                    file_name,
                    history_id: None,
                    text: None,
                    error: Some("Decoded audio contained no samples".to_string()),
                });
                continue;
            }
            Ok(Err(e)) => {
                error!("[file_import] Failed to decode '{}': {}", raw_path, e);
                crate::notices::raise_without_overlay(
                    &app,
                    crate::notices::Notice::new(
                        crate::notices::NoticeCode::FileTranscriptionFailed,
                        crate::notices::NoticeSource::File,
                    )
                    .with_detail(format!("{}: {}", file_name, e)),
                );
                results.push(FileTranscriptionItemResult {
                    path: raw_path,
                    file_name,
                    history_id: None,
                    text: None,
                    error: Some(e.to_string()),
                });
                continue;
            }
            Err(e) => {
                results.push(FileTranscriptionItemResult {
                    path: raw_path,
                    file_name,
                    history_id: None,
                    text: None,
                    error: Some(format!("Decode task failed: {}", e)),
                });
                continue;
            }
        };

        let _ = app.emit(
            "file-transcription-progress",
            FileTranscriptionProgress {
                current: idx + 1,
                total,
                file_name: file_name.clone(),
                path: raw_path.clone(),
                stage: "transcribing".to_string(),
            },
        );

        let duration_ms = (samples.len() as f64 / 16000.0 * 1000.0) as i64;
        let (raw_text, model_id, elapsed_ms, resolved_language) =
            match transcribe_samples_for_history(
                &app,
                Arc::clone(&transcription_manager),
                &settings,
                samples.clone(),
                "file_import",
            )
            .await
            {
                Ok(res) => res,
                Err(err) => {
                    error!(
                        "[file_import] Transcription failed for '{}': {}",
                        raw_path, err
                    );
                    crate::notices::raise_without_overlay(
                        &app,
                        crate::notices::Notice::new(
                            crate::notices::NoticeCode::FileTranscriptionFailed,
                            crate::notices::NoticeSource::File,
                        )
                        .with_detail(format!("{}: {}", file_name, err)),
                    );
                    results.push(FileTranscriptionItemResult {
                        path: raw_path,
                        file_name,
                        history_id: None,
                        text: None,
                        error: Some(err),
                    });
                    continue;
                }
            };

        let final_text = crate::actions::post_process::maybe_convert_chinese_variant_with_language(
            &settings,
            &raw_text,
            Some(resolved_language.as_str()),
        )
        .await
        .unwrap_or(raw_text);

        match history_manager
            .save_transcription(
                samples,
                final_text.clone(),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(duration_ms),
                Some(elapsed_ms),
                Some(resolved_language),
                Some(model_id),
                Some("File Import".to_string()),
                Some(file_name.clone()),
            )
            .await
        {
            Ok(history_id) => {
                results.push(FileTranscriptionItemResult {
                    path: raw_path,
                    file_name,
                    history_id: Some(history_id),
                    text: Some(final_text),
                    error: None,
                });
            }
            Err(e) => {
                error!(
                    "[file_import] Failed to save transcription for '{}': {}",
                    raw_path, e
                );
                results.push(FileTranscriptionItemResult {
                    path: raw_path,
                    file_name,
                    history_id: None,
                    text: None,
                    error: Some(e.to_string()),
                });
            }
        }
    }

    Ok(results)
}
