//! Standalone lightweight always-on-top Edit & Voice Secondary Rewrite Popup ("弹窗编辑模式").
//! Created on demand via `WebviewUrl::App("index.html?view=rewrite-popup")` and completely
//! destroyed on confirm/cancel so background memory stays lean (< 30 MiB).

use crate::hotkey;
use crate::lifecycle::reclaim_freed_memory;
use crate::state::DesktopAppState;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
use votype_core::cleaner::clean_model_output;
use votype_core::rewrite::{compute_diff_chunks, DiffChunk};

pub const POPUP_WINDOW_LABEL: &str = "rewrite-popup";
pub const MIN_POPUP_WIDTH: f64 = 540.0;
pub const MIN_POPUP_HEIGHT: f64 = 320.0;
const MAX_POPUP_WIDTH: f64 = 680.0;
const MAX_POPUP_HEIGHT: f64 = 760.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupEditPayload {
    pub session_id: u64,
    pub history_id: Option<i64>,
    pub origin_pid: i32,
    pub origin_app: String,
    pub origin_app_icon_data_url: Option<String>,
    pub source_text: String,
    pub polished_text: String,
    pub active_text: String,
    pub diff_chunks: Vec<DiffChunk>,
    pub rewrite_turns: Vec<(String, String)>,
    pub voice_recording: bool,
}

impl PopupEditPayload {
    pub fn new(
        session_id: u64,
        history_id: Option<i64>,
        origin_pid: i32,
        origin_app: String,
        source_text: String,
        polished_text: String,
    ) -> Self {
        let diff_chunks = compute_diff_chunks(&source_text, &polished_text);
        #[cfg(target_os = "macos")]
        let origin_app_icon_data_url = overlay_macos::extract_app_icon_png_data_url(origin_pid);
        #[cfg(not(target_os = "macos"))]
        let origin_app_icon_data_url = None;
        Self {
            session_id,
            history_id,
            origin_pid,
            origin_app,
            origin_app_icon_data_url,
            source_text,
            active_text: polished_text.clone(),
            polished_text,
            diff_chunks,
            rewrite_turns: Vec::new(),
            voice_recording: false,
        }
    }

    pub fn apply_revision(&mut self, instruction: String, revised: String) {
        let cleaned = clean_model_output(&revised);
        if !cleaned.is_empty() {
            self.diff_chunks = compute_diff_chunks(&self.source_text, &cleaned);
            self.rewrite_turns.push((instruction, cleaned.clone()));
            self.active_text = cleaned;
        }
    }
}

/// Estimates comfortable logical popup dimensions `(width, height)` for `text` inside a monitor
/// work area `(work_w, work_h)`, keeping `(MIN_POPUP_WIDTH, MIN_POPUP_HEIGHT)` as the compact floor
/// while expanding cleanly for longer utterances so the full content stays visible without scrollbars.
pub fn compute_popup_dimensions(text: &str, work_w: f64, work_h: f64) -> (f64, f64) {
    let max_w = (work_w * 0.72).clamp(MIN_POPUP_WIDTH, MAX_POPUP_WIDTH);
    let max_h = (work_h * 0.78).clamp(MIN_POPUP_HEIGHT, MAX_POPUP_HEIGHT);

    let visual_units: f64 = text
        .chars()
        .map(|c| {
            if c == '\n' {
                0.0
            } else if c.is_ascii() {
                0.56
            } else {
                1.0
            }
        })
        .sum();
    let explicit_breaks = text.bytes().filter(|&b| b == b'\n').count();

    // Keep short dictations compact at 540px; widen smoothly up to 680px for longer paragraphs.
    let target_w = if visual_units <= 96.0 && explicit_breaks <= 3 {
        MIN_POPUP_WIDTH
    } else {
        let extra = ((visual_units - 96.0) * 0.7).min(max_w - MIN_POPUP_WIDTH);
        (MIN_POPUP_WIDTH + extra).clamp(MIN_POPUP_WIDTH, max_w)
    };

    // Estimate wrapped line count at `target_w` (14px font, ~32px inner horizontal padding + 28px card margins).
    let usable_text_w = (target_w - 64.0).max(260.0);
    let units_per_line = (usable_text_w / 14.2).max(18.0);
    let mut wrapped_lines = 0.0_f64;
    for paragraph in text.split('\n') {
        let para_units: f64 = paragraph
            .chars()
            .map(|c| if c.is_ascii() { 0.56 } else { 1.0 })
            .sum();
        wrapped_lines += (para_units / units_per_line).ceil().max(1.0);
    }
    if wrapped_lines < 1.0 {
        wrapped_lines = 1.0;
    }

    // Reserve 1.5 extra breathing lines below the last line so text never crowds the status bar.
    let editor_body_h = (wrapped_lines + 1.5) * 24.5 + 26.0;
    // Chrome = slim header (40) + outer pad (24) + status strip (30) + command bar (48) + footer (48).
    let chrome_h = 192.0;
    let target_h = (editor_body_h + chrome_h).clamp(MIN_POPUP_HEIGHT, max_h);

    (target_w.round(), target_h.round())
}

