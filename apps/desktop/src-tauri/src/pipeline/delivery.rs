//! Safe paste transaction, clipboard management, and recoverable raw-text fallback
//! so users never lose dictated text when polish or paste fails after ASR succeeds.

use crate::context_engine;
use crate::pipeline::context::probe_active_app;
use crate::pipeline::{emit_state, truncate_title, CaptureIntent, DictationEventPayload};
use crate::popup_rewrite::{open_rewrite_popup, PopupEditPayload};
use crate::state::{DesktopAppState, PendingRecovery};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use votype_core::db::history::NewHistoryEntry;
use votype_core::paste::{execute_safe_paste_async_restore, PasteBackend, PasteTransactionOptions};
use votype_core::rewrite::FALLBACK_CLIPBOARD_NOTICE;

#[cfg(target_os = "macos")]
use votype_core::paste::macos::MacOsPasteBackend;

pub(crate) struct DeliveryOutcome {
    pub pasted: bool,
    pub status_message: String,
}

pub fn reactivate_origin_app(origin_pid: i32, self_pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        if origin_pid > 0 && origin_pid != self_pid {
            return MacOsPasteBackend::activate_pid_and_wait(
                origin_pid,
                Duration::from_millis(500),
            );
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (origin_pid, self_pid);
        false
    }
}

/// Writes plain text directly to the system clipboard as a lossless fallback.
pub(crate) fn copy_plain_text_to_clipboard(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        MacOsPasteBackend.write_plain_text(text).is_ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = text;
        false
    }
}

/// Schedules a delayed capsule hide that only executes if no newer recording session started.
pub(crate) fn schedule_session_capsule_hide(
    app: &AppHandle,
    expected_session_id: u64,
    delay_ms: u64,
) {
    let app_hide = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        let st = app_hide.state::<DesktopAppState>();
        if st.dictation.recording_session_id.load(Ordering::SeqCst) == expected_session_id {
            st.dictation.hide_capsule();
        }
    });
}

/// Formats a concise native overlay notice carrying both the fallback reason and a preview
/// snippet of the recovered text so the user immediately sees their dictation was preserved.
pub(crate) fn format_recoverable_overlay_notice(reason: &str, text: &str) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return reason.to_string();
    }
    let preview: String = compact.chars().take(28).collect();
    if compact.chars().count() > 28 {
        format!("{reason}：{preview}…")
    } else {
        format!("{reason}：{preview}")
    }
}

/// Stores a structured recovery card when auto-paste is blocked (focus drifted to another app,
/// missing Accessibility permission, blacklisted app, or polish failure) so the user never loses
/// text and can safely re-insert into the exact original app or copy with 1 click.
#[allow(clippy::too_many_arguments)]
fn record_pending_recovery(
    app: &AppHandle,
    state: &DesktopAppState,
    session_id: u64,
    origin_pid: i32,
    origin_app: &str,
    current_front_app: Option<String>,
    reason: String,
    text: &str,
    raw_text: &str,
    history_id: Option<i64>,
) {
    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let rec = PendingRecovery {
        id: session_id,
        origin_pid,
        origin_app: origin_app.to_string(),
        current_front_app,
        reason,
        text: text.to_string(),
        raw_text: raw_text.to_string(),
        history_id,
        created_at,
    };
    if let Ok(mut guard) = state.pending_recovery.lock() {
        *guard = Some(rec.clone());
    }
    let _ = app.emit("dictation-recovery-needed", rec);
}

fn clear_pending_recovery(app: &AppHandle, state: &DesktopAppState) {
    let had_any = state
        .pending_recovery
        .lock()
        .ok()
        .map(|mut g| g.take().is_some())
        .unwrap_or(false);
    if had_any {
        let _ = app.emit("dictation-recovery-cleared", ());
    }
}

/// Projects recoverable text + notice to the native overlay and copies it to clipboard.
pub(crate) fn project_recoverable_fallback(
    app: &AppHandle,
    state: &DesktopAppState,
    expected_session_id: u64,
    text: &str,
    reason: &str,
) -> String {
    state.dictation.remember_last_output(text);
    let _ = copy_plain_text_to_clipboard(text);
    let overlay_msg = format_recoverable_overlay_notice(reason, text);
    state.dictation.show_capsule_notice(&overlay_msg);
    schedule_session_capsule_hide(app, expected_session_id, 2400);
    overlay_msg
}

