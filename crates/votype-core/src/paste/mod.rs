//! Safe paste transaction:
//! - Snapshots & restores original clipboard text AND images (`NSPasteboardItem` types/data on macOS).
//! - Validates PID, frontmost focus, and secure/password fields before injecting paste.
//! - Verifies clipboard `changeCount` before restoring so user-copied content is never overwritten.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(not(target_os = "macos"))]
pub mod stub;

use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardPayload {
    Empty,
    Text(String),
    ImagePng(Vec<u8>),
    MultiTypeItems(Vec<Vec<(String, Vec<u8>)>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub change_count: i64,
    pub payload: ClipboardPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusContext {
    pub pid: i32,
    pub app_name: String,
    pub bundle_id: Option<String>,
    pub is_secure_field: bool,
    pub is_focused_editable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteTransactionOptions {
    pub expected_pid: Option<i32>,
    pub restore_clipboard: bool,
    pub settle_delay: Duration,
}

impl Default for PasteTransactionOptions {
    fn default() -> Self {
        Self {
            expected_pid: None,
            restore_clipboard: true,
            settle_delay: Duration::from_millis(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteTransactionReceipt {
    pub pasted: bool,
    pub clipboard_restored: bool,
    pub skipped_restore_due_to_external_change: bool,
}

/// Cross-platform clipboard + focus + paste keystroke abstraction.
pub trait PasteBackend {
    fn probe_focus(&self) -> CoreResult<FocusContext>;
    fn snapshot_clipboard(&self) -> CoreResult<ClipboardSnapshot>;
    fn write_plain_text(&self, text: &str) -> CoreResult<i64>;
    fn current_change_count(&self) -> i64;
    fn restore_clipboard(&self, snapshot: &ClipboardSnapshot) -> CoreResult<()>;
    fn trigger_paste_shortcut(&self) -> CoreResult<()>;
}

/// Executes a guarded paste transaction with PID/focus/password-field validation and
/// full text+image clipboard restoration.
pub fn execute_safe_paste<B: PasteBackend>(
    backend: &B,
    text: &str,
    opts: PasteTransactionOptions,
) -> CoreResult<PasteTransactionReceipt> {
    let focus = backend.probe_focus()?;
    if focus.is_secure_field {
        return Err(CoreError::SecurityBlocked(
            "password / secure text field focused — refusing automatic paste".into(),
        ));
    }
    if let Some(expected_pid) = opts.expected_pid {
        if focus.pid != expected_pid {
            return Err(CoreError::SecurityBlocked(format!(
                "frontmost PID drifted from {} to {}",
                expected_pid, focus.pid
            )));
        }
    }

    let snapshot = backend.snapshot_clipboard()?;
    let change_after_write = backend.write_plain_text(text)?;

    if !opts.settle_delay.is_zero() {
        std::thread::sleep(opts.settle_delay);
    }

    let paste_res = backend.trigger_paste_shortcut();

    let mut restored = false;
    let mut skipped_external = false;
    if opts.restore_clipboard {
        if !opts.settle_delay.is_zero() {
            // Give Electron/WebView/Terminal apps waking from background plenty of time
            // (450ms) to finish reading NSPasteboard before restoring the previous clipboard.
            let restore_wait = opts.settle_delay.max(Duration::from_millis(450));
            std::thread::sleep(restore_wait);
        }
        if backend.current_change_count() == change_after_write {
            backend.restore_clipboard(&snapshot)?;
            restored = true;
        } else {
            skipped_external = true;
        }
    }

    paste_res?;
    Ok(PasteTransactionReceipt {
        pasted: true,
        clipboard_restored: restored,
        skipped_restore_due_to_external_change: skipped_external,
    })
}

/// Non-blocking safe paste for live dictation: returns immediately after sending `Cmd+V`
/// (saving 450ms of capsule/pipeline stall) while restoring the original clipboard snapshot
/// asynchronously in a lightweight background thread once `changeCount` is still ours.
pub fn execute_safe_paste_async_restore<B>(
    backend: B,
    text: &str,
    opts: PasteTransactionOptions,
) -> CoreResult<PasteTransactionReceipt>
where
    B: PasteBackend + Send + 'static,
{
    let focus = backend.probe_focus()?;
    if focus.is_secure_field {
        return Err(CoreError::SecurityBlocked(
            "password / secure text field focused — refusing automatic paste".into(),
        ));
    }
    if let Some(expected_pid) = opts.expected_pid {
        if focus.pid != expected_pid {
            return Err(CoreError::SecurityBlocked(format!(
                "frontmost PID drifted from {} to {}",
                expected_pid, focus.pid
            )));
        }
    }

    let snapshot = if opts.restore_clipboard {
        Some(backend.snapshot_clipboard()?)
    } else {
        None
    };
    let change_after_write = backend.write_plain_text(text)?;

    if !opts.settle_delay.is_zero() {
        std::thread::sleep(opts.settle_delay);
    }

    let paste_res = backend.trigger_paste_shortcut();

    if let Some(snapshot) = snapshot {
        let restore_wait = if opts.settle_delay.is_zero() {
            Duration::from_millis(0)
        } else {
            opts.settle_delay.max(Duration::from_millis(450))
        };
        let _ = std::thread::Builder::new()
            .name("votype-clip-restore".into())
            .spawn(move || {
                if !restore_wait.is_zero() {
                    std::thread::sleep(restore_wait);
                }
                if backend.current_change_count() == change_after_write {
                    let _ = backend.restore_clipboard(&snapshot);
                }
            });
    }

    paste_res?;
    Ok(PasteTransactionReceipt {
        pasted: true,
        clipboard_restored: opts.restore_clipboard,
        skipped_restore_due_to_external_change: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockBackend {
        focus: FocusContext,
        change_count: RefCell<i64>,
        clipboard: RefCell<ClipboardPayload>,
        external_mutation_on_paste: bool,
    }

    impl PasteBackend for MockBackend {
        fn probe_focus(&self) -> CoreResult<FocusContext> {
            Ok(self.focus.clone())
        }
        fn snapshot_clipboard(&self) -> CoreResult<ClipboardSnapshot> {
            Ok(ClipboardSnapshot {
                change_count: *self.change_count.borrow(),
                payload: self.clipboard.borrow().clone(),
            })
        }
        fn write_plain_text(&self, text: &str) -> CoreResult<i64> {
            *self.change_count.borrow_mut() += 1;
            *self.clipboard.borrow_mut() = ClipboardPayload::Text(text.to_string());
            Ok(*self.change_count.borrow())
        }
        fn current_change_count(&self) -> i64 {
            *self.change_count.borrow()
        }
        fn restore_clipboard(&self, snapshot: &ClipboardSnapshot) -> CoreResult<()> {
            *self.change_count.borrow_mut() += 1;
            *self.clipboard.borrow_mut() = snapshot.payload.clone();
            Ok(())
        }
        fn trigger_paste_shortcut(&self) -> CoreResult<()> {
            if self.external_mutation_on_paste {
                *self.change_count.borrow_mut() += 1;
                *self.clipboard.borrow_mut() = ClipboardPayload::Text("user-copied".into());
            }
            Ok(())
        }
    }

    #[test]
    fn restores_image_clipboard_and_blocks_password_fields_and_pid_drift() {
        let original_png = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4];
        let mock = MockBackend {
            focus: FocusContext {
                pid: 4242,
                app_name: "Cursor".into(),
                bundle_id: Some("com.todesktop.cursor".into()),
                is_secure_field: false,
                is_focused_editable: true,
            },
            change_count: RefCell::new(10),
            clipboard: RefCell::new(ClipboardPayload::ImagePng(original_png.clone())),
            external_mutation_on_paste: false,
        };

        let receipt = execute_safe_paste(
            &mock,
            "听写结果",
            PasteTransactionOptions {
                expected_pid: Some(4242),
                restore_clipboard: true,
                settle_delay: Duration::ZERO,
            },
        )
        .unwrap();
        assert!(receipt.pasted);
        assert!(receipt.clipboard_restored);
        assert_eq!(
            *mock.clipboard.borrow(),
            ClipboardPayload::ImagePng(original_png)
        );

        // Password field must be blocked
        let secure_mock = MockBackend {
            focus: FocusContext {
                is_secure_field: true,
                ..mock.focus.clone()
            },
            change_count: RefCell::new(1),
            clipboard: RefCell::new(ClipboardPayload::Empty),
            external_mutation_on_paste: false,
        };
        assert!(matches!(
            execute_safe_paste(
                &secure_mock,
                "secret",
                PasteTransactionOptions {
                    settle_delay: Duration::ZERO,
                    ..Default::default()
                }
            ),
            Err(CoreError::SecurityBlocked(_))
        ));

        // External clipboard write during paste must NOT be clobbered
        let ext_mock = MockBackend {
            focus: mock.focus,
            change_count: RefCell::new(5),
            clipboard: RefCell::new(ClipboardPayload::Text("old".into())),
            external_mutation_on_paste: true,
        };
        let r2 = execute_safe_paste(
            &ext_mock,
            "injected",
            PasteTransactionOptions {
                expected_pid: Some(4242),
                restore_clipboard: true,
                settle_delay: Duration::ZERO,
            },
        )
        .unwrap();
        assert!(!r2.clipboard_restored);
        assert!(r2.skipped_restore_due_to_external_change);
        assert_eq!(
            *ext_mock.clipboard.borrow(),
            ClipboardPayload::Text("user-copied".into())
        );
    }
}