/// Returns the logical work area `(x, y, width, height)` of the monitor containing the cursor
/// (falling back to the primary monitor).
fn resolve_cursor_monitor_work_area(app: &AppHandle) -> Option<(f64, f64, f64, f64)> {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor().max(1.0);
    let area = monitor.work_area();
    Some((
        area.position.x as f64 / scale,
        area.position.y as f64 / scale,
        area.size.width as f64 / scale,
        area.size.height as f64 / scale,
    ))
}

/// Computes a logical top-left position centered squarely on the monitor
/// currently containing the mouse pointer (works seamlessly across multi-monitor setups).
fn resolve_popup_origin_on_cursor_screen(app: &AppHandle, w: f64, h: f64) -> Option<(f64, f64)> {
    let (ax, ay, aw, ah) = resolve_cursor_monitor_work_area(app)?;
    let x = (ax + (aw - w) * 0.5).max(ax + 12.0).round();
    let y = (ay + (ah - h) * 0.5).max(ay + 12.0).round();
    Some((x, y))
}

/// Dynamically resizes the active rewrite popup window to fit live edited/rewritten content,
/// clamping cleanly to the current monitor's work area while preserving the window's visual center.
pub fn resize_rewrite_popup_for_content(
    app: &AppHandle,
    desired_width: f64,
    desired_height: f64,
) -> tauri::Result<()> {
    let Some(win) = app.get_webview_window(POPUP_WINDOW_LABEL) else {
        return Ok(());
    };
    if !desired_width.is_finite() || !desired_height.is_finite() {
        return Ok(());
    }

    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let (ax, ay, aw, ah) = if let Some(m) = monitor {
        let scale = m.scale_factor().max(1.0);
        let area = m.work_area();
        (
            area.position.x as f64 / scale,
            area.position.y as f64 / scale,
            area.size.width as f64 / scale,
            area.size.height as f64 / scale,
        )
    } else {
        (0.0, 0.0, 1440.0, 900.0)
    };

    let max_w = (aw * 0.72).clamp(MIN_POPUP_WIDTH, MAX_POPUP_WIDTH);
    let max_h = (ah * 0.78).clamp(MIN_POPUP_HEIGHT, MAX_POPUP_HEIGHT);
    let next_w = desired_width.clamp(MIN_POPUP_WIDTH, max_w).round();
    let next_h = desired_height.clamp(MIN_POPUP_HEIGHT, max_h).round();

    let scale = win.scale_factor().unwrap_or(1.0).max(1.0);
    let cur_size = win
        .inner_size()
        .ok()
        .map(|s| (s.width as f64 / scale, s.height as f64 / scale));
    if let Some((cw, ch)) = cur_size {
        if (cw - next_w).abs() < 3.0 && (ch - next_h).abs() < 3.0 {
            return Ok(());
        }
    }

    // Preserve visual center when resizing and keep the whole popup comfortably inside work area.
    let next_pos = win.outer_position().ok().and_then(|pos| {
        let (cw, ch) = cur_size?;
        let old_x = pos.x as f64 / scale;
        let old_y = pos.y as f64 / scale;
        let center_x = old_x + cw * 0.5;
        let center_y = old_y + ch * 0.5;
        let max_x = (ax + aw - next_w - 12.0).max(ax + 12.0);
        let max_y = (ay + ah - next_h - 12.0).max(ay + 12.0);
        let x = (center_x - next_w * 0.5).clamp(ax + 12.0, max_x).round();
        let y = (center_y - next_h * 0.5).clamp(ay + 12.0, max_y).round();
        Some((x, y))
    });

    let _ = win.set_size(LogicalSize::new(next_w, next_h));
    if let Some((x, y)) = next_pos {
        let _ = win.set_position(LogicalPosition::new(x, y));
    }
    Ok(())
}

