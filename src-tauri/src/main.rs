// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new("/dev/dri").exists()
            && std::env::var("WAYLAND_DISPLAY").is_err()
            && std::env::var("XDG_SESSION_TYPE").unwrap_or_default() == "x11"
        {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }

    // Transcription worker: runs transcribe.cpp in isolation and never touches
    // Tauri or single-instance handling. Checked after the env setup above so
    // the worker inherits it.
    if votype_app_lib::engine_supervisor::is_worker_invocation() {
        std::process::exit(votype_app_lib::engine_supervisor::run_worker());
    }

    votype_app_lib::run()
}
