//! macOS LaunchAgent autostart manager using `~/Library/LaunchAgents/com.votype.app.plist`.

use crate::error::CoreResult;
use std::path::PathBuf;

pub const LAUNCH_AGENT_LABEL: &str = "com.votype.app";

pub fn launch_agent_plist_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{LAUNCH_AGENT_LABEL}.plist")),
    )
}

pub fn is_autostart_installed() -> bool {
    launch_agent_plist_path()
        .map(|p| p.is_file())
        .unwrap_or(false)
}

/// Synchronizes macOS login LaunchAgent plist with `enabled` and `start_hidden`.
pub fn sync_macos_autostart(enabled: bool, start_hidden: bool) -> CoreResult<bool> {
    #[cfg(target_os = "macos")]
    {
        let Some(plist_path) = launch_agent_plist_path() else {
            return Ok(false);
        };
        if !enabled {
            if plist_path.is_file() {
                let _ = std::fs::remove_file(&plist_path);
            }
            return Ok(false);
        }

        if let Some(parent) = plist_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Prefer installed `/Applications/Votype.app` executable when present.
        let app_exec = PathBuf::from("/Applications/Votype.app/Contents/MacOS/votype-desktop");
        let exec_path = if app_exec.is_file() {
            app_exec
        } else {
            std::env::current_exe().unwrap_or(app_exec)
        };

        let mut args_xml = format!(
            "        <string>{}</string>\n",
            xml_escape(&exec_path.to_string_lossy())
        );
        if start_hidden {
            args_xml.push_str("        <string>--start-hidden</string>\n");
        }

        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
{args_xml}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
        );
        std::fs::write(&plist_path, plist)?;
        Ok(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (enabled, start_hidden);
        Ok(false)
    }
}

#[cfg(target_os = "macos")]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
