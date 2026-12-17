//! Cross-platform hardware keyboard form-factor & national key-legend detection.
//!
//! - macOS: Queries Carbon HIToolbox (`LMGetKbdType` / `KBGetLayoutType` for ANSI vs ISO vs JIS)
//!   and Text Input Sources (`TISCopyCurrentKeyboardLayoutInputSource` + `UCKeyTranslate`) to
//!   inspect the active country keyboard legends (QWERTY / QWERTZ / AZERTY / etc.).
//! - Windows / Linux: Provides clean cross-platform defaults (`platform: "windows" | "linux"`,
//!   `supports_native_fn: false`) ready for native Win32/XKB hooks.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardLayoutInfo {
    /// `"macos" | "windows" | "linux"`
    pub platform: String,
    /// Physical keyboard form factor: `"ansi" | "iso" | "jis"`
    pub form_factor: String,
    /// Detected layout family from active legends: `"qwerty" | "qwertz" | "azerty" | "jis"`
    pub layout_family: String,
    /// Localized active input source display name (e.g. `"ABC"`, `"简体拼音"`, `"German"`).
    pub input_source_name: String,
    /// System input source identifier (e.g. `"com.apple.keylayout.ABC"`).
    pub input_source_id: String,
    /// Whether this platform/hardware generally exposes a system-visible Fn/Globe key.
    pub supports_native_fn: bool,
    /// Map of canonical physical key IDs (e.g. `"q"`, `"y"`, `"z"`, `"semicolon"`) to uppercase
    /// characters printed on the user's current national keyboard layout.
    pub key_labels: HashMap<String, String>,
}

