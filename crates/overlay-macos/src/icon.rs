//! Native macOS target application icon extraction (`NSRunningApplication::icon`)
//! producing both Retina premultiplied BGRA bitmaps for CoreGraphics capsules and
//! compact `data:image/png;base64,...` URLs for the standalone rewrite popup.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, AnyThread};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSRunningApplication, NSWorkspace,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapContextCreate, CGBitmapContextCreateImage,
    CGBitmapContextGetBytesPerRow, CGBitmapContextGetData, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, CGInterpolationQuality,
};
use objc2_foundation::{NSDictionary, NSString};
use overlay_core::canvas::RgbaBitmap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr::{null, null_mut, NonNull};
use std::sync::{Arc, Mutex, OnceLock};

static APP_ICON_DATA_URL_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

/// Extracts a crisp `size_px x size_px` premultiplied BGRA8888 icon for `pid`.
pub fn extract_app_icon_bitmap(pid: i32, size_px: u32) -> Option<RgbaBitmap> {
    let (_, bytes) = render_pid_icon_resized(pid, size_px)?;
    Some(RgbaBitmap {
        width: size_px,
        height: size_px,
        bgra_premul: Arc::new(bytes),
    })
}

/// Extracts a compact `48x48` PNG `data:image/png;base64,...` icon URL for `pid`
/// suitable for embedding directly in the standalone rewrite popup header.
pub fn extract_app_icon_png_data_url(pid: i32) -> Option<String> {
    let (cg_img, _) = render_pid_icon_resized(pid, 48)?;
    cg_image_to_png_data_url(&cg_img)
}

/// Extracts a cached `40x40` PNG `data:image/png;base64,...` icon URL for a macOS app
/// by localized/display/bundle name (works for both running and installed-but-closed apps).
pub fn extract_app_icon_by_name_png_data_url(app_name: &str) -> Option<String> {
    let target = app_name.trim();
    if target.is_empty() {
        return None;
    }
    let cache_key = target.to_lowercase();
    let cache = APP_ICON_DATA_URL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return Some(hit.clone());
        }
    }

    let ns_image = find_ns_image_for_app_name(target)?;
    let (cg_img, _) = render_ns_image_resized(&ns_image, 40)?;
    let data_url = cg_image_to_png_data_url(&cg_img)?;

    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, data_url.clone());
    }
    Some(data_url)
}

fn find_ns_image_for_app_name(target: &str) -> Option<Retained<NSImage>> {
    let target_lower = target.to_lowercase();
    let workspace = NSWorkspace::sharedWorkspace();

    // 1. Check currently running apps first (handles localized names & helper bundles cleanly)
    let running = workspace.runningApplications();
    for app in running.iter() {
        let name_matches = app
            .localizedName()
            .map(|n| n.to_string().to_lowercase() == target_lower)
            .unwrap_or(false);
        let bundle_matches = if name_matches {
            true
        } else {
            let url_raw: *mut AnyObject = unsafe { msg_send![&*app, bundleURL] };
            if url_raw.is_null() {
                false
            } else {
                let path_opt: Option<Retained<NSString>> = unsafe { msg_send![url_raw, path] };
                path_opt
                    .and_then(|p| {
                        PathBuf::from(p.to_string())
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_lowercase() == target_lower)
                    })
                    .unwrap_or(false)
            }
        };
        if bundle_matches {
            if let Some(icon) = app.icon() {
                return Some(icon);
            }
        }
    }

    // 2. Ask LaunchServices via NSWorkspace.fullPathForApplication:
    let ns_target = NSString::from_str(target);
    let full_path: Option<Retained<NSString>> =
        unsafe { msg_send![&*workspace, fullPathForApplication: &*ns_target] };
    if let Some(path) = full_path {
        if !path.to_string().is_empty() {
            return Some(workspace.iconForFile(&path));
        }
    }

    // 3. Scan standard macOS application directories (stem match + localized Finder display name)
    let mut dirs: Vec<PathBuf> = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/Applications/Utilities"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.insert(1, PathBuf::from(home).join("Applications"));
    }

    let fm: Option<Retained<AnyObject>> =
        unsafe { msg_send![class!(NSFileManager), defaultManager] };

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("app") {
                continue;
            }
            let stem_match = p
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase() == target_lower)
                .unwrap_or(false);
            let path_str = p.to_string_lossy();
            let ns_path = NSString::from_str(&path_str);
            let display_match = if stem_match {
                true
            } else if let Some(ref fm_obj) = fm {
                let disp: Option<Retained<NSString>> =
                    unsafe { msg_send![&**fm_obj, displayNameAtPath: &*ns_path] };
                disp.map(|d| {
                    let s = d.to_string();
                    let stripped = s.strip_suffix(".app").unwrap_or(&s);
                    stripped.to_lowercase() == target_lower
                })
                .unwrap_or(false)
            } else {
                false
            };
            if display_match {
                return Some(workspace.iconForFile(&ns_path));
            }
        }
    }

    None
}

fn cg_image_to_png_data_url(cg_img: &CGImage) -> Option<String> {
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), cg_img);
    let props = NSDictionary::new();
    let png_data =
        unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }?;
    let bytes = png_data.to_vec();
    if bytes.is_empty() {
        return None;
    }
    Some(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

fn render_pid_icon_resized(pid: i32, size_px: u32) -> Option<(CFRetained<CGImage>, Vec<u8>)> {
    if pid <= 0 || size_px == 0 {
        return None;
    }
    let app: Option<Retained<NSRunningApplication>> = unsafe {
        msg_send![
            class!(NSRunningApplication),
            runningApplicationWithProcessIdentifier: pid
        ]
    };
    let app = app?;
    let ns_image = app.icon()?;
    render_ns_image_resized(&ns_image, size_px)
}

fn render_ns_image_resized(
    ns_image: &NSImage,
    size_px: u32,
) -> Option<(CFRetained<CGImage>, Vec<u8>)> {
    if size_px == 0 {
        return None;
    }
    let mut proposed = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(size_px as f64, size_px as f64),
    );
    let src_cg_raw: *mut CGImage = unsafe {
        msg_send![
            ns_image,
            CGImageForProposedRect: &mut proposed as *mut CGRect,
            context: null::<AnyObject>(),
            hints: null::<AnyObject>()
        ]
    };
    let src_cg = unsafe { CFRetained::retain(NonNull::new(src_cg_raw)?) };

    let bytes_per_row = (size_px as usize).checked_mul(4)?;
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let bitmap_info =
        CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;

    let ctx = unsafe {
        CGBitmapContextCreate(
            null_mut(),
            size_px as usize,
            size_px as usize,
            8,
            bytes_per_row,
            Some(&space),
            bitmap_info,
        )?
    };

    let dst_rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(size_px as f64, size_px as f64),
    );
    CGContext::clear_rect(Some(&ctx), dst_rect);
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::High);
    CGContext::draw_image(Some(&ctx), dst_rect, Some(&src_cg));

    let data = CGBitmapContextGetData(Some(&ctx)) as *const u8;
    if data.is_null() {
        return None;
    }
    let stride = CGBitmapContextGetBytesPerRow(Some(&ctx));
    let mut out = Vec::with_capacity((size_px as usize) * (size_px as usize) * 4);
    unsafe {
        for y in 0..size_px as usize {
            let row = std::slice::from_raw_parts(data.add(y * stride), size_px as usize * 4);
            out.extend_from_slice(row);
        }
    }
    let resized_cg = CGBitmapContextCreateImage(Some(&ctx))?;
    Some((resized_cg, out))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
