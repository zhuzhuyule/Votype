//! Offscreen premultiplied BGRA `CGBitmapContext` renderer owned strictly by the
//! dedicated overlay render thread. Produces immutable `CFRetained<CGImage>` snapshots
//! with Apple-grade outside-only elevation shadows, specular inner rims, and smooth
//! `DestinationIn` alpha-faded text viewports.

use crate::ct::CoreTextEngine;
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapContextCreate, CGBitmapContextCreateImage,
    CGBitmapContextGetBytesPerRow, CGBitmapContextGetData, CGBlendMode, CGColor,
    CGColorRenderingIntent, CGColorSpace, CGContext, CGDataProvider, CGGradient,
    CGGradientDrawingOptions, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, CGLineCap, CGLineJoin, CGPath,
};
use overlay_core::canvas::{DrawCommand, FramePlan, Rgba, RgbaBitmap};
use overlay_core::geom::PxRect;
use std::cell::RefCell;
use std::ptr::{null, null_mut};

thread_local! {
    /// Cached sRGB `CGColorSpace` on the render thread (avoids recreating color space per draw cmd).
    static SRGB_SPACE: RefCell<Option<CFRetained<CGColorSpace>>> = const { RefCell::new(None) };
    /// Reusable offscreen `CGBitmapContext` matching the latest `(width_px, height_px)` so 50 FPS
    /// frames avoid allocating & zeroing ~760 KB pixel buffers on every single frame.
    static REUSABLE_CANVAS: RefCell<Option<(u32, u32, CFRetained<CGContext>)>> =
        const { RefCell::new(None) };
}

fn cached_srgb_space() -> Option<CFRetained<CGColorSpace>> {
    SRGB_SPACE.with(|slot| {
        if let Some(ref sp) = *slot.borrow() {
            return Some(sp.clone());
        }
        let sp = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
        *slot.borrow_mut() = Some(sp.clone());
        Some(sp)
    })
}

fn acquire_bitmap_context(width_px: u32, height_px: u32) -> Option<CFRetained<CGContext>> {
    REUSABLE_CANVAS.with(|slot| {
        if let Some((w, h, ref ctx)) = *slot.borrow() {
            if w == width_px && h == height_px {
                return Some(ctx.clone());
            }
        }
        let bytes_per_row = (width_px as usize).checked_mul(4)?;
        let space = cached_srgb_space()?;
        let bitmap_info =
            CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
        let ctx = unsafe {
            CGBitmapContextCreate(
                null_mut(),
                width_px as usize,
                height_px as usize,
                8,
                bytes_per_row,
                Some(&space),
                bitmap_info,
            )?
        };
        *slot.borrow_mut() = Some((width_px, height_px, ctx.clone()));
        Some(ctx)
    })
}

pub struct OffscreenRenderResult {
    pub image: CFRetained<CGImage>,
    pub width_px: u32,
    pub height_px: u32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub non_transparent_pixels: usize,
}

pub struct CgCanvas {
    ctx: CFRetained<CGContext>,
    width_px: u32,
    height_px: u32,
    scale: f64,
}

impl CgCanvas {
    pub fn new(logical_w: f32, logical_h: f32, scale: f64) -> Option<Self> {
        let width_px = (logical_w.ceil().max(1.0) as f64 * scale).round() as u32;
        let height_px = (logical_h.ceil().max(1.0) as f64 * scale).round() as u32;
        if width_px == 0 || height_px == 0 {
            return None;
        }
        let ctx = acquire_bitmap_context(width_px, height_px)?;
        Some(Self {
            ctx,
            width_px,
            height_px,
            scale,
        })
    }

    /// Renders `plan` and counts non-transparent pixels (used by headless rendering verification tests).
    pub fn render_plan(plan: &FramePlan, scale: f64) -> Option<OffscreenRenderResult> {
        Self::render_plan_with_metrics(plan, scale, true)
    }