/// Executes final text delivery with guaranteed raw-text recovery:
/// - If polish failed after ASR succeeded: always copies raw ASR text to clipboard, projects
///   raw text + notice to the native overlay, and never overwrites a selection with a raw command.
/// - If paste fails (or target app is blacklisted): copies final/raw text to clipboard and
///   projects the text snippet + notice to the native overlay.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deliver_or_recover_output(
    app: &AppHandle,
    state: &DesktopAppState,
    expected_session_id: u64,
    origin_pid: i32,
    origin_app: &str,
    raw_text: &str,
    final_text: &str,
    is_selection_rewrite: bool,
    polish_error: Option<&str>,
    learning_enabled: bool,
    history_id: Option<i64>,
) -> DeliveryOutcome {
    let self_pid = std::process::id() as i32;

    if let Some(err) = polish_error {
        tracing::warn!(
            origin_app,
            is_selection_rewrite,
            "polish failed after ASR succeeded, triggering recoverable raw-text fallback: {err}"
        );

        // Selection rewrite failure must never overwrite the user's selected text with a raw command.
        if is_selection_rewrite {
            let notice = project_recoverable_fallback(
                app,
                state,
                expected_session_id,
                raw_text,
                "润色失败，已复制原文",
            );
            record_pending_recovery(
                app,
                state,
                expected_session_id,
                origin_pid,
                origin_app,
                None,
                "润色失败，未覆盖原选区，已完整保留你的口述原文".into(),
                raw_text,
                raw_text,
                history_id,
            );
            return DeliveryOutcome {
                pasted: false,
                status_message: notice,
            };
        }

        // Normal dictation: attempt paste of raw text while guaranteeing clipboard copy + overlay projection.
        let pasted = deliver_output_text_with_settings_inner(
            state,
            origin_pid,
            self_pid,
            origin_app,
            raw_text,
            Some(false),
        );
        let reason = if pasted {
            "润色失败，已直出并复制原文"
        } else {
            "润色失败，原文已复制到剪贴板"
        };
        if !pasted {
            let (front_pid, front_app) = probe_active_app();
            let drifted_app = if origin_pid > 0 && front_pid > 0 && front_pid != origin_pid {
                Some(front_app)
            } else {
                None
            };
            record_pending_recovery(
                app,
                state,
                expected_session_id,
                origin_pid,
                origin_app,
                drifted_app,
                "润色失败且未能自动粘贴，已安全保留识别原文".into(),
                raw_text,
                raw_text,
                history_id,
            );
        }
        let notice =
            project_recoverable_fallback(app, state, expected_session_id, raw_text, reason);
        return DeliveryOutcome {
            pasted,
            status_message: notice,
        };
    }

    let text_to_deliver = if final_text.trim().is_empty() {
        raw_text
    } else {
        final_text
    };
    let pasted =
        deliver_output_text_with_settings(state, origin_pid, self_pid, origin_app, text_to_deliver);

    if pasted {
        clear_pending_recovery(app, state);
        state.dictation.hide_capsule();
        if learning_enabled {
            let app_for_learn = app.clone();
            context_engine::spawn_post_insert_ax_watch(
                state.paths.db_path(),
                origin_pid,
                origin_app.to_string(),
                history_id,
                text_to_deliver.to_string(),
                Some(std::sync::Arc::new(move |notice: String| {
                    crate::pipeline::flash_learned_notice(&app_for_learn, notice);
                })),
            );
        }
        return DeliveryOutcome {
            pasted: true,
            status_message: if is_selection_rewrite {
                "已完成选区原地语音改写并还原剪贴板".into()
            } else {
                "已自动粘贴上屏并还原原剪贴板".into()
            },
        };
    }

    // Paste failed (window focus drifted, missing Accessibility, or blacklisted):
    // copy to clipboard, record recovery card so user can return to origin app, and project preview.
    let (front_pid, front_app) = probe_active_app();
    let drifted =
        origin_pid > 0 && front_pid > 0 && front_pid != origin_pid && front_pid != self_pid;
    let (reason, recovery_reason, drifted_app) = if drifted {
        (
            "焦点已切换，已拦截防误贴",
            format!("前台窗口已切换至「{front_app}」，已拦截避免误粘贴到错误位置"),
            Some(front_app),
        )
    } else if is_selection_rewrite {
        (
            FALLBACK_CLIPBOARD_NOTICE,
            "未能原地替换选区，已安全保留改写结果供你手动粘贴或重试".into(),
            None,
        )
    } else {
        (
            "未能自动上屏，已安全保留文本",
            format!(
                "未能自动写入「{origin_app}」（可能缺少辅助功能权限或命中黑名单），已复制到剪贴板"
            ),
            None,
        )
    };
    record_pending_recovery(
        app,
        state,
        expected_session_id,
        origin_pid,
        origin_app,
        drifted_app,
        recovery_reason,
        text_to_deliver,
        raw_text,
        history_id,
    );
    let overlay_notice =
        project_recoverable_fallback(app, state, expected_session_id, text_to_deliver, reason);
    DeliveryOutcome {
        pasted: false,
        status_message: overlay_notice,
    }
}

