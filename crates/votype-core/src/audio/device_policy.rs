//! Smart microphone selection policy:
//! - AirPods / Bluetooth HFP avoidance (prefers built-in/wired mic so output audio stays high-res A2DP)
//! - MacBook Clamshell (lid closed) automatic switch to configured external microphone.

use crate::audio::recorder::list_input_devices;

/// Detects whether a MacBook lid is currently closed (`AppleClamshellState = Yes`).
/// Cached with a 5-second TTL so rapid consecutive dictations never spawn `ioreg` repeatedly.
pub fn is_macos_clamshell_closed() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::sync::{Mutex, OnceLock};
        use std::time::{Duration, Instant};

        static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = lock.lock() {
            if let Some((at, val)) = *guard {
                if at.elapsed() < Duration::from_secs(5) {
                    return val;
                }
            }
        }
        let closed = std::process::Command::new("ioreg")
            .args(["-r", "-k", "AppleClamshellState", "-d", "4"])
            .output()
            .ok()
            .map(|out| {
                String::from_utf8_lossy(&out.stdout).contains("\"AppleClamshellState\" = Yes")
            })
            .unwrap_or(false);
        if let Ok(mut guard) = lock.lock() {
            *guard = Some((Instant::now(), closed));
        }
        closed
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn is_bluetooth_headset_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("airpods")
        || lower.contains("bluetooth")
        || lower.contains("buds")
        || lower.contains("beats")
        || lower.contains("sony wh-")
        || lower.contains("bose")
        || lower.contains("hands-free")
}

/// Resolves the effective input device name according to clamshell & AirPods policies.
/// Zero-cost fast path (`<1µs`) when no custom mic, clamshell mic, or AirPods policy is active.
pub fn resolve_effective_mic_device(
    preferred: Option<&str>,
    clamshell_mic: Option<&str>,
    airpods_mode_enabled: bool,
) -> Option<String> {
    let pref = preferred.map(str::trim).filter(|s| !s.is_empty());
    let clam = clamshell_mic.map(str::trim).filter(|s| !s.is_empty());
    if pref.is_none() && clam.is_none() && !airpods_mode_enabled {
        return None;
    }
    let available = list_input_devices();
    let clamshell_closed = if clam.is_some() {
        is_macos_clamshell_closed()
    } else {
        false
    };
    resolve_effective_mic_from_list(
        &available,
        pref,
        clam,
        airpods_mode_enabled,
        clamshell_closed,
    )
}

pub fn resolve_effective_mic_from_list(
    available: &[String],
    preferred: Option<&str>,
    clamshell_mic: Option<&str>,
    airpods_mode_enabled: bool,
    clamshell_closed: bool,
) -> Option<String> {
    if clamshell_closed {
        if let Some(cm) = clamshell_mic.filter(|s| !s.trim().is_empty()) {
            if available.iter().any(|d| d == cm) {
                return Some(cm.to_string());
            }
        }
        // When lid is closed without explicit clamshell mic, pick first non-built-in mic if present
        if let Some(ext) = available.iter().find(|d| {
            let l = d.to_ascii_lowercase();
            !l.contains("macbook")
                && !l.contains("built-in")
                && (!airpods_mode_enabled || !is_bluetooth_headset_name(d))
        }) {
            return Some(ext.clone());
        }
    }

    if let Some(pref) = preferred.filter(|s| !s.trim().is_empty()) {
        if available.iter().any(|d| d == pref)
            && !(airpods_mode_enabled && is_bluetooth_headset_name(pref))
        {
            return Some(pref.to_string());
        }
    }

    if airpods_mode_enabled {
        // Prefer MacBook / Built-in / USB microphone over Bluetooth HFP
        if let Some(non_bt) = available.iter().find(|d| !is_bluetooth_headset_name(d)) {
            return Some(non_bt.clone());
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avoids_airpods_and_switches_on_clamshell() {
        let devs = vec![
            "AirPods Pro".to_string(),
            "MacBook Pro Microphone".to_string(),
            "Shure MV7 USB".to_string(),
        ];
        assert_eq!(
            resolve_effective_mic_from_list(
                &devs,
                Some("AirPods Pro"),
                Some("Shure MV7 USB"),
                true,
                false
            ),
            Some("MacBook Pro Microphone".to_string())
        );
        assert_eq!(
            resolve_effective_mic_from_list(&devs, None, Some("Shure MV7 USB"), true, true),
            Some("Shure MV7 USB".to_string())
        );
    }
}
