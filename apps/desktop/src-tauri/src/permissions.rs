//! Real-time macOS TCC permission checks & native prompts (Accessibility + Microphone),
//! with cross-platform fallback stubs for Windows/Linux.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    pub microphone: String,
    pub microphone_granted: bool,
    pub accessibility_granted: bool,
    pub is_dev_mode: bool,
    pub executable_path: String,
    pub signing_hint: Option<String>,
}

pub fn check_permissions() -> PermissionStatus {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let is_dev_mode = cfg!(debug_assertions) || !exe.contains(".app/Contents/MacOS/");

    #[cfg(target_os = "macos")]
    {
        let microphone = macos_impl::microphone_status().to_string();
        let microphone_granted = microphone == "granted";
        let accessibility_granted = macos_impl::is_accessibility_trusted();
        let signing_hint = if !accessibility_granted || !microphone_granted {
            if is_dev_mode {
                Some("当前处于 Dev 开发模式，macOS 权限会归属到启动它的终端/IDE（如 Ghostty/Cursor/iTerm2），无需重复清理签名缓存。".into())
            } else {
                Some("若系统设置中已勾选但仍显示未授权，通常是旧版临时签名缓存失效：请先在列表中选中 Votype 点「-」移除，再点击「请求授权」重新勾选。".into())
            }
        } else {
            None
        };
        PermissionStatus {
            microphone,
            microphone_granted,
            accessibility_granted,
            is_dev_mode,
            executable_path: exe,
            signing_hint,
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        PermissionStatus {
            microphone: "granted".into(),
            microphone_granted: true,
            accessibility_granted: true,
            is_dev_mode,
            executable_path: exe,
            signing_hint: None,
        }
    }
}

pub fn request_permission(kind: &str) -> PermissionStatus {
    #[cfg(target_os = "macos")]
    match kind {
        "accessibility" => {
            macos_impl::prompt_accessibility();
            if !macos_impl::is_accessibility_trusted() {
                open_privacy_pane("accessibility");
            }
        }
        "microphone" => {
            let st = macos_impl::microphone_status();
            if st == "not_determined" {
                macos_impl::request_microphone_async();
            } else if st != "granted" {
                open_privacy_pane("microphone");
            }
        }
        other => open_privacy_pane(other),
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
    }

    check_permissions()
}

pub fn open_privacy_pane(pane: &str) {
    #[cfg(target_os = "macos")]
    {
        let url = match pane {
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            "accessibility" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            "screen" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security",
        };
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pane;
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, Bool};
    use objc2_foundation::NSString;
    use std::ffi::c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {}

    pub fn is_accessibility_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    pub fn prompt_accessibility() -> bool {
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks as *const c_void,
                &raw const kCFTypeDictionaryValueCallBacks as *const c_void,
            );
            if dict.is_null() {
                return AXIsProcessTrusted();
            }
            let trusted = AXIsProcessTrustedWithOptions(dict);
            CFRelease(dict);
            trusted
        }
    }

    pub fn microphone_status() -> &'static str {
        let Some(cls) = AnyClass::get(c"AVCaptureDevice") else {
            return "unknown";
        };
        let media_type = NSString::from_str("soun");
        let status: isize =
            unsafe { msg_send![cls, authorizationStatusForMediaType: &*media_type] };
        match status {
            0 => "not_determined",
            1 => "restricted",
            2 => "denied",
            3 => "granted",
            _ => "unknown",
        }
    }

    pub fn request_microphone_async() {
        let Some(cls) = AnyClass::get(c"AVCaptureDevice") else {
            return;
        };
        let media_type = NSString::from_str("soun");
        let block = RcBlock::new(|_granted: Bool| {});
        unsafe {
            let _: () = msg_send![
                cls,
                requestAccessForMediaType: &*media_type,
                completionHandler: &*block
            ];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_probe_returns_valid_status_without_prompting() {
        let st = check_permissions();
        assert!(!st.microphone.is_empty());
        assert!(!st.executable_path.is_empty());
    }
}