pub fn detect_keyboard_layout() -> KeyboardLayoutInfo {
    #[cfg(target_os = "macos")]
    {
        macos::detect()
    }
    #[cfg(target_os = "windows")]
    {
        KeyboardLayoutInfo {
            platform: "windows".into(),
            form_factor: "ansi".into(),
            layout_family: "qwerty".into(),
            input_source_name: "Windows Standard".into(),
            input_source_id: "windows.default".into(),
            supports_native_fn: false,
            key_labels: HashMap::new(),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        KeyboardLayoutInfo {
            platform: "linux".into(),
            form_factor: "ansi".into(),
            layout_family: "qwerty".into(),
            input_source_name: "Standard XKB".into(),
            input_source_id: "linux.default".into(),
            supports_native_fn: false,
            key_labels: HashMap::new(),
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::KeyboardLayoutInfo;
    use std::collections::HashMap;
    use std::ffi::{c_char, c_void, CStr};

    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFDataRef = *const c_void;
    type TISInputSourceRef = *const c_void;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_UC_KEY_ACTION_DISPLAY: u16 = 3;
    const K_UC_KEY_TRANSLATE_NO_DEAD_KEYS_BIT: u32 = 0;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn LMGetKbdType() -> u8;
        fn KBGetLayoutType(i_keyboard_type: i16) -> u32;
        fn TISCopyCurrentKeyboardInputSource() -> TISInputSourceRef;
        fn TISCopyCurrentKeyboardLayoutInputSource() -> TISInputSourceRef;
        fn TISGetInputSourceProperty(
            input_source: TISInputSourceRef,
            property_key: CFStringRef,
        ) -> CFTypeRef;
        fn UCKeyTranslate(
            key_layout_ptr: *const c_void,
            virtual_key_code: u16,
            key_action: u16,
            modifier_key_state: u32,
            keyboard_type: u32,
            key_translate_options: u32,
            dead_key_state: *mut u32,
            max_string_length: usize,
            actual_string_length: *mut usize,
            unicode_string: *mut u16,
        ) -> i32;

        static kTISPropertyInputSourceID: CFStringRef;
        static kTISPropertyLocalizedName: CFStringRef;
        static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> bool;
        fn CFDataGetBytePtr(the_data: CFDataRef) -> *const u8;
    }

    fn cf_string_to_rust(s: CFStringRef) -> Option<String> {
        if s.is_null() {
            return None;
        }
        let mut buf = [0i8; 256];
        let ok = unsafe {
            CFStringGetCString(
                s,
                buf.as_mut_ptr(),
                buf.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
            )
        };
        if !ok {
            return None;
        }
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr()) };
        Some(cstr.to_string_lossy().into_owned())
    }

    /// Physical ANSI virtual keycodes mapped to our canonical VirtualKeyboard IDs.
    const PHYSICAL_KEY_MAP: &[(&str, u16)] = &[
        ("`", 50),
        ("1", 18),
        ("2", 19),
        ("3", 20),
        ("4", 21),
        ("5", 23),
        ("6", 22),
        ("7", 26),
        ("8", 28),
        ("9", 25),
        ("0", 29),
        ("-", 27),
        ("=", 24),
        ("q", 12),
        ("w", 13),
        ("e", 14),
        ("r", 15),
        ("t", 17),
        ("y", 16),
        ("u", 32),
        ("i", 34),
        ("o", 31),
        ("p", 35),
        ("[", 33),
        ("]", 30),
        ("\\", 42),
        ("a", 0),
        ("s", 1),
        ("d", 2),
        ("f", 3),
        ("g", 5),
        ("h", 4),
        ("j", 38),
        ("k", 40),
        ("l", 37),
        (";", 41),
        ("'", 39),
        ("z", 6),
        ("x", 7),
        ("c", 8),
        ("v", 9),
        ("b", 11),
        ("n", 45),
        ("m", 46),
        (",", 43),
        (".", 47),
        ("/", 44),
        ("iso_extra", 10),
    ];

    pub fn detect() -> KeyboardLayoutInfo {
        let kbd_type = unsafe { LMGetKbdType() };
        let layout_type = unsafe { KBGetLayoutType(kbd_type as i16) };
        let form_factor = match layout_type {
            1 => "iso",
            2 => "jis",
            _ => "ansi",
        }
        .to_string();

        let current_src = unsafe { TISCopyCurrentKeyboardInputSource() };
        let input_source_id = if !current_src.is_null() {
            let prop = unsafe { TISGetInputSourceProperty(current_src, kTISPropertyInputSourceID) };
            cf_string_to_rust(prop).unwrap_or_else(|| "com.apple.keylayout.ABC".into())
        } else {
            "com.apple.keylayout.ABC".into()
        };
        let input_source_name = if !current_src.is_null() {
            let prop = unsafe { TISGetInputSourceProperty(current_src, kTISPropertyLocalizedName) };
            cf_string_to_rust(prop).unwrap_or_else(|| "ABC".into())
        } else {
            "ABC".into()
        };
        if !current_src.is_null() {
            unsafe { CFRelease(current_src) };
        }

        let mut key_labels = HashMap::new();
        let layout_src = unsafe { TISCopyCurrentKeyboardLayoutInputSource() };
        if !layout_src.is_null() {
            let data_ref =
                unsafe { TISGetInputSourceProperty(layout_src, kTISPropertyUnicodeKeyLayoutData) };
            if !data_ref.is_null() {
                let layout_ptr = unsafe { CFDataGetBytePtr(data_ref) } as *const c_void;
                if !layout_ptr.is_null() {
                    for &(key_id, vk) in PHYSICAL_KEY_MAP {
                        let mut dead_state: u32 = 0;
                        let mut chars = [0u16; 8];
                        let mut len: usize = 0;
                        let status = unsafe {
                            UCKeyTranslate(
                                layout_ptr,
                                vk,
                                K_UC_KEY_ACTION_DISPLAY,
                                0,
                                kbd_type as u32,
                                1 << K_UC_KEY_TRANSLATE_NO_DEAD_KEYS_BIT,
                                &mut dead_state,
                                chars.len(),
                                &mut len,
                                chars.as_mut_ptr(),
                            )
                        };
                        if status == 0 && len > 0 {
                            if let Ok(s) = String::from_utf16(&chars[..len]) {
                                let trimmed = s.trim();
                                if !trimmed.is_empty() && !trimmed.chars().any(|c| c.is_control()) {
                                    key_labels.insert(key_id.to_string(), trimmed.to_uppercase());
                                }
                            }
                        }
                    }
                }
            }
            unsafe { CFRelease(layout_src) };
        }

        let layout_family = if form_factor == "jis" {
            "jis"
        } else if key_labels.get("q").map(String::as_str) == Some("A")
            && key_labels.get("w").map(String::as_str) == Some("Z")
        {
            "azerty"
        } else if key_labels.get("y").map(String::as_str) == Some("Z")
            && key_labels.get("z").map(String::as_str) == Some("Y")
        {
            "qwertz"
        } else {
            "qwerty"
        }
        .to_string();

        KeyboardLayoutInfo {
            platform: "macos".into(),
            form_factor,
            layout_family,
            input_source_name,
            input_source_id,
            supports_native_fn: true,
            key_labels,
        }
    }
}