pub(crate) struct FinalizeDeliveryInput<'a> {
    pub stop_session_id: u64,
    pub intent: CaptureIntent,
    pub origin_pid: i32,
    pub origin_app: &'a str,
    pub window_title: Option<String>,
    pub wav_name: String,
    pub timestamp: i64,
    pub duration_ms: u64,
    pub asr_ms: u64,
    pub polish_ms: Option<u64>,
    pub asr_model_id: String,
    pub asr_lang_label: String,
    pub active_llm_id: String,
    pub prompt_id: String,
    pub review_policy: &'a str,
    pub raw_text: String,
    pub final_text: String,
    pub is_selection_rewrite: bool,
    pub polish_error: Option<String>,
    pub learning_enabled: bool,
}

/// Persists history into WAL SQLite, opens standalone edit popup when requested,
/// or executes safe paste with guaranteed recoverable raw-text fallback.
pub(crate) fn persist_history_and_deliver(
    app: &AppHandle,
    state: &DesktopAppState,
    input: FinalizeDeliveryInput<'_>,
) {
    state.dictation.remember_last_output(&input.final_text);

    let history_id = state
        .db
        .insert_history(&NewHistoryEntry {
            file_name: input.wav_name,
            timestamp: input.timestamp,
            title: truncate_title(&input.final_text),
            transcription_text: input.raw_text.clone(),
            post_processed_text: Some(input.final_text.clone()),
            post_process_prompt_id: Some(input.prompt_id),
            post_process_model: input.polish_ms.map(|_| input.active_llm_id),
            asr_model: Some(input.asr_model_id),
            language: Some(input.asr_lang_label),
            duration_ms: Some(input.duration_ms as i64),
            transcription_ms: Some(input.asr_ms as i64),
            app_name: (!input.origin_app.is_empty()).then_some(input.origin_app.to_string()),
            window_title: input.window_title,
        })
        .ok();

    let should_open_popup = input.intent == CaptureIntent::PopupEdit
        || (input.intent == CaptureIntent::Dictate && input.review_policy == "always");

    if should_open_popup {
        state.dictation.hide_capsule();
        let popup_payload = PopupEditPayload::new(
            input.stop_session_id,
            history_id,
            input.origin_pid,
            input.origin_app.to_string(),
            input.raw_text.clone(),
            input.final_text.clone(),
        );
        let _ = open_rewrite_popup(app, popup_payload);
        emit_state(
            app,
            DictationEventPayload {
                phase: "done".into(),
                raw_text: Some(input.raw_text),
                final_text: Some(input.final_text),
                asr_ms: Some(input.asr_ms),
                polish_ms: input.polish_ms,
                duration_ms: Some(input.duration_ms),
                app_name: Some(input.origin_app.to_string()),
                pasted: false,
                message: Some("已打开独立二次改写弹窗，确认后自动插入原应用".into()),
            },
        );
        return;
    }

    let delivery = deliver_or_recover_output(
        app,
        state,
        input.stop_session_id,
        input.origin_pid,
        input.origin_app,
        &input.raw_text,
        &input.final_text,
        input.is_selection_rewrite,
        input.polish_error.as_deref(),
        input.learning_enabled,
        history_id,
    );

    emit_state(
        app,
        DictationEventPayload {
            phase: "done".into(),
            raw_text: Some(input.raw_text),
            final_text: Some(input.final_text),
            asr_ms: Some(input.asr_ms),
            polish_ms: input.polish_ms,
            duration_ms: Some(input.duration_ms),
            app_name: Some(input.origin_app.to_string()),
            pasted: delivery.pasted,
            message: Some(delivery.status_message),
        },
    );
}

/// Immediately pastes the most recent dictation/polished output into the currently focused app
/// (triggered globally via `paste_last_shortcut`, default `Control + Shift + V`).
pub fn paste_last_result(app: AppHandle) -> bool {
    let state = app.state::<DesktopAppState>();
    let latest_text = state.dictation.last_output_snapshot().or_else(|| {
        state
            .db
            .list_recent_history(1, None)
            .ok()
            .and_then(|mut rows| rows.pop())
            .and_then(|row| {
                row.post_processed_text
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        (!row.transcription_text.trim().is_empty())
                            .then_some(row.transcription_text)
                    })
            })
    });

    let Some(text) = latest_text else {
        let sid = state.dictation.recording_session_id.load(Ordering::SeqCst);
        state
            .dictation
            .show_capsule_notice("暂无可粘贴的最近听写内容");
        schedule_session_capsule_hide(&app, sid, 1200);
        return false;
    };

    let (front_pid, _front_app) = probe_active_app();
    let self_pid = std::process::id() as i32;
    let app_for_thread = app.clone();
    std::thread::spawn(move || {
        // Brief pause so physical Control+Shift+V keys release cleanly before synthetic Cmd+V
        std::thread::sleep(Duration::from_millis(110));
        let pasted = deliver_output_text(front_pid, self_pid, &text);
        if !pasted {
            let st = app_for_thread.state::<DesktopAppState>();
            let sid = st.dictation.recording_session_id.load(Ordering::SeqCst);
            st.dictation
                .show_capsule_notice("已复制最近听写内容到剪贴板");
            schedule_session_capsule_hide(&app_for_thread, sid, 1300);
        }
    });
    true
}