    /// Fast production render path: reuses thread-local bitmap context/font/color-space caches
    /// and skips the full-buffer 190k-pixel alpha scan (~5-10x less per-frame CPU work).
    pub fn render_plan_fast(plan: &FramePlan, scale: f64) -> Option<OffscreenRenderResult> {
        Self::render_plan_with_metrics(plan, scale, false)
    }

    fn render_plan_with_metrics(
        plan: &FramePlan,
        scale: f64,
        measure_non_transparent: bool,
    ) -> Option<OffscreenRenderResult> {
        if plan.width <= 0.0 || plan.height <= 0.0 {
            return None;
        }
        let canvas = Self::new(plan.width, plan.height, scale)?;
        let ctx = &canvas.ctx;

        // Clear and configure top-left DIP coordinate space
        let full_px = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(canvas.width_px as f64, canvas.height_px as f64),
        );
        CGContext::clear_rect(Some(ctx), full_px);
        CGContext::save_g_state(Some(ctx));
        CGContext::translate_ctm(Some(ctx), 0.0, canvas.height_px as f64);
        CGContext::scale_ctm(Some(ctx), canvas.scale, -canvas.scale);
        CGContext::set_should_antialias(Some(ctx), true);
        CGContext::set_allows_font_smoothing(Some(ctx), true);

        let mut fade_stack: Vec<(PxRect, f32, f32)> = Vec::new();
        for cmd in &plan.commands {
            execute_draw_cmd(ctx, cmd, canvas.scale, &mut fade_stack);
        }
        CGContext::restore_g_state(Some(ctx));

        let non_transparent_pixels = if measure_non_transparent {
            count_non_transparent_pixels(ctx, canvas.width_px, canvas.height_px)
        } else {
            0
        };
        let image = CGBitmapContextCreateImage(Some(ctx))?;

        Some(OffscreenRenderResult {
            image,
            width_px: canvas.width_px,
            height_px: canvas.height_px,
            logical_width: plan.width,
            logical_height: plan.height,
            non_transparent_pixels,
        })
    }
}

fn set_fill_rgba(ctx: &CGContext, c: Rgba) {
    CGContext::set_rgb_fill_color(Some(ctx), c.r as f64, c.g as f64, c.b as f64, c.a as f64);
}

fn set_stroke_rgba(ctx: &CGContext, c: Rgba, width: f32) {
    CGContext::set_rgb_stroke_color(Some(ctx), c.r as f64, c.g as f64, c.b as f64, c.a as f64);
    CGContext::set_line_width(Some(ctx), width as f64);
}

fn rounded_path(rect: PxRect, radius: f32) -> CFRetained<CGPath> {
    let cg_rect = CGRect::new(
        CGPoint::new(rect.x as f64, rect.y as f64),
        CGSize::new(rect.width as f64, rect.height as f64),
    );
    let r = (radius as f64)
        .min(rect.width as f64 * 0.5)
        .min(rect.height as f64 * 0.5)
        .max(0.0);
    unsafe { CGPath::with_rounded_rect(cg_rect, r, r, null()) }
}

