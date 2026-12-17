//! Cross-platform pointer gesture detectors:
//! 1. Mouse shake floating orb detector (650 ms window, 3..=5 reversals by sensitivity,
//!    net/path <= 0.35, dwell hold + cooldown).
//! 2. I-Beam rapid-click recording trigger (420 ms window, 12 px radius, editability & I-Beam gate).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const SHAKE_WINDOW: Duration = Duration::from_millis(650);
pub const DWELL_HOLD: Duration = Duration::from_millis(140);
pub const GESTURE_COOLDOWN: Duration = Duration::from_millis(1500);

pub const RAPID_CLICK_WINDOW: Duration = Duration::from_millis(420);
pub const RAPID_CLICK_PRESS_MAX: Duration = Duration::from_millis(350);
pub const RAPID_CLICK_RADIUS_PX: f64 = 12.0;

#[derive(Debug, Clone, Copy)]
pub struct PointerSample {
    pub x: f64,
    pub y: f64,
    pub at: Instant,
}

#[derive(Debug, Clone, Copy)]
pub struct ShakeThresholds {
    pub min_path_px: f64,
    pub min_leg_px: f64,
    pub min_speed_px_per_sec: f64,
    pub min_reversals: usize,
}

/// Maps sensitivity `0.5..=2.0` (default `1.0`) to reversal count `3..=5` and distance thresholds.
pub fn shake_thresholds(sensitivity: f32) -> ShakeThresholds {
    let s = sensitivity.clamp(0.5, 2.0) as f64;
    let t = (s - 0.5) / 1.5; // 0.0 ..= 1.0
    let min_reversals = if s <= 0.7 {
        5
    } else if s < 1.5 {
        4
    } else {
        3
    };
    ShakeThresholds {
        min_path_px: 420.0 - 200.0 * t,
        min_leg_px: 44.0 - 22.0 * t,
        min_speed_px_per_sec: 900.0 - 350.0 * t,
        min_reversals,
    }
}

#[derive(Debug)]
pub struct MouseShakeDetector {
    sensitivity: f32,
    samples: VecDeque<PointerSample>,
    last_trigger: Option<Instant>,
}

