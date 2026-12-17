//! CoreText text measurement & drawing on the dedicated overlay render thread.

use objc2_core_foundation::{
    CFAttributedString, CFDictionary, CFRetained, CFString, CFType, CGAffineTransform,
};
use objc2_core_graphics::{CGColor, CGContext};
use objc2_core_text::{
    kCTFontAttributeName, kCTForegroundColorAttributeName, CTFont, CTFontUIFontType, CTLine,
};
use overlay_core::canvas::{Rgba, TextMeasurer, TextStyle};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null_mut;

thread_local! {
    /// Per-thread `CTFont` cache keyed by `(size * 10, bold)` so 50 FPS overlay rendering
    /// never queries CoreText system font descriptors repeatedly.
    static FONT_CACHE: RefCell<HashMap<(u16, bool), CFRetained<CTFont>>> =
        RefCell::new(HashMap::new());
}

#[derive(Debug, Default)]
pub struct CoreTextEngine;

impl CoreTextEngine {
    pub fn make_font(size: f32, bold: bool) -> CFRetained<CTFont> {
        let key = ((size.clamp(6.0, 96.0) * 10.0).round() as u16, bold);
        FONT_CACHE.with(|cache| {
            if let Some(existing) = cache.borrow().get(&key) {
                return existing.clone();
            }
            let font = Self::create_font_uncached(size, bold);
            cache.borrow_mut().insert(key, font.clone());
            font
        })
    }

    fn create_font_uncached(size: f32, bold: bool) -> CFRetained<CTFont> {
        let lang = CFString::from_str("zh-Hans");
        let ui_type = if bold {
            CTFontUIFontType::EmphasizedSystem
        } else {
            CTFontUIFontType::System
        };
        if let Some(font) =
            unsafe { CTFont::new_ui_font_for_language(ui_type, size as f64, Some(&lang)) }
        {
            return font;
        }
        let fallback = CFString::from_str(if bold {
            "PingFangSC-Semibold"
        } else {
            "PingFangSC-Regular"
        });
        unsafe { CTFont::with_name(&fallback, size as f64, std::ptr::null()) }
    }

    pub fn make_line(text: &str, style: TextStyle) -> Option<CFRetained<CTLine>> {
        let cf_str = CFString::from_str(text);
        let font = Self::make_font(style.font_size, style.bold);
        let color = CGColor::new_srgb(
            style.color.r as f64,
            style.color.g as f64,
            style.color.b as f64,
            style.color.a as f64,
        );
        unsafe {
            let keys: [&CFString; 2] = [kCTFontAttributeName, kCTForegroundColorAttributeName];
            let vals: [&CFType; 2] = [font.as_ref(), color.as_ref()];
            let dict = CFDictionary::from_slices(&keys, &vals);
            let attr = CFAttributedString::new(None, Some(&cf_str), Some(dict.as_opaque()))?;
            Some(CTLine::with_attributed_string(&attr))
        }
    }

    /// Draws `text` at top-left DIP coordinates `(x, baseline_y)` inside a flipped CGContext.
    pub fn draw_text(ctx: &CGContext, text: &str, x: f32, baseline_y: f32, style: TextStyle) {
        if text.is_empty() {
            return;
        }
        let Some(line) = Self::make_line(text, style) else {
            return;
        };
        CGContext::save_g_state(Some(ctx));
        // Context is flipped (y-down); flip text matrix back so glyphs render upright.
        let text_matrix = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        CGContext::set_text_matrix(Some(ctx), text_matrix);
        CGContext::set_text_position(Some(ctx), x as f64, baseline_y as f64);
        unsafe {
            line.draw(ctx);
        }
        CGContext::restore_g_state(Some(ctx));
    }
}

impl TextMeasurer for CoreTextEngine {
    fn measure_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let style = TextStyle {
            font_size,
            bold,
            color: Rgba::LIGHT_INK_PRIMARY,
        };
        let Some(line) = Self::make_line(text, style) else {
            return 0.0;
        };
        unsafe { line.typographic_bounds(null_mut(), null_mut(), null_mut()) as f32 }
    }
}