fn execute_draw_cmd(
    ctx: &CGContext,
    cmd: &DrawCommand,
    scale: f64,
    fade_stack: &mut Vec<(PxRect, f32, f32)>,
) {
    match cmd {
        DrawCommand::GlassPill {
            rect,
            radius,
            fill,
            border,
            inner_rim,
            alpha,
        } => {
            let a = alpha.clamp(0.0, 1.0) as f64;
            let outer_path = rounded_path(*rect, *radius);

            // 1. Two-tier Apple elevation shadow rendered cleanly OUTSIDE the glass pill.
            // Shadow offset in CoreGraphics is in default device space (y-up), so negative dy casts downward.
            CGContext::save_g_state(Some(ctx));
            let ambient = CGColor::new_srgb(0.06, 0.09, 0.16, 0.13 * a);
            CGContext::set_shadow_with_color(
                Some(ctx),
                CGSize::new(0.0, -4.5 * scale),
                11.0 * scale,
                Some(&ambient),
            );
            set_fill_rgba(ctx, Rgba::new(1.0, 1.0, 1.0, *alpha));
            CGContext::add_path(Some(ctx), Some(&outer_path));
            CGContext::fill_path(Some(ctx));

            let contact = CGColor::new_srgb(0.06, 0.09, 0.16, 0.08 * a);
            CGContext::set_shadow_with_color(
                Some(ctx),
                CGSize::new(0.0, -1.2 * scale),
                2.8 * scale,
                Some(&contact),
            );
            CGContext::add_path(Some(ctx), Some(&outer_path));
            CGContext::fill_path(Some(ctx));
            CGContext::restore_g_state(Some(ctx));

            // 2. Punch out interior with Clear blend mode so shadows never muddy translucent glass.
            CGContext::save_g_state(Some(ctx));
            CGContext::set_blend_mode(Some(ctx), CGBlendMode::Clear);
            CGContext::add_path(Some(ctx), Some(&outer_path));
            CGContext::fill_path(Some(ctx));
            CGContext::restore_g_state(Some(ctx));

            // 3. Light frosted glass surface tint (lets live NSVisualEffectView blur shine cleanly).
            set_fill_rgba(ctx, fill.with_alpha(fill.a * *alpha));
            CGContext::add_path(Some(ctx), Some(&outer_path));
            CGContext::fill_path(Some(ctx));

            // 4. Subtle bright specular inner highlight rim (1.0px inset).
            if rect.width > 4.0 && rect.height > 4.0 {
                let rim_rect = PxRect::new(
                    rect.x + 1.0,
                    rect.y + 1.0,
                    rect.width - 2.0,
                    rect.height - 2.0,
                );
                let rim_path = rounded_path(rim_rect, (*radius - 1.0).max(0.0));
                set_stroke_rgba(ctx, inner_rim.with_alpha(inner_rim.a * *alpha), 0.75);
                CGContext::add_path(Some(ctx), Some(&rim_path));
                CGContext::stroke_path(Some(ctx));
            }

            // 5. Crisp 1px hairline border (0.5px inset for razor-sharp Retina antialiasing).
            if rect.width > 2.0 && rect.height > 2.0 {
                let border_rect = PxRect::new(
                    rect.x + 0.5,
                    rect.y + 0.5,
                    rect.width - 1.0,
                    rect.height - 1.0,
                );
                let border_path = rounded_path(border_rect, (*radius - 0.5).max(0.0));
                set_stroke_rgba(ctx, border.with_alpha(border.a * *alpha), 1.0);
                CGContext::add_path(Some(ctx), Some(&border_path));
                CGContext::stroke_path(Some(ctx));
            }
        }
        DrawCommand::RoundedRect {
            rect,
            radius,
            fill,
            stroke,
        } => {
            let path = rounded_path(*rect, *radius);
            if let Some(color) = fill {
                set_fill_rgba(ctx, *color);
                CGContext::add_path(Some(ctx), Some(&path));
                CGContext::fill_path(Some(ctx));
            }
            if let Some((color, width)) = stroke {
                set_stroke_rgba(ctx, *color, *width);
                CGContext::add_path(Some(ctx), Some(&path));
                CGContext::stroke_path(Some(ctx));
            }
        }
        DrawCommand::Circle {
            cx,
            cy,
            radius,
            fill,
            stroke,
        } => {
            let d = (*radius as f64) * 2.0;
            let cg_rect = CGRect::new(
                CGPoint::new((*cx - *radius) as f64, (*cy - *radius) as f64),
                CGSize::new(d, d),
            );
            if let Some(color) = fill {
                set_fill_rgba(ctx, *color);
                CGContext::fill_ellipse_in_rect(Some(ctx), cg_rect);
            }
            if let Some((color, width)) = stroke {
                set_stroke_rgba(ctx, *color, *width);
                CGContext::stroke_ellipse_in_rect(Some(ctx), cg_rect);
            }
        }
        DrawCommand::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            color,
        } => {
            set_stroke_rgba(ctx, *color, *width);
            CGContext::set_line_cap(Some(ctx), CGLineCap::Round);
            CGContext::begin_path(Some(ctx));
            CGContext::move_to_point(Some(ctx), *x1 as f64, *y1 as f64);
            CGContext::add_line_to_point(Some(ctx), *x2 as f64, *y2 as f64);
            CGContext::stroke_path(Some(ctx));
        }
        DrawCommand::SmoothStroke {
            points,
            width,
            color,
            closed,
        } => {
            if points.len() < 2 || color.a <= 0.004 || *width <= 0.0 {
                return;
            }
            set_stroke_rgba(ctx, *color, *width);
            CGContext::set_line_cap(Some(ctx), CGLineCap::Round);
            CGContext::set_line_join(Some(ctx), CGLineJoin::Round);
            CGContext::begin_path(Some(ctx));
            if points.len() == 2 {
                CGContext::move_to_point(Some(ctx), points[0].0 as f64, points[0].1 as f64);
                CGContext::add_line_to_point(Some(ctx), points[1].0 as f64, points[1].1 as f64);
            } else if *closed {
                let n = points.len();
                let last = points[n - 1];
                let first = points[0];
                CGContext::move_to_point(
                    Some(ctx),
                    ((last.0 + first.0) * 0.5) as f64,
                    ((last.1 + first.1) * 0.5) as f64,
                );
                for i in 0..n {
                    let cur = points[i];
                    let nxt = points[(i + 1) % n];
                    CGContext::add_quad_curve_to_point(
                        Some(ctx),
                        cur.0 as f64,
                        cur.1 as f64,
                        ((cur.0 + nxt.0) * 0.5) as f64,
                        ((cur.1 + nxt.1) * 0.5) as f64,
                    );
                }
                CGContext::close_path(Some(ctx));
            } else {
                CGContext::move_to_point(Some(ctx), points[0].0 as f64, points[0].1 as f64);
                for i in 1..(points.len() - 1) {
                    let cur = points[i];
                    let nxt = points[i + 1];
                    CGContext::add_quad_curve_to_point(
                        Some(ctx),
                        cur.0 as f64,
                        cur.1 as f64,
                        ((cur.0 + nxt.0) * 0.5) as f64,
                        ((cur.1 + nxt.1) * 0.5) as f64,
                    );
                }
                let last = points[points.len() - 1];
                CGContext::add_line_to_point(Some(ctx), last.0 as f64, last.1 as f64);
            }
            CGContext::stroke_path(Some(ctx));
        }
        DrawCommand::RadialGlow {
            clip_rect,
            clip_radius,
            cx,
            cy,
            radius,
            color,
        } => {
            if color.a <= 0.004 || *radius <= 1.0 {
                return;
            }
            let Some(space) = cached_srgb_space() else {
                return;
            };
            let comps: [f64; 8] = [
                color.r as f64,
                color.g as f64,
                color.b as f64,
                color.a as f64,
                color.r as f64,
                color.g as f64,
                color.b as f64,
                0.0,
            ];
            let locs: [f64; 2] = [0.0, 1.0];
            let Some(grad) = (unsafe {
                CGGradient::with_color_components(Some(&space), comps.as_ptr(), locs.as_ptr(), 2)
            }) else {
                return;
            };
            CGContext::save_g_state(Some(ctx));
            let clip_path = rounded_path(*clip_rect, *clip_radius);
            CGContext::add_path(Some(ctx), Some(&clip_path));
            CGContext::clip(Some(ctx));
            let center = CGPoint::new(*cx as f64, *cy as f64);
            CGContext::draw_radial_gradient(
                Some(ctx),
                Some(&grad),
                center,
                0.0,
                center,
                *radius as f64,
                CGGradientDrawingOptions::empty(),
            );
            CGContext::restore_g_state(Some(ctx));
        }
        DrawCommand::PushClip { rect } => {
            CGContext::save_g_state(Some(ctx));
            let cg_rect = CGRect::new(
                CGPoint::new(rect.x as f64, rect.y as f64),
                CGSize::new(rect.width as f64, rect.height as f64),
            );
            CGContext::clip_to_rect(Some(ctx), cg_rect);
        }
        DrawCommand::PopClip => {
            CGContext::restore_g_state(Some(ctx));
        }
        DrawCommand::PushFadeClip {
            rect,
            fade_left,
            fade_right,
        } => {
            CGContext::save_g_state(Some(ctx));
            let cg_rect = CGRect::new(
                CGPoint::new(rect.x as f64, rect.y as f64),
                CGSize::new(rect.width as f64, rect.height as f64),
            );
            CGContext::clip_to_rect(Some(ctx), cg_rect);
            if *fade_left > 0.5 || *fade_right > 0.5 {
                unsafe {
                    CGContext::begin_transparency_layer_with_rect(Some(ctx), cg_rect, None);
                }
            }
            fade_stack.push((*rect, *fade_left, *fade_right));
        }
        DrawCommand::PopFadeClip => {
            if let Some((rect, fade_left, fade_right)) = fade_stack.pop() {
                if fade_left > 0.5 || fade_right > 0.5 {
                    apply_edge_alpha_mask(ctx, rect, fade_left, fade_right);
                    CGContext::end_transparency_layer(Some(ctx));
                }
            }
            CGContext::restore_g_state(Some(ctx));
        }
        DrawCommand::Text { text, x, y, style } => {
            CoreTextEngine::draw_text(ctx, text, *x, *y, *style);
        }
        DrawCommand::Image {
            rect,
            radius,
            alpha,
            bitmap,
        } => {
            draw_rounded_bitmap(ctx, *rect, *radius, *alpha, bitmap);
        }
    }
}

