//! A2: Accessibility snapshot of the focused editable element.
//!
//! Mirrors the status taxonomy used by Vokie's `editable-text-snapshot`
//! (`available` / `permission_denied` / `no_focused_element` / `not_editable`
//! / `value_unavailable` / `too_large` / `native_unavailable`) so failures
//! surface as stable codes instead of free-form strings. This snapshot is the
//! "pre-insert state" hook the later paste_tx reliable-paste phase will verify
//! against.

use serde::Serialize;

/// Stable failure/success codes for editor snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotStatus {
    /// Success code, kept for the serialized status contract (paste_tx receipts);
    /// the Rust API signals success via `Ok` instead.
    #[allow(dead_code)]
    Available,
    PermissionDenied,
    NoFocusedElement,
    NotEditable,
    ValueUnavailable,
    TooLarge,
    NativeUnavailable,
}

impl SnapshotStatus {
    pub fn code(self) -> &'static str {
        match self {
            SnapshotStatus::Available => "available",
            SnapshotStatus::PermissionDenied => "permission_denied",
            SnapshotStatus::NoFocusedElement => "no_focused_element",
            SnapshotStatus::NotEditable => "not_editable",
            SnapshotStatus::ValueUnavailable => "value_unavailable",
            SnapshotStatus::TooLarge => "too_large",
            SnapshotStatus::NativeUnavailable => "native_unavailable",
        }
    }
}

/// AX roles considered user-editable text targets.
const EDITABLE_ROLES: &[&str] = &["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"];

/// Reject AXValue payloads larger than this (chars) before splitting.
pub const SNAPSHOT_MAX_CHARS: usize = 100_000;

/// Maximum length (in Unicode scalar values) returned when reading selected text.
pub const SELECTED_TEXT_MAX_CHARS: usize = 20_000;

#[cfg(target_os = "macos")]
const AX_WARM_TIMEOUT_SECS: f32 = 0.5;

fn is_editable_role(role: &str) -> bool {
    EDITABLE_ROLES.iter().any(|r| r.eq_ignore_ascii_case(role))
}

/// Returns true if `pid` is a valid external process id eligible for AX pre-warming.
pub(crate) fn is_warmable_pid(pid: i32, self_pid: i32) -> bool {
    pid > 0 && pid != self_pid
}

/// Truncate `text` to at most `max_chars` Unicode scalar values without splitting
/// multi-byte UTF-8 sequences.
pub(crate) fn truncate_selected_text(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => text[..byte_idx].to_string(),
        None => text.to_string(),
    }
}

/// Extract a UTF-16 `(location, length)` slice from `text`, capped at `max_chars`.
/// Returns `None` if the range is invalid or empty.
pub(crate) fn extract_utf16_slice(
    text: &str,
    location_utf16: i64,
    length_utf16: i64,
    max_chars: usize,
) -> Option<String> {
    if location_utf16 < 0 || length_utf16 <= 0 || max_chars == 0 {
        return None;
    }
    let start_u16 = location_utf16 as usize;
    let end_u16 = start_u16.saturating_add(length_utf16 as usize);
    let start_char = utf16_offset_to_char_index(text, start_u16);
    let end_char = utf16_offset_to_char_index(text, end_u16);
    if end_char <= start_char {
        return None;
    }
    let take_chars = (end_char - start_char).min(max_chars);
    let sliced: String = text.chars().skip(start_char).take(take_chars).collect();
    if sliced.is_empty() {
        None
    } else {
        Some(sliced)
    }
}

/// Interpret an `AXMarkedTextRange` CFRange `(location, length)`.
/// Composition is active only when location is valid (non-negative and not `NSNotFound`)
/// and length is strictly positive.
pub(crate) fn is_marked_range_composing(location: i64, length: i64) -> bool {
    location >= 0 && location != i64::MAX && length > 0
}

/// Best-effort UTF-16 `(location, length)` fallback when `AXSelectedTextMarkerRange`
/// succeeded in WebKit/Blink but marker-to-index APIs were unavailable.
pub(crate) fn fallback_selection_range_from_text(
    full_text: &str,
    selected_text: Option<&str>,
) -> (i64, i64) {
    if let Some(sel) = selected_text {
        if !sel.is_empty() {
            if let Some(byte_idx) = full_text.find(sel) {
                let loc = full_text[..byte_idx].encode_utf16().count() as i64;
                let len = sel.encode_utf16().count() as i64;
                return (loc, len);
            }
        }
    }
    (full_text.encode_utf16().count() as i64, 0)
}

/// A snapshot of the focused editable element at one instant.
#[derive(Debug, Clone, Serialize)]
pub struct EditableSnapshot {
    /// AX role of the element (e.g. `AXTextArea`).
    pub role: String,
    /// Hex identity of the element (AXUIElementGetHash), for change detection.
    pub element_id: String,
    /// Full text content of the element.
    pub full_text: String,
    /// Selection start as a UTF-16 code-unit offset (raw AX semantics).
    pub selection_location_utf16: i64,
    /// Selection length as a UTF-16 code-unit offset (raw AX semantics).
    pub selection_length_utf16: i64,
    /// Caret/selection start converted to a `char` index into `full_text`.
    pub cursor_char: usize,
    /// Whether the focused element currently has active IME pre-edit (marked) text.
    pub is_composing: bool,
}

impl EditableSnapshot {
    /// Split full text into the parts before/after the caret (char-accurate).
    pub fn split_at_cursor(&self) -> (String, String) {
        let chars: Vec<char> = self.full_text.chars().collect();
        let pos = self.cursor_char.min(chars.len());
        (chars[..pos].iter().collect(), chars[pos..].iter().collect())
    }

    /// Return the currently selected text slice (capped at `SELECTED_TEXT_MAX_CHARS`),
    /// or `None` when the selection is collapsed or invalid.
    #[allow(dead_code)]
    pub fn selected_text(&self) -> Option<String> {
        extract_utf16_slice(
            &self.full_text,
            self.selection_location_utf16,
            self.selection_length_utf16,
            SELECTED_TEXT_MAX_CHARS,
        )
    }
}