impl MouseShakeDetector {
    pub fn new(sensitivity: f32) -> Self {
        Self {
            sensitivity: sensitivity.clamp(0.5, 2.0),
            samples: VecDeque::with_capacity(64),
            last_trigger: None,
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
    }

    /// Feeds a pointer movement sample. Returns `Some((x, y))` when a shake gesture fires.
    pub fn push_move(&mut self, sample: PointerSample) -> Option<(f64, f64)> {
        if let Some(last) = self.last_trigger {
            if sample.at.saturating_duration_since(last) < GESTURE_COOLDOWN {
                return None;
            }
        }
        if let Some(prev) = self.samples.back() {
            let dist = ((sample.x - prev.x).powi(2) + (sample.y - prev.y).powi(2)).sqrt();
            if dist < 3.0 {
                return None;
            }
        }
        self.samples.push_back(sample);
        while let Some(front) = self.samples.front() {
            if sample.at.saturating_duration_since(front.at) > SHAKE_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }

        if self.samples.len() < 4 {
            return None;
        }

        let th = shake_thresholds(self.sensitivity);
        let first = *self.samples.front()?;
        let last = *self.samples.back()?;
        let elapsed_s = last.at.saturating_duration_since(first.at).as_secs_f64();
        if elapsed_s < 0.08 {
            return None;
        }

        let mut total_path = 0.0;
        let mut reversals = 0usize;
        let mut leg_dx = 0.0;
        let mut last_dir: i8 = 0;

        for pair in self.samples.iter().collect::<Vec<_>>().windows(2) {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            total_path += (dx * dx + dy * dy).sqrt();
            leg_dx += dx;

            if leg_dx.abs() >= th.min_leg_px {
                let dir = if leg_dx > 0.0 { 1 } else { -1 };
                if last_dir != 0 && dir != last_dir {
                    reversals += 1;
                }
                last_dir = dir;
                leg_dx = 0.0;
            }
        }

        let net = ((last.x - first.x).powi(2) + (last.y - first.y).powi(2)).sqrt();
        let speed = total_path / elapsed_s;

        if total_path >= th.min_path_px
            && reversals >= th.min_reversals
            && speed >= th.min_speed_px_per_sec
            && (net / total_path) <= 0.35
        {
            self.last_trigger = Some(sample.at);
            self.samples.clear();
            return Some((last.x, last.y));
        }

        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEditability {
    Editable,
    NotEditable,
    SecureBlocked,
    Unknown,
}

/// Gate determining whether a completed rapid-click burst at `(x, y)` should start recording.
pub fn evaluate_ibeam_rapid_click_gate(
    ax_verdict: InputEditability,
    cursor_is_ibeam: bool,
) -> bool {
    match ax_verdict {
        InputEditability::Editable => true,
        InputEditability::NotEditable | InputEditability::SecureBlocked => false,
        InputEditability::Unknown => cursor_is_ibeam,
    }
}

#[derive(Debug)]
pub struct RapidClickDetector {
    required_clicks: u8,
    pending_press: Option<PointerSample>,
    clicks: VecDeque<PointerSample>,
    last_trigger: Option<Instant>,
}

impl RapidClickDetector {
    pub fn new(required_clicks: u8) -> Self {
        Self {
            required_clicks: required_clicks.clamp(2, 6),
            pending_press: None,
            clicks: VecDeque::with_capacity(8),
            last_trigger: None,
        }
    }

    pub fn on_left_down(&mut self, sample: PointerSample) {
        self.pending_press = Some(sample);
    }

    pub fn on_left_up(
        &mut self,
        sample: PointerSample,
        ax_verdict: InputEditability,
        cursor_is_ibeam: bool,
    ) -> Option<(f64, f64)> {
        let press = self.pending_press.take()?;
        if sample.at.saturating_duration_since(press.at) > RAPID_CLICK_PRESS_MAX {
            self.clicks.clear();
            return None;
        }
        let drag_dist = ((sample.x - press.x).powi(2) + (sample.y - press.y).powi(2)).sqrt();
        if drag_dist > RAPID_CLICK_RADIUS_PX {
            self.clicks.clear();
            return None;
        }
        if let Some(last) = self.last_trigger {
            if sample.at.saturating_duration_since(last) < GESTURE_COOLDOWN {
                return None;
            }
        }

        // Enforce consecutive inter-click interval <= RAPID_CLICK_WINDOW (420ms) and spatial radius
        // <= 12px so 3/4/5/6 rapid clicks trigger comfortably without requiring superhuman speed.
        if let Some(prev) = self.clicks.back() {
            let gap_too_long = sample.at.saturating_duration_since(prev.at) > RAPID_CLICK_WINDOW;
            let too_far = ((sample.x - prev.x).powi(2) + (sample.y - prev.y).powi(2)).sqrt()
                > RAPID_CLICK_RADIUS_PX;
            if gap_too_long || too_far {
                self.clicks.clear();
            }
        }
        while let Some(front) = self.clicks.front() {
            let drift = ((sample.x - front.x).powi(2) + (sample.y - front.y).powi(2)).sqrt();
            if drift > RAPID_CLICK_RADIUS_PX {
                self.clicks.pop_front();
            } else {
                break;
            }
        }

        self.clicks.push_back(sample);
        if self.clicks.len() >= self.required_clicks as usize {
            self.clicks.clear();
            if evaluate_ibeam_rapid_click_gate(ax_verdict, cursor_is_ibeam) {
                self.last_trigger = Some(sample.at);
                return Some((sample.x, sample.y));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_shake_triggers_on_reversals_within_650ms() {
        let mut det = MouseShakeDetector::new(1.0);
        let t0 = Instant::now();
        let xs = [100.0, 210.0, 95.0, 220.0, 90.0, 215.0, 100.0];
        let mut triggered = false;
        for (i, &x) in xs.iter().enumerate() {
            if det
                .push_move(PointerSample {
                    x,
                    y: 200.0,
                    at: t0 + Duration::from_millis((i as u64) * 55),
                })
                .is_some()
            {
                triggered = true;
                break;
            }
        }
        assert!(triggered);
    }

    #[test]
    fn ibeam_rapid_click_triggers_within_420ms_and_12px() {
        let mut det = RapidClickDetector::new(2);
        let t0 = Instant::now();
        det.on_left_down(PointerSample {
            x: 300.0,
            y: 400.0,
            at: t0,
        });
        assert!(det
            .on_left_up(
                PointerSample {
                    x: 302.0,
                    y: 401.0,
                    at: t0 + Duration::from_millis(40)
                },
                InputEditability::Unknown,
                true,
            )
            .is_none());

        det.on_left_down(PointerSample {
            x: 304.0,
            y: 400.0,
            at: t0 + Duration::from_millis(180),
        });
        let hit = det.on_left_up(
            PointerSample {
                x: 305.0,
                y: 401.0,
                at: t0 + Duration::from_millis(220),
            },
            InputEditability::Unknown,
            true,
        );
        assert!(hit.is_some());

        // Secure fields always blocked
        assert!(!evaluate_ibeam_rapid_click_gate(
            InputEditability::SecureBlocked,
            true
        ));
    }

    #[test]
    fn ibeam_five_clicks_ignores_double_click_and_triggers_on_fifth() {
        let mut det = RapidClickDetector::new(5);
        let t0 = Instant::now();
        for i in 0..5u64 {
            let down_at = t0 + Duration::from_millis(i * 190);
            let up_at = down_at + Duration::from_millis(45);
            det.on_left_down(PointerSample {
                x: 240.0,
                y: 360.0,
                at: down_at,
            });
            let res = det.on_left_up(
                PointerSample {
                    x: 241.0,
                    y: 360.5,
                    at: up_at,
                },
                InputEditability::Unknown,
                true,
            );
            if i < 4 {
                assert!(
                    res.is_none(),
                    "click {} must not trigger 5-click gate",
                    i + 1
                );
            } else {
                assert!(res.is_some(), "5th click should trigger");
            }
        }
    }
}
