//! Dedicated background overlay render thread (`votype-overlay-render`).
//! Owns CoreGraphics / CoreText / glass mask rendering exclusively off the main thread,
//! drives a silky ~50 FPS animation loop ONLY while the capsule is visible (0% idle CPU),
//! and communicates with AppKit strictly via lock-free `CommitSlot` + async main queue.

use crate::cg::{CgCanvas, OffscreenRenderResult};
use crate::commit::{CommitSlot, CommittedFrame, SendableCgImage};
use crate::ct::CoreTextEngine;
use crate::glass::GlassMaskCache;
use crate::icon::extract_app_icon_bitmap;
use crate::panel::{
    register_click_sender, schedule_hide_async, schedule_present_async, set_capsule_anchor_mode,
};
use overlay_core::assistant::{AssistantAction, AssistantFloatModel};
use overlay_core::canvas::RgbaBitmap;
use overlay_core::capsule::{
    CapsuleAction, CapsuleEffectStyle, CapsuleModel, CapsulePhase, CapsuleSurfaceTheme,
};
use overlay_core::geom::{PxPoint, PxRect};
use overlay_core::orb::{OrbAction, OrbModel, OrbPhase, ORB_DIAMETER};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const SURFACE_CAPSULE: u64 = 1;
pub const SURFACE_ORB: u64 = 2;
pub const SURFACE_ASSISTANT: u64 = 3;

/// Active animation frame cadence (~50 FPS) while the dictation capsule is visible.
const ACTIVE_FRAME_INTERVAL: Duration = Duration::from_millis(20);

/// Interactive actions emitted by clicking native overlay surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayActionEvent {
    CapsuleFinishRecording,
    CapsuleSkipPolish,
    CapsuleCancel,
    OrbToggleRecord,
    OrbSelectionRewrite,
    OrbDismiss,
    AssistantCopy,
    AssistantInsert,
    AssistantClose,
}

#[derive(Debug, Clone)]
pub enum RenderCommand {
    CapsuleListening {
        origin_x: f32,
        origin_y: f32,
        target_pid: i32,
    },
    CapsuleLevel {
        rms: f32,
        origin_x: f32,
        origin_y: f32,
    },
    CapsuleTranscript {
        committed: String,
        tentative: String,
        origin_x: f32,
        origin_y: f32,
    },
    CapsulePolishing {
        origin_x: f32,
        origin_y: f32,
    },
    CapsuleNotice {
        message: String,
        origin_x: f32,
        origin_y: f32,
    },
    CapsuleHide,
    CapsuleAppearance {
        effect: String,
        theme: String,
        anchor: String,
    },
    OrbShow {
        x: f32,
        y: f32,
    },
    OrbHide,
    AssistantAnswer {
        app_context: String,
        question: String,
        answer: String,
        x: f32,
        y: f32,
    },
    AssistantHide,
    SurfaceClick {
        surface_id: u64,
        x: f32,
        y: f32,
        right_button: bool,
        option_held: bool,
    },
    Shutdown,
}

/// Handle to the dedicated background macOS overlay rendering thread.
pub struct MacOverlayRenderer {
    tx: Sender<RenderCommand>,
    handle: Option<JoinHandle<()>>,
}

impl MacOverlayRenderer {
    /// Starts the background overlay render thread. When `headless` is true, frames
    /// are rasterized via real CoreGraphics + CoreText without touching AppKit windows.
    pub fn spawn(headless: bool, scale: f64) -> Self {
        Self::spawn_with_handler(headless, scale, None)
    }

