//! Native macOS frosted glass backdrop (`NSVisualEffectView`) + single-channel
//! 8-bit alpha mask generated off the main thread on `votype-overlay-render`.

use crate::commit::SendableCgImage;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSImage, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowOrderingMode, NSWorkspace,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGContext, CGImage, CGImageAlphaInfo, CGPath,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use overlay_core::canvas::GlassMask;
use std::ptr::{null, null_mut};

/// Renders a single-channel 8-bit AlphaOnly `CGImage` matching `mask` inside
/// a `logical_w x logical_h` surface at `scale`. Safe to call on background render thread.
pub fn render_glass_mask(
    mask: GlassMask,
    logical_w: f32,
    logical_h: f32,
    scale: f64,
) -> Option<CFRetained<CGImage>> {
    let width_px = (logical_w.ceil().max(1.0) as f64 * scale).round() as usize;
    let height_px = (logical_h.ceil().max(1.0) as f64 * scale).round() as usize;
    if width_px == 0 || height_px == 0 || width_px > 8192 || height_px > 8192 {
        return None;
    }

    let ctx = unsafe {
        CGBitmapContextCreate(
            null_mut(),
            width_px,
            height_px,
            8,
            width_px,
            None,
            CGImageAlphaInfo::Only.0,
        )?
    };

    CGContext::clear_rect(
        Some(&ctx),
        CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width_px as f64, height_px as f64),
        ),
    );
    CGContext::translate_ctm(Some(&ctx), 0.0, height_px as f64);
    CGContext::scale_ctm(Some(&ctx), scale, -scale);
    CGContext::set_should_antialias(Some(&ctx), true);
    CGContext::set_alpha(Some(&ctx), 1.0);

    let cg_rect = CGRect::new(
        CGPoint::new(mask.rect.x as f64, mask.rect.y as f64),
        CGSize::new(mask.rect.width as f64, mask.rect.height as f64),
    );
    let r = (mask.radius as f64)
        .min(mask.rect.width as f64 * 0.5)
        .min(mask.rect.height as f64 * 0.5)
        .max(0.0);
    let path = unsafe { CGPath::with_rounded_rect(cg_rect, r, r, null()) };
    CGContext::add_path(Some(&ctx), Some(&path));
    CGContext::fill_path(Some(&ctx));

    CGBitmapContextCreateImage(Some(&ctx))
}

/// Geometry-keyed cache owned by the background render thread so steady frames
/// reuse the immutable `CGImage` mask without re-rasterizing.
#[derive(Default)]
pub struct GlassMaskCache {
    last_key: Option<(u32, u32, i32, i32, i32, i32, i32)>,
    last_img: Option<CFRetained<CGImage>>,
}

impl GlassMaskCache {
    pub fn get(
        &mut self,
        mask: Option<GlassMask>,
        logical_w: f32,
        logical_h: f32,
        scale: f64,
    ) -> Option<SendableCgImage> {
        let mask = mask?;
        let key = (
            (logical_w * 4.0).round() as u32,
            (logical_h * 4.0).round() as u32,
            (mask.rect.x * 4.0).round() as i32,
            (mask.rect.y * 4.0).round() as i32,
            (mask.rect.width * 4.0).round() as i32,
            (mask.rect.height * 4.0).round() as i32,
            (mask.radius * 4.0).round() as i32,
        );
        if self.last_key != Some(key) {
            self.last_img = render_glass_mask(mask, logical_w, logical_h, scale);
            self.last_key = Some(key);
        }
        self.last_img.clone().map(SendableCgImage)
    }
}

/// Main-thread manager for an `NSVisualEffectView` placed behind `draw_view`.
#[derive(Default)]
pub struct GlassBackdrop {
    view: Option<Retained<NSVisualEffectView>>,
    appearance_applied: bool,
    last_mask_key: Option<(usize, u32, u32)>,
}

impl GlassBackdrop {
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        panel: &NSWindow,
        root: &NSView,
        draw: &NSView,
        mask: Option<&SendableCgImage>,
        logical_w: f64,
        logical_h: f64,
        mtm: MainThreadMarker,
    ) {
        if !self.appearance_applied {
            unsafe {
                panel.setAppearance(NSAppearance::appearanceNamed(NSAppearanceNameAqua).as_deref());
            }
            self.appearance_applied = true;
        }

        let reduce_transparency =
            NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency();
        let Some(mask) = mask.filter(|_| !reduce_transparency) else {
            if let Some(view) = self.view.take() {
                view.removeFromSuperview();
            }
            self.last_mask_key = None;
            return;
        };

        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(logical_w, logical_h));
        let view = self.view.get_or_insert_with(|| {
            let v = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
            v.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            v.setState(NSVisualEffectState::Active);
            v.setMaterial(NSVisualEffectMaterial::Popover);
            root.addSubview_positioned_relativeTo(&v, NSWindowOrderingMode::Below, Some(draw));
            v
        });

        if view.frame() != frame {
            view.setFrame(frame);
        }

        let key = (
            CFRetained::as_ptr(&mask.0).as_ptr() as usize,
            logical_w.round() as u32,
            logical_h.round() as u32,
        );
        if self.last_mask_key != Some(key) {
            let ns_img = NSImage::initWithCGImage_size(
                NSImage::alloc(),
                &mask.0,
                NSSize::new(logical_w, logical_h),
            );
            view.setMaskImage(Some(&ns_img));
            self.last_mask_key = Some(key);
        }
    }
}
