//! ① Native Unified Single-Capsule Dictation Window (Original Votype Visual Language):
//! - Fixed transparent canvas (`548 x 76`) with generous shadow margins so `NSPanel` geometry
//!   never jitters while the frosted glass pill springs smoothly from the center.
//! - Listening (no text yet): compact frosted pill (`128 x 36`) displaying Votype's original
//!   Fluid Dual-Harmonic Ribbon — two layered Bezier acoustic strings (Cobalt + Indigo) pinned
//!   cleanly at both ends that undulate in real time with microphone RMS energy.
//! - Streaming (live ASR text): fluid ribbon glides into the left dock (`46px`), delicate divider
//!   appears, and the capsule smoothly expands up to `500px` max width with left-edge alpha fade.
//! - Polishing (key released): ribbon condenses smoothly into Votype's original Three-Bead
//!   Tilted Gravitational Orbit (Cobalt, Indigo, Sky Cyan with depth parallax & comet trails)
//!   paired with a restrained traveling inner-rim shimmer; left-click skips polish, right-click cancels.

use crate::anim::DampedSpring;
use crate::canvas::{DrawCommand, FramePlan, GlassMask, Rgba, RgbaBitmap, TextMeasurer, TextStyle};
use crate::geom::{PxPoint, PxRect};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Fixed outer logical canvas dimensions (includes shadow padding so window frame never resizes).
pub const CAPSULE_CANVAS_W: f32 = 548.0;
pub const CAPSULE_CANVAS_H: f32 = 76.0;
pub const CAPSULE_PAD_TOP: f32 = 16.0;

pub const CAPSULE_COMPACT_W: f32 = 176.0;
pub const CAPSULE_POLISH_W: f32 = 88.0;
pub const CAPSULE_STREAM_MIN_W: f32 = 198.0;
pub const CAPSULE_STREAM_MAX_W: f32 = 500.0;
pub const CAPSULE_NOTICE_MAX_W: f32 = 380.0;
pub const CAPSULE_HEIGHT: f32 = 36.0;

/// Left coral recording dot & compact-mode right timer slot (reference `.capsule` layout).
const REC_DOT_SLOT_W: f32 = 18.0;
const TIMER_SLOT_W: f32 = 46.0;

/// Stop-and-finish circular icon button docked on the right side during recording phases.
const STOP_BTN_RADIUS: f32 = 10.5;
const STOP_BTN_PAD_RIGHT: f32 = 8.0;
const STOP_BTN_SLOT_W: f32 = STOP_BTN_RADIUS * 2.0 + STOP_BTN_PAD_RIGHT + 6.0;

/// Target app icon badge geometry on the left end of the pill when an origin app icon is present.
const ICON_SIZE: f32 = 20.0;
const ICON_PAD_LEFT: f32 = 10.0;
const ICON_CORNER_RADIUS: f32 = 5.0;
const ICON_DIVIDER_X: f32 = ICON_PAD_LEFT + ICON_SIZE + 6.0;
const ICON_SLOT_W: f32 = 32.0;

/// Inline streaming layout geometry inside the pill.
const INLINE_PAD_LEFT: f32 = 13.0;
const INLINE_WAVE_W: f32 = 44.0;
const INLINE_DIVIDER_GAP: f32 = 13.0;
const INLINE_TEXT_LEFT_OFFSET: f32 = INLINE_PAD_LEFT + INLINE_WAVE_W + INLINE_DIVIDER_GAP;
const INLINE_PAD_RIGHT: f32 = 16.0;
const STREAM_TEXT_SIZE: f32 = 13.5;
const STREAM_LEFT_FADE_PX: f32 = 28.0;

/// Fluid Dual-Harmonic Ribbon & unified soft-voice AGC physics.
const RIBBON_SAMPLES_COMPACT: usize = 34;
const RIBBON_SAMPLES_DOCKED: usize = 22;
const RIBBON_MIN_AMP: f32 = 1.8;
const RIBBON_MAX_AMP_COMPACT: f32 = 10.2;
const RIBBON_MAX_AMP_DOCKED: f32 = 7.8;
const WAVE_AGC_FLOOR: f32 = 0.00055;
const WAVE_AGC_INIT: f32 = 0.0032;
const WAVE_NOISE_FLOOR_INIT: f32 = 0.00016;

/// Three-Bead Tilted Gravitational Orbit + Inner Rim Shimmer geometry (original Votype polish state).
const ORBIT_TILT_RAD: f32 = -0.19; // ~ -11 degrees
const ORBIT_SPEED: f32 = 3.15;
const ORBIT_TRAIL_STEPS: usize = 5;
const RIM_SHIMMER_SEGMENTS: usize = 20;
const RIM_SHIMMER_ARC_FRAC: f32 = 0.24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsuleEffectStyle {
    /// 04 极光丝带: layered silk ribbons undulating with voice -> flowing aurora band on polish.
    #[default]
    AuroraRibbon,
    /// 01 星尘: micro-particles dispersing on voice -> coalescing into a rotating cosmic ring.
    Stardust,
    /// 13 星尘珠链: orbiting beads + sparks undulating -> contracting into a 3D meteor loop.
    BeadChain,
    /// 23 声栅丝带: floating bar wave -> snapping into alignment with sweeping column highlight.
    AcousticGrid,
    /// 26 逐列刷新: dot-grid wave -> vertical refresh cursor rewriting wave polarity column by column.
    ColumnRefresh,
    /// Original Votype Fluid Dual-Harmonic Ribbon + 3-Bead Tilted Orbital Polish.
    FluidDual,
}