    pub fn spawn_with_handler(
        headless: bool,
        scale: f64,
        on_action: Option<Arc<dyn Fn(OverlayActionEvent) + Send + Sync>>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<RenderCommand>();
        if !headless {
            register_click_sender(tx.clone());
        }
        let handle = thread::Builder::new()
            .name("votype-overlay-render".into())
            .spawn(move || {
                let text_engine = CoreTextEngine;
                let mut capsule = CapsuleModel::new();
                let mut orb = OrbModel::default();
                let mut assistant = AssistantFloatModel::default();
                let mut mask_cache = GlassMaskCache::default();
                let mut icon_cache: HashMap<i32, Option<RgbaBitmap>> = HashMap::new();

                let slot_capsule = CommitSlot::new();
                let slot_orb = CommitSlot::new();
                let slot_assistant = CommitSlot::new();

                let mut capsule_origin = (-1.0_f32, -1.0_f32);
                let mut last_tick = Instant::now();
                let mut last_render = Instant::now() - ACTIVE_FRAME_INTERVAL;

                loop {
                    // Block indefinitely when hidden OR showing a static Notice (0% idle CPU);
                    // tick at ~50 FPS strictly while listening/streaming/polishing animations run.
                    let needs_anim = !headless
                        && matches!(
                            capsule.phase,
                            CapsulePhase::ListeningCompact
                                | CapsulePhase::StreamingText
                                | CapsulePhase::Polishing
                        );
                    let first_cmd = if needs_anim {
                        let wait = ACTIVE_FRAME_INTERVAL
                            .saturating_sub(last_render.elapsed())
                            .max(Duration::from_millis(2));
                        match rx.recv_timeout(wait) {
                            Ok(cmd) => Some(cmd),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match rx.recv() {
                            Ok(cmd) => Some(cmd),
                            Err(_) => break,
                        }
                    };

                    let mut should_shutdown = false;
                    let mut capsule_dirty = false;
                    let mut capsule_urgent = false;

                    let mut process = |cmd: RenderCommand,
                                       capsule: &mut CapsuleModel,
                                       orb: &mut OrbModel,
                                       assistant: &mut AssistantFloatModel,
                                       capsule_origin: &mut (f32, f32),
                                       mask_cache: &mut GlassMaskCache|
                     -> bool {
                        match cmd {
                            RenderCommand::CapsuleListening {
                                origin_x,
                                origin_y,
                                target_pid,
                            } => {
                                *capsule_origin = (origin_x, origin_y);
                                let icon = if target_pid > 0 {
                                    if icon_cache.len() > 64 {
                                        icon_cache.clear();
                                    }
                                    icon_cache
                                        .entry(target_pid)
                                        .or_insert_with(|| extract_app_icon_bitmap(target_pid, 48))
                                        .clone()
                                } else {
                                    None
                                };
                                capsule.set_target_app_icon(icon);
                                capsule.begin_listening();
                                capsule_dirty = true;
                                capsule_urgent = true;
                            }
                            RenderCommand::CapsuleLevel {
                                rms,
                                origin_x,
                                origin_y,
                            } => {
                                *capsule_origin = (origin_x, origin_y);
                                capsule.push_audio_level(rms);
                                capsule_dirty = true;
                            }
                            RenderCommand::CapsuleNotice {
                                message,
                                origin_x,
                                origin_y,
                            } => {
                                *capsule_origin = (origin_x, origin_y);
                                capsule.show_notice(&message, &text_engine);
                                capsule_dirty = true;
                                capsule_urgent = true;
                            }
                            RenderCommand::CapsuleTranscript {
                                committed,
                                tentative,
                                origin_x,
                                origin_y,
                            } => {
                                *capsule_origin = (origin_x, origin_y);
                                capsule.update_transcript(&committed, &tentative, &text_engine);
                                capsule_dirty = true;
                                capsule_urgent = true;
                            }
                            RenderCommand::CapsulePolishing { origin_x, origin_y } => {
                                *capsule_origin = (origin_x, origin_y);
                                capsule.begin_polishing();
                                capsule_dirty = true;
                                capsule_urgent = true;
                            }
                            RenderCommand::CapsuleHide => {
                                capsule.hide();
                                capsule_dirty = false;
                                capsule_urgent = false;
                                if !headless {
                                    schedule_hide_async(SURFACE_CAPSULE);
                                }
                            }
                            RenderCommand::CapsuleAppearance {
                                effect,
                                theme,
                                anchor,
                            } => {
                                capsule.set_appearance(
                                    CapsuleEffectStyle::from_str_loose(&effect),
                                    CapsuleSurfaceTheme::from_str_loose(&theme),
                                );
                                set_capsule_anchor_mode(&anchor);
                                if capsule.is_visible() {
                                    capsule_dirty = true;
                                    capsule_urgent = true;
                                }
                            }
                            RenderCommand::OrbShow { x, y } => {
                                orb.show_ready();
                                let plan = orb.layout();
                                let clickable_rects = orb_clickable_rects(orb);
                                commit_if_live(
                                    &plan,
                                    scale,
                                    x,
                                    y,
                                    SURFACE_ORB,
                                    &slot_orb,
                                    mask_cache,
                                    clickable_rects,
                                    headless,
                                );
                            }
                            RenderCommand::OrbHide => {
                                orb.set_phase(OrbPhase::Hidden);
                                if !headless {
                                    schedule_hide_async(SURFACE_ORB);
                                }
                            }
                            RenderCommand::AssistantAnswer {
                                app_context,
                                question,
                                answer,
                                x,
                                y,
                            } => {
                                assistant.open(&app_context, &question);
                                assistant.set_answer(&answer);
                                let plan = assistant.layout();
                                let clickable_rects = assistant_clickable_rects(
                                    &plan,
                                    assistant.has_history_paging(),
                                );
                                commit_if_live(
                                    &plan,
                                    scale,
                                    x,
                                    y,
                                    SURFACE_ASSISTANT,
                                    &slot_assistant,
                                    mask_cache,
                                    clickable_rects,
                                    headless,
                                );
                            }
                            RenderCommand::AssistantHide => {
                                assistant.close();
                                if !headless {
                                    schedule_hide_async(SURFACE_ASSISTANT);
                                }
                            }
                            RenderCommand::SurfaceClick {
                                surface_id,
                                x,
                                y,
                                right_button,
                                option_held,
                            } => {
                                let pt = PxPoint { x, y };
                                let evt = match surface_id {
                                    SURFACE_CAPSULE => match capsule.handle_click(pt, right_button)
                                    {
                                        CapsuleAction::FinishRecording => {
                                            Some(OverlayActionEvent::CapsuleFinishRecording)
                                        }
                                        CapsuleAction::SkipPolish => {
                                            Some(OverlayActionEvent::CapsuleSkipPolish)
                                        }
                                        CapsuleAction::Cancel => {
                                            Some(OverlayActionEvent::CapsuleCancel)
                                        }
                                        CapsuleAction::None => None,
                                    },
                                    SURFACE_ORB => {
                                        match orb.handle_click(pt, right_button, option_held) {
                                            OrbAction::ToggleRecord => {
                                                Some(OverlayActionEvent::OrbToggleRecord)
                                            }
                                            OrbAction::StartSelectionRewrite => {
                                                Some(OverlayActionEvent::OrbSelectionRewrite)
                                            }
                                            OrbAction::CancelOrDismiss => {
                                                Some(OverlayActionEvent::OrbDismiss)
                                            }
                                            OrbAction::None => None,
                                        }
                                    }
                                    SURFACE_ASSISTANT => match assistant.handle_click(pt) {
                                        AssistantAction::CopyAnswer => {
                                            Some(OverlayActionEvent::AssistantCopy)
                                        }
                                        AssistantAction::InsertAnswer => {
                                            Some(OverlayActionEvent::AssistantInsert)
                                        }
                                        AssistantAction::PrevAnswer => {
                                            if assistant.navigate_prev() {
                                                let plan = assistant.layout();
                                                let clickable_rects = assistant_clickable_rects(
                                                    &plan,
                                                    assistant.has_history_paging(),
                                                );
                                                commit_if_live(
                                                    &plan,
                                                    scale,
                                                    -1.0,
                                                    -1.0,
                                                    SURFACE_ASSISTANT,
                                                    &slot_assistant,
                                                    mask_cache,
                                                    clickable_rects,
                                                    headless,
                                                );
                                            }
                                            None
                                        }
                                        AssistantAction::NextAnswer => {
                                            if assistant.navigate_next() {
                                                let plan = assistant.layout();
                                                let clickable_rects = assistant_clickable_rects(
                                                    &plan,
                                                    assistant.has_history_paging(),
                                                );
                                                commit_if_live(
                                                    &plan,
                                                    scale,
                                                    -1.0,
                                                    -1.0,
                                                    SURFACE_ASSISTANT,
                                                    &slot_assistant,
                                                    mask_cache,
                                                    clickable_rects,
                                                    headless,
                                                );
                                            }
                                            None
                                        }
                                        AssistantAction::Close => {
                                            Some(OverlayActionEvent::AssistantClose)
                                        }
                                        AssistantAction::None => None,
                                    },
                                    _ => None,
                                };
                                if let (Some(action), Some(ref cb)) = (evt, &on_action) {
                                    cb(action);
                                }
                            }
                            RenderCommand::Shutdown => return true,
                        }
                        false
                    };

                    if let Some(cmd) = first_cmd {
                        if process(
                            cmd,
                            &mut capsule,
                            &mut orb,
                            &mut assistant,
                            &mut capsule_origin,
                            &mut mask_cache,
                        ) {
                            should_shutdown = true;
                        }
                    }

                    // Coalesce any queued burst of commands into this single animation frame.
                    while !should_shutdown {
                        match rx.try_recv() {
                            Ok(cmd) => {
                                if process(
                                    cmd,
                                    &mut capsule,
                                    &mut orb,
                                    &mut assistant,
                                    &mut capsule_origin,
                                    &mut mask_cache,
                                ) {
                                    should_shutdown = true;
                                }
                            }
                            Err(_) => break,
                        }
                    }

                    if should_shutdown {
                        break;
                    }

                    if capsule.is_visible() {
                        let now = Instant::now();
                        // Cap high-frequency RMS level bursts to ~50 FPS while letting phase transitions
                        // and text updates commit immediately without a frame of latency.
                        let frame_due = capsule_urgent
                            || headless
                            || now.saturating_duration_since(last_render) >= ACTIVE_FRAME_INTERVAL;
                        if frame_due {
                            let dt = now
                                .saturating_duration_since(last_tick)
                                .as_secs_f32()
                                .clamp(0.008, 0.05);
                            last_tick = now;
                            let animating = capsule.tick(dt);
                            if animating || capsule_dirty {
                                last_render = now;
                                let plan = capsule.layout(&text_engine);
                                let clickable_rects = capsule_clickable_rects(&capsule);
                                commit_if_live(
                                    &plan,
                                    scale,
                                    capsule_origin.0,
                                    capsule_origin.1,
                                    SURFACE_CAPSULE,
                                    &slot_capsule,
                                    &mut mask_cache,
                                    clickable_rects,
                                    headless,
                                );
                            }
                        }
                    } else {
                        last_tick = Instant::now();
                        last_render = last_tick - ACTIVE_FRAME_INTERVAL;
                    }
                }
            })
            .expect("failed to spawn votype-overlay-render thread");

        Self {
            tx,
            handle: Some(handle),
        }
    }

    pub fn send(&self, cmd: RenderCommand) -> bool {
        self.tx.send(cmd).is_ok()
    }
}

impl Drop for MacOverlayRenderer {
    fn drop(&mut self) {
        let _ = self.tx.send(RenderCommand::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn capsule_clickable_rects(capsule: &CapsuleModel) -> Vec<PxRect> {
    match capsule.phase {
        CapsulePhase::ListeningCompact | CapsulePhase::StreamingText | CapsulePhase::Polishing => {
            vec![capsule.pill_rect()]
        }
        CapsulePhase::Hidden | CapsulePhase::Notice => Vec::new(),
    }
}

fn orb_clickable_rects(orb: &OrbModel) -> Vec<PxRect> {
    if orb.phase == OrbPhase::Hidden {
        Vec::new()
    } else {
        vec![PxRect::new(0.0, 0.0, ORB_DIAMETER, ORB_DIAMETER)]
    }
}

fn assistant_clickable_rects(
    plan: &overlay_core::canvas::FramePlan,
    has_paging: bool,
) -> Vec<PxRect> {
    if plan.width <= 0.0 || plan.height <= 0.0 {
        return Vec::new();
    }
    let mut rects = Vec::with_capacity(if has_paging { 5 } else { 3 });
    if has_paging {
        rects.push(PxRect::new(plan.width - 96.0, 10.0, 22.0, 22.0)); // prev Q&A (`‹`)
        rects.push(PxRect::new(plan.width - 68.0, 10.0, 22.0, 22.0)); // next Q&A (`›`)
    }
    rects.push(PxRect::new(plan.width - 36.0, 10.0, 24.0, 24.0)); // close (`×`)
    rects.push(PxRect::new(16.0, plan.height - 38.0, 76.0, 26.0)); // copy
    rects.push(PxRect::new(100.0, plan.height - 38.0, 76.0, 26.0)); // insert
    rects
}

#[allow(clippy::too_many_arguments)]
fn commit_if_live(
    plan: &overlay_core::canvas::FramePlan,
    scale: f64,
    origin_x: f32,
    origin_y: f32,
    surface_id: u64,
    slot: &Arc<CommitSlot>,
    mask_cache: &mut GlassMaskCache,
    clickable_rects: Vec<PxRect>,
    headless: bool,
) {
    let Some(rendered) = CgCanvas::render_plan_fast(plan, scale) else {
        return;
    };
    let glass_mask = mask_cache.get(
        plan.glass_mask,
        rendered.logical_width,
        rendered.logical_height,
        scale,
    );
    if headless {
        return;
    }
    let frame = CommittedFrame {
        image: SendableCgImage(rendered.image),
        glass_mask,
        logical_width: rendered.logical_width,
        logical_height: rendered.logical_height,
        scale,
        origin_x,
        origin_y,
        clickable_rects,
    };
    let slot_clone = Arc::clone(slot);
    slot.publish(frame, move || {
        schedule_present_async(surface_id, slot_clone);
    });
}

/// Synchronous offscreen CoreGraphics + CoreText rasterization helper for headless QA tests.
pub fn render_capsule_offscreen(
    capsule: &CapsuleModel,
    scale: f64,
) -> Option<OffscreenRenderResult> {
    let engine = CoreTextEngine;
    let plan = capsule.layout(&engine);
    CgCanvas::render_plan(&plan, scale)
}

pub fn render_orb_offscreen(orb: &OrbModel, scale: f64) -> Option<OffscreenRenderResult> {
    let plan = orb.layout();
    CgCanvas::render_plan(&plan, scale)
}

pub fn render_assistant_offscreen(
    assistant: &AssistantFloatModel,
    scale: f64,
) -> Option<OffscreenRenderResult> {
    let plan = assistant.layout();
    CgCanvas::render_plan(&plan, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::render_glass_mask;
    use objc2_core_graphics::CGImage;
    use overlay_core::canvas::TextMeasurer;
    use overlay_core::capsule::{CAPSULE_CANVAS_H, CAPSULE_CANVAS_W, CAPSULE_STREAM_MAX_W};

    #[test]
    fn offscreen_coregraphics_and_coretext_render_all_three_native_overlays_without_windows() {
        let ct = CoreTextEngine;
        assert!(ct.measure_width("实时语音转写 Votype", 13.5, false) > 60.0);

        // 1. Unified single-capsule across all 3 phases on fixed 548x76 canvas + glass mask
        let mut cap = CapsuleModel::new();
        cap.begin_listening();
        for _ in 0..25 {
            cap.tick(0.02);
        }
        let compact_plan = cap.layout(&ct);
        let compact_mask = render_glass_mask(
            compact_plan.glass_mask.expect("compact glass mask"),
            compact_plan.width,
            compact_plan.height,
            2.0,
        )
        .expect("compact alpha mask CGImage");
        assert_eq!(CGImage::bits_per_pixel(Some(&compact_mask)), 8);

        let compact = render_capsule_offscreen(&cap, 2.0).expect("compact capsule CGImage");
        assert_eq!(compact.logical_width, CAPSULE_CANVAS_W);
        assert_eq!(compact.logical_height, CAPSULE_CANVAS_H);
        assert!(compact.non_transparent_pixels > 15_000);
        maybe_dump_plan(&compact_plan, "capsule-compact.bgra");

        // 1b. Target app icon renders cleanly on the left side of the frosted pill
        let mut cap_with_icon = CapsuleModel::new();
        let fake_icon = RgbaBitmap {
            width: 48,
            height: 48,
            bgra_premul: Arc::new(vec![0xFFu8; 48 * 48 * 4]),
        };
        cap_with_icon.set_target_app_icon(Some(fake_icon));
        cap_with_icon.begin_listening();
        for _ in 0..25 {
            cap_with_icon.tick(0.02);
        }
        let icon_img =
            render_capsule_offscreen(&cap_with_icon, 2.0).expect("capsule with app icon CGImage");
        assert!(icon_img.non_transparent_pixels > compact.non_transparent_pixels);

        // Long streaming text expands pill cleanly to 500px max width with left-edge fade
        cap.update_transcript(
            "正在用本地金属引擎实时听写并且测试超过五百像素最大宽度时的左侧渐隐平滑滚动效果",
            "继续识别中",
            &ct,
        );
        for _ in 0..45 {
            cap.tick(0.02);
        }
        assert!(
            cap.pill_rect().width > 480.0 && cap.pill_rect().width <= CAPSULE_STREAM_MAX_W + 0.5
        );
        maybe_dump_plan(&cap.layout(&ct), "capsule-streaming.bgra");
        let streaming = render_capsule_offscreen(&cap, 2.0).expect("streaming capsule CGImage");
        assert_eq!(streaming.width_px, compact.width_px);
        assert!(streaming.non_transparent_pixels > compact.non_transparent_pixels);

        // Polishing collapses streaming text and narrows pill to compact dot-matrix scanner
        cap.begin_polishing();
        for _ in 0..45 {
            cap.tick(0.02);
        }
        maybe_dump_plan(&cap.layout(&ct), "capsule-polishing.bgra");
        let polishing = render_capsule_offscreen(&cap, 2.0).expect("polishing capsule CGImage");
        assert!(cap.pill_rect().width < 95.0);
        assert!(polishing.non_transparent_pixels < streaming.non_transparent_pixels);
        assert!(polishing.non_transparent_pixels > 10_000);

        // 2. Floating orb
        let mut orb = OrbModel::default();
        orb.show_ready();
        let orb_img = render_orb_offscreen(&orb, 2.0).expect("orb CGImage");
        assert!(orb_img.non_transparent_pixels > 3000);

        // 3. Screen assistant float
        let mut asst = AssistantFloatModel::default();
        asst.open("Cursor", "总结当前窗口报错");
        asst.set_answer("缺少 Cargo 特性开关，建议启用对应 feature 后重编。");
        let asst_img = render_assistant_offscreen(&asst, 2.0).expect("assistant CGImage");
        assert!(asst_img.non_transparent_pixels > 20000);

        // 4. Dedicated render thread headless roundtrip (zero dispatch_sync, zero window popup)
        let renderer = MacOverlayRenderer::spawn(true, 2.0);
        assert!(renderer.send(RenderCommand::CapsuleListening {
            origin_x: 0.0,
            origin_y: 0.0,
            target_pid: 0,
        }));
        assert!(renderer.send(RenderCommand::CapsuleTranscript {
            committed: "离屏渲染验证".into(),
            tentative: "通过".into(),
            origin_x: 0.0,
            origin_y: 0.0,
        }));
        assert!(renderer.send(RenderCommand::CapsulePolishing {
            origin_x: 0.0,
            origin_y: 0.0
        }));
        assert!(renderer.send(RenderCommand::OrbShow { x: 100.0, y: 100.0 }));
        assert!(renderer.send(RenderCommand::AssistantAnswer {
            app_context: "Terminal".into(),
            question: "解释命令".into(),
            answer: "查看动态库链接依赖。".into(),
            x: 100.0,
            y: 100.0,
        }));
    }

    #[test]
    fn clickable_rects_align_with_overlay_core_hit_regions() {
        let ct = CoreTextEngine;

        // Capsule: clickable during listening & polishing, non-clickable during notice
        let mut cap = CapsuleModel::new();
        cap.begin_listening();
        for _ in 0..10 {
            cap.tick(0.02);
        }
        let cap_rects = capsule_clickable_rects(&cap);
        assert_eq!(cap_rects.len(), 1);
        let center = PxPoint {
            x: cap_rects[0].x + cap_rects[0].width * 0.5,
            y: cap_rects[0].y + cap_rects[0].height * 0.5,
        };
        assert_eq!(
            cap.handle_click(center, false),
            CapsuleAction::FinishRecording
        );
        cap.show_notice("已复制", &ct);
        assert!(capsule_clickable_rects(&cap).is_empty());

        // Orb: clickable when ready, empty when hidden
        let mut orb = OrbModel::default();
        assert!(orb_clickable_rects(&orb).is_empty());
        orb.show_ready();
        let orb_rects = orb_clickable_rects(&orb);
        assert_eq!(orb_rects.len(), 1);
        assert_eq!(
            orb.handle_click(PxPoint { x: 23.0, y: 23.0 }, false, false),
            OrbAction::ToggleRecord
        );

        // Assistant: Close, Copy, Insert buttons (3 rects when single entry; 5 rects when paged)
        let mut asst = AssistantFloatModel::default();
        asst.open("Cursor", "问题");
        asst.set_answer("回答内容");
        let plan = asst.layout();
        let rects = assistant_clickable_rects(&plan, asst.has_history_paging());
        assert_eq!(rects.len(), 3);
        let actions: Vec<AssistantAction> = rects
            .iter()
            .map(|r| {
                asst.handle_click(PxPoint {
                    x: r.x + r.width * 0.5,
                    y: r.y + r.height * 0.5,
                })
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                AssistantAction::Close,
                AssistantAction::CopyAnswer,
                AssistantAction::InsertAnswer,
            ]
        );

        // Second Q&A enables history paging (`‹` / `›`) hit regions
        asst.open("Cursor", "问题二");
        asst.set_answer("回答二");
        let paged_plan = asst.layout();
        let paged_rects = assistant_clickable_rects(&paged_plan, asst.has_history_paging());
        assert_eq!(paged_rects.len(), 5);
        assert_eq!(
            asst.handle_click(PxPoint {
                x: paged_rects[0].x + paged_rects[0].width * 0.5,
                y: paged_rects[0].y + paged_rects[0].height * 0.5,
            }),
            AssistantAction::PrevAnswer
        );
        assert_eq!(
            asst.handle_click(PxPoint {
                x: paged_rects[1].x + paged_rects[1].width * 0.5,
                y: paged_rects[1].y + paged_rects[1].height * 0.5,
            }),
            AssistantAction::NextAnswer
        );
    }

    fn maybe_dump_plan(plan: &overlay_core::canvas::FramePlan, name: &str) {
        let Ok(dir) = std::env::var("VOTYPE_DUMP_CAPSULE_DIR") else {
            return;
        };
        let Some((w, h, bgra)) = crate::cg::render_plan_bgra_bytes(plan, 2.0) else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        let mut out = Vec::with_capacity(8 + bgra.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&bgra);
        let _ = std::fs::write(std::path::Path::new(&dir).join(name), out);
    }
}