fn draw_rounded_bitmap(
    ctx: &CGContext,
    rect: PxRect,
    radius: f32,
    alpha: f32,
    bitmap: &RgbaBitmap,
) {
    if bitmap.width == 0 || bitmap.height == 0 || alpha <= 0.01 {
        return;
    }
    let expected = (bitmap.width as usize)
        .saturating_mul(bitmap.height as usize)
        .saturating_mul(4);
    if bitmap.bgra_premul.len() < expected {
        return;
    }
    let Some(space) = cached_srgb_space() else {
        return;
    };
    let cf_data = CFData::from_bytes(&bitmap.bgra_premul);
    let Some(provider) = CGDataProvider::with_cf_data(Some(&cf_data)) else {
        return;
    };
    let bitmap_info =
        CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let Some(cg_img) = (unsafe {
        CGImage::new(
            bitmap.width as usize,
            bitmap.height as usize,
            8,
            32,
            (bitmap.width as usize) * 4,
            Some(&space),
            objc2_core_graphics::CGBitmapInfo(bitmap_info),
            Some(&provider),
            null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }) else {
        return;
    };

    CGContext::save_g_state(Some(ctx));
    let clip = rounded_path(rect, radius);
    CGContext::add_path(Some(ctx), Some(&clip));
    CGContext::clip(Some(ctx));
    CGContext::set_alpha(Some(ctx), alpha.clamp(0.0, 1.0) as f64);
    CGContext::set_interpolation_quality(Some(ctx), CGInterpolationQuality::High);
    // Locally invert flipped top-left CTM so CGContext::draw_image renders right-side-up.
    CGContext::translate_ctm(Some(ctx), rect.x as f64, (rect.y + rect.height) as f64);
    CGContext::scale_ctm(Some(ctx), 1.0, -1.0);
    let draw_rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(rect.width as f64, rect.height as f64),
    );
    CGContext::draw_image(Some(ctx), draw_rect, Some(&cg_img));
    CGContext::restore_g_state(Some(ctx));
}