impl CapsuleEffectStyle {
    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "aurora_ribbon" | "aurora" | "04" => Self::AuroraRibbon,
            "stardust" | "01" => Self::Stardust,
            "bead_chain" | "beads" | "13" => Self::BeadChain,
            "acoustic_grid" | "ribbon_bars" | "23" => Self::AcousticGrid,
            "column_refresh" | "refresh" | "26" => Self::ColumnRefresh,
            "fluid_dual" | "fluid" | "dual" => Self::FluidDual,
            _ => Self::AuroraRibbon,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsuleSurfaceTheme {
    /// Default Cupertino light ice-white frosted glass with high-contrast jewel palettes.
    #[default]
    Light,
    /// Pure white pill with crisp `#ccd8e9` hairline outline (reference `.capsule.outline`).
    Outline,
    /// Deep Slate dark glass (`#29354b` inspired by reference `.capsule.smoke`) with ambient glow.
    Dark,
}

impl CapsuleSurfaceTheme {
    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dark" | "obsidian" | "smoke" => Self::Dark,
            "outline" | "white" | "border" => Self::Outline,
            _ => Self::Light,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsulePhase {
    Hidden,
    ListeningCompact,
    StreamingText,
    Polishing,
    Notice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsuleAction {
    None,
    FinishRecording,
    SkipPolish,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct CapsuleModel {
    pub phase: CapsulePhase,
    pub effect_style: CapsuleEffectStyle,
    pub surface_theme: CapsuleSurfaceTheme,
    pub committed_text: String,
    pub tentative_text: String,
    pub notice_text: String,
    pub target_app_icon: Option<RgbaBitmap>,
    wave_target_energy: f32,
    wave_energy_spring: DampedSpring,
    wave_phase: f32,
    wave_agc_peak: f32,
    wave_noise_floor: f32,
    wave_silence_age: f32,
    pub width_spring: DampedSpring,
    pub wave_left_ratio: DampedSpring, // 0.0 = centered compact, 1.0 = docked left for text
    pub morph_spring: DampedSpring, // 0.0 = fluid dual-harmonic ribbon, 1.0 = 3-bead orbital polish
    pub text_alpha: DampedSpring,   // 0.0 = hidden, 1.0 = visible
    pub enter_alpha: DampedSpring,  // 0.0 = off-screen, 1.0 = fully presented
    pub scroll_spring: DampedSpring,
    pub scroll_x: f32,
    pub anim_time: f32,
    pub record_elapsed: f32,
}

impl Default for CapsuleModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Folds long streaming text from the left along clean word/punctuation boundaries so
/// English words are never sliced in half while always preserving the latest tail.
pub fn fit_streaming_tail<'a>(
    committed: &'a str,
    tentative: &'a str,
    viewport_w: f32,
    measurer: &dyn TextMeasurer,
) -> (&'a str, &'a str, bool) {
    let committed_w = measurer.measure_width(committed, STREAM_TEXT_SIZE, false);
    let tentative_w = measurer.measure_width(tentative, STREAM_TEXT_SIZE, false);
    if committed_w + tentative_w <= viewport_w || viewport_w <= 20.0 {
        return (committed, tentative, false);
    }

    // First try trimming `committed` from the left on clean word/punctuation boundaries
    if !committed.is_empty() && tentative_w < viewport_w {
        let mut best_start = committed.len();
        let mut prev_boundary = true;
        for (idx, ch) in committed.char_indices() {
            let is_cjk = ('\u{4E00}'..='\u{9FFF}').contains(&ch)
                || ('\u{3000}'..='\u{303F}').contains(&ch)
                || ('\u{FF00}'..='\u{FFEF}').contains(&ch);
            let is_sep =
                ch.is_whitespace() || matches!(ch, ',' | '.' | ';' | ':' | '!' | '?' | '-' | '/');
            if prev_boundary || is_cjk {
                let candidate = committed[idx..].trim_start();
                let w = measurer.measure_width(candidate, STREAM_TEXT_SIZE, false);
                if w + tentative_w <= viewport_w {
                    best_start = idx;
                    break;
                }
            }
            prev_boundary = is_sep;
        }
        let folded_committed = committed[best_start..].trim_start();
        if !folded_committed.is_empty() {
            return (folded_committed, tentative, true);
        }
    }

    // If tentative alone exceeds viewport, trim tentative from left along word/CJK boundaries
    if tentative_w > viewport_w {
        let mut prev_boundary = true;
        for (idx, ch) in tentative.char_indices() {
            let is_cjk = ('\u{4E00}'..='\u{9FFF}').contains(&ch)
                || ('\u{3000}'..='\u{303F}').contains(&ch)
                || ('\u{FF00}'..='\u{FFEF}').contains(&ch);
            let is_sep =
                ch.is_whitespace() || matches!(ch, ',' | '.' | ';' | ':' | '!' | '?' | '-' | '/');
            if prev_boundary || is_cjk {
                let candidate = tentative[idx..].trim_start();
                if measurer.measure_width(candidate, STREAM_TEXT_SIZE, false) <= viewport_w {
                    return ("", candidate, true);
                }
            }
            prev_boundary = is_sep;
        }
    }

    ("", tentative, true)
}

impl CapsuleModel {
    pub fn new() -> Self {
        let mut this = Self {
            phase: CapsulePhase::Hidden,
            effect_style: CapsuleEffectStyle::default(),
            surface_theme: CapsuleSurfaceTheme::default(),
            committed_text: String::new(),
            tentative_text: String::new(),
            notice_text: String::new(),
            target_app_icon: None,
            wave_target_energy: 0.08,
            wave_energy_spring: DampedSpring::new(0.08, 300.0, 22.0),
            wave_phase: 0.0,
            wave_agc_peak: WAVE_AGC_INIT,
            wave_noise_floor: WAVE_NOISE_FLOOR_INIT,
            wave_silence_age: 0.0,
            width_spring: DampedSpring::new(CAPSULE_COMPACT_W, 340.0, 35.0),
            wave_left_ratio: DampedSpring::new(0.0, 320.0, 34.0),
            morph_spring: DampedSpring::new(0.0, 280.0, 31.0),
            text_alpha: DampedSpring::new(0.0, 340.0, 35.0),
            enter_alpha: DampedSpring::new(0.0, 420.0, 38.0),
            scroll_spring: DampedSpring::new(0.0, 240.0, 29.0),
            scroll_x: 0.0,
            anim_time: 0.0,
            record_elapsed: 0.0,
        };
        this.reset_wave();
        this
    }

    fn reset_wave(&mut self) {
        self.wave_target_energy = 0.08;
        self.wave_energy_spring.snap(0.08);
        self.wave_phase = 0.0;
        self.wave_agc_peak = WAVE_AGC_INIT;
        self.wave_noise_floor = WAVE_NOISE_FLOOR_INIT;
        self.wave_silence_age = 0.0;
    }

    fn icon_slot_width(&self) -> f32 {
        if self.target_app_icon.is_some() {
            ICON_SLOT_W
        } else {
            0.0
        }
    }

    /// Updates the visual effect preset and light/dark glass surface theme live.
    pub fn set_appearance(
        &mut self,
        effect_style: CapsuleEffectStyle,
        surface_theme: CapsuleSurfaceTheme,
    ) {
        self.effect_style = effect_style;
        self.surface_theme = surface_theme;
    }

    /// Sets the target application's icon displayed on the left of the floating capsule.
    pub fn set_target_app_icon(&mut self, icon: Option<RgbaBitmap>) {
        self.target_app_icon = icon;
        let slot = self.icon_slot_width();
        match self.phase {
            CapsulePhase::ListeningCompact => {
                self.width_spring.set_target(CAPSULE_COMPACT_W + slot);
            }
            CapsulePhase::Polishing => {
                self.width_spring.set_target(CAPSULE_POLISH_W + slot);
            }
            _ => {}
        }
    }

    pub fn begin_listening(&mut self) {
        let was_hidden = self.phase == CapsulePhase::Hidden;
        let compact_w = CAPSULE_COMPACT_W + self.icon_slot_width();
        self.phase = CapsulePhase::ListeningCompact;
        self.committed_text.clear();
        self.tentative_text.clear();
        self.notice_text.clear();
        self.scroll_x = 0.0;
        self.scroll_spring.snap(0.0);
        self.record_elapsed = 0.0;
        self.reset_wave();

        if was_hidden {
            self.width_spring.snap(compact_w);
            self.wave_left_ratio.snap(0.0);
            self.morph_spring.snap(0.0);
            self.text_alpha.snap(0.0);
            self.enter_alpha.snap(0.0);
        }
        self.width_spring.set_target(compact_w);
        self.wave_left_ratio.set_target(0.0);
        self.morph_spring.set_target(0.0);
        self.text_alpha.set_target(0.0);
        self.enter_alpha.set_target(1.0);
    }

    pub fn push_audio_level(&mut self, rms: f32) {
        let rms = rms.max(0.0);
        // Track quiet room floor slowly so whisper-soft speech stands out cleanly from background hum.
        if rms < self.wave_noise_floor * 1.8 {
            self.wave_noise_floor =
                (self.wave_noise_floor * 0.92 + rms * 0.08).clamp(0.00005, 0.004);
        } else {
            self.wave_noise_floor = (self.wave_noise_floor * 0.996).max(0.00005);
        }

        let signal = (rms - self.wave_noise_floor * 0.80).max(0.0);

        // Adaptive peak AGC with fast attack and quick recovery (~0.6s) so soft voices
        // (~0.001–0.004 RMS) animate vividly alongside loud voices (~0.10+ RMS).
        if signal > self.wave_agc_peak {
            self.wave_agc_peak = self.wave_agc_peak * 0.45 + signal * 0.55;
        } else {
            self.wave_agc_peak = (self.wave_agc_peak * 0.965).max(WAVE_AGC_FLOOR);
        }

        let denom = self.wave_agc_peak.max(WAVE_AGC_FLOOR);
        // Perceptual loudness lift (gamma 0.44) boosts gentle/soft voices into 0.55..0.90 visually.
        let ratio = (signal / denom).clamp(0.0, 1.0);
        let normalized = if ratio > 0.02 {
            (ratio.powf(0.44) * 1.08).clamp(0.0, 1.0)
        } else {
            0.06
        };

        if normalized > self.wave_target_energy {
            self.wave_target_energy = self.wave_target_energy * 0.22 + normalized * 0.78;
        } else {
            self.wave_target_energy = self.wave_target_energy * 0.74 + normalized * 0.26;
        }
        self.wave_silence_age = 0.0;
    }

    /// Updates streaming ASR text. Smoothly docks the waveform left and widens the pill
    /// up to `CAPSULE_STREAM_MAX_W` (`500px`). Text exceeding `500px` scrolls smoothly
    /// off the left edge with an alpha fade so the newest words stay visible.
    pub fn update_transcript(
        &mut self,
        committed: &str,
        tentative: &str,
        measurer: &dyn TextMeasurer,
    ) {
        self.committed_text = committed.to_string();
        self.tentative_text = tentative.to_string();

        let slot = self.icon_slot_width();
        let has_text = !committed.trim().is_empty() || !tentative.trim().is_empty();
        if has_text {
            self.phase = CapsulePhase::StreamingText;
            self.wave_left_ratio.set_target(1.0);
            self.morph_spring.set_target(0.0);
            self.text_alpha.set_target(1.0);
            self.enter_alpha.set_target(1.0);

            let combined = self.combined_text();
            let text_w = measurer.measure_width(&combined, STREAM_TEXT_SIZE, false);
            let left_offset = INLINE_TEXT_LEFT_OFFSET + slot;
            let right_reserve = STOP_BTN_SLOT_W + 4.0;
            let desired_w = (left_offset + text_w + right_reserve)
                .clamp(CAPSULE_STREAM_MIN_W + slot, CAPSULE_STREAM_MAX_W);
            self.width_spring.set_target(desired_w);

            let viewport_w = (desired_w - left_offset - right_reserve).max(24.0);
            let target_scroll = (text_w - viewport_w).max(0.0);
            self.scroll_x = target_scroll;
            self.scroll_spring.set_target(target_scroll);
        } else if self.phase == CapsulePhase::StreamingText {
            self.phase = CapsulePhase::ListeningCompact;
            self.wave_left_ratio.set_target(0.0);
            self.text_alpha.set_target(0.0);
            self.width_spring.set_target(CAPSULE_COMPACT_W + slot);
            self.scroll_x = 0.0;
            self.scroll_spring.set_target(0.0);
        }
    }

    /// Called when user finishes speaking and enters LLM polishing: collapses streaming text
    /// and narrows into a compact Gaussian dot-matrix scanner pill.
    pub fn begin_polishing(&mut self) {
        self.phase = CapsulePhase::Polishing;
        self.committed_text.clear();
        self.tentative_text.clear();
        self.scroll_x = 0.0;
        self.scroll_spring.snap(0.0);
        self.wave_left_ratio.set_target(0.0);
        self.text_alpha.set_target(0.0);
        self.morph_spring.set_target(1.0);
        self.width_spring
            .set_target(CAPSULE_POLISH_W + self.icon_slot_width());
        self.enter_alpha.set_target(1.0);
    }

    pub fn show_notice(&mut self, msg: &str, measurer: &dyn TextMeasurer) {
        self.phase = CapsulePhase::Notice;
        self.notice_text = msg.to_string();
        self.committed_text.clear();
        self.tentative_text.clear();
        self.scroll_x = 0.0;
        self.scroll_spring.snap(0.0);
        self.text_alpha.set_target(0.0);
        let text_w = measurer.measure_width(msg, 13.0, false);
        let w = (text_w + 46.0).clamp(148.0, CAPSULE_NOTICE_MAX_W);
        self.width_spring.set_target(w);
        self.enter_alpha.set_target(1.0);
    }

    pub fn hide(&mut self) {
        self.phase = CapsulePhase::Hidden;
        self.committed_text.clear();
        self.tentative_text.clear();
        self.notice_text.clear();
        self.target_app_icon = None;
        self.enter_alpha.snap(0.0);
    }

    pub fn is_visible(&self) -> bool {
        self.phase != CapsulePhase::Hidden
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.0, 0.1);
        self.anim_time += dt;

        // Advance fluid acoustic phase, live recording timer & gentle ambient decay while recording.
        if matches!(
            self.phase,
            CapsulePhase::ListeningCompact | CapsulePhase::StreamingText
        ) {
            self.record_elapsed += dt;
            self.wave_silence_age += dt;
            if self.wave_silence_age > 0.12 {
                let breath = 0.08 + 0.04 * (self.anim_time * 2.4).sin().abs();
                self.wave_target_energy = self.wave_target_energy * 0.88 + breath * 0.12;
            }
            self.wave_energy_spring
                .set_target(self.wave_target_energy.clamp(0.06, 1.0));
            let energy = self.wave_energy_spring.current.clamp(0.06, 1.0);
            // Traveling wave flows noticeably faster when speaking, calm ripple when idle.
            self.wave_phase += dt * (2.6 + energy * 5.2);
        }

        let w_step = self.wave_energy_spring.step(dt);
        let a = self.width_spring.step(dt);
        let b = self.wave_left_ratio.step(dt);
        let c = self.morph_spring.step(dt);
        let d = self.text_alpha.step(dt);
        let e = self.enter_alpha.step(dt);
        let f = self.scroll_spring.step(dt);

        w_step
            || a
            || b
            || c
            || d
            || e
            || f
            || matches!(
                self.phase,
                CapsulePhase::ListeningCompact
                    | CapsulePhase::StreamingText
                    | CapsulePhase::Polishing
            )
    }

    /// Returns the centered frosted pill rect inside the fixed `CAPSULE_CANVAS_W x CAPSULE_CANVAS_H` canvas.
    pub fn pill_rect(&self) -> PxRect {
        let w = self
            .width_spring
            .current
            .clamp(CAPSULE_POLISH_W, CAPSULE_STREAM_MAX_W);
        let enter = self.enter_alpha.current.clamp(0.0, 1.0);
        let slide_y = (1.0 - enter) * 6.0;
        let x = (CAPSULE_CANVAS_W - w) * 0.5;
        PxRect::new(x, CAPSULE_PAD_TOP + slide_y, w, CAPSULE_HEIGHT)
    }

    /// Click handling:
    /// - During `ListeningCompact` / `StreamingText`: left-click finishes recording and transcribes;
    ///   right-click cancels without inserting.
    /// - During `Polishing`: left-click skips polish; right-click cancels.
    pub fn handle_click(&self, pt: PxPoint, right_button: bool) -> CapsuleAction {
        let bounds = self.pill_rect();
        if !bounds.contains(pt) {
            return CapsuleAction::None;
        }
        if right_button {
            return match self.phase {
                CapsulePhase::ListeningCompact
                | CapsulePhase::StreamingText
                | CapsulePhase::Polishing => CapsuleAction::Cancel,
                _ => CapsuleAction::None,
            };
        }
        match self.phase {
            CapsulePhase::ListeningCompact | CapsulePhase::StreamingText => {
                CapsuleAction::FinishRecording
            }
            CapsulePhase::Polishing => CapsuleAction::SkipPolish,
            _ => CapsuleAction::None,
        }
    }

    pub fn combined_text(&self) -> String {
        if self.committed_text.is_empty() {
            self.tentative_text.clone()
        } else if self.tentative_text.is_empty() {
            self.committed_text.clone()
        } else {
            format!("{}{}", self.committed_text, self.tentative_text)
        }
    }

    pub fn layout(&self, measurer: &dyn TextMeasurer) -> FramePlan {
        if self.phase == CapsulePhase::Hidden {
            return FramePlan::default();
        }
        let pill = self.pill_rect();
        let radius = pill.height * 0.5;
        let alpha = self.enter_alpha.current.clamp(0.05, 1.0);
        let mut cmds = Vec::with_capacity(64);

        let is_dark = self.surface_theme == CapsuleSurfaceTheme::Dark;
        let (glass_fill, glass_border, glass_rim, divider_col, ink_primary, ink_muted) =
            match self.surface_theme {
                CapsuleSurfaceTheme::Dark => (
                    Rgba::DARK_GLASS_TINT,
                    Rgba::DARK_BORDER,
                    Rgba::DARK_INNER_RIM,
                    Rgba::DARK_DIVIDER,
                    Rgba::DARK_INK_PRIMARY,
                    Rgba::DARK_INK_MUTED,
                ),
                CapsuleSurfaceTheme::Outline => (
                    Rgba::OUTLINE_GLASS_TINT,
                    Rgba::OUTLINE_BORDER,
                    Rgba::OUTLINE_INNER_RIM,
                    Rgba::LIGHT_DIVIDER,
                    Rgba::LIGHT_INK_PRIMARY,
                    Rgba::LIGHT_INK_MUTED,
                ),
                CapsuleSurfaceTheme::Light => (
                    Rgba::LIGHT_GLASS_TINT,
                    Rgba::LIGHT_BORDER,
                    Rgba::LIGHT_INNER_RIM,
                    Rgba::LIGHT_DIVIDER,
                    Rgba::LIGHT_INK_PRIMARY,
                    Rgba::LIGHT_INK_MUTED,
                ),
            };

        // Layered frosted glass pill shell (outside shadow + translucent tint + specular rim + hairline)
        cmds.push(DrawCommand::GlassPill {
            rect: pill,
            radius,
            fill: glass_fill,
            border: glass_border,
            inner_rim: glass_rim,
            alpha,
        });

        // Soft centered radial aura inside Dark Obsidian glass pills (faithful to Voice Lab aesthetic)
        if is_dark {
            let (_, accent_b) = self.effect_palette();
            cmds.push(DrawCommand::RadialGlow {
                clip_rect: pill,
                clip_radius: radius,
                cx: pill.x + pill.width * 0.5,
                cy: pill.y + pill.height * 0.5,
                radius: (pill.width * 0.55).clamp(44.0, 115.0),
                color: accent_b.with_alpha(0.24 * alpha),
            });
        }

        match self.phase {
            CapsulePhase::ListeningCompact
            | CapsulePhase::StreamingText
            | CapsulePhase::Polishing => {
                let dock = self.wave_left_ratio.current.clamp(0.0, 1.0);
                let morph = self.morph_spring.current.clamp(0.0, 1.0);
                let text_vis = self.text_alpha.current.clamp(0.0, 1.0);
                let slot = self.icon_slot_width();

                // 0. Target app icon badge on the left end of the pill (shows insertion target app)
                if let Some(ref icon) = self.target_app_icon {
                    let icon_y = pill.y + (pill.height - ICON_SIZE) * 0.5;
                    cmds.push(DrawCommand::Image {
                        rect: PxRect::new(pill.x + ICON_PAD_LEFT, icon_y, ICON_SIZE, ICON_SIZE),
                        radius: ICON_CORNER_RADIUS,
                        alpha,
                        bitmap: icon.clone(),
                    });
                    let div_x = pill.x + ICON_DIVIDER_X;
                    cmds.push(DrawCommand::Line {
                        x1: div_x,
                        y1: pill.y + 10.5,
                        x2: div_x,
                        y2: pill.bottom() - 10.5,
                        width: 1.0,
                        color: divider_col.with_alpha(divider_col.a * alpha),
                    });
                }

                // Content region between optional left app icon slot and right stop button (fades out in Polishing)
                let stop_reserve = STOP_BTN_SLOT_W * (1.0 - morph);
                let rec_vis = (1.0 - morph).clamp(0.0, 1.0);
                let compact_timer_vis = ((1.0 - dock) * (1.0 - morph)).clamp(0.0, 1.0);
                let left_dot_reserve = REC_DOT_SLOT_W * rec_vis * (1.0 - dock);
                let right_timer_reserve = TIMER_SLOT_W * compact_timer_vis;

                // 0b. Reference-style coral recording indicator dot (`#fa625b`) with subtle breathing aura
                if left_dot_reserve > 2.0 {
                    let dot_cx = pill.x + slot + 13.5;
                    let dot_cy = pill.y + pill.height * 0.5;
                    let pulse = 0.72 + 0.28 * (self.anim_time * 3.8).sin().abs();
                    cmds.push(DrawCommand::Circle {
                        cx: dot_cx,
                        cy: dot_cy,
                        radius: 5.2,
                        fill: Some(
                            Rgba::RECORD_DOT_RED
                                .with_alpha(0.22 * pulse * rec_vis * (1.0 - dock) * alpha),
                        ),
                        stroke: None,
                    });
                    cmds.push(DrawCommand::Circle {
                        cx: dot_cx,
                        cy: dot_cy,
                        radius: 3.2,
                        fill: Some(
                            Rgba::RECORD_DOT_RED.with_alpha(0.95 * rec_vis * (1.0 - dock) * alpha),
                        ),
                        stroke: None,
                    });
                }

                let content_pill = PxRect::new(
                    pill.x + slot + left_dot_reserve,
                    pill.y,
                    (pill.width - slot - stop_reserve - left_dot_reserve - right_timer_reserve)
                        .max(20.0),
                    pill.height,
                );

                // 0c. Reference-style vertical divider + live tabular recording timer (`00:08`) in compact mode
                if compact_timer_vis > 0.08 {
                    let timer_x = pill.right() - stop_reserve - right_timer_reserve;
                    cmds.push(DrawCommand::Line {
                        x1: timer_x + 2.0,
                        y1: pill.y + 10.5,
                        x2: timer_x + 2.0,
                        y2: pill.bottom() - 10.5,
                        width: 1.0,
                        color: divider_col.with_alpha(divider_col.a * compact_timer_vis * alpha),
                    });
                    let total_secs = self.record_elapsed.max(0.0) as u32;
                    let mins = (total_secs / 60).min(99);
                    let secs = total_secs % 60;
                    cmds.push(DrawCommand::Text {
                        text: format!("{mins:02}:{secs:02}"),
                        x: timer_x + 9.0,
                        y: pill.y + pill.height * 0.5 + 4.3,
                        style: TextStyle {
                            font_size: 12.0,
                            bold: false,
                            color: ink_primary.with_alpha(0.88 * compact_timer_vis * alpha),
                        },
                    });
                }

                // Interpolate indicator container from full content width (centered) to compact left dock
                let docked_rect = PxRect::new(
                    content_pill.x + INLINE_PAD_LEFT,
                    content_pill.y,
                    INLINE_WAVE_W
                        .min((content_pill.width - INLINE_PAD_LEFT - INLINE_PAD_RIGHT).max(20.0)),
                    content_pill.height,
                );
                let ind_x = content_pill.x + (docked_rect.x - content_pill.x) * dock;
                let ind_w = content_pill.width + (docked_rect.width - content_pill.width) * dock;
                let indicator_rect = PxRect::new(ind_x, content_pill.y, ind_w, content_pill.height);

                // 1 & 2. Render selected Votype visual effect (with continuous speaking -> polishing morph)
                match self.effect_style {
                    CapsuleEffectStyle::FluidDual => {
                        if morph < 0.99 {
                            let wave_alpha = (1.0 - morph) * alpha;
                            self.emit_fluid_ribbon(
                                &mut cmds,
                                indicator_rect,
                                wave_alpha,
                                1.0 - morph,
                                dock,
                            );
                        }
                        if morph > 0.01 {
                            let polish_pill = PxRect::new(
                                pill.x + slot,
                                pill.y,
                                (pill.width - slot).max(20.0),
                                pill.height,
                            );
                            self.emit_orbital_polish(&mut cmds, pill, polish_pill, morph, alpha);
                        }
                    }
                    CapsuleEffectStyle::AuroraRibbon => {
                        self.emit_aurora_ribbon(&mut cmds, indicator_rect, alpha, morph, dock);
                    }
                    CapsuleEffectStyle::Stardust => {
                        self.emit_stardust(&mut cmds, indicator_rect, alpha, morph, dock);
                    }
                    CapsuleEffectStyle::BeadChain => {
                        self.emit_bead_chain(&mut cmds, indicator_rect, alpha, morph, dock);
                    }
                    CapsuleEffectStyle::AcousticGrid => {
                        self.emit_acoustic_grid(&mut cmds, indicator_rect, alpha, morph, dock);
                    }
                    CapsuleEffectStyle::ColumnRefresh => {
                        self.emit_column_refresh(&mut cmds, indicator_rect, alpha, morph, dock);
                    }
                }

                // 3. Inline streaming text viewport (max 500px capsule, soft left fade when overflowing)
                if text_vis > 0.02
                    && (!self.committed_text.is_empty() || !self.tentative_text.is_empty())
                {
                    let divider_x = content_pill.x + INLINE_PAD_LEFT + INLINE_WAVE_W + 6.5;
                    if divider_x + 16.0 < pill.right() - stop_reserve - 4.0 {
                        cmds.push(DrawCommand::Line {
                            x1: divider_x,
                            y1: pill.y + 10.5,
                            x2: divider_x,
                            y2: pill.bottom() - 10.5,
                            width: 1.0,
                            color: divider_col.with_alpha(divider_col.a * text_vis * alpha),
                        });
                    }

                    let text_left = content_pill.x + INLINE_TEXT_LEFT_OFFSET;
                    let text_right = pill.right() - stop_reserve - 4.0;
                    let viewport_w = (text_right - text_left).max(0.0);
                    if viewport_w > 12.0 {
                        let text_clip =
                            PxRect::new(text_left, pill.y + 2.0, viewport_w, pill.height - 4.0);
                        let (vis_committed, vis_tentative, folded) = fit_streaming_tail(
                            &self.committed_text,
                            &self.tentative_text,
                            viewport_w,
                            measurer,
                        );
                        let committed_w =
                            measurer.measure_width(vis_committed, STREAM_TEXT_SIZE, false);
                        let tentative_w =
                            measurer.measure_width(vis_tentative, STREAM_TEXT_SIZE, false);
                        let total_vis_w = committed_w + tentative_w;
                        let overflow = (total_vis_w - viewport_w).max(0.0);
                        let fade_left = if folded || overflow > 1.5 {
                            STREAM_LEFT_FADE_PX.min(viewport_w * 0.25)
                        } else {
                            0.0
                        };

                        cmds.push(DrawCommand::PushFadeClip {
                            rect: text_clip,
                            fade_left,
                            fade_right: 0.0,
                        });

                        let draw_x = if overflow > 0.0 {
                            text_clip.x - overflow
                        } else if folded {
                            // Right-align folded tail cleanly so new words flow smoothly on the right
                            text_clip.x + (viewport_w - total_vis_w).max(0.0)
                        } else {
                            text_clip.x
                        };
                        // Optically centered baseline inside 36px pill for 13.5px PingFang SC / SF Pro
                        let baseline_y = pill.y + pill.height * 0.5 + 4.7;

                        if !vis_committed.is_empty() {
                            cmds.push(DrawCommand::Text {
                                text: vis_committed.to_string(),
                                x: draw_x,
                                y: baseline_y,
                                style: TextStyle {
                                    font_size: STREAM_TEXT_SIZE,
                                    bold: false,
                                    color: ink_primary.with_alpha(ink_primary.a * text_vis * alpha),
                                },
                            });
                        }
                        if !vis_tentative.is_empty() {
                            cmds.push(DrawCommand::Text {
                                text: vis_tentative.to_string(),
                                x: draw_x + committed_w,
                                y: baseline_y,
                                style: TextStyle {
                                    font_size: STREAM_TEXT_SIZE,
                                    bold: false,
                                    color: ink_muted.with_alpha(ink_muted.a * text_vis * alpha),
                                },
                            });
                        }
                        cmds.push(DrawCommand::PopFadeClip);
                    }
                }

                // 4. Tactile stop-and-finish button docked on the right while recording (fades out in Polishing)
                let stop_alpha = (1.0 - morph) * alpha;
                if stop_alpha > 0.03 {
                    let btn_cx = pill.right() - STOP_BTN_PAD_RIGHT - STOP_BTN_RADIUS;
                    let btn_cy = pill.y + pill.height * 0.5;
                    cmds.push(DrawCommand::Circle {
                        cx: btn_cx,
                        cy: btn_cy,
                        radius: STOP_BTN_RADIUS,
                        fill: Some(Rgba::ACCENT_ROSE.with_alpha(if is_dark {
                            0.22 * stop_alpha
                        } else {
                            0.13 * stop_alpha
                        })),
                        stroke: Some((
                            Rgba::ACCENT_ROSE.with_alpha(if is_dark {
                                0.42 * stop_alpha
                            } else {
                                0.26 * stop_alpha
                            }),
                            1.0,
                        )),
                    });
                    let sq = 7.4;
                    cmds.push(DrawCommand::RoundedRect {
                        rect: PxRect::new(btn_cx - sq * 0.5, btn_cy - sq * 0.5, sq, sq),
                        radius: 2.0,
                        fill: Some(Rgba::ACCENT_ROSE.with_alpha(0.95 * stop_alpha)),
                        stroke: None,
                    });
                }
            }
            CapsulePhase::Notice => {
                // Subtle status emerald dot + clean centered notice text
                let dot_x = pill.x + 17.0;
                let cy = pill.y + pill.height * 0.5;
                cmds.push(DrawCommand::Circle {
                    cx: dot_x,
                    cy,
                    radius: 3.5,
                    fill: Some(Rgba::ACCENT_EMERALD.with_alpha(alpha)),
                    stroke: None,
                });
                let clip = PxRect::new(
                    pill.x + 28.0,
                    pill.y + 2.0,
                    (pill.width - 42.0).max(20.0),
                    pill.height - 4.0,
                );
                cmds.push(DrawCommand::PushClip { rect: clip });
                cmds.push(DrawCommand::Text {
                    text: self.notice_text.clone(),
                    x: pill.x + 28.0,
                    y: cy + 4.5,
                    style: TextStyle {
                        font_size: 13.0,
                        bold: false,
                        color: ink_primary.with_alpha(ink_primary.a * alpha),
                    },
                });
                cmds.push(DrawCommand::PopClip);
            }
            CapsulePhase::Hidden => {}
        }

        FramePlan {
            width: CAPSULE_CANVAS_W,
            height: CAPSULE_CANVAS_H,
            glass_mask: Some(GlassMask { rect: pill, radius }),
            commands: cmds,
        }
    }

    /// Calibrated `(highlight_a, primary_b)` palette pair for the active effect & light/dark surface.
    fn effect_palette(&self) -> (Rgba, Rgba) {
        let is_dark = self.surface_theme == CapsuleSurfaceTheme::Dark;
        match (self.effect_style, is_dark) {
            (CapsuleEffectStyle::AuroraRibbon, false) => (
                Rgba::new(0.918, 0.345, 0.047, 1.0), // #EA580C warm amber-orange
                Rgba::new(0.882, 0.114, 0.282, 1.0), // #E11D48 vivid aurora rose
            ),
            (CapsuleEffectStyle::AuroraRibbon, true) => (
                Rgba::new(1.0, 0.682, 0.525, 1.0), // #FFAE86
                Rgba::new(1.0, 0.380, 0.557, 1.0), // #FF618E
            ),
            (CapsuleEffectStyle::Stardust, false) => (
                Rgba::new(0.008, 0.518, 0.780, 1.0), // #0284C7 deep sky
                Rgba::new(0.310, 0.275, 0.898, 1.0), // #4F46E5 cosmic indigo
            ),
            (CapsuleEffectStyle::Stardust, true) => (
                Rgba::new(0.600, 0.929, 1.0, 1.0), // #99EDFF
                Rgba::new(0.388, 0.541, 1.0, 1.0), // #638AFF
            ),
            (CapsuleEffectStyle::BeadChain, false) => (
                Rgba::new(0.851, 0.467, 0.024, 1.0), // #D97706 rich amber gold
                Rgba::new(0.918, 0.345, 0.047, 1.0), // #EA580C coral flame
            ),
            (CapsuleEffectStyle::BeadChain, true) => (
                Rgba::new(1.0, 0.965, 0.851, 1.0), // #FFF6D9
                Rgba::new(1.0, 0.592, 0.380, 1.0), // #FF9761
            ),
            (CapsuleEffectStyle::AcousticGrid, false) => (
                Rgba::new(0.051, 0.580, 0.533, 1.0), // #0D9488 deep teal
                Rgba::new(0.008, 0.518, 0.780, 1.0), // #0284C7 lake blue
            ),
            (CapsuleEffectStyle::AcousticGrid, true) => (
                Rgba::new(0.643, 1.0, 0.941, 1.0),   // #A4FFF0
                Rgba::new(0.149, 0.675, 0.800, 1.0), // #26ACCC
            ),
            (CapsuleEffectStyle::ColumnRefresh, false) => (
                Rgba::new(0.020, 0.588, 0.412, 1.0), // #059669 emerald jade
                Rgba::new(0.051, 0.580, 0.533, 1.0), // #0D9488 deep cyan-teal
            ),
            (CapsuleEffectStyle::ColumnRefresh, true) => (
                Rgba::new(0.745, 1.0, 0.898, 1.0),   // #BEFFE5
                Rgba::new(0.149, 0.780, 0.659, 1.0), // #26C7A8
            ),
            (CapsuleEffectStyle::FluidDual, false) => (Rgba::ACCENT_CYAN, Rgba::ACCENT_BLUE),
            (CapsuleEffectStyle::FluidDual, true) => (
                Rgba::new(0.220, 0.741, 0.973, 1.0), // #38BDF8
                Rgba::new(0.376, 0.647, 0.980, 1.0), // #60A5FA
            ),
        }
    }

    /// Samples the animated horizontal shimmer gradient (`b -> a -> b`) at normalized `x ∈ [-1, 1]`.
    fn gradient_at(&self, norm_x: f32) -> Rgba {
        let (a, b) = self.effect_palette();
        let u = (norm_x * 0.5 + 0.5).clamp(0.0, 1.0);
        let peak = 0.5 + 0.24 * (self.anim_time * 3.0).sin();
        let dist = ((u - peak).abs() / 0.52).clamp(0.0, 1.0);
        a.lerp(b, dist)
    }

    #[inline]
    fn det_noise(i: f32) -> f32 {
        let v = (i * 77.12).sin() * 4318.0;
        v - v.floor()
    }

    /// Maximum safe vertical displacement from `cy` inside a `36px` tall pill (leaving crisp
    /// top/bottom glass breathing margin and tapering smoothly inside rounded endcaps).
    #[inline]
    fn safe_half_y(area: PxRect, px: f32, inset: f32) -> f32 {
        let r = (area.height * 0.5 - inset).max(2.0);
        let straight = (area.width * 0.5 - area.height * 0.5).max(0.0);
        let cx = area.x + area.width * 0.5;
        let dx_cap = ((px - cx).abs() - straight).max(0.0);
        if dx_cap >= r {
            return 0.0;
        }
        (r * r - dx_cap * dx_cap).sqrt()
    }

    /// 04 极光丝带: layered multi-strand ribbons undulating with voice -> flowing aurora band on polish.
    fn emit_aurora_ribbon(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        p: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 2.5 * dock;
        let half_w = ((area.width - pad_x * 2.0) * 0.5).max(10.0);
        let half_h = (area.height * 0.32).min(10.8);
        let cx = area.x + area.width * 0.5;
        let cy = area.y + area.height * 0.5;
        let t = self.anim_time;
        let v = self.wave_energy_spring.current.clamp(0.08, 1.0);
        let (col_a, col_b) = self.effect_palette();
        let is_dark = self.surface_theme == CapsuleSurfaceTheme::Dark;

        let layers = if dock > 0.5 { 11usize } else { 18usize };
        let samples = if dock > 0.5 { 20usize } else { 32usize };
        let layer_alpha = if is_dark { 0.22 } else { 0.24 };

        for layer in 0..layers {
            let fi = (layer as f32 / (layers - 1).max(1) as f32) * 31.0;
            let blend = layer as f32 / (layers - 1).max(1) as f32;
            let color = col_b
                .lerp(col_a, (1.0 - (blend - 0.5).abs() * 1.8).clamp(0.0, 1.0))
                .with_alpha(layer_alpha * alpha);
            let mut pts = Vec::with_capacity(samples);
            for s in 0..samples {
                let x = (s as f32 / (samples - 1) as f32) * 2.0 - 1.0;
                let h = 1.0 - x * x;
                let px = cx + x * half_w;
                let max_y = Self::safe_half_y(area, px, 4.5).max(1.5);
                let speak_y = (0.14 + 0.78 * v)
                    * (6.0 * x + self.wave_phase * 0.95 + fi * 0.064).sin()
                    * (fi * 0.04 + x).cos();
                let polish_y =
                    0.46 * (4.0 * x - t * 3.0).sin() + 0.22 * (x * 7.0 + fi * 0.1 + t * 3.0).cos();
                let dy = (h * (speak_y + (polish_y - speak_y) * p) * half_h).clamp(-max_y, max_y);
                pts.push((px, cy + dy));
            }
            cmds.push(DrawCommand::SmoothStroke {
                points: pts,
                width: if dock > 0.5 { 0.95 } else { 1.1 },
                color,
                closed: false,
            });
        }
    }

    /// 01 星尘: micro-particles dispersing on voice -> coalescing smoothly into a rotating cosmic ring.
    fn emit_stardust(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        p: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 2.5 * dock;
        let half_w = ((area.width - pad_x * 2.0) * 0.5).max(10.0);
        let half_h = (area.height * 0.30).min(10.4);
        let cx = area.x + area.width * 0.5;
        let cy = area.y + area.height * 0.5;
        let t = self.anim_time;
        let v = self.wave_energy_spring.current.clamp(0.06, 1.0);
        let phase = self.wave_phase;
        let count = if dock > 0.5 { 64usize } else { 145usize };

        for i in 0..count {
            let fi = i as f32;
            let x = Self::det_noise(fi) * 2.0 - 1.0;
            let h = 1.0 - x * x;
            let z = Self::det_noise(fi + 501.0);
            let q = TAU * x + t * 2.0 + z;

            let speak_x = x * half_w * (0.90 + 0.08 * v);
            let polish_x = q.cos() * (half_w * (0.42 + z * 0.16));
            let px = cx + speak_x + (polish_x - speak_x) * p;

            let voice_pulse = 0.78 + 0.36 * v;
            let base_r = 0.62 + Self::det_noise(fi + 900.0) * 0.95;
            let r = base_r * (voice_pulse + (1.0 - voice_pulse) * p) * (1.0 - dock * 0.18);

            let max_y = (Self::safe_half_y(area, px, 4.2) - r).max(0.5);
            let speak_y = h
                * (0.10 + v * 0.88)
                * ((x * 9.0 + phase * 1.15).sin() * 0.36 + (z - 0.5) * 1.25)
                * half_h;
            let polish_y = (q.sin() * (0.42 + z * 0.28) + 0.16 * (3.0 * q + t).cos()) * half_h;
            let dy = (speak_y + (polish_y - speak_y) * p).clamp(-max_y, max_y);
            let py = cy + dy;

            let dot_a = ((0.30 + 0.70 * z) * (0.68 + 0.32 * v.max(p))) * alpha;
            let col = self
                .gradient_at((px - cx) / half_w.max(1.0))
                .with_alpha(dot_a);
            cmds.push(DrawCommand::Circle {
                cx: px,
                cy: py,
                radius: r,
                fill: Some(col),
                stroke: None,
            });
        }
    }

    /// 13 星尘珠链: undulating luminous bead chain + companion sparks -> 3D spinning meteor ring.
    fn emit_bead_chain(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        p: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 3.0 * dock;
        let half_w = ((area.width - pad_x * 2.0) * 0.5).max(10.0);
        let half_h = (area.height * 0.30).min(10.2);
        let cx = area.x + area.width * 0.5;
        let cy = area.y + area.height * 0.5;
        let t = self.anim_time;
        let v = self.wave_energy_spring.current.clamp(0.08, 1.0);
        let half_n: i32 = if dock > 0.5 { 5 } else { 9 };

        for i in -half_n..=half_n {
            let fi = i as f32;
            let u = fi / (half_n as f32 + 1.0);
            let h = 1.0 - u * u;
            let q = fi * 0.52 + self.wave_phase * 1.25;
            let z = (fi * 0.83 + t * 3.0).cos();

            let speak_x = (fi / half_n as f32) * half_w * 0.90;
            let polish_x = half_w * 0.46 * z;
            let px = cx + speak_x + (polish_x - speak_x) * p;

            let speak_r = (1.25 + v * 1.35 * h) * (1.0 - dock * 0.2);
            let polish_r = (1.60 + 0.65 * z) * (1.0 - dock * 0.15);
            let r = (speak_r + (polish_r - speak_r) * p).max(0.5);

            let max_y = (Self::safe_half_y(area, px, 4.2) - r).max(0.5);
            let speak_y = (0.10 + v * 0.78) * h * q.sin() * half_h;
            let polish_y = 0.52 * (fi * 0.83 + t * 3.0).sin() * half_h;
            let py = cy + (speak_y + (polish_y - speak_y) * p).clamp(-max_y, max_y);

            let col = self
                .gradient_at((px - cx) / half_w.max(1.0))
                .with_alpha((0.76 + 0.22 * z) * alpha);
            cmds.push(DrawCommand::Circle {
                cx: px,
                cy: py,
                radius: r,
                fill: Some(col),
                stroke: None,
            });

            if p < 0.95 {
                let spark_a = (1.0 - p) * 0.62 * alpha;
                let spark_r = 0.95 * (1.0 - dock * 0.2);
                let sx = cx + speak_x;
                let spark_max_y = (Self::safe_half_y(area, sx, 4.2) - spark_r).max(0.5);
                for sign in [-1.0_f32, 1.0_f32] {
                    let sdy = ((v * 0.58 * h * q.sin()
                        + sign * 0.42 * v * (fi * 2.0 + t * 7.0).cos())
                        * half_h)
                        .clamp(-spark_max_y, spark_max_y);
                    cmds.push(DrawCommand::Circle {
                        cx: sx,
                        cy: cy + sdy,
                        radius: spark_r,
                        fill: Some(self.gradient_at(u).with_alpha(spark_a)),
                        stroke: None,
                    });
                }
            }
        }
    }

    /// 23 声栅丝带: floating short vertical bars tracing a ribbon wave -> aligning & sweeping on polish.
    fn emit_acoustic_grid(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        p: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 3.0 * dock;
        let half_w = ((area.width - pad_x * 2.0) * 0.5).max(10.0);
        let half_h = (area.height * 0.31).min(10.8);
        let cx = area.x + area.width * 0.5;
        let cy = area.y + area.height * 0.5;
        let t = self.anim_time;
        let v = self.wave_energy_spring.current.clamp(0.08, 1.0);
        let sweep = ((t * 0.59).fract()) * 3.0 - 1.5;
        let half_n: i32 = if dock > 0.5 { 6 } else { 11 };
        let bar_w = if dock > 0.5 { 2.1 } else { 2.6 };

        for i in -half_n..=half_n {
            let x = i as f32 / half_n as f32;
            let h = 1.0 - x * x;
            let px = cx + x * half_w;
            let max_y = (Self::safe_half_y(area, px, 4.5) - bar_w * 0.5).max(1.0);
            let mid = h * (0.08 + v * 0.44) * (5.0 * x - self.wave_phase * 1.1).sin();
            let rad = h * (0.09 + v * 0.34 * (1.0 + 0.35 * (7.0 * x + t * 4.0).sin()));
            let d = (x - sweep) * 4.8;
            let u = (-d * d).exp();

            let y1 = (((mid - rad) + ((-0.10 - 0.52 * u) - (mid - rad)) * p) * half_h)
                .clamp(-max_y, max_y);
            let y2 = (((mid + rad) + ((0.10 + 0.52 * u) - (mid + rad)) * p) * half_h)
                .clamp(-max_y, max_y);
            let bar_a = (0.94 + ((0.36 + 0.64 * u) - 0.94) * p) * alpha;

            cmds.push(DrawCommand::Line {
                x1: px,
                y1: cy + y1,
                x2: px,
                y2: cy + y2,
                width: bar_w,
                color: self.gradient_at(x).with_alpha(bar_a),
            });
        }
    }

    /// 26 逐列刷新: sampled wave moving across grid dots -> vertical refresh cursor rewriting polarity.
    fn emit_column_refresh(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        p: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 3.0 * dock;
        let half_w = ((area.width - pad_x * 2.0) * 0.5).max(10.0);
        let cx = area.x + area.width * 0.5;
        let cy = area.y + area.height * 0.5;
        let t = self.anim_time;
        let v = self.wave_energy_spring.current.clamp(0.08, 1.0);
        let half_cols: i32 = if dock > 0.5 { 4 } else { 8 };
        let row_step = if dock > 0.5 { 3.7 } else { 4.2 };

        let cycle = t * 0.52;
        let edge = cycle.fract() * 2.8 - 1.4;
        let pass = (cycle.floor() as i32) % 2;

        for i in -half_cols..=half_cols {
            let x = i as f32 / half_cols as f32;
            let h = 1.0 - x * x;
            let px = cx + x * half_w;
            let crest = (0.28 + v * 1.65) * h * (6.0 * x - t * 5.0).sin();
            let z = x - edge;
            let sign = if pass == 0 { -1.0_f32 } else { 1.0_f32 };
            let target_row = sign * (z * 10.0).tanh() * 1.45 * (x * 5.0).sin();
            let cursor_glow = (-(z * 10.0) * (z * 10.0)).exp();

            for j in -2..=2 {
                let fj = j as f32;
                let py = cy + fj * row_step;

                let speak_d = (fj - crest) * 1.15;
                let speak_light = 0.14 + 0.86 * (-(speak_d * speak_d)).exp();

                let pol_d = (fj - target_row) * 1.45;
                let polish_light = 0.10 + 0.90 * (-(pol_d * pol_d)).exp().max(cursor_glow);

                let power = speak_light + (polish_light - speak_light) * p;
                let r = (0.72 + 1.25 * power) * (1.0 - dock * 0.15);
                cmds.push(DrawCommand::Circle {
                    cx: px,
                    cy: py,
                    radius: r,
                    fill: Some(self.gradient_at(x).with_alpha(power * alpha)),
                    stroke: None,
                });
            }
        }
    }

    /// Original Votype listening animation: two layered continuous Bezier harmonic strings
    /// (Cobalt + Indigo) plus a delicate outer glow ribbon, smoothly tapered to zero at both tips.
    fn emit_fluid_ribbon(
        &self,
        cmds: &mut Vec<DrawCommand>,
        area: PxRect,
        alpha: f32,
        shrink: f32,
        dock: f32,
    ) {
        if alpha < 0.01 {
            return;
        }
        let pad_x = 12.0 * (1.0 - dock) + 2.0 * dock;
        let full_w = (area.width - pad_x * 2.0).max(16.0);
        // Slightly contract horizontally as the wave condenses into the orbital beads during morph.
        let span = full_w * (0.45 + 0.55 * shrink);
        let left = area.x + (area.width - span) * 0.5;
        let cy = area.y + area.height * 0.5;

        let energy = self.wave_energy_spring.current.clamp(0.06, 1.0);
        let max_amp = RIBBON_MAX_AMP_COMPACT * (1.0 - dock) + RIBBON_MAX_AMP_DOCKED * dock;
        let amp = (RIBBON_MIN_AMP + energy * (max_amp - RIBBON_MIN_AMP)) * shrink;
        let phase = self.wave_phase;
        let t = self.anim_time;

        // 0. Subtle baseline string anchor so silence still looks poised and intentional
        cmds.push(DrawCommand::Line {
            x1: left,
            y1: cy,
            x2: left + span,
            y2: cy,
            width: 0.75,
            color: Rgba::ACCENT_BLUE.with_alpha(0.14 * alpha),
        });

        let samples = if dock > 0.5 {
            RIBBON_SAMPLES_DOCKED
        } else {
            RIBBON_SAMPLES_COMPACT
        };
        let mut primary_pts = Vec::with_capacity(samples);
        let mut secondary_pts = Vec::with_capacity(samples);

        for i in 0..samples {
            let u = i as f32 / (samples - 1) as f32;
            let x = left + u * span;
            // Smooth Hann-like acoustic envelope pins both ends gracefully to `cy`
            let env = (std::f32::consts::PI * u).sin().max(0.0).powf(1.6);

            let primary_wave = (u * 2.2 * std::f32::consts::PI + phase).sin() * 0.64
                + (u * 4.1 * std::f32::consts::PI - phase * 0.62 + 0.4).sin() * 0.36;
            let secondary_wave = (u * 2.5 * std::f32::consts::PI - phase * 0.78 + 1.25).sin()
                * 0.66
                + (u * 4.4 * std::f32::consts::PI + t * 2.4).sin() * 0.34;

            primary_pts.push((x, cy + primary_wave * env * amp));
            secondary_pts.push((x, cy + secondary_wave * env * amp * 0.72));
        }

        // 1. Soft translucent cobalt-sky aura ribbon behind the primary string
        cmds.push(DrawCommand::SmoothStroke {
            points: primary_pts.clone(),
            width: (4.6 - dock * 0.9) * shrink.max(0.5),
            color: Rgba::ACCENT_CYAN.with_alpha(0.15 * alpha * (0.45 + 0.55 * energy)),
            closed: false,
        });

        // 2. Counter-traveling indigo harmonic string
        cmds.push(DrawCommand::SmoothStroke {
            points: secondary_pts,
            width: 1.45 - dock * 0.15,
            color: Rgba::ACCENT_INDIGO.with_alpha(0.56 * alpha),
            closed: false,
        });

        // 3. Crisp primary Votype cobalt acoustic ribbon
        cmds.push(DrawCommand::SmoothStroke {
            points: primary_pts,
            width: 2.15 - dock * 0.25,
            color: Rgba::ACCENT_BLUE.with_alpha(0.96 * alpha),
            closed: false,
        });

        // 4. Delicate terminal pin dots at both ribbon anchors
        let pin_r = (1.25 - dock * 0.2) * shrink;
        if pin_r > 0.35 {
            let pin_color = Rgba::ACCENT_BLUE.with_alpha(0.55 * alpha);
            cmds.push(DrawCommand::Circle {
                cx: left,
                cy,
                radius: pin_r,
                fill: Some(pin_color),
                stroke: None,
            });
            cmds.push(DrawCommand::Circle {
                cx: left + span,
                cy,
                radius: pin_r,
                fill: Some(pin_color),
                stroke: None,
            });
        }
    }

    /// Original Votype polishing animation: three luminous beads orbiting on a gently tilted
    /// gravitational ellipse with 3D depth parallax and liquid comet trails, accented by a
    /// restrained traveling specular arc along the capsule's inner glass rim.
    fn emit_orbital_polish(
        &self,
        cmds: &mut Vec<DrawCommand>,
        outer_pill: PxRect,
        content_pill: PxRect,
        morph: f32,
        alpha: f32,
    ) {
        let vis = morph * alpha;
        if vis < 0.01 {
            return;
        }

        // 1. Restrained traveling shimmer arc gliding clockwise along the inner capsule rim
        self.emit_pill_rim_shimmer(cmds, outer_pill, vis);

        let cx = content_pill.x + content_pill.width * 0.5;
        let cy = content_pill.y + content_pill.height * 0.5;
        let scale = 0.55 + 0.45 * morph;
        let rx = (content_pill.width * 0.27).clamp(12.0, 23.0) * scale;
        let ry = 6.8 * scale;
        let cos_t = ORBIT_TILT_RAD.cos();
        let sin_t = ORBIT_TILT_RAD.sin();

        let orbit_pt = |angle: f32| -> (f32, f32, f32) {
            let ex = rx * angle.cos();
            let ey = ry * angle.sin();
            let px = cx + ex * cos_t - ey * sin_t;
            let py = cy + ex * sin_t + ey * cos_t;
            // depth in 0.0 (far/back) .. 1.0 (near/front)
            let depth = angle.sin() * 0.5 + 0.5;
            (px, py, depth)
        };

        // 2. Whisper-thin tilted elliptical guide track
        let track_n = 28usize;
        let mut track_pts = Vec::with_capacity(track_n);
        for i in 0..track_n {
            let a = (i as f32 / track_n as f32) * TAU;
            let (px, py, _) = orbit_pt(a);
            track_pts.push((px, py));
        }
        cmds.push(DrawCommand::SmoothStroke {
            points: track_pts,
            width: 0.85,
            color: Rgba::ACCENT_BLUE.with_alpha(0.13 * vis),
            closed: true,
        });

        // 3. Three orbiting luminous beads (Cobalt, Indigo, Sky Cyan) sorted back-to-front
        let palette = [Rgba::ACCENT_BLUE, Rgba::ACCENT_INDIGO, Rgba::ACCENT_CYAN];
        let base_angle = self.anim_time * ORBIT_SPEED;
        let mut beads: [(usize, f32, f32, f32, f32); 3] = [(0, 0.0, 0.0, 0.0, 0.0); 3];
        for (idx, slot) in beads.iter_mut().enumerate() {
            let angle = base_angle + (idx as f32) * (TAU / 3.0);
            let (px, py, depth) = orbit_pt(angle);
            *slot = (idx, angle, px, py, depth);
        }
        beads.sort_by(|a, b| a.4.total_cmp(&b.4));

        for (idx, angle, px, py, depth) in beads {
            let color = palette[idx];
            // Soft liquid comet tail behind each bead along the orbital curve
            for step in (1..=ORBIT_TRAIL_STEPS).rev() {
                let frac = step as f32 / (ORBIT_TRAIL_STEPS as f32 + 1.0);
                let tail_angle = angle - step as f32 * 0.14;
                let (tx, ty, t_depth) = orbit_pt(tail_angle);
                let tail_r = (1.65 + 1.05 * t_depth) * (1.0 - frac * 0.72) * scale;
                let tail_a = (1.0 - frac).powf(1.4) * (0.20 + 0.28 * t_depth) * vis;
                if tail_r > 0.25 && tail_a > 0.015 {
                    cmds.push(DrawCommand::Circle {
                        cx: tx,
                        cy: ty,
                        radius: tail_r,
                        fill: Some(color.with_alpha(tail_a)),
                        stroke: None,
                    });
                }
            }

            // Subtle ambient halo around the bead
            let r = (1.95 + 1.35 * depth) * scale;
            cmds.push(DrawCommand::Circle {
                cx: px,
                cy: py,
                radius: r * 1.75,
                fill: Some(color.with_alpha((0.08 + 0.12 * depth) * vis)),
                stroke: None,
            });

            // Crisp luminous bead core
            cmds.push(DrawCommand::Circle {
                cx: px,
                cy: py,
                radius: r,
                fill: Some(color.with_alpha((0.55 + 0.45 * depth) * vis)),
                stroke: None,
            });
        }
    }

    /// Samples a traveling specular highlight arc along the rounded pill's inner perimeter.
    fn emit_pill_rim_shimmer(&self, cmds: &mut Vec<DrawCommand>, pill: PxRect, vis: f32) {
        let inset = 1.6;
        let w = (pill.width - inset * 2.0).max(8.0);
        let h = (pill.height - inset * 2.0).max(8.0);
        let r = h * 0.5;
        let straight = (w - h).max(0.0);
        let left_cx = pill.x + inset + r;
        let right_cx = left_cx + straight;
        let cy = pill.y + pill.height * 0.5;

        let arc_len = std::f32::consts::PI * r;
        let perimeter = 2.0 * straight + 2.0 * arc_len;
        if perimeter < 8.0 {
            return;
        }

        let point_on_pill = |s_in: f32| -> (f32, f32) {
            let mut s = s_in.rem_euclid(perimeter);
            if s < straight {
                return (left_cx + s, cy - r);
            }
            s -= straight;
            if s < arc_len {
                let theta = -std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::PI;
                return (right_cx + r * theta.cos(), cy + r * theta.sin());
            }
            s -= arc_len;
            if s < straight {
                return (right_cx - s, cy + r);
            }
            s -= straight;
            let theta = std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::PI;
            (left_cx + r * theta.cos(), cy + r * theta.sin())
        };

        let head = (self.anim_time * 0.42).fract() * perimeter;
        let span = perimeter * RIM_SHIMMER_ARC_FRAC;
        let mut pts = Vec::with_capacity(RIM_SHIMMER_SEGMENTS + 1);
        for i in 0..=RIM_SHIMMER_SEGMENTS {
            let u = i as f32 / RIM_SHIMMER_SEGMENTS as f32;
            pts.push(point_on_pill(head - span * 0.5 + u * span));
        }

        cmds.push(DrawCommand::SmoothStroke {
            points: pts.clone(),
            width: 2.2,
            color: Rgba::ACCENT_CYAN.with_alpha(0.16 * vis),
            closed: false,
        });
        cmds.push(DrawCommand::SmoothStroke {
            points: pts,
            width: 1.15,
            color: Rgba::ACCENT_BLUE.with_alpha(0.36 * vis),
            closed: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::HeuristicTextMeasurer;

    #[test]
    fn capsule_transitions_compact_to_500px_streaming_fade_to_polishing_scanner() {
        let measurer = HeuristicTextMeasurer;
        let mut cap = CapsuleModel::new();
        cap.begin_listening();
        assert_eq!(cap.phase, CapsulePhase::ListeningCompact);
        assert_eq!(cap.width_spring.target, CAPSULE_COMPACT_W);

        // Left-clicking during recording finishes recording; right-clicking cancels
        let listen_pill = cap.pill_rect();
        let listen_center = PxPoint {
            x: listen_pill.x + listen_pill.width * 0.5,
            y: listen_pill.y + listen_pill.height * 0.5,
        };
        assert_eq!(
            cap.handle_click(listen_center, false),
            CapsuleAction::FinishRecording
        );
        assert_eq!(cap.handle_click(listen_center, true), CapsuleAction::Cancel);

        // Feed long streaming text -> expands cleanly up to 500px cap & scrolls left with fade
        let long_text =
            "这是一段超过五百像素最大宽度的实时语音识别流式转写文字用来验证胶囊自动展开与左侧渐隐滚动定位效果";
        cap.update_transcript(long_text, "进行中", &measurer);
        assert_eq!(cap.phase, CapsulePhase::StreamingText);
        assert_eq!(cap.width_spring.target, CAPSULE_STREAM_MAX_W);
        assert_eq!(CAPSULE_STREAM_MAX_W, 500.0);
        assert_eq!(cap.wave_left_ratio.target, 1.0);
        assert!(cap.scroll_x > 0.0);

        for _ in 0..45 {
            cap.tick(0.02);
        }
        let streaming_frame = cap.layout(&measurer);
        assert_eq!(streaming_frame.width, CAPSULE_CANVAS_W);
        assert_eq!(streaming_frame.height, CAPSULE_CANVAS_H);
        let mask = streaming_frame.glass_mask.expect("capsule glass mask");
        assert!(mask.rect.width > 480.0 && mask.rect.width <= 500.5);
        assert!(streaming_frame.commands.iter().any(|c| matches!(
            c,
            DrawCommand::PushFadeClip { fade_left, .. } if *fade_left > 10.0
        )));

        // Release hotkey -> polish collapses text & narrows to compact 3-bead orbital pill
        cap.begin_polishing();
        assert_eq!(cap.phase, CapsulePhase::Polishing);
        assert_eq!(cap.width_spring.target, CAPSULE_POLISH_W);
        for _ in 0..45 {
            cap.tick(0.02);
        }
        let polish_frame = cap.layout(&measurer);
        assert!(polish_frame
            .commands
            .iter()
            .any(|c| matches!(c, DrawCommand::SmoothStroke { .. })));
        let pill = cap.pill_rect();
        assert!(pill.width < 95.0);
        let center = PxPoint {
            x: pill.x + pill.width * 0.5,
            y: pill.y + pill.height * 0.5,
        };
        assert_eq!(cap.handle_click(center, false), CapsuleAction::SkipPolish);
        assert_eq!(cap.handle_click(center, true), CapsuleAction::Cancel);
    }

    #[test]
    fn listening_emits_fluid_dual_harmonic_ribbon_curves() {
        let measurer = HeuristicTextMeasurer;
        let mut cap = CapsuleModel::new();
        cap.begin_listening();
        cap.push_audio_level(0.08);
        for _ in 0..10 {
            cap.tick(0.02);
        }
        let frame = cap.layout(&measurer);
        let strokes = frame
            .commands
            .iter()
            .filter(|c| matches!(c, DrawCommand::SmoothStroke { closed: false, .. }))
            .count();
        assert!(strokes >= 3, "expected aura + secondary + primary ribbons");
    }

    #[test]
    fn all_six_curated_capsule_styles_and_both_themes_render_cleanly() {
        let measurer = HeuristicTextMeasurer;
        let styles = [
            CapsuleEffectStyle::AuroraRibbon,
            CapsuleEffectStyle::Stardust,
            CapsuleEffectStyle::BeadChain,
            CapsuleEffectStyle::AcousticGrid,
            CapsuleEffectStyle::ColumnRefresh,
            CapsuleEffectStyle::FluidDual,
        ];
        let themes = [
            CapsuleSurfaceTheme::Light,
            CapsuleSurfaceTheme::Outline,
            CapsuleSurfaceTheme::Dark,
        ];
        for style in styles {
            for theme in themes {
                let mut cap = CapsuleModel::new();
                cap.set_appearance(style, theme);
                cap.begin_listening();
                cap.push_audio_level(0.12);
                for _ in 0..8 {
                    cap.tick(0.02);
                }
                let listen = cap.layout(&measurer);
                assert!(
                    listen.commands.len() >= 5,
                    "listen frame empty for {style:?}/{theme:?}"
                );
                if theme == CapsuleSurfaceTheme::Dark {
                    assert!(listen
                        .commands
                        .iter()
                        .any(|c| matches!(c, DrawCommand::RadialGlow { .. })));
                }
                cap.begin_polishing();
                for _ in 0..20 {
                    cap.tick(0.02);
                }
                let polish = cap.layout(&measurer);
                assert!(
                    polish.commands.len() >= 5,
                    "polish frame empty for {style:?}/{theme:?}"
                );
            }
        }
    }

    #[test]
    fn soft_voice_rms_drives_vivid_capsule_energy() {
        let mut cap = CapsuleModel::new();
        cap.begin_listening();
        for _ in 0..10 {
            cap.push_audio_level(0.0016);
            cap.tick(0.03);
        }
        assert!(
            cap.wave_energy_spring.current > 0.55,
            "soft voice energy too weak: {}",
            cap.wave_energy_spring.current
        );
    }

    #[test]
    fn all_effects_stay_strictly_inside_pill_bounds_at_max_volume() {
        let measurer = HeuristicTextMeasurer;
        for style in [
            CapsuleEffectStyle::AuroraRibbon,
            CapsuleEffectStyle::Stardust,
            CapsuleEffectStyle::BeadChain,
            CapsuleEffectStyle::AcousticGrid,
            CapsuleEffectStyle::ColumnRefresh,
            CapsuleEffectStyle::FluidDual,
        ] {
            let mut cap = CapsuleModel::new();
            cap.set_appearance(style, CapsuleSurfaceTheme::Light);
            cap.begin_listening();
            for _ in 0..25 {
                cap.push_audio_level(0.45);
                cap.tick(0.02);
            }
            let pill = cap.pill_rect();
            let frame = cap.layout(&measurer);
            for cmd in &frame.commands {
                match cmd {
                    DrawCommand::Circle { cy, radius, .. } => {
                        assert!(
                            *cy - *radius >= pill.y + 1.0 && *cy + *radius <= pill.bottom() - 1.0,
                            "{style:?} circle spilled outside pill: cy={cy} r={radius} pill={pill:?}"
                        );
                    }
                    DrawCommand::Line { y1, y2, .. } => {
                        assert!(
                            *y1 >= pill.y + 1.0
                                && *y1 <= pill.bottom() - 1.0
                                && *y2 >= pill.y + 1.0
                                && *y2 <= pill.bottom() - 1.0,
                            "{style:?} line spilled outside pill: y1={y1} y2={y2} pill={pill:?}"
                        );
                    }
                    DrawCommand::SmoothStroke { points, .. } => {
                        for &(_, y) in points {
                            assert!(
                                y >= pill.y + 1.0 && y <= pill.bottom() - 1.0,
                                "{style:?} stroke spilled outside pill: y={y} pill={pill:?}"
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn streaming_tail_folds_from_left_on_word_boundaries_preserving_tail() {
        let measurer = HeuristicTextMeasurer;
        let (vis_c, vis_t, folded) = fit_streaming_tail(
            "please deploy the production cluster immediately ",
            "tomorrow morning",
            220.0,
            &measurer,
        );
        assert!(folded);
        assert_eq!(vis_t, "tomorrow morning");
        assert!(
            vis_c.is_empty() || !vis_c.starts_with("e "),
            "folded committed text must start at a clean word boundary, got: {vis_c:?}"
        );
    }
}
