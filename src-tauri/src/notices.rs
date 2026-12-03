//! Notices: how background errors and warnings are surfaced consistently across
//! the tray menu, recording overlay, and footer notice panel.
//!
//! Each [`NoticeSource`] holds at most one active notice so repeated failures
//! replace the stale one, and a subsequent success clears it automatically.

use crate::overlay;
use crate::tray;
use log::warn;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    /// Dictation or processing failed to produce a usable result.
    Error,
    /// A result was delivered, but post-processing or a secondary step degraded.
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum NoticeSource {
    Dictation,
    File,
    Model,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum NoticeCode {
    TranscriptionFailed,
    PasteFailed,
    NoMicrophone,
    MicrophoneSilent,
    MicPermissionDenied,
    RecordingFailed,
    ModelLoadFailed,
    NoModelSelected,
    PostProcessFailed,
    FileTranscriptionFailed,
    FilePostProcessFailed,
}

impl NoticeCode {
    pub fn level(self) -> NoticeLevel {
        match self {
            Self::TranscriptionFailed
            | Self::PasteFailed
            | Self::NoMicrophone
            | Self::MicrophoneSilent
            | Self::MicPermissionDenied
            | Self::RecordingFailed
            | Self::ModelLoadFailed
            | Self::NoModelSelected
            | Self::FileTranscriptionFailed => NoticeLevel::Error,
            Self::PostProcessFailed | Self::FilePostProcessFailed => NoticeLevel::Warning,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NoticeAction {
    pub label: String,
    pub command: String,
    pub token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Notice {
    pub code: NoticeCode,
    pub level: NoticeLevel,
    pub source: NoticeSource,
    /// Technical detail (model name, underlying error) displayed on demand.
    pub detail: Option<String>,
    /// Optional inline action button rendered on overlay notices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<NoticeAction>,
}

impl Notice {
    pub fn new(code: NoticeCode, source: NoticeSource) -> Self {
        Self {
            code,
            level: code.level(),
            source,
            detail: None,
            action: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<Option<String>>) -> Self {
        self.detail = detail.into();
        self
    }

    #[allow(dead_code)]
    pub fn with_action(mut self, action: NoticeAction) -> Self {
        self.action = Some(action);
        self
    }
}

/// Overlay-only lightweight notice payload. Supports both standard error/warning
/// [`Notice`]s and transient informational toasts (e.g. auto-learned hotword with
/// an inline undo button) without polluting the persistent tray warning store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayNotice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<NoticeCode>,
    pub level: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<NoticeSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<NoticeAction>,
}

impl OverlayNotice {
    pub fn info(title: impl Into<String>) -> Self {
        Self {
            code: None,
            level: "info".to_string(),
            source: None,
            detail: None,
            title: Some(title.into()),
            action: None,
        }
    }

    pub fn with_action(mut self, action: NoticeAction) -> Self {
        self.action = Some(action);
        self
    }
}

impl From<&Notice> for OverlayNotice {
    fn from(notice: &Notice) -> Self {
        let level = match notice.level {
            NoticeLevel::Error => "error",
            NoticeLevel::Warning => "warning",
        };
        Self {
            code: Some(notice.code),
            level: level.to_string(),
            source: Some(notice.source),
            detail: notice.detail.clone(),
            title: None,
            action: notice.action.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct NoticesChanged {
    /// Every active notice, newest first.
    pub notices: Vec<Notice>,
    /// `None` when a notice was cleared or dismissed.
    pub raised: Option<Notice>,
}

/// Active background notices, ordered newest first.
#[derive(Default)]
pub struct NoticeStore(Mutex<Vec<Notice>>);

impl NoticeStore {
    fn lock(&self) -> MutexGuard<'_, Vec<Notice>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn insert(active: &mut Vec<Notice>, notice: Notice) {
    remove(active, notice.source, None);
    active.insert(0, notice);
}

fn remove(active: &mut Vec<Notice>, source: NoticeSource, code: Option<NoticeCode>) -> bool {
    let before = active.len();
    active.retain(|notice| notice.source != source || code.is_some_and(|c| notice.code != c));
    active.len() != before
}

/// The notice surfaced in the tray headline: newest error, or newest warning.
fn headline(active: &[Notice]) -> Option<&Notice> {
    active
        .iter()
        .find(|notice| notice.level == NoticeLevel::Error)
        .or(active.first())
}

fn publish(app: &AppHandle, active: &[Notice], raised: Option<Notice>) {
    let event = NoticesChanged {
        notices: active.to_vec(),
        raised,
    };
    if let Err(e) = app.emit("notices-changed", &event) {
        warn!("Failed to emit notices-changed: {e}");
    }
}

/// Replaces the source's previous notice. Dictation notices also surface on
/// the recording overlay.
pub fn raise(app: &AppHandle, notice: Notice) {
    if notice.source == NoticeSource::Dictation {
        overlay::show_overlay_notice(app, &notice);
    }
    raise_without_overlay(app, notice);
}

/// [`raise`] without displacing the active recording overlay.
pub fn raise_without_overlay(app: &AppHandle, notice: Notice) {
    if let Some(store) = app.try_state::<NoticeStore>() {
        let mut active = store.lock();
        insert(&mut active, notice.clone());
        publish(app, &active, Some(notice));
    }
    tray::refresh_tray_icon(app);
}

/// Clears the active notice for `source` (typically when `source` succeeds).
pub fn clear(app: &AppHandle, source: NoticeSource) {
    clear_matching(app, source, None);
}

/// Clears the active notice for `source` matching `code` (or all for `source`
/// when `code` is `None`).
pub fn clear_matching(app: &AppHandle, source: NoticeSource, code: Option<NoticeCode>) {
    let Some(store) = app.try_state::<NoticeStore>() else {
        return;
    };
    let cleared = {
        let mut active = store.lock();
        let cleared = remove(&mut active, source, code);
        if cleared {
            publish(app, &active, None);
        }
        cleared
    };
    if cleared {
        tray::refresh_tray_icon(app);
    }
}

pub fn tray_headline(app: &AppHandle) -> Option<Notice> {
    let store = app.try_state::<NoticeStore>()?;
    let active = store.lock();
    headline(&active).cloned()
}

#[tauri::command]
#[specta::specta]
pub fn get_active_notices(store: State<'_, NoticeStore>) -> Vec<Notice> {
    store.lock().clone()
}

#[tauri::command]
#[specta::specta]
pub fn dismiss_notice(app: AppHandle, source: NoticeSource, code: NoticeCode) {
    clear_matching(&app, source, Some(code));
}

/// Shows a transient informational toast on the recording overlay without
/// adding a warning/error entry to the persistent tray notice store.
pub fn show_overlay_info(app: &AppHandle, notice: OverlayNotice) {
    overlay::show_overlay_toast(app, &notice);
}

#[tauri::command]
#[specta::specta]
pub fn dismiss_overlay_notice(app: AppHandle) {
    overlay::dismiss_overlay_notice(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictation(code: NoticeCode) -> Notice {
        Notice::new(code, NoticeSource::Dictation)
    }

    fn file(code: NoticeCode) -> Notice {
        Notice::new(code, NoticeSource::File)
    }

    #[test]
    fn each_source_keeps_only_its_newest_notice_newest_first() {
        let mut active = Vec::new();
        insert(&mut active, dictation(NoticeCode::PasteFailed));
        insert(&mut active, file(NoticeCode::FileTranscriptionFailed));
        insert(&mut active, dictation(NoticeCode::PostProcessFailed));

        assert_eq!(
            active,
            vec![
                dictation(NoticeCode::PostProcessFailed),
                file(NoticeCode::FileTranscriptionFailed),
            ]
        );
    }

    #[test]
    fn clearing_removes_only_that_source() {
        let mut active = vec![file(NoticeCode::FileTranscriptionFailed)];

        assert!(!remove(&mut active, NoticeSource::Dictation, None));
        assert!(remove(&mut active, NoticeSource::File, None));
        assert!(active.is_empty());
    }

    #[test]
    fn dismissing_spares_a_newer_notice_from_the_same_source() {
        let mut active = vec![dictation(NoticeCode::PasteFailed)];

        let stale = Some(NoticeCode::PostProcessFailed);
        assert!(!remove(&mut active, NoticeSource::Dictation, stale));
        assert_eq!(active, vec![dictation(NoticeCode::PasteFailed)]);

        let shown = Some(NoticeCode::PasteFailed);
        assert!(remove(&mut active, NoticeSource::Dictation, shown));
        assert!(active.is_empty());
    }

    #[test]
    fn headline_prefers_an_older_error_to_a_newer_warning() {
        let mut active = Vec::new();
        assert_eq!(headline(&active), None);

        insert(&mut active, file(NoticeCode::FileTranscriptionFailed));
        insert(&mut active, dictation(NoticeCode::PostProcessFailed));
        assert_eq!(
            headline(&active),
            Some(&file(NoticeCode::FileTranscriptionFailed))
        );
    }

    #[test]
    fn no_model_selected_and_microphone_silent_are_errors() {
        assert_eq!(NoticeCode::NoModelSelected.level(), NoticeLevel::Error);
        assert_eq!(NoticeCode::MicrophoneSilent.level(), NoticeLevel::Error);
    }

    #[test]
    fn overlay_info_notice_serializes_action_and_preserves_standard_notice() {
        let info = OverlayNotice::info("已记住词条：Vite").with_action(NoticeAction {
            label: "撤销".to_string(),
            command: "undo_post_insert_hotword".to_string(),
            token: "pil-1".to_string(),
        });
        assert_eq!(info.level, "info");
        assert_eq!(info.code, None);
        assert_eq!(info.title.as_deref(), Some("已记住词条：Vite"));
        assert_eq!(
            info.action.as_ref().map(|a| a.command.as_str()),
            Some("undo_post_insert_hotword")
        );

        let standard = OverlayNotice::from(&dictation(NoticeCode::PasteFailed));
        assert_eq!(standard.code, Some(NoticeCode::PasteFailed));
        assert_eq!(standard.level, "error");
        assert_eq!(standard.action, None);
    }
}