/// Applies a smooth `DestinationIn` alpha gradient mask inside the active transparency layer
/// so overflowing streaming text fades directly to transparent over live frosted glass.
fn apply_edge_alpha_mask(ctx: &CGContext, rect: PxRect, fade_left: f32, fade_right: f32) {
    let Some(space) = cached_srgb_space() else {
        return;
    };
    CGContext::save_g_state(Some(ctx));
    CGContext::set_blend_mode(Some(ctx), CGBlendMode::DestinationIn);
    let opts = CGGradientDrawingOptions::DrawsBeforeStartLocation
        | CGGradientDrawingOptions::DrawsAfterEndLocation;

    if fade_left > 0.5 {
        let components: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let locations: [f64; 2] = [0.0, 1.0];
        let grad = unsafe {
            CGGradient::with_color_components(
                Some(&space),
                components.as_ptr(),
                locations.as_ptr(),
                2,
            )
        };
        if let Some(grad) = grad {
            CGContext::draw_linear_gradient(
                Some(ctx),
                Some(&grad),
                CGPoint::new(rect.x as f64, rect.y as f64),
                CGPoint::new((rect.x + fade_left) as f64, rect.y as f64),
                opts,
            );
        }
    }

    if fade_right > 0.5 {
        let components: [f64; 8] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
        let locations: [f64; 2] = [0.0, 1.0];
        let grad = unsafe {
            CGGradient::with_color_components(
                Some(&space),
                components.as_ptr(),
                locations.as_ptr(),
                2,
            )
        };
        if let Some(grad) = grad {
            CGContext::draw_linear_gradient(
                Some(ctx),
                Some(&grad),
                CGPoint::new((rect.right() - fade_right) as f64, rect.y as f64),
                CGPoint::new(rect.right() as f64, rect.y as f64),
                opts,
            );
        }
    }

    CGContext::restore_g_state(Some(ctx));
}

