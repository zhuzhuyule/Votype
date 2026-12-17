use crate::geom::PxRect;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    /// Light-mode Cupertino glass palette tokens (default light frosted aesthetic, ice-white tint).
    pub const LIGHT_SURFACE: Self = Self::new(0.99, 0.99, 1.0, 0.94);
    /// Translucent frosted glass tint drawn over native `NSVisualEffectView`.
    pub const LIGHT_GLASS_TINT: Self = Self::new(0.972, 0.984, 1.0, 0.88);
    /// Crisp hairline border framing light glass pills against any desktop wallpaper.
    pub const LIGHT_BORDER: Self = Self::new(0.08, 0.14, 0.25, 0.14);
    /// Subtle bright inner specular rim highlighting the glass edge.
    pub const LIGHT_INNER_RIM: Self = Self::new(1.0, 1.0, 1.0, 0.92);
    /// Delicate vertical divider separating docked waveform from streaming text or timer.
    pub const LIGHT_DIVIDER: Self = Self::new(0.10, 0.16, 0.28, 0.14);
    pub const LIGHT_INK_PRIMARY: Self = Self::new(0.11, 0.14, 0.20, 0.95);
    pub const LIGHT_INK_MUTED: Self = Self::new(0.38, 0.44, 0.52, 0.82);

    /// Crisp pure-white Outline glass tokens (`.capsule.outline`: pure white + `#ccd8e9` border).
    pub const OUTLINE_GLASS_TINT: Self = Self::new(1.0, 1.0, 1.0, 0.97);
    pub const OUTLINE_BORDER: Self = Self::new(0.80, 0.847, 0.914, 0.96);
    pub const OUTLINE_INNER_RIM: Self = Self::new(1.0, 1.0, 1.0, 1.0);

    /// Deep Slate dark glass tokens (inspired by reference `.capsule.smoke` `#29354b`).
    pub const DARK_GLASS_TINT: Self = Self::new(0.161, 0.208, 0.294, 0.93);
    pub const DARK_BORDER: Self = Self::new(1.0, 1.0, 1.0, 0.18);
    pub const DARK_INNER_RIM: Self = Self::new(1.0, 1.0, 1.0, 0.22);
    pub const DARK_DIVIDER: Self = Self::new(0.694, 0.745, 0.757, 0.40);
    pub const DARK_INK_PRIMARY: Self = Self::new(0.97, 0.98, 1.0, 0.97);
    pub const DARK_INK_MUTED: Self = Self::new(0.76, 0.82, 0.90, 0.86);

    /// Live recording coral-red indicator dot (`#fa625b`).
    pub const RECORD_DOT_RED: Self = Self::new(0.980, 0.384, 0.357, 1.0);

    pub const ACCENT_BLUE: Self = Self::new(0.145, 0.388, 0.922, 1.0);
    pub const ACCENT_INDIGO: Self = Self::new(0.357, 0.404, 0.945, 1.0);
    pub const ACCENT_CYAN: Self = Self::new(0.055, 0.647, 0.914, 1.0);
    pub const ACCENT_EMERALD: Self = Self::new(0.06, 0.68, 0.48, 1.0);
    pub const ACCENT_AMBER: Self = Self::new(0.88, 0.54, 0.08, 1.0);
    pub const ACCENT_ROSE: Self = Self::new(0.88, 0.22, 0.28, 1.0);
    pub const LIGHT_CHIP_BG: Self = Self::new(0.95, 0.96, 0.98, 1.0);

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let f = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * f,
            g: self.g + (other.g - self.g) * f,
            b: self.b + (other.b - self.b) * f,
            a: self.a + (other.a - self.a) * f,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_size: f32,
    pub bold: bool,
    pub color: Rgba,
}

/// Platform-agnostic text width measurer (implemented via CoreText on macOS,
/// heuristic fallback in unit tests & non-macOS).
pub trait TextMeasurer {
    fn measure_width(&self, text: &str, font_size: f32, bold: bool) -> f32;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct HeuristicTextMeasurer;

impl TextMeasurer for HeuristicTextMeasurer {
    fn measure_width(&self, text: &str, font_size: f32, _bold: bool) -> f32 {
        text.chars()
            .map(|c| {
                if c.is_ascii() {
                    font_size * 0.56
                } else {
                    font_size * 1.02
                }
            })
            .sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GlassMask {
    pub rect: PxRect,
    pub radius: f32,
}

/// Premultiplied BGRA8888 bitmap (little-endian, native to CoreGraphics) shared
/// via `Arc` so cloning into per-frame `DrawCommand::Image` is O(1) with zero pixel copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaBitmap {
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    /// Layered Apple-grade frosted glass pill with clean outside-only ambient & contact
    /// drop shadows, translucent tint glaze, bright inner specular rim, and hairline stroke.
    GlassPill {
        rect: PxRect,
        radius: f32,
        fill: Rgba,
        border: Rgba,
        inner_rim: Rgba,
        alpha: f32,
    },
    RoundedRect {
        rect: PxRect,
        radius: f32,
        fill: Option<Rgba>,
        stroke: Option<(Rgba, f32)>,
    },
    Circle {
        cx: f32,
        cy: f32,
        radius: f32,
        fill: Option<Rgba>,
        stroke: Option<(Rgba, f32)>,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Rgba,
    },
    /// Smooth multi-point vector curve rendered with quadratic Bezier midpoint smoothing.
    SmoothStroke {
        points: Vec<(f32, f32)>,
        width: f32,
        color: Rgba,
        closed: bool,
    },
    /// Soft radial ambient glow clipped inside a rounded pill (used for dark obsidian capsule depth).
    RadialGlow {
        clip_rect: PxRect,
        clip_radius: f32,
        cx: f32,
        cy: f32,
        radius: f32,
        color: Rgba,
    },
    PushClip {
        rect: PxRect,
    },
    PopClip,
    /// Clipped transparency layer that smoothly fades alpha across `fade_left` px on the left
    /// edge (and/or `fade_right` px on the right edge) when text overflows the viewport.
    PushFadeClip {
        rect: PxRect,
        fade_left: f32,
        fade_right: f32,
    },
    PopFadeClip,
    Text {
        text: String,
        x: f32,
        y: f32,
        style: TextStyle,
    },
    Image {
        rect: PxRect,
        radius: f32,
        alpha: f32,
        bitmap: RgbaBitmap,
    },
}

#[derive(Debug, Clone, Default)]
pub struct FramePlan {
    pub width: f32,
    pub height: f32,
    pub glass_mask: Option<GlassMask>,
    pub commands: Vec<DrawCommand>,
}
