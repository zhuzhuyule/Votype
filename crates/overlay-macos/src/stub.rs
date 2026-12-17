//! Cross-platform compile stub when targeting Windows or Linux.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayActionEvent {
    CapsuleFinishRecording,
    CapsuleSkipPolish,
    CapsuleCancel,
    OrbToggleRecord,
    OrbSelectionRewrite,
    OrbDismiss,
    AssistantCopy,
    AssistantInsert,
    AssistantClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayInteractionEvent {
    PointerDown,
    DragMoved,
    PointerUp,
}

pub fn register_interaction_listener(
    _listener: std::sync::Arc<dyn Fn(OverlayInteractionEvent) + Send + Sync>,
) {
}

pub fn active_overlay_frames() -> Vec<(f64, f64, f64, f64)> {
    Vec::new()
}

pub fn query_mouse_and_dock_rect() -> (Option<(f64, f64)>, Option<(f64, f64, f64, f64)>) {
    (None, None)
}

pub fn enable_sets_cursor_in_background() -> bool {
    false
}

pub fn extract_app_icon_by_name_png_data_url(_app_name: &str) -> Option<String> {
    None
}

#[derive(Debug, Clone)]
pub enum RenderCommand {
    CapsuleHide,
    CapsuleAppearance {
        effect: String,
        theme: String,
        anchor: String,
    },
    Shutdown,
}

#[derive(Debug, Default)]
pub struct MacOverlayRenderer;

impl MacOverlayRenderer {
    pub fn spawn(_headless: bool, _scale: f64) -> Self {
        Self
    }

    pub fn spawn_with_handler(
        _headless: bool,
        _scale: f64,
        _on_action: Option<std::sync::Arc<dyn Fn(OverlayActionEvent) + Send + Sync>>,
    ) -> Self {
        Self
    }

    pub fn send(&self, _cmd: RenderCommand) -> bool {
        true
    }
}