/// Convert a UTF-16 code-unit offset into a `char` (Unicode scalar) index.
/// Offsets landing inside a surrogate pair snap to the pair's start.
fn utf16_offset_to_char_index(text: &str, utf16_offset: usize) -> usize {
    let mut remaining = utf16_offset;
    let mut char_index = 0;
    for ch in text.chars() {
        if remaining == 0 {
            break;
        }
        let width = ch.len_utf16();
        if remaining < width {
            break;
        }
        remaining -= width;
        char_index += 1;
    }
    char_index
}

#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct AxCFRange {
    location: i64,
    length: i64,
}

/// RAII wrapper for an owned CoreFoundation object (Create/Copy rule).
/// Guarantees `CFRelease` on every exit path and never releases null pointers.
#[cfg(target_os = "macos")]
struct CfGuard(*mut std::ffi::c_void);

#[cfg(target_os = "macos")]
impl CfGuard {
    unsafe fn new(ptr: *mut std::ffi::c_void) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(ptr))
        }
    }

    fn as_ptr(&self) -> *mut std::ffi::c_void {
        self.0
    }

    /// Relinquish ownership without releasing (e.g. transfer to `wrap_under_create_rule`).
    fn into_raw(self) -> *mut std::ffi::c_void {
        let ptr = self.0;
        std::mem::forget(self);
        ptr
    }
}

#[cfg(target_os = "macos")]
impl Drop for CfGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                core_foundation::base::CFRelease(self.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_ax_ffi {
    use core_foundation::base::CFTypeID;
    use core_foundation::string::CFStringRef;
    use std::ffi::c_void;
    use std::sync::OnceLock;

    // kAXValueCFRangeType
    pub const K_AX_VALUE_CF_RANGE_TYPE: u32 = 4;
    // AXError codes we need to interpret
    pub const K_AX_ERROR_FAILURE: i32 = -25200;
    pub const K_AX_ERROR_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
    pub const K_AX_ERROR_API_DISABLED: i32 = -25211;
    pub const K_AX_ERROR_NO_VALUE: i32 = -25212;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
        pub fn AXUIElementCreateSystemWide() -> *mut c_void;
        pub fn AXUIElementCreateApplication(pid: i32) -> *mut c_void;
        pub fn AXUIElementSetAttributeValue(
            element: *mut c_void,
            attribute: CFStringRef,
            value: *const c_void,
        ) -> i32;
        pub fn AXUIElementSetMessagingTimeout(element: *mut c_void, timeout_in_seconds: f32)
            -> i32;
        pub fn AXUIElementCopyAttributeValue(
            element: *mut c_void,
            attribute: CFStringRef,
            value: *mut *mut c_void,
        ) -> i32;
        pub fn AXUIElementCopyParameterizedAttributeValue(
            element: *mut c_void,
            parameterized_attribute: CFStringRef,
            parameter: *const c_void,
            result: *mut *mut c_void,
        ) -> i32;
        pub fn AXValueGetTypeID() -> CFTypeID;
        pub fn AXValueGetValue(value: *mut c_void, value_type: u32, value_ptr: *mut c_void)
            -> bool;
    }

    #[link(name = "System")]
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::os::raw::c_char) -> *mut c_void;
    }

    unsafe fn resolve_symbol(name: &std::ffi::CStr) -> Option<*mut c_void> {
        // RTLD_DEFAULT = (void *) -2
        let sym = dlsym(-2isize as *mut c_void, name.as_ptr());
        if sym.is_null() {
            None
        } else {
            Some(sym)
        }
    }

    // Private/semi-public AX symbols resolved at runtime via dlsym so missing
    // SDK stubs never break linking and unavailable symbols degrade cleanly.
    pub type AxGetHashFn = unsafe extern "C" fn(element: *mut c_void, hash: *mut usize) -> i32;
    pub type AxMarkerRangeGetTypeIdFn = unsafe extern "C" fn() -> CFTypeID;
    pub type AxMarkerRangeCopyMarkerFn = unsafe extern "C" fn(range: *const c_void) -> *mut c_void;
    pub type AxMarkerRangeCreateFn = unsafe extern "C" fn(
        allocator: *const c_void,
        start_marker: *const c_void,
        end_marker: *const c_void,
    ) -> *mut c_void;

    pub fn ax_get_hash() -> Option<AxGetHashFn> {
        static CACHED: OnceLock<Option<AxGetHashFn>> = OnceLock::new();
        *CACHED.get_or_init(|| unsafe {
            resolve_symbol(c"AXUIElementGetHash")
                .map(|sym| std::mem::transmute::<*mut c_void, AxGetHashFn>(sym))
        })
    }

    pub fn ax_text_marker_range_get_type_id() -> Option<AxMarkerRangeGetTypeIdFn> {
        static CACHED: OnceLock<Option<AxMarkerRangeGetTypeIdFn>> = OnceLock::new();
        *CACHED.get_or_init(|| unsafe {
            resolve_symbol(c"AXTextMarkerRangeGetTypeID")
                .map(|sym| std::mem::transmute::<*mut c_void, AxMarkerRangeGetTypeIdFn>(sym))
        })
    }

    pub fn ax_text_marker_range_copy_start_marker() -> Option<AxMarkerRangeCopyMarkerFn> {
        static CACHED: OnceLock<Option<AxMarkerRangeCopyMarkerFn>> = OnceLock::new();
        *CACHED.get_or_init(|| unsafe {
            resolve_symbol(c"AXTextMarkerRangeCopyStartMarker")
                .map(|sym| std::mem::transmute::<*mut c_void, AxMarkerRangeCopyMarkerFn>(sym))
        })
    }

    pub fn ax_text_marker_range_copy_end_marker() -> Option<AxMarkerRangeCopyMarkerFn> {
        static CACHED: OnceLock<Option<AxMarkerRangeCopyMarkerFn>> = OnceLock::new();
        *CACHED.get_or_init(|| unsafe {
            resolve_symbol(c"AXTextMarkerRangeCopyEndMarker")
                .map(|sym| std::mem::transmute::<*mut c_void, AxMarkerRangeCopyMarkerFn>(sym))
        })
    }

    pub fn ax_text_marker_range_create() -> Option<AxMarkerRangeCreateFn> {
        static CACHED: OnceLock<Option<AxMarkerRangeCreateFn>> = OnceLock::new();
        *CACHED.get_or_init(|| unsafe {
            resolve_symbol(c"AXTextMarkerRangeCreate")
                .map(|sym| std::mem::transmute::<*mut c_void, AxMarkerRangeCreateFn>(sym))
        })
    }
}