/// Activates Votype as the macOS frontmost key app and focuses the rewrite popup window
/// so `Cmd+Enter` and typing work immediately without clicking into the window first.
fn activate_and_focus_popup(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let self_pid = std::process::id() as i32;
        let _ = votype_core::paste::macos::MacOsPasteBackend::activate_pid_now(self_pid);
    }
    if let Some(win) = app.get_webview_window(POPUP_WINDOW_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Opens (or updates & focuses) the compact always-on-top Edit & Voice Rewrite popup window.
pub fn open_rewrite_popup(app: &AppHandle, payload: PopupEditPayload) -> tauri::Result<()> {
    {
        let st = app.state::<DesktopAppState>();
        if let Ok(mut guard) = st.popup_edit.lock() {
            *guard = Some(payload.clone());
        };
    }

    let (_, _, work_w, work_h) =
        resolve_cursor_monitor_work_area(app).unwrap_or((0.0, 0.0, 1440.0, 900.0));
    let sizing_text = if payload.active_text.chars().count() >= payload.source_text.chars().count()
    {
        payload.active_text.as_str()
    } else {
        payload.source_text.as_str()
    };
    let (popup_w, popup_h) = compute_popup_dimensions(sizing_text, work_w, work_h);
    let cursor_origin = resolve_popup_origin_on_cursor_screen(app, popup_w, popup_h);

    if let Some(win) = app.get_webview_window(POPUP_WINDOW_LABEL) {
        hotkey::arm_escape_cancel_shortcut(app);
        let _ = win.set_size(LogicalSize::new(popup_w, popup_h));
        if let Some((x, y)) = cursor_origin {
            let _ = win.set_position(LogicalPosition::new(x, y));
        }
        activate_and_focus_popup(app);
        let _ = app.emit("popup-edit-update", payload);
        return Ok(());
    }

    let mut builder = WebviewWindowBuilder::new(
        app,
        POPUP_WINDOW_LABEL,
        WebviewUrl::App("index.html?view=rewrite-popup".into()),
    )
    .title("Votype · 二次改写与确认")
    .inner_size(popup_w, popup_h)
    .min_inner_size(460.0, 290.0)
    .resizable(true)
    .always_on_top(true)
    .visible(true)
    .focused(true);

    builder = if let Some((x, y)) = cursor_origin {
        builder.position(x, y)
    } else {
        builder.center()
    };

    let win = builder.build()?;

    let app_handle = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            close_and_destroy_rewrite_popup(&app_handle);
        }
    });

    hotkey::arm_escape_cancel_shortcut(app);
    activate_and_focus_popup(app);
    // Re-assert key-window focus after WKWebView finishes attaching its first frame.
    let app_refocus = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(90));
        let app_main = app_refocus.clone();
        let _ = app_refocus.run_on_main_thread(move || {
            activate_and_focus_popup(&app_main);
        });
    });
    let _ = app.emit("popup-edit-update", payload);
    Ok(())
}

/// Destroys the popup WebView immediately and reclaims freed memory.
pub fn close_and_destroy_rewrite_popup(app: &AppHandle) {
    if !app
        .state::<DesktopAppState>()
        .dictation
        .has_active_session_or_overlay()
    {
        hotkey::disarm_escape_cancel_shortcut(app);
    }
    if let Some(win) = app.get_webview_window(POPUP_WINDOW_LABEL) {
        let _ = win.clear_all_browsing_data();
        let _ = win.destroy();
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        reclaim_freed_memory();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_dimensions_stay_compact_for_short_text_and_grow_for_long_text() {
        let (sw, sh) = compute_popup_dimensions("帮我看一下接口。", 1440.0, 900.0);
        assert_eq!(sw, MIN_POPUP_WIDTH);
        assert_eq!(sh, MIN_POPUP_HEIGHT);

        let long_text = "这是一段较长的语音听写内容，用来验证弹窗在文字比较多时会自动放宽并增高，尽可能一屏完整展示所有文字而无需产生滚动条。".repeat(6);
        let (lw, lh) = compute_popup_dimensions(&long_text, 1440.0, 900.0);
        assert!(lw > MIN_POPUP_WIDTH, "expected wider popup, got {lw}");
        assert!(
            lh > MIN_POPUP_HEIGHT + 120.0,
            "expected taller popup, got {lh}"
        );
        assert!(lw <= MAX_POPUP_WIDTH);
        assert!(lh <= (900.0_f64 * 0.78).ceil());
    }
}