fn count_non_transparent_pixels(ctx: &CGContext, width_px: u32, height_px: u32) -> usize {
    let data = CGBitmapContextGetData(Some(ctx)) as *const u8;
    if data.is_null() {
        return 0;
    }
    let stride = CGBitmapContextGetBytesPerRow(Some(ctx));
    let mut non_zero = 0usize;
    unsafe {
        for y in 0..height_px as usize {
            let row = data.add(y * stride);
            for x in 0..width_px as usize {
                // Premultiplied BGRA little-endian: alpha is byte +3
                if *row.add(x * 4 + 3) > 0 {
                    non_zero += 1;
                }
            }
        }
    }
    non_zero
}

#[cfg(test)]
pub(crate) fn render_plan_bgra_bytes(plan: &FramePlan, scale: f64) -> Option<(u32, u32, Vec<u8>)> {
    if plan.width <= 0.0 || plan.height <= 0.0 {
        return None;
    }
    let canvas = CgCanvas::new(plan.width, plan.height, scale)?;
    let ctx = &canvas.ctx;
    let full_px = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(canvas.width_px as f64, canvas.height_px as f64),
    );
    CGContext::clear_rect(Some(ctx), full_px);
    CGContext::save_g_state(Some(ctx));
    CGContext::translate_ctm(Some(ctx), 0.0, canvas.height_px as f64);
    CGContext::scale_ctm(Some(ctx), canvas.scale, -canvas.scale);
    CGContext::set_should_antialias(Some(ctx), true);
    CGContext::set_allows_font_smoothing(Some(ctx), true);
    let mut fade_stack = Vec::new();
    for cmd in &plan.commands {
        execute_draw_cmd(ctx, cmd, canvas.scale, &mut fade_stack);
    }
    CGContext::restore_g_state(Some(ctx));

    let data = CGBitmapContextGetData(Some(ctx)) as *const u8;
    if data.is_null() {
        return None;
    }
    let stride = CGBitmapContextGetBytesPerRow(Some(ctx));
    let mut out = Vec::with_capacity((canvas.width_px as usize) * (canvas.height_px as usize) * 4);
    unsafe {
        for y in 0..canvas.height_px as usize {
            let row =
                std::slice::from_raw_parts(data.add(y * stride), canvas.width_px as usize * 4);
            out.extend_from_slice(row);
        }
    }
    Some((canvas.width_px, canvas.height_px, out))
}
