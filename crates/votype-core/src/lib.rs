pub mod api;
pub mod audio;
pub mod autostart;
pub mod cleaner;
pub mod dag;
pub mod db;
pub mod downloader;
pub mod error;
pub mod gesture;
pub mod intent;
pub mod learning;
pub mod legacy_import;
pub mod paste;
pub mod paths;
pub mod protocol;
pub mod redact;
pub mod registry;
pub mod rewrite;
pub mod router;
pub mod screen_vocab;
pub mod settings;
pub mod shortcut_tap;
pub mod sidecar;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
