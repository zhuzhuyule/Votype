//! macOS native paste transaction backend using `NSPasteboard` (text + image + multi-type
//! preservation), Carbon `IsSecureEventInputEnabled()`, `NSWorkspace` frontmost PID, and
//! physical CoreGraphics `Cmd+V` key events (safe off-main-thread without triggering TIS crash).

use crate::error::{CoreError, CoreResult};
use crate::paste::{ClipboardPayload, ClipboardSnapshot, FocusContext, PasteBackend};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSPasteboard, NSPasteboardItem,
    NSRunningApplication, NSWorkspace,
};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};
use objc2_foundation::{NSArray, NSData, NSString};
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const std::ffi::c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;
const K_CF_NUMBER_FLOAT64_TYPE: isize = 6;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

const KEYCODE_V: u16 = 9;

#[derive(Debug, Default)]
pub struct MacOsPasteBackend;

impl MacOsPasteBackend {
    pub fn is_secure_event_input_enabled() -> bool {
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    pub fn is_accessibility_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    /// Direct Unicode keystroke typing backend (`direct_type` paste method) that bypasses
    /// `NSPasteboard` entirely via CoreGraphics `keyboard_set_unicode_string` UTF-16 chunks.
    pub fn type_text_directly(text: &str, expected_pid: Option<i32>) -> CoreResult<()> {
        if !Self::is_accessibility_trusted() {
            return Err(CoreError::SecurityBlocked(
                "未授予 macOS 辅助功能权限，无法直接模拟键入".into(),
            ));
        }
        if Self::is_secure_event_input_enabled() {
            return Err(CoreError::SecurityBlocked(
                "检测到密码输入框，拒绝自动键入".into(),
            ));
        }
        if let Some(pid) = expected_pid {
            let focus = Self.probe_focus()?;
            if focus.pid != pid {
                return Err(CoreError::SecurityBlocked(format!(
                    "前台窗口已切换 ({pid} -> {})，已中止直接键入",
                    focus.pid
                )));
            }
        }
        let source = CGEventSource::new(CGEventSourceStateID::Private)
            .or_else(|| CGEventSource::new(CGEventSourceStateID::CombinedSessionState))
            .ok_or_else(|| CoreError::Sidecar("failed to create CGEventSource".into()))?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        for chunk in utf16.chunks(16) {
            let down = CGEvent::new_keyboard_event(Some(&source), 0, true)
                .ok_or_else(|| CoreError::Sidecar("failed to create unicode keyDown".into()))?;
            let up = CGEvent::new_keyboard_event(Some(&source), 0, false)
                .ok_or_else(|| CoreError::Sidecar("failed to create unicode keyUp".into()))?;
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(&down), chunk.len() as _, chunk.as_ptr());
                CGEvent::keyboard_set_unicode_string(Some(&up), chunk.len() as _, chunk.as_ptr());
            }
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
            std::thread::sleep(Duration::from_millis(6));
        }
        Ok(())
    }

    /// Checks whether `pid` is still a live regular desktop application and returns its localized name.
    pub fn is_regular_app_running(pid: i32) -> Option<String> {
        if pid <= 0 {
            return None;
        }
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        if app.isTerminated() || app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            return None;
        }
        let name = app
            .localizedName()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("PID {pid}"));
        Some(name)
    }

    /// Queries macOS WindowServer's front-to-back window stack to find the topmost visible
    /// regular desktop application window behind `self_pid` (i.e. the exact app the user just
    /// switched from into Votype). Zero background polling and no Screen Recording needed.
    pub fn find_previous_regular_app(self_pid: i32) -> Option<(i32, String)> {
        unsafe {
            let list = CGWindowListCopyWindowInfo(
                K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
                0,
            );
            if list.is_null() {
                return None;
            }
            let key_layer = CFStringCreateWithCString(
                std::ptr::null(),
                c"kCGWindowLayer".as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );
            let key_pid = CFStringCreateWithCString(
                std::ptr::null(),
                c"kCGWindowOwnerPID".as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );
            let key_alpha = CFStringCreateWithCString(
                std::ptr::null(),
                c"kCGWindowAlpha".as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );

            let mut found = None;
            let count = CFArrayGetCount(list);
            for idx in 0..count {
                let dict = CFArrayGetValueAtIndex(list, idx);
                if dict.is_null() {
                    continue;
                }
                let mut layer: i32 = -1;
                let layer_ref = CFDictionaryGetValue(dict, key_layer);
                if layer_ref.is_null()
                    || !CFNumberGetValue(
                        layer_ref,
                        K_CF_NUMBER_SINT32_TYPE,
                        (&mut layer as *mut i32).cast(),
                    )
                    || layer != 0
                {
                    continue;
                }
                let alpha_ref = CFDictionaryGetValue(dict, key_alpha);
                if !alpha_ref.is_null() {
                    let mut alpha: f64 = 1.0;
                    if CFNumberGetValue(
                        alpha_ref,
                        K_CF_NUMBER_FLOAT64_TYPE,
                        (&mut alpha as *mut f64).cast(),
                    ) && alpha <= 0.01
                    {
                        continue;
                    }
                }
                let mut pid: i32 = 0;
                let pid_ref = CFDictionaryGetValue(dict, key_pid);
                if pid_ref.is_null()
                    || !CFNumberGetValue(
                        pid_ref,
                        K_CF_NUMBER_SINT32_TYPE,
                        (&mut pid as *mut i32).cast(),
                    )
                    || pid <= 0
                    || pid == self_pid
                {
                    continue;
                }
                if let Some(name) = Self::is_regular_app_running(pid) {
                    found = Some((pid, name));
                    break;
                }
            }

            if !key_layer.is_null() {
                CFRelease(key_layer);
            }
            if !key_pid.is_null() {
                CFRelease(key_pid);
            }
            if !key_alpha.is_null() {
                CFRelease(key_alpha);
            }
            CFRelease(list);
            found
        }
    }

    /// Triggers immediate activation of `target_pid` (most reliable when called while
    /// our app is still frontmost before tearing down a popup window).
    #[allow(deprecated)]
    pub fn activate_pid_now(target_pid: i32) -> bool {
        if target_pid <= 0 {
            return false;
        }
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(target_pid)
        {
            let opts = NSApplicationActivationOptions::ActivateAllWindows
                | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
            return app.activateWithOptions(opts);
        }
        false
    }

    /// Explicitly returns macOS foreground focus to `target_pid` (e.g. after closing
    /// the standalone rewrite popup) and waits up to `max_wait` for it to become frontmost.
    pub fn activate_pid_and_wait(target_pid: i32, max_wait: Duration) -> bool {
        if target_pid <= 0 {
            return false;
        }
        let _ = Self::activate_pid_now(target_pid);

        let deadline = Instant::now() + max_wait;
        let ws = NSWorkspace::sharedWorkspace();
        loop {
            if let Some(front) = ws.frontmostApplication() {
                if front.processIdentifier() == target_pid {
                    // Allow Electron/WebView/Terminal windows to finish restoring key focus before Cmd+V
                    std::thread::sleep(Duration::from_millis(90));
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

impl PasteBackend for MacOsPasteBackend {
    fn probe_focus(&self) -> CoreResult<FocusContext> {
        let workspace = NSWorkspace::sharedWorkspace();
        let front = workspace.frontmostApplication();
        let (pid, app_name, bundle_id) = match front {
            Some(app) => {
                let pid = app.processIdentifier();
                let name = app
                    .localizedName()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let bid = app.bundleIdentifier().map(|s| s.to_string());
                (pid, name, bid)
            }
            None => (0, String::new(), None),
        };
        Ok(FocusContext {
            pid,
            app_name,
            bundle_id,
            is_secure_field: Self::is_secure_event_input_enabled(),
            is_focused_editable: true,
        })
    }

    fn snapshot_clipboard(&self) -> CoreResult<ClipboardSnapshot> {
        let pb = NSPasteboard::generalPasteboard();
        let change_count = pb.changeCount() as i64;
        let mut items_out: Vec<Vec<(String, Vec<u8>)>> = Vec::new();

        if let Some(items) = pb.pasteboardItems() {
            for item in items.iter() {
                let mut pairs = Vec::new();
                let types = item.types();
                for ty in types.iter() {
                    if let Some(data) = item.dataForType(&ty) {
                        pairs.push((ty.to_string(), data.to_vec()));
                    }
                }
                if !pairs.is_empty() {
                    items_out.push(pairs);
                }
            }
        }

        let payload = if items_out.is_empty() {
            ClipboardPayload::Empty
        } else {
            ClipboardPayload::MultiTypeItems(items_out)
        };
        Ok(ClipboardSnapshot {
            change_count,
            payload,
        })
    }

    fn write_plain_text(&self, text: &str) -> CoreResult<i64> {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        let ns_str = NSString::from_str(text);
        let uti = NSString::from_str("public.utf8-plain-text");
        if !pb.setString_forType(&ns_str, &uti) {
            let item = NSPasteboardItem::new();
            let _ = item.setString_forType(&ns_str, &uti);
            let arr = NSArray::from_retained_slice(&[item]);
            let _ = unsafe { pb.writeObjects(&*(&*arr as *const _ as *const NSArray<_>)) };
        }
        Ok(pb.changeCount() as i64)
    }

    fn current_change_count(&self) -> i64 {
        let pb = NSPasteboard::generalPasteboard();
        pb.changeCount() as i64
    }

    fn restore_clipboard(&self, snapshot: &ClipboardSnapshot) -> CoreResult<()> {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        match &snapshot.payload {
            ClipboardPayload::Empty => Ok(()),
            ClipboardPayload::Text(s) => {
                let ns_str = NSString::from_str(s);
                let uti = NSString::from_str("public.utf8-plain-text");
                let _ = pb.setString_forType(&ns_str, &uti);
                Ok(())
            }
            ClipboardPayload::ImagePng(bytes) => {
                let data = NSData::with_bytes(bytes);
                let uti = NSString::from_str("public.png");
                let _ = pb.setData_forType(Some(&data), &uti);
                Ok(())
            }
            ClipboardPayload::MultiTypeItems(items) => {
                let mut ns_items: Vec<Retained<NSPasteboardItem>> = Vec::with_capacity(items.len());
                for item_pairs in items {
                    let item = NSPasteboardItem::new();
                    for (ty, bytes) in item_pairs {
                        let ns_ty = NSString::from_str(ty);
                        let ns_data = NSData::with_bytes(bytes);
                        let _ = item.setData_forType(&ns_data, &ns_ty);
                    }
                    ns_items.push(item);
                }
                let arr = NSArray::from_retained_slice(&ns_items);
                // Safe cast: NSPasteboardItem conforms to NSPasteboardWriting
                let _ = unsafe { pb.writeObjects(&*(&*arr as *const _ as *const NSArray<_>)) };
                Ok(())
            }
        }
    }

    fn trigger_paste_shortcut(&self) -> CoreResult<()> {
        if !Self::is_accessibility_trusted() {
            return Err(CoreError::SecurityBlocked(
                "未授予 macOS 辅助功能权限，已自动改用剪贴板兜底".into(),
            ));
        }
        // Use Private event source so lingering physical modifiers (e.g. from Cmd+Enter)
        // never corrupt the synthetic Cmd+V paste event.
        let source = CGEventSource::new(CGEventSourceStateID::Private)
            .or_else(|| CGEventSource::new(CGEventSourceStateID::CombinedSessionState))
            .ok_or_else(|| CoreError::Sidecar("failed to create CGEventSource".into()))?;
        let down = CGEvent::new_keyboard_event(Some(&source), KEYCODE_V, true)
            .ok_or_else(|| CoreError::Sidecar("failed to create keyDown CGEvent".into()))?;
        let up = CGEvent::new_keyboard_event(Some(&source), KEYCODE_V, false)
            .ok_or_else(|| CoreError::Sidecar("failed to create keyUp CGEvent".into()))?;
        CGEvent::set_flags(Some(&down), CGEventFlags::MaskCommand);
        CGEvent::set_flags(Some(&up), CGEventFlags::MaskCommand);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
        std::thread::sleep(Duration::from_millis(15));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
        Ok(())
    }
}