/// Pre-warm macOS Accessibility tree for Chromium/Electron/WebKit applications
/// by setting `AXManualAccessibility = kCFBooleanTrue` on the target application's
/// `AXUIElement`. Returns `true` if the attribute was accepted.
///
/// Safely rejects non-positive PIDs and Votype's own PID. On non-macOS this is
/// a safe no-op returning `false`.
#[cfg(target_os = "macos")]
pub fn warm_application_accessibility(pid: i32) -> bool {
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::string::CFString;
    use macos_ax_ffi::*;
    use std::ffi::c_void;

    if !is_warmable_pid(pid, std::process::id() as i32) {
        return false;
    }
    if unsafe { !AXIsProcessTrusted() } {
        return false;
    }

    unsafe {
        let Some(app_element) = CfGuard::new(AXUIElementCreateApplication(pid)) else {
            return false;
        };
        let _ = AXUIElementSetMessagingTimeout(app_element.as_ptr(), AX_WARM_TIMEOUT_SECS);
        let attr = CFString::new("AXManualAccessibility");
        let val = CFBoolean::true_value();
        let err = AXUIElementSetAttributeValue(
            app_element.as_ptr(),
            attr.as_concrete_TypeRef(),
            val.as_concrete_TypeRef() as *const c_void,
        );
        if err == 0 {
            log::debug!("[AxSnapshot] warmed AXManualAccessibility for pid {}", pid);
            true
        } else {
            log::debug!(
                "[AxSnapshot] AXManualAccessibility not applied for pid {} (AXError={})",
                pid,
                err
            );
            false
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn warm_application_accessibility(_pid: i32) -> bool {
    false
}

#[cfg(target_os = "macos")]
unsafe fn extract_cf_range(value: &CfGuard) -> Option<AxCFRange> {
    use core_foundation::base::CFGetTypeID;
    use macos_ax_ffi::*;
    use std::ffi::c_void;

    if CFGetTypeID(value.as_ptr() as *const _) != AXValueGetTypeID() {
        return None;
    }
    let mut range = AxCFRange {
        location: 0,
        length: 0,
    };
    let extracted = AXValueGetValue(
        value.as_ptr(),
        K_AX_VALUE_CF_RANGE_TYPE,
        &mut range as *mut _ as *mut c_void,
    );
    if extracted {
        Some(range)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
unsafe fn is_valid_text_marker_range(value: &CfGuard) -> bool {
    use core_foundation::base::CFGetTypeID;
    match macos_ax_ffi::ax_text_marker_range_get_type_id() {
        Some(get_type_id) => CFGetTypeID(value.as_ptr() as *const _) == get_type_id(),
        None => true,
    }
}

/// WebKit/Blink fallback when standard `AXSelectedTextRange` fails.
/// Queries `AXSelectedTextMarkerRange` and resolves `(location, length)` via
/// marker index/prefix attributes or text-matching fallback.
#[cfg(target_os = "macos")]
unsafe fn resolve_selection_via_marker_range(
    element: *mut std::ffi::c_void,
    full_text: &str,
) -> Option<AxCFRange> {
    use macos_ax_ffi::*;
    use std::ptr;

    let marker_range = copy_attribute_guarded(element, "AXSelectedTextMarkerRange").ok()?;
    if !is_valid_text_marker_range(&marker_range) {
        return None;
    }

    let selected_text = copy_string_parameterized_attribute(
        element,
        "AXStringForTextMarkerRange",
        marker_range.as_ptr(),
    )
    .map(|s| truncate_selected_text(&s, SELECTED_TEXT_MAX_CHARS));

    let selected_u16_len = selected_text
        .as_deref()
        .map(|s| s.encode_utf16().count() as i64)
        .or_else(|| {
            copy_i64_parameterized_attribute(
                element,
                "AXLengthForTextMarkerRange",
                marker_range.as_ptr(),
            )
            .filter(|&len| len >= 0)
        })
        .unwrap_or(0);

    if let Some(copy_start) = ax_text_marker_range_copy_start_marker() {
        if let Some(start_marker) = CfGuard::new(copy_start(marker_range.as_ptr())) {
            // 1. Direct index query (supported by WebKit & Chromium Blink).
            if let Some(start_idx) = copy_i64_parameterized_attribute(
                element,
                "AXIndexForTextMarker",
                start_marker.as_ptr(),
            ) {
                if start_idx >= 0 {
                    let length = ax_text_marker_range_copy_end_marker()
                        .and_then(|copy_end| CfGuard::new(copy_end(marker_range.as_ptr())))
                        .and_then(|end_marker| {
                            copy_i64_parameterized_attribute(
                                element,
                                "AXIndexForTextMarker",
                                end_marker.as_ptr(),
                            )
                        })
                        .filter(|&end_idx| end_idx >= start_idx)
                        .map(|end_idx| end_idx - start_idx)
                        .unwrap_or(selected_u16_len);

                    return Some(AxCFRange {
                        location: start_idx,
                        length,
                    });
                }
            }

            // 2. Prefix string measurement from document start marker to selection start marker.
            if let Some(create_range) = ax_text_marker_range_create() {
                if let Ok(doc_start) = copy_attribute_guarded(element, "AXStartTextMarker") {
                    if let Some(prefix_range) = CfGuard::new(create_range(
                        ptr::null(),
                        doc_start.as_ptr(),
                        start_marker.as_ptr(),
                    )) {
                        if let Some(prefix) = copy_string_parameterized_attribute(
                            element,
                            "AXStringForTextMarkerRange",
                            prefix_range.as_ptr(),
                        ) {
                            return Some(AxCFRange {
                                location: prefix.encode_utf16().count() as i64,
                                length: selected_u16_len,
                            });
                        }
                    }
                }
            }
        }
    }

    // 3. Text-matching fallback when marker-to-index APIs are absent.
    let (location, length) =
        fallback_selection_range_from_text(full_text, selected_text.as_deref());
    Some(AxCFRange { location, length })
}

/// Detect whether `element` currently has active CJK/IME pre-edit (marked) text.
#[cfg(target_os = "macos")]
unsafe fn detect_element_composing(element: *mut std::ffi::c_void) -> bool {
    if element.is_null() {
        return false;
    }

    // 1. Standard AppKit / Chromium AXMarkedTextRange (CFRange)
    if let Ok(marked_range_val) = copy_attribute_guarded(element, "AXMarkedTextRange") {
        if let Some(range) = extract_cf_range(&marked_range_val) {
            if is_marked_range_composing(range.location, range.length) {
                return true;
            }
        }
    }

    // 2. WebKit / Blink marker-based AXMarkedTextMarkerRange fallback
    if let Ok(marker_range) = copy_attribute_guarded(element, "AXMarkedTextMarkerRange") {
        if is_valid_text_marker_range(&marker_range) {
            if let Some(len) = copy_i64_parameterized_attribute(
                element,
                "AXLengthForTextMarkerRange",
                marker_range.as_ptr(),
            ) {
                if len > 0 {
                    return true;
                }
            } else if let Some(text) = copy_string_parameterized_attribute(
                element,
                "AXStringForTextMarkerRange",
                marker_range.as_ptr(),
            ) {
                if !text.is_empty() {
                    return true;
                }
            }
        }
    }

    // 3. Direct AXMarkedText string fallback (used by some custom/Qt widgets)
    if let Some(text) = copy_string_attribute(element, "AXMarkedText") {
        if !text.is_empty() {
            return true;
        }
    }

    false
}

/// Returns `true` if the currently focused UI element has an active IME
/// pre-edit / composition range (e.g., Chinese Pinyin / Japanese Kana before commit).
#[allow(dead_code)]
#[cfg(target_os = "macos")]
pub fn is_focused_element_composing() -> bool {
    use macos_ax_ffi::*;

    if unsafe { !AXIsProcessTrusted() } {
        return false;
    }

    unsafe {
        let Some(system_element) = CfGuard::new(AXUIElementCreateSystemWide()) else {
            return false;
        };
        let Ok(focused) = copy_attribute_guarded(system_element.as_ptr(), "AXFocusedUIElement")
        else {
            return false;
        };
        detect_element_composing(focused.as_ptr())
    }
}

#[allow(dead_code)]
#[cfg(not(target_os = "macos"))]
pub fn is_focused_element_composing() -> bool {
    false
}

/// Safely read the currently selected text from the focused UI element on macOS,
/// with WebKit/Blink `AXSelectedTextMarkerRange` fallback and a 20,000-char cap.
/// Never reads from `AXSecureTextField`. Returns `None` if unavailable or empty.
#[allow(dead_code)]
#[cfg(target_os = "macos")]
pub fn read_selected_text() -> Option<String> {
    use macos_ax_ffi::*;

    if unsafe { !AXIsProcessTrusted() } {
        return None;
    }

    unsafe {
        let system_element = CfGuard::new(AXUIElementCreateSystemWide())?;
        let focused = copy_attribute_guarded(system_element.as_ptr(), "AXFocusedUIElement").ok()?;

        if let Some(role) = copy_string_attribute(focused.as_ptr(), "AXRole") {
            if role.eq_ignore_ascii_case("AXSecureTextField") {
                return None;
            }
        }

        // 1. Direct AXSelectedText attribute
        if let Some(selected) = copy_string_attribute(focused.as_ptr(), "AXSelectedText") {
            if !selected.is_empty() {
                return Some(truncate_selected_text(&selected, SELECTED_TEXT_MAX_CHARS));
            }
        }

        // 2. Standard AXSelectedTextRange -> AXStringForRange or AXValue UTF-16 slice
        if let Ok(range_val) = copy_attribute_guarded(focused.as_ptr(), "AXSelectedTextRange") {
            if let Some(range) = extract_cf_range(&range_val) {
                if range.location >= 0 && range.length > 0 {
                    if let Some(selected) = copy_string_parameterized_attribute(
                        focused.as_ptr(),
                        "AXStringForRange",
                        range_val.as_ptr(),
                    ) {
                        if !selected.is_empty() {
                            return Some(truncate_selected_text(
                                &selected,
                                SELECTED_TEXT_MAX_CHARS,
                            ));
                        }
                    }
                    if let Some(full_text) = copy_string_attribute(focused.as_ptr(), "AXValue") {
                        if let Some(sliced) = extract_utf16_slice(
                            &full_text,
                            range.location,
                            range.length,
                            SELECTED_TEXT_MAX_CHARS,
                        ) {
                            return Some(sliced);
                        }
                    }
                }
            }
        }

        // 3. WebKit/Blink fallback: AXSelectedTextMarkerRange -> AXStringForTextMarkerRange
        if let Ok(marker_range) =
            copy_attribute_guarded(focused.as_ptr(), "AXSelectedTextMarkerRange")
        {
            if is_valid_text_marker_range(&marker_range) {
                if let Some(selected) = copy_string_parameterized_attribute(
                    focused.as_ptr(),
                    "AXStringForTextMarkerRange",
                    marker_range.as_ptr(),
                ) {
                    if !selected.is_empty() {
                        return Some(truncate_selected_text(&selected, SELECTED_TEXT_MAX_CHARS));
                    }
                }
            }
        }

        None
    }
}

#[allow(dead_code)]
#[cfg(not(target_os = "macos"))]
pub fn read_selected_text() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
pub fn snapshot_focused_editor() -> Result<EditableSnapshot, SnapshotStatus> {
    use macos_ax_ffi::*;

    if unsafe { !AXIsProcessTrusted() } {
        return Err(SnapshotStatus::PermissionDenied);
    }

    unsafe {
        let Some(system_element) = CfGuard::new(AXUIElementCreateSystemWide()) else {
            return Err(SnapshotStatus::NativeUnavailable);
        };

        let focused = match copy_attribute_guarded(system_element.as_ptr(), "AXFocusedUIElement") {
            Ok(v) => v,
            Err(err) => {
                return Err(match err {
                    e if e == K_AX_ERROR_API_DISABLED => SnapshotStatus::PermissionDenied,
                    _ => SnapshotStatus::NoFocusedElement,
                });
            }
        };

        let role = match copy_string_attribute(focused.as_ptr(), "AXRole") {
            Some(role) => role,
            None => return Err(SnapshotStatus::NoFocusedElement),
        };
        if !is_editable_role(&role) {
            return Err(SnapshotStatus::NotEditable);
        }

        let full_text = match copy_string_attribute(focused.as_ptr(), "AXValue") {
            Some(text) => text,
            None => return Err(SnapshotStatus::ValueUnavailable),
        };
        if full_text.chars().count() > SNAPSHOT_MAX_CHARS {
            return Err(SnapshotStatus::TooLarge);
        }

        let range = match copy_attribute_guarded(focused.as_ptr(), "AXSelectedTextRange") {
            Ok(range_val) => match extract_cf_range(&range_val) {
                Some(r) if r.location >= 0 && r.length >= 0 => r,
                _ => match resolve_selection_via_marker_range(focused.as_ptr(), &full_text) {
                    Some(r) if r.location >= 0 && r.length >= 0 => r,
                    _ => return Err(SnapshotStatus::ValueUnavailable),
                },
            },
            Err(err) => {
                if err == K_AX_ERROR_API_DISABLED {
                    return Err(SnapshotStatus::PermissionDenied);
                }
                match resolve_selection_via_marker_range(focused.as_ptr(), &full_text) {
                    Some(r) if r.location >= 0 && r.length >= 0 => r,
                    _ => {
                        return Err(
                            if err == K_AX_ERROR_ATTRIBUTE_UNSUPPORTED || err == K_AX_ERROR_NO_VALUE
                            {
                                SnapshotStatus::NotEditable
                            } else {
                                SnapshotStatus::ValueUnavailable
                            },
                        );
                    }
                }
            }
        };

        let mut hash: usize = 0;
        let element_id = match ax_get_hash() {
            Some(f) if f(focused.as_ptr(), &mut hash) == 0 => format!("{:016x}", hash),
            _ => String::new(),
        };

        let is_composing = detect_element_composing(focused.as_ptr());

        let cursor_char = utf16_offset_to_char_index(&full_text, range.location as usize);
        Ok(EditableSnapshot {
            role,
            element_id,
            full_text,
            selection_location_utf16: range.location,
            selection_length_utf16: range.length,
            cursor_char,
            is_composing,
        })
    }
}

#[cfg(target_os = "macos")]
unsafe fn copy_attribute(
    element: *mut std::ffi::c_void,
    attr: &str,
) -> Result<*mut std::ffi::c_void, i32> {
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;
    use std::ffi::c_void;
    use std::ptr;

    if element.is_null() {
        return Err(macos_ax_ffi::K_AX_ERROR_FAILURE);
    }

    let name = CFString::new(attr);
    let mut value: *mut c_void = ptr::null_mut();
    let err = macos_ax_ffi::AXUIElementCopyAttributeValue(
        element,
        name.as_concrete_TypeRef(),
        &mut value,
    );
    if err == 0 && !value.is_null() {
        Ok(value)
    } else {
        Err(err)
    }
}

#[cfg(target_os = "macos")]
unsafe fn copy_attribute_guarded(
    element: *mut std::ffi::c_void,
    attr: &str,
) -> Result<CfGuard, i32> {
    let raw = copy_attribute(element, attr)?;
    CfGuard::new(raw).ok_or(macos_ax_ffi::K_AX_ERROR_FAILURE)
}

#[cfg(target_os = "macos")]
unsafe fn copy_parameterized_attribute_guarded(
    element: *mut std::ffi::c_void,
    attr: &str,
    param: *const std::ffi::c_void,
) -> Result<CfGuard, i32> {
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;
    use std::ffi::c_void;
    use std::ptr;

    if element.is_null() || param.is_null() {
        return Err(macos_ax_ffi::K_AX_ERROR_FAILURE);
    }

    let name = CFString::new(attr);
    let mut value: *mut c_void = ptr::null_mut();
    let err = macos_ax_ffi::AXUIElementCopyParameterizedAttributeValue(
        element,
        name.as_concrete_TypeRef(),
        param,
        &mut value,
    );
    if err == 0 && !value.is_null() {
        CfGuard::new(value).ok_or(macos_ax_ffi::K_AX_ERROR_FAILURE)
    } else {
        Err(err)
    }
}

#[cfg(target_os = "macos")]
unsafe fn cf_guard_to_string(guard: CfGuard) -> Option<String> {
    use core_foundation::base::{CFGetTypeID, TCFType};
    use core_foundation::string::{CFString, CFStringRef};

    if CFGetTypeID(guard.as_ptr() as *const _) != CFString::type_id() {
        // `guard` drops here and calls CFRelease, preventing leaks on type mismatch.
        return None;
    }
    // wrap_under_create_rule takes ownership; Drop releases the CFString.
    Some(CFString::wrap_under_create_rule(guard.into_raw() as CFStringRef).to_string())
}

#[cfg(target_os = "macos")]
unsafe fn copy_string_attribute(element: *mut std::ffi::c_void, attr: &str) -> Option<String> {
    let guard = copy_attribute_guarded(element, attr).ok()?;
    cf_guard_to_string(guard)
}

#[cfg(target_os = "macos")]
unsafe fn copy_string_parameterized_attribute(
    element: *mut std::ffi::c_void,
    attr: &str,
    param: *const std::ffi::c_void,
) -> Option<String> {
    let guard = copy_parameterized_attribute_guarded(element, attr, param).ok()?;
    cf_guard_to_string(guard)
}

#[cfg(target_os = "macos")]
unsafe fn copy_i64_parameterized_attribute(
    element: *mut std::ffi::c_void,
    attr: &str,
    param: *const std::ffi::c_void,
) -> Option<i64> {
    use core_foundation::base::{CFGetTypeID, TCFType};
    use core_foundation::number::{CFNumber, CFNumberRef};

    let guard = copy_parameterized_attribute_guarded(element, attr, param).ok()?;
    if CFGetTypeID(guard.as_ptr() as *const _) != CFNumber::type_id() {
        // `guard` drops here and calls CFRelease.
        return None;
    }
    CFNumber::wrap_under_create_rule(guard.into_raw() as CFNumberRef).to_i64()
}

#[cfg(not(target_os = "macos"))]
pub fn snapshot_focused_editor() -> Result<EditableSnapshot, SnapshotStatus> {
    Err(SnapshotStatus::NativeUnavailable)
}

/// Default cap on screen-extracted temporary vocabulary terms.
pub const SCREEN_VOCAB_MAX_TERMS: usize = 24;

#[cfg(target_os = "macos")]
const SCREEN_VOCAB_MAX_NODES: usize = 1500;
#[cfg(target_os = "macos")]
const SCREEN_VOCAB_MAX_DEPTH: usize = 40;
#[cfg(target_os = "macos")]
const SCREEN_VOCAB_MAX_BYTES: usize = 32 * 1024;
#[cfg(target_os = "macos")]
const SCREEN_VOCAB_MAX_NODE_BYTES: usize = 4096;
#[cfg(target_os = "macos")]
const SCREEN_VOCAB_DEADLINE_MS: u64 = 150;

const SCREEN_VOCAB_STOPWORDS: &[&str] = &[
    "ok",
    "cancel",
    "save",
    "close",
    "open",
    "edit",
    "delete",
    "remove",
    "add",
    "back",
    "next",
    "done",
    "search",
    "settings",
    "preferences",
    "help",
    "file",
    "view",
    "window",
    "menu",
    "copy",
    "paste",
    "cut",
    "undo",
    "redo",
    "select",
    "all",
    "new",
    "loading",
    "error",
    "warning",
    "info",
    "debug",
    "trace",
    "true",
    "false",
    "null",
    "none",
    "auto",
    "default",
    "enabled",
    "disabled",
    "http",
    "https",
    "localhost",
];

fn is_hex_hash(token: &str) -> bool {
    token.len() >= 8
        && token.chars().all(|c| c.is_ascii_hexdigit())
        && token.chars().any(|c| c.is_ascii_digit())
}

fn is_domain_term_candidate(token: &str, at_sentence_start: bool) -> bool {
    let len = token.chars().count();
    if len < 2 || len > 48 {
        return false;
    }
    if token
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '_')
    {
        return false;
    }
    if is_hex_hash(token) {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if SCREEN_VOCAB_STOPWORDS.contains(&lower.as_str()) {
        return false;
    }

    let has_upper = token.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = token.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    let has_separator = token.contains('_') || token.contains('-') || token.contains('.');

    // 1. CamelCase / PascalCase (internal uppercase after index 0) or mixed with digits/separators
    let has_internal_upper = token.chars().skip(1).any(|c| c.is_ascii_uppercase());
    if (has_internal_upper && has_lower) || (has_digit && (has_upper || has_lower)) {
        return true;
    }
    if has_separator && (has_upper || has_lower) && len >= 3 {
        return true;
    }

    // 2. 2-6 character all-caps acronyms (e.g. ASR, MCP, SQL, Tauri-like? Tauri goes to rule 3)
    if (2..=6).contains(&len) && token.chars().all(|c| c.is_ascii_uppercase()) {
        return true;
    }

    // 3. Capitalized proper nouns away from sentence start
    if !at_sentence_start
        && token.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && has_lower
    {
        return true;
    }

    false
}

/// Extracts high-signal domain terms (CamelCase, acronyms, alphanumeric identifiers,
/// mid-sentence proper nouns) from visible window text. Pure, bounded, and stateless.
pub fn extract_domain_terms(text: &str, max_terms: usize) -> Vec<String> {
    if max_terms == 0 || text.trim().is_empty() {
        return Vec::new();
    }

    let mut result = Vec::new();
    let mut seen_lower = std::collections::HashSet::new();
    let mut at_sentence_start = true;

    for raw_word in text.split_whitespace() {
        let trimmed = raw_word
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.')
            .trim_matches(|c: char| c == '.' || c == '-');
        let ends_sentence = raw_word
            .trim_end()
            .chars()
            .last()
            .is_some_and(|c| matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '\n'));

        if !trimmed.is_empty() && is_domain_term_candidate(trimmed, at_sentence_start) {
            let key = trimmed.to_ascii_lowercase();
            if seen_lower.insert(key) {
                result.push(trimmed.to_string());
                if result.len() >= max_terms {
                    break;
                }
            }
        }

        at_sentence_start = ends_sentence;
    }

    result
}

/// Captures bounded visible text from the current focused application window on macOS
/// and extracts temporary domain terms (never touching password fields or Votype itself).
#[cfg(target_os = "macos")]
pub fn capture_screen_vocabulary(max_terms: usize) -> Vec<String> {
    use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
    use core_foundation::base::{CFGetTypeID, CFRelease, TCFType};
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXUIElementCreateSystemWide() -> *mut c_void;
        fn AXUIElementGetPid(element: *mut c_void, pid: *mut i32) -> i32;
    }

    if max_terms == 0 || unsafe { !AXIsProcessTrusted() } {
        return Vec::new();
    }

    let start = Instant::now();
    let deadline = Duration::from_millis(SCREEN_VOCAB_DEADLINE_MS);
    let self_pid = std::process::id() as i32;
    let mut collected = String::new();

    unsafe {
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return Vec::new();
        }

        let focused_app = match copy_attribute(system, "AXFocusedApplication") {
            Ok(app) => app,
            Err(_) => {
                CFRelease(system);
                return Vec::new();
            }
        };
        CFRelease(system);

        let mut pid: i32 = 0;
        if AXUIElementGetPid(focused_app, &mut pid) == 0 && pid == self_pid {
            CFRelease(focused_app);
            return Vec::new();
        }

        let root = match copy_attribute(focused_app, "AXFocusedWindow") {
            Ok(win) => win,
            Err(_) => {
                CFRelease(focused_app);
                return Vec::new();
            }
        };
        CFRelease(focused_app);

        let mut queue: VecDeque<(*mut c_void, usize)> = VecDeque::new();
        queue.push_back((root, 0));
        let mut visited_nodes = 0usize;

        while let Some((node, depth)) = queue.pop_front() {
            if visited_nodes >= SCREEN_VOCAB_MAX_NODES
                || collected.len() >= SCREEN_VOCAB_MAX_BYTES
                || start.elapsed() >= deadline
            {
                CFRelease(node);
                break;
            }
            visited_nodes += 1;

            let role = copy_string_attribute(node, "AXRole").unwrap_or_default();
            if role.eq_ignore_ascii_case("AXSecureTextField") {
                CFRelease(node);
                continue;
            }

            for attr in ["AXValue", "AXTitle", "AXDescription"] {
                if let Some(val) = copy_string_attribute(node, attr) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && trimmed.len() <= SCREEN_VOCAB_MAX_NODE_BYTES {
                        if !collected.is_empty() {
                            collected.push(' ');
                        }
                        let remaining = SCREEN_VOCAB_MAX_BYTES.saturating_sub(collected.len());
                        if trimmed.len() <= remaining {
                            collected.push_str(trimmed);
                        } else {
                            // Respect UTF-8 boundary when truncating
                            let safe_end = trimmed
                                .char_indices()
                                .take_while(|(idx, ch)| idx + ch.len_utf8() <= remaining)
                                .last()
                                .map(|(idx, ch)| idx + ch.len_utf8())
                                .unwrap_or(0);
                            collected.push_str(&trimmed[..safe_end]);
                        }
                    }
                    if collected.len() >= SCREEN_VOCAB_MAX_BYTES {
                        break;
                    }
                }
            }

            if depth < SCREEN_VOCAB_MAX_DEPTH {
                if let Ok(children_raw) = copy_attribute(node, "AXChildren") {
                    if CFGetTypeID(children_raw as *const _)
                        == core_foundation::array::CFArray::<*const c_void>::type_id()
                    {
                        let arr_ref = children_raw as CFArrayRef;
                        let count = CFArrayGetCount(arr_ref);
                        for idx in 0..count {
                            if queue.len() + visited_nodes >= SCREEN_VOCAB_MAX_NODES {
                                break;
                            }
                            let child = CFArrayGetValueAtIndex(arr_ref, idx) as *mut c_void;
                            if !child.is_null() {
                                core_foundation::base::CFRetain(child as *const _);
                                queue.push_back((child, depth + 1));
                            }
                        }
                    }
                    CFRelease(children_raw);
                }
            }

            CFRelease(node);
        }

        // Release any unvisited nodes remaining in the queue
        while let Some((node, _)) = queue.pop_front() {
            CFRelease(node);
        }
    }

    extract_domain_terms(&collected, max_terms)
}

#[cfg(not(target_os = "macos"))]
pub fn capture_screen_vocabulary(_max_terms: usize) -> Vec<String> {
    Vec::new()
}

/// Captures or reuses a short-lived (15s) ephemeral snapshot of screen domain terms
/// so multiple stages of a single dictation (stream start, batch fallback, LLM post-process)
/// avoid repeating the Accessibility tree traversal. Never persisted to disk.
pub fn capture_screen_vocabulary_cached(max_terms: usize) -> Vec<String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<String>)>>> = OnceLock::new();
    const TTL: Duration = Duration::from_secs(15);

    if max_terms == 0 {
        return Vec::new();
    }

    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some((captured_at, ref terms)) = *guard {
            if captured_at.elapsed() <= TTL {
                return terms.iter().take(max_terms).cloned().collect();
            }
        }
    }

    let fresh = capture_screen_vocabulary(max_terms.max(SCREEN_VOCAB_MAX_TERMS));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((Instant::now(), fresh.clone()));
    }
    fresh.into_iter().take(max_terms).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_match_vokie_taxonomy() {
        assert_eq!(SnapshotStatus::Available.code(), "available");
        assert_eq!(SnapshotStatus::PermissionDenied.code(), "permission_denied");
        assert_eq!(
            SnapshotStatus::NoFocusedElement.code(),
            "no_focused_element"
        );
        assert_eq!(SnapshotStatus::NotEditable.code(), "not_editable");
        assert_eq!(SnapshotStatus::ValueUnavailable.code(), "value_unavailable");
        assert_eq!(SnapshotStatus::TooLarge.code(), "too_large");
        assert_eq!(
            SnapshotStatus::NativeUnavailable.code(),
            "native_unavailable"
        );
    }

    #[test]
    fn editable_roles_accepted_case_insensitive() {
        assert!(is_editable_role("AXTextArea"));
        assert!(is_editable_role("axtextfield"));
        assert!(is_editable_role("AXComboBox"));
        assert!(is_editable_role("AXSearchField"));
        assert!(!is_editable_role("AXButton"));
        assert!(!is_editable_role("AXStaticText"));
        assert!(!is_editable_role(""));
    }

    #[test]
    fn utf16_offset_maps_surrogates() {
        // "a😀b": utf-16 widths 1, 2, 1
        let text = "a\u{1F600}b";
        assert_eq!(utf16_offset_to_char_index(text, 0), 0);
        assert_eq!(utf16_offset_to_char_index(text, 1), 1);
        assert_eq!(utf16_offset_to_char_index(text, 3), 2);
        assert_eq!(utf16_offset_to_char_index(text, 4), 3);
        // offset inside the surrogate pair snaps to the pair start
        assert_eq!(utf16_offset_to_char_index(text, 2), 1);
        // beyond the end clamps to the last char index
        assert_eq!(utf16_offset_to_char_index(text, 99), 3);
    }

    #[test]
    fn split_at_cursor_is_char_accurate() {
        let snap = EditableSnapshot {
            role: "AXTextArea".into(),
            element_id: "0000000000000000".into(),
            full_text: "前😀后".into(),
            selection_location_utf16: 3, // after the emoji pair
            selection_length_utf16: 0,
            cursor_char: utf16_offset_to_char_index("前😀后", 3),
            is_composing: false,
        };
        let (before, after) = snap.split_at_cursor();
        assert_eq!(before, "前\u{1F600}");
        assert_eq!(after, "后");
    }

    #[test]
    fn split_clamps_out_of_range_cursor() {
        let snap = EditableSnapshot {
            role: "AXTextArea".into(),
            element_id: String::new(),
            full_text: "abc".into(),
            selection_location_utf16: 500,
            selection_length_utf16: 0,
            cursor_char: 500,
            is_composing: false,
        };
        let (before, after) = snap.split_at_cursor();
        assert_eq!(before, "abc");
        assert!(after.is_empty());
    }

    #[test]
    fn warm_pid_safety_boundaries() {
        assert!(!is_warmable_pid(0, 1000));
        assert!(!is_warmable_pid(-1, 1000));
        assert!(!is_warmable_pid(i32::MIN, 1000));
        assert!(!is_warmable_pid(1000, 1000));
        assert!(is_warmable_pid(1, 1000));
        assert!(is_warmable_pid(4242, 1000));

        // Direct API calls must safely reject invalid & self PIDs without touching AX FFI.
        assert!(!warm_application_accessibility(0));
        assert!(!warm_application_accessibility(-42));
        assert!(!warm_application_accessibility(std::process::id() as i32));
    }

    #[test]
    fn truncate_selected_text_respects_20k_cap_and_utf8_boundaries() {
        assert_eq!(truncate_selected_text("hello", 0), "");
        assert_eq!(truncate_selected_text("你好😀世界", 3), "你好😀");
        assert_eq!(
            truncate_selected_text("short", SELECTED_TEXT_MAX_CHARS),
            "short"
        );

        let oversized: String = "汉".repeat(SELECTED_TEXT_MAX_CHARS + 500);
        let truncated = truncate_selected_text(&oversized, SELECTED_TEXT_MAX_CHARS);
        assert_eq!(truncated.chars().count(), SELECTED_TEXT_MAX_CHARS);
    }

    #[test]
    fn extract_utf16_slice_and_snapshot_selected_text() {
        // "前😀中间后": UTF-16 lengths: 前(1) 😀(2) 中(1) 间(1) 后(1)
        let text = "前\u{1F600}中间后";
        assert_eq!(
            extract_utf16_slice(text, 1, 4, SELECTED_TEXT_MAX_CHARS).as_deref(),
            Some("\u{1F600}中间")
        );
        assert_eq!(
            extract_utf16_slice(text, 0, 0, SELECTED_TEXT_MAX_CHARS),
            None
        );
        assert_eq!(
            extract_utf16_slice(text, -1, 2, SELECTED_TEXT_MAX_CHARS),
            None
        );
        assert_eq!(
            extract_utf16_slice(text, 0, -3, SELECTED_TEXT_MAX_CHARS),
            None
        );
        assert_eq!(
            extract_utf16_slice(text, 1, 4, 2).as_deref(),
            Some("\u{1F600}中")
        );

        let snap = EditableSnapshot {
            role: "AXTextArea".into(),
            element_id: "abcd".into(),
            full_text: text.into(),
            selection_location_utf16: 3,
            selection_length_utf16: 2,
            cursor_char: utf16_offset_to_char_index(text, 3),
            is_composing: false,
        };
        assert_eq!(snap.selected_text().as_deref(), Some("中间"));
    }

    #[test]
    fn marker_range_text_fallback_resolves_utf16_offsets() {
        let full = "Hello 🌍 Cursor编辑器";
        // "Hello " = 6 UTF-16 units, "🌍" = 2, " " = 1 => "Cursor" starts at 9, len 6
        assert_eq!(
            fallback_selection_range_from_text(full, Some("Cursor")),
            (9, 6)
        );
        // Collapsed caret (empty selected text) falls back to end of full_text
        assert_eq!(
            fallback_selection_range_from_text(full, Some("")),
            (full.encode_utf16().count() as i64, 0)
        );
        assert_eq!(
            fallback_selection_range_from_text(full, None),
            (full.encode_utf16().count() as i64, 0)
        );
        // Unmatched selection falls back to end of full_text
        assert_eq!(
            fallback_selection_range_from_text(full, Some("NotPresent")),
            (full.encode_utf16().count() as i64, 0)
        );
    }

    #[test]
    fn marked_range_composing_detection_handles_edge_cases() {
        // Active CJK IME pre-edit: e.g. "nihao" at offset 4 with length 5
        assert!(is_marked_range_composing(0, 1));
        assert!(is_marked_range_composing(4, 5));
        // No pre-edit: zero length, negative length, negative location, or NSNotFound
        assert!(!is_marked_range_composing(0, 0));
        assert!(!is_marked_range_composing(4, 0));
        assert!(!is_marked_range_composing(-1, 3));
        assert!(!is_marked_range_composing(4, -2));
        assert!(!is_marked_range_composing(i64::MAX, 0));
        assert!(!is_marked_range_composing(i64::MAX, 5));
    }

    #[test]
    fn editable_snapshot_serializes_is_composing() {
        let snap = EditableSnapshot {
            role: "AXTextField".into(),
            element_id: "01".into(),
            full_text: "nihao".into(),
            selection_location_utf16: 5,
            selection_length_utf16: 0,
            cursor_char: 5,
            is_composing: true,
        };
        let json = serde_json::to_value(&snap).expect("serialize EditableSnapshot");
        assert_eq!(json["is_composing"], serde_json::Value::Bool(true));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_null_pointer_guards_do_not_crash() {
        unsafe {
            assert!(CfGuard::new(std::ptr::null_mut()).is_none());
            assert!(!detect_element_composing(std::ptr::null_mut()));
            assert!(copy_attribute(std::ptr::null_mut(), "AXRole").is_err());
            assert!(copy_parameterized_attribute_guarded(
                std::ptr::null_mut(),
                "AXStringForTextMarkerRange",
                std::ptr::null()
            )
            .is_err());
        }
    }

    #[test]
    fn extract_domain_terms_captures_camel_acronyms_and_skips_noise() {
        let text = "Hello world. We use TranscriptionCoordinator and Qwen3-ASR via MCP! \
                    Ignore deadbeef1234 or 123456 or Ok Cancel Save. \
                    Also check SQLite and HotwordManager in Votype.";
        let terms = extract_domain_terms(text, SCREEN_VOCAB_MAX_TERMS);
        assert!(terms.contains(&"TranscriptionCoordinator".to_string()));
        assert!(terms.contains(&"Qwen3-ASR".to_string()));
        assert!(terms.contains(&"MCP".to_string()));
        assert!(terms.contains(&"SQLite".to_string()));
        assert!(terms.contains(&"HotwordManager".to_string()));
        assert!(terms.contains(&"Votype".to_string()));
        // Sentence-start ordinary word & stopwords & hex hashes excluded
        assert!(!terms.contains(&"Hello".to_string()));
        assert!(!terms.contains(&"deadbeef1234".to_string()));
        assert!(!terms.contains(&"123456".to_string()));
        assert!(!terms.contains(&"Cancel".to_string()));
    }

    #[test]
    fn extract_domain_terms_respects_cap() {
        let words: Vec<String> = (0..40).map(|i| format!("MyService{i}")).collect();
        let terms = extract_domain_terms(&words.join(" "), 24);
        assert_eq!(terms.len(), 24);
    }
}
