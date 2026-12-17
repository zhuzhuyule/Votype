#[cfg(target_os = "macos")]
pub mod cg;
#[cfg(target_os = "macos")]
pub mod commit;
#[cfg(target_os = "macos")]
pub mod ct;
#[cfg(target_os = "macos")]
pub mod glass;
#[cfg(target_os = "macos")]
pub mod icon;
#[cfg(target_os = "macos")]
pub mod panel;
#[cfg(target_os = "macos")]
pub mod render;

#[cfg(not(target_os = "macos"))]
pub mod stub;

#[cfg(target_os = "macos")]
pub use icon::{extract_app_icon_by_name_png_data_url, extract_app_icon_png_data_url};
#[cfg(target_os = "macos")]
pub use panel::{
    active_overlay_frames, enable_sets_cursor_in_background, query_mouse_and_dock_rect,
    register_interaction_listener, OverlayInteractionEvent,
};
#[cfg(target_os = "macos")]
pub use render::{
    render_assistant_offscreen, render_capsule_offscreen, render_orb_offscreen, MacOverlayRenderer,
    OverlayActionEvent, RenderCommand,
};
#[cfg(not(target_os = "macos"))]
pub use stub::{
    active_overlay_frames, enable_sets_cursor_in_background, extract_app_icon_by_name_png_data_url,
    query_mouse_and_dock_rect, register_interaction_listener, MacOverlayRenderer,
    OverlayActionEvent, OverlayInteractionEvent, RenderCommand,
};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