/// Delivers output text honoring `paste_method`, `insert_blacklist_apps`, and `clipboard_restore_policy`.
pub fn deliver_output_text_with_settings(
    state: &DesktopAppState,
    origin_pid: i32,
    self_pid: i32,
    origin_app: &str,
    text: &str,
) -> bool {
    deliver_output_text_with_settings_inner(state, origin_pid, self_pid, origin_app, text, None)
}

fn deliver_output_text_with_settings_inner(
    state: &DesktopAppState,
    origin_pid: i32,
    self_pid: i32,
    origin_app: &str,
    text: &str,
    restore_override: Option<bool>,
) -> bool {
    let (paste_method, blacklist, default_restore_clipboard) = state
        .settings
        .read()
        .map(|s| {
            (
                s.paste_method.clone(),
                s.insert_blacklist_apps.clone(),
                s.clipboard_restore_policy != "keep_result",
            )
        })
        .unwrap_or_else(|_| ("clipboard".into(), Vec::new(), true));
    let restore_clipboard = restore_override.unwrap_or(default_restore_clipboard);

    let app_lower = origin_app.trim().to_ascii_lowercase();
    let blocked = !app_lower.is_empty()
        && blacklist.iter().any(|b| {
            let bl = b.trim().to_ascii_lowercase();
            !bl.is_empty() && (app_lower == bl || app_lower.contains(&bl))
        });
    if blocked {
        let _ = copy_plain_text_to_clipboard(text);
        return false;
    }

    #[cfg(target_os = "macos")]
    {
        if paste_method == "direct_type"
            && origin_pid > 0
            && origin_pid != self_pid
            && MacOsPasteBackend::type_text_directly(text, Some(origin_pid)).is_ok()
        {
            if !restore_clipboard {
                let _ = MacOsPasteBackend.write_plain_text(text);
            }
            return true;
        }
        let backend = MacOsPasteBackend;
        if origin_pid > 0 && origin_pid != self_pid {
            let res = execute_safe_paste_async_restore(
                MacOsPasteBackend,
                text,
                PasteTransactionOptions {
                    expected_pid: Some(origin_pid),
                    restore_clipboard,
                    settle_delay: Duration::from_millis(60),
                },
            );
            match res {
                Ok(_) => return true,
                Err(err) => {
                    tracing::warn!(origin_pid, "safe paste fell back to clipboard: {err}");
                }
            }
        }
        let _ = backend.write_plain_text(text);
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (origin_pid, self_pid, text, paste_method, restore_clipboard);
        false
    }
}

pub fn deliver_output_text(origin_pid: i32, self_pid: i32, text: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let backend = MacOsPasteBackend;
        if origin_pid > 0 && origin_pid != self_pid {
            let res = execute_safe_paste_async_restore(
                MacOsPasteBackend,
                text,
                PasteTransactionOptions {
                    expected_pid: Some(origin_pid),
                    restore_clipboard: true,
                    settle_delay: Duration::from_millis(60),
                },
            );
            match res {
                Ok(_) => return true,
                Err(err) => {
                    tracing::warn!(origin_pid, "safe paste fell back to clipboard: {err}");
                }
            }
        }
        let _ = backend.write_plain_text(text);
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (origin_pid, self_pid, text);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_recoverable_overlay_notice_with_bounded_preview() {
        let short =
            format_recoverable_overlay_notice("润色失败，已复制原文", "今天开会讨论发布计划");
        assert_eq!(short, "润色失败，已复制原文：今天开会讨论发布计划");

        let long_raw =
            "这是一段超过二十八个字符的语音听写原始文本用于测试截断后的恢复提示展示是否清晰可读";
        let formatted = format_recoverable_overlay_notice("粘贴失败，已复制到剪贴板", long_raw);
        assert!(formatted.starts_with("粘贴失败，已复制到剪贴板："));
        assert!(formatted.ends_with('…'));
        assert!(formatted.chars().count() < long_raw.chars().count() + 16);
    }

    #[test]
    fn formats_recoverable_overlay_notice_with_empty_text() {
        assert_eq!(
            format_recoverable_overlay_notice("已复制到剪贴板", "   "),
            "已复制到剪贴板"
        );
    }
}
