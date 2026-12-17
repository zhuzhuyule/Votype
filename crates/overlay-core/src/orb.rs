//! ② Mouse-Shake & I-Beam Rapid-Click Floating Orb.

use crate::anim::dot_matrix_pulse;
use crate::canvas::{DrawCommand, FramePlan, Rgba};
use crate::geom::{PxPoint, PxRect};
use serde::{Deserialize, Serialize};

pub const ORB_DIAMETER: f32 = 46.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbPhase {
    Hidden,
    Ready,
    Listening,
    Polishing,
    Rewriting,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbAction {
    None,
    ToggleRecord,
    StartSelectionRewrite,
    CancelOrDismiss,
}

#[derive(Debug, Clone)]
pub struct OrbModel {
    pub phase: OrbPhase,
    pub anim_time: f32,
    pub audio_level: f32,
}

impl Default for OrbModel {
    fn default() -> Self {
        Self {
            phase: OrbPhase::Hidden,
            anim_time: 0.0,
            audio_level: 0.25,
        }
    }
}

impl OrbModel {
    pub fn show_ready(&mut self) {
        self.phase = OrbPhase::Ready;
    }

    pub fn set_phase(&mut self, phase: OrbPhase) {
        self.phase = phase;
    }

    pub fn tick(&mut self, dt_secs: f32) {
        self.anim_time += dt_secs;
    }

    pub fn handle_click(&self, pt: PxPoint, right_button: bool, option_held: bool) -> OrbAction {
        let bounds = PxRect::new(0.0, 0.0, ORB_DIAMETER, ORB_DIAMETER);
        if !bounds.contains(pt) || self.phase == OrbPhase::Hidden {
            return OrbAction::None;
        }
        if right_button {
            return OrbAction::CancelOrDismiss;
        }
        if option_held {
            return OrbAction::StartSelectionRewrite;
        }
        OrbAction::ToggleRecord
    }

    pub fn layout(&self) -> FramePlan {
        if self.phase == OrbPhase::Hidden {
            return FramePlan::default();
        }
        let d = ORB_DIAMETER;
        let c = d * 0.5;
        let mut cmds = Vec::with_capacity(16);

        let accent = match self.phase {
            OrbPhase::Ready => Rgba::new(0.35, 0.30, 0.90, 1.0), // Votype official indigo-violet
            OrbPhase::Listening => Rgba::ACCENT_EMERALD,
            OrbPhase::Polishing | OrbPhase::Rewriting => Rgba::ACCENT_AMBER,
            OrbPhase::Error => Rgba::ACCENT_ROSE,
            OrbPhase::Hidden => Rgba::LIGHT_BORDER,
        };

        // Light circular frosted shell with crisp subtle border
        cmds.push(DrawCommand::Circle {
            cx: c,
            cy: c,
            radius: c - 1.5,
            fill: Some(Rgba::LIGHT_SURFACE),
            stroke: Some((Rgba::new(accent.r, accent.g, accent.b, 0.38), 1.5)),
        });

        match self.phase {
            OrbPhase::Listening => {
                let pulse = (self.anim_time * 6.0).sin().abs() * 3.0 + self.audio_level * 4.0;
                cmds.push(DrawCommand::Circle {
                    cx: c,
                    cy: c,
                    radius: (7.0 + pulse).min(14.0),
                    fill: Some(Rgba::new(accent.r, accent.g, accent.b, 0.22)),
                    stroke: None,
                });
                cmds.push(DrawCommand::Circle {
                    cx: c,
                    cy: c,
                    radius: 5.5,
                    fill: Some(accent),
                    stroke: None,
                });
            }
            OrbPhase::Polishing | OrbPhase::Rewriting => {
                for i in 0..3 {
                    let a = dot_matrix_pulse(self.anim_time, 1, i, 3);
                    cmds.push(DrawCommand::Circle {
                        cx: c - 8.0 + i as f32 * 8.0,
                        cy: c,
                        radius: 2.5,
                        fill: Some(Rgba::new(accent.r, accent.g, accent.b, a)),
                        stroke: None,
                    });
                }
            }
            _ => {
                // Refined Votype emblem matching the 1024x1024 master proportions:
                // outer ring r=12.6, stroke=2.6; 3 symmetric acoustic pill bars inside.
                cmds.push(DrawCommand::Circle {
                    cx: c,
                    cy: c,
                    radius: 12.6,
                    fill: Some(Rgba::new(accent.r, accent.g, accent.b, 0.09)),
                    stroke: Some((accent, 2.6)),
                });
                let bar_w = 2.7_f32;
                let bar_r = bar_w * 0.5;
                let bars: [(f32, f32); 3] = [
                    (-5.4, 9.2), // left medium bar
                    (0.0, 15.6), // center tall bar
                    (5.4, 5.6),  // right short bar
                ];
                for (dx, h) in bars {
                    cmds.push(DrawCommand::RoundedRect {
                        rect: PxRect::new(c + dx - bar_w * 0.5, c - h * 0.5, bar_w, h),
                        radius: bar_r,
                        fill: Some(accent),
                        stroke: None,
                    });
                }
            }
        }

        FramePlan {
            width: d,
            height: d,
            glass_mask: None,
            commands: cmds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_routes_click_option_click_and_right_click() {
        let mut orb = OrbModel::default();
        orb.show_ready();
        let center = PxPoint { x: 23.0, y: 23.0 };
        assert_eq!(
            orb.handle_click(center, false, false),
            OrbAction::ToggleRecord
        );
        assert_eq!(
            orb.handle_click(center, false, true),
            OrbAction::StartSelectionRewrite
        );
        assert_eq!(
            orb.handle_click(center, true, false),
            OrbAction::CancelOrDismiss
        );
    }
}
