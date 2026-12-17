//! Cross-platform compile stub for Windows / Linux paste backends.

use crate::error::{CoreError, CoreResult};
use crate::paste::{ClipboardPayload, ClipboardSnapshot, FocusContext, PasteBackend};

#[derive(Debug, Default)]
pub struct StubPasteBackend;

impl PasteBackend for StubPasteBackend {
    fn probe_focus(&self) -> CoreResult<FocusContext> {
        Ok(FocusContext {
            pid: 0,
            app_name: "unsupported-platform".into(),
            bundle_id: None,
            is_secure_field: false,
            is_focused_editable: true,
        })
    }

    fn snapshot_clipboard(&self) -> CoreResult<ClipboardSnapshot> {
        Ok(ClipboardSnapshot {
            change_count: 0,
            payload: ClipboardPayload::Empty,
        })
    }

    fn write_plain_text(&self, _text: &str) -> CoreResult<i64> {
        Err(CoreError::Sidecar(
            "native paste backend not yet implemented for this OS".into(),
        ))
    }

    fn current_change_count(&self) -> i64 {
        0
    }

    fn restore_clipboard(&self, _snapshot: &ClipboardSnapshot) -> CoreResult<()> {
        Ok(())
    }

    fn trigger_paste_shortcut(&self) -> CoreResult<()> {
        Err(CoreError::Sidecar(
            "native paste shortcut not yet implemented for this OS".into(),
        ))
    }
}
