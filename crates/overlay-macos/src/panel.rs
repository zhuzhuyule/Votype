//! Non-activating floating `NSPanel` presenter with native `NSVisualEffectView`
//! frosted glass backdrop, crisp Retina `CALayer` composition, background cursor
//! updates (`SetsCursorInBackground`), smooth drag-repositioning, and first-click
//! mouse hit routing back to the background render thread (strictly async main-queue commits).

use crate::commit::{CommitSlot, CommittedFrame};
use crate::glass::GlassBackdrop;
use crate::render::{RenderCommand, SURFACE_ASSISTANT, SURFACE_CAPSULE};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSEventModifierFlags, NSPanel, NSScreen, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::CATransaction;
use overlay_core::geom::{PxPoint, PxRect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Once, OnceLock};

// NSFloatingWindowLevel + 1 keeps the dictation capsule above normal windows without grabbing focus.
const OVERLAY_WINDOW_LEVEL: isize = 25;

// NSTrackingMouseEnteredAndExited (0x01) | NSTrackingMouseMoved (0x02)
// | NSTrackingActiveAlways (0x80) | NSTrackingInVisibleRect (0x200).
// Note: AppKit forbids combining NSTrackingCursorUpdate (0x04) with NSTrackingActiveAlways.
const OVERLAY_TRACKING_OPTIONS: usize = 0x01 | 0x02 | 0x80 | 0x200;

/// Squared pointer movement threshold (4pt) before a press transitions from click to drag.
const DRAG_THRESHOLD_SQ: f64 = 16.0;

/// Minimum Dock band thickness when an auto-hidden Dock only reserves a tiny 2..20pt edge strip.
const AUTOHIDE_DOCK_MIN_THICKNESS: f64 = 76.0;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGSMainConnectionID() -> u32;
    fn CGSSetConnectionProperty(
        cid: u32,
        target_cid: u32,
        key: *const c_void,
        value: *const c_void,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: *const c_void;
}

/// Lifecycle notifications emitted before, during, and after mouse interactions on native
/// overlay panels so the host app can suppress spurious macOS `RunEvent::Reopen` activations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayInteractionEvent {
    PointerDown,
    DragMoved,
    PointerUp,
}

type InteractionListener = Arc<dyn Fn(OverlayInteractionEvent) + Send + Sync>;
type ScreenRectTuple = (f64, f64, f64, f64);

static CLICK_COMMAND_TX: OnceLock<Mutex<Option<Sender<RenderCommand>>>> = OnceLock::new();
static INTERACTION_LISTENER: OnceLock<Mutex<Option<InteractionListener>>> = OnceLock::new();
static ACTIVE_OVERLAY_FRAMES: OnceLock<Mutex<HashMap<u64, ScreenRectTuple>>> = OnceLock::new();
static CURSOR_IN_BG_ONCE: Once = Once::new();

/// Enables the macOS WindowServer `SetsCursorInBackground` connection property so non-activating
/// `NSPanel` overlays can switch to `NSCursor.pointingHandCursor` / `closedHandCursor` while
/// hovering or dragging without activating the application.
pub fn enable_sets_cursor_in_background() -> bool {
    let cid = unsafe { CGSMainConnectionID() };
    if cid == 0 {
        return false;
    }
    let key = CFString::from_static_str("SetsCursorInBackground");
    let key_ptr: *const c_void = CFRetained::as_ptr(&key).as_ptr().cast();
    let status = unsafe { CGSSetConnectionProperty(cid, cid, key_ptr, kCFBooleanTrue) };
    if status != 0 {
        tracing::debug!(
            status,
            "CGSSetConnectionProperty(SetsCursorInBackground) returned non-zero"
        );
    }
    status == 0
}

fn ensure_sets_cursor_in_background() {
    CURSOR_IN_BG_ONCE.call_once(|| {
        let enabled = enable_sets_cursor_in_background();
        tracing::debug!(
            enabled,
            "configured macOS SetsCursorInBackground for non-activating overlays"
        );
    });
}

pub fn register_click_sender(tx: Sender<RenderCommand>) {
    let lock = CLICK_COMMAND_TX.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(tx);
    }
}

/// Registers a callback notified before, during, and after native overlay pointer/drag events.
pub fn register_interaction_listener(listener: InteractionListener) {
    let lock = INTERACTION_LISTENER.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(listener);
    }
}

fn emit_interaction(event: OverlayInteractionEvent) {
    let listener = INTERACTION_LISTENER
        .get()
        .and_then(|lock| lock.lock().ok())
        .and_then(|guard| guard.clone());
    if let Some(cb) = listener {
        cb(event);
    }
}

fn emit_surface_click(surface_id: u64, x: f32, y: f32, right_button: bool, option_held: bool) {
    if let Some(lock) = CLICK_COMMAND_TX.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.send(RenderCommand::SurfaceClick {
                    surface_id,
                    x,
                    y,
                    right_button,
                    option_held,
                });
            }
        }
    }
}

fn record_active_overlay_frame(surface_id: u64, rect: NSRect) {
    let lock = ACTIVE_OVERLAY_FRAMES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = lock.lock() {
        guard.insert(
            surface_id,
            (
                rect.origin.x,
                rect.origin.y,
                rect.size.width,
                rect.size.height,
            ),
        );
    }
}

fn remove_active_overlay_frame(surface_id: u64) {
    if let Some(lock) = ACTIVE_OVERLAY_FRAMES.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.remove(&surface_id);
        }
    }
}

/// Returns the current global AppKit screen rectangles `(x, y, width, height)` of all visible
/// native overlay panels. Lock-light and safe to call from any thread.
pub fn active_overlay_frames() -> Vec<(f64, f64, f64, f64)> {
    ACTIVE_OVERLAY_FRAMES
        .get()
        .and_then(|lock| lock.lock().ok())
        .map(|guard| guard.values().copied().collect())
        .unwrap_or_default()
}

/// Pure helper computing the Dock's screen rectangle `(x, y, width, height)` from a display's
/// full `frame` and `visible_frame` in AppKit bottom-left coordinates (including negative
/// multi-monitor coordinates).
pub(crate) fn compute_dock_rect_from_screen(
    frame: (f64, f64, f64, f64),
    visible: (f64, f64, f64, f64),
) -> Option<(f64, f64, f64, f64)> {
    let (fx, fy, fw, fh) = frame;
    let (vx, vy, vw, _vh) = visible;
    if fw <= 0.0 || fh <= 0.0 {
        return None;
    }

    let bottom_inset = vy - fy;
    if bottom_inset > 1.0 {
        let thickness = if bottom_inset < 20.0 {
            AUTOHIDE_DOCK_MIN_THICKNESS.min(fh)
        } else {
            bottom_inset.min(fh)
        };
        return Some((fx, fy, fw, thickness));
    }

    let left_inset = vx - fx;
    if left_inset > 1.0 {
        let thickness = if left_inset < 20.0 {
            AUTOHIDE_DOCK_MIN_THICKNESS.min(fw)
        } else {
            left_inset.min(fw)
        };
        return Some((fx, fy, thickness, fh));
    }

    let right_inset = (fx + fw) - (vx + vw);
    if right_inset > 1.0 {
        let thickness = if right_inset < 20.0 {
            AUTOHIDE_DOCK_MIN_THICKNESS.min(fw)
        } else {
            right_inset.min(fw)
        };
        return Some((fx + fw - thickness, fy, thickness, fh));
    }

    None
}

/// Queries the current global AppKit pointer position `(x, y)` and the Dock screen rectangle
/// `(x, y, width, height)` for the screen hosting the pointer (falling back to any screen
/// carrying a Dock inset). Must be called on the main thread for `NSScreen` inspection;
/// gracefully returns `(Some(mouse), None)` if called off the main thread.
pub fn query_mouse_and_dock_rect() -> (Option<(f64, f64)>, Option<ScreenRectTuple>) {
    let mouse = NSEvent::mouseLocation();
    let mouse_pos = Some((mouse.x, mouse.y));
    let Some(mtm) = MainThreadMarker::new() else {
        return (mouse_pos, None);
    };

    let screens = NSScreen::screens(mtm);
    let mut matched_dock: Option<(f64, f64, f64, f64)> = None;
    let mut fallback_dock: Option<(f64, f64, f64, f64)> = None;

    for i in 0..screens.count() {
        let screen = screens.objectAtIndex(i);
        let frame = screen.frame();
        let vis = screen.visibleFrame();
        let dock = compute_dock_rect_from_screen(
            (
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ),
            (vis.origin.x, vis.origin.y, vis.size.width, vis.size.height),
        );
        if fallback_dock.is_none() {
            fallback_dock = dock;
        }
        let in_x = mouse.x >= frame.origin.x && mouse.x <= frame.origin.x + frame.size.width;
        let in_y = mouse.y >= frame.origin.y && mouse.y <= frame.origin.y + frame.size.height;
        if in_x && in_y {
            matched_dock = dock;
            break;
        }
    }

    (mouse_pos, matched_dock.or(fallback_dock))
}

fn set_pointing_hand_cursor() {
    unsafe {
        let cls = class!(NSCursor);
        let cursor: *mut AnyObject = msg_send![cls, pointingHandCursor];
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }
}

fn set_closed_hand_cursor() {
    unsafe {
        let cls = class!(NSCursor);
        let cursor: *mut AnyObject = msg_send![cls, closedHandCursor];
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }
}

fn set_arrow_cursor() {
    unsafe {
        let cls = class!(NSCursor);
        let cursor: *mut AnyObject = msg_send![cls, arrowCursor];
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }
}

pub(crate) fn point_in_clickable_rects(x: f32, y: f32, rects: &[PxRect]) -> bool {
    let pt = PxPoint { x, y };
    rects.iter().any(|r| r.contains(pt))
}

#[derive(Debug, Clone, Copy)]
struct DragSession {
    start_mouse_screen: NSPoint,
    start_panel_origin: NSPoint,
    option_held: bool,
    dragged: bool,
}

struct OverlayViewIvars {
    surface_id: Cell<u64>,
    clickable_rects: RefCell<Vec<PxRect>>,
    tracking_area: RefCell<Option<Retained<AnyObject>>>,
    drag_session: RefCell<Option<DragSession>>,
    cursor_overridden: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "VotypeInteractiveOverlayView"]
    #[ivars = OverlayViewIvars]
    struct InteractiveOverlayView;

    impl InteractiveOverlayView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> Bool {
            Bool::YES
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            self.install_tracking_area();
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.update_hover_cursor(event);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.update_hover_cursor(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            if self.ivars().drag_session.borrow().is_none()
                && self.ivars().cursor_overridden.replace(false)
            {
                set_arrow_cursor();
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            emit_interaction(OverlayInteractionEvent::PointerDown);
            let option_held = event.modifierFlags().contains(NSEventModifierFlags::Option);
            let start_mouse_screen = NSEvent::mouseLocation();
            let start_panel_origin = self
                .window()
                .map(|w| w.frame().origin)
                .unwrap_or_else(|| NSPoint::new(0.0, 0.0));
            *self.ivars().drag_session.borrow_mut() = Some(DragSession {
                start_mouse_screen,
                start_panel_origin,
                option_held,
                dragged: false,
            });
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let _ = event;
            emit_interaction(OverlayInteractionEvent::DragMoved);
            let now_screen = NSEvent::mouseLocation();
            let mut next_origin: Option<NSPoint> = None;

            if let Some(ref mut session) = *self.ivars().drag_session.borrow_mut() {
                let dx = now_screen.x - session.start_mouse_screen.x;
                let dy = now_screen.y - session.start_mouse_screen.y;
                if !session.dragged && (dx * dx + dy * dy) >= DRAG_THRESHOLD_SQ {
                    session.dragged = true;
                }
                if session.dragged {
                    next_origin = Some(NSPoint::new(
                        (session.start_panel_origin.x + dx).round(),
                        (session.start_panel_origin.y + dy).round(),
                    ));
                }
            }

            if let Some(origin) = next_origin {
                if let Some(win) = self.window() {
                    win.setFrameOrigin(origin);
                    let updated_frame = win.frame();
                    let sid = self.ivars().surface_id.get();
                    record_active_overlay_frame(sid, updated_frame);
                    MAIN_PANELS.with(|map| {
                        if let Ok(mut guard) = map.try_borrow_mut() {
                            if let Some(surface) = guard.get_mut(&sid) {
                                let pos = (updated_frame.origin.x, updated_frame.origin.y);
                                surface.last_frame = Some(updated_frame);
                                surface.dragged_origin = Some(pos);
                                surface.anchored_origin = Some(pos);
                            }
                        }
                    });
                }
                set_closed_hand_cursor();
                self.ivars().cursor_overridden.set(true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            emit_interaction(OverlayInteractionEvent::PointerUp);
            let session = self.ivars().drag_session.borrow_mut().take();
            if let Some(s) = session {
                if !s.dragged {
                    let (x, y) = self.local_dip_point(event);
                    emit_surface_click(
                        self.ivars().surface_id.get(),
                        x,
                        y,
                        false,
                        s.option_held,
                    );
                }
            }
            self.update_hover_cursor(event);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            emit_interaction(OverlayInteractionEvent::PointerDown);
            self.dispatch_click(event, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, _event: &NSEvent) {
            emit_interaction(OverlayInteractionEvent::PointerUp);
        }
    }
);

impl InteractiveOverlayView {
    fn new(mtm: MainThreadMarker, frame: NSRect, surface_id: u64) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(OverlayViewIvars {
            surface_id: Cell::new(surface_id),
            clickable_rects: RefCell::new(Vec::new()),
            tracking_area: RefCell::new(None),
            drag_session: RefCell::new(None),
            cursor_overridden: Cell::new(false),
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.install_tracking_area();
        view
    }

    fn set_clickable_rects(&self, rects: Vec<PxRect>) {
        *self.ivars().clickable_rects.borrow_mut() = rects;
    }

    fn clear_tracking_area(&self) {
        if let Some(old) = self.ivars().tracking_area.borrow_mut().take() {
            let _: () = unsafe { msg_send![self, removeTrackingArea: &*old] };
        }
    }

    fn install_tracking_area(&self) {
        self.clear_tracking_area();
        let rect = self.bounds();
        let area = unsafe {
            let cls = class!(NSTrackingArea);
            let alloc: *mut AnyObject = msg_send![cls, alloc];
            if alloc.is_null() {
                None
            } else {
                let owner: &AnyObject = &*(self as *const Self as *const AnyObject);
                let user_info: *const AnyObject = std::ptr::null();
                let raw: *mut AnyObject = msg_send![
                    alloc,
                    initWithRect: rect,
                    options: OVERLAY_TRACKING_OPTIONS,
                    owner: owner,
                    userInfo: user_info
                ];
                Retained::from_raw(raw)
            }
        };
        if let Some(area) = area {
            let _: () = unsafe { msg_send![self, addTrackingArea: &*area] };
            *self.ivars().tracking_area.borrow_mut() = Some(area);
        }
    }

    fn local_dip_point(&self, event: &NSEvent) -> (f32, f32) {
        let win_pt = event.locationInWindow();
        let local = self.convertPoint_fromView(win_pt, None);
        let bounds = self.bounds();
        // Convert AppKit bottom-left coordinates into overlay-core top-left DIP coordinates.
        let x = local.x as f32;
        let y = (bounds.size.height - local.y) as f32;
        (x, y)
    }

    fn update_hover_cursor(&self, event: &NSEvent) {
        if self
            .ivars()
            .drag_session
            .borrow()
            .as_ref()
            .is_some_and(|s| s.dragged)
        {
            set_closed_hand_cursor();
            self.ivars().cursor_overridden.set(true);
            return;
        }
        let (x, y) = self.local_dip_point(event);
        let clickable = {
            let rects = self.ivars().clickable_rects.borrow();
            point_in_clickable_rects(x, y, &rects)
        };
        if clickable {
            set_pointing_hand_cursor();
            self.ivars().cursor_overridden.set(true);
        } else if self.ivars().cursor_overridden.replace(false) {
            set_arrow_cursor();
        }
    }

    fn dispatch_click(&self, event: &NSEvent, right_button: bool) {
        let (x, y) = self.local_dip_point(event);
        let option_held = event.modifierFlags().contains(NSEventModifierFlags::Option);
        emit_surface_click(
            self.ivars().surface_id.get(),
            x,
            y,
            right_button,
            option_held,
        );
    }
}

struct PanelSurface {
    panel: Retained<NSPanel>,
    root_view: Retained<NSView>,
    draw_view: Retained<InteractiveOverlayView>,
    glass: GlassBackdrop,
    last_frame: Option<NSRect>,
    /// Locked origin for auto-anchored surfaces (`origin_x < 0 || origin_y < 0`) so the pill
    /// spawns right near the pointer on activation and stays steady while the user clicks Stop.
    anchored_origin: Option<(f64, f64)>,
    /// User-dragged origin (may be negative on secondary displays) preserved until hide/close.
    dragged_origin: Option<(f64, f64)>,
}

use std::sync::atomic::{AtomicU8, Ordering};

const ANCHOR_CURSOR: u8 = 0;
const ANCHOR_BOTTOM_CENTER: u8 = 1;
const ANCHOR_NOTCH: u8 = 2;

static CAPSULE_ANCHOR_MODE: AtomicU8 = AtomicU8::new(ANCHOR_CURSOR);

/// Configures where the auto-anchored dictation capsule spawns (`"cursor" | "bottom_center" | "notch"`).
pub fn set_capsule_anchor_mode(mode: &str) {
    let v = match mode.trim().to_ascii_lowercase().as_str() {
        "bottom_center" | "bottom" => ANCHOR_BOTTOM_CENTER,
        "notch" | "dynamic_island" | "top_center" => ANCHOR_NOTCH,
        _ => ANCHOR_CURSOR,
    };
    CAPSULE_ANCHOR_MODE.store(v, Ordering::Relaxed);
}

thread_local! {
    static MAIN_PANELS: RefCell<HashMap<u64, PanelSurface>> = RefCell::new(HashMap::new());
}

/// Schedules an async main-queue presentation of the latest frame in `slot`.
/// Guaranteed NEVER to block the calling render thread (`exec_async` only).
pub fn schedule_present_async(surface_id: u64, slot: Arc<CommitSlot>) {
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(frame) = slot.take_for_present() else {
            return;
        };
        present_frame_on_main(mtm, surface_id, frame);
    });
}

/// Schedules an async hide & release of an overlay surface on the main queue.
pub fn schedule_hide_async(surface_id: u64) {
    remove_active_overlay_frame(surface_id);
    DispatchQueue::main().exec_async(move || {
        MAIN_PANELS.with(|map| {
            if let Some(surface) = map.borrow_mut().remove(&surface_id) {
                surface.draw_view.clear_tracking_area();
                if surface.draw_view.ivars().cursor_overridden.replace(false) {
                    set_arrow_cursor();
                }
                surface.panel.orderOut(None);
                surface.panel.close();
            }
        });
    });
}

/// Resolves a Cocoa bottom-left origin on the screen currently containing the mouse pointer:
/// - `SURFACE_ASSISTANT` (secondary answer floating card): centered squarely on the pointer's screen.
/// - `SURFACE_CAPSULE` (live dictation pill): anchored right above the cursor (flipping below near top).
fn resolve_mouse_anchored_cocoa_origin(
    mtm: MainThreadMarker,
    surface_id: u64,
    w: f64,
    h: f64,
) -> (f64, f64) {
    let mouse = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let mut matched_vis: Option<NSRect> = None;

    for i in 0..screens.count() {
        let screen = screens.objectAtIndex(i);
        let frame = screen.frame();
        let in_x = mouse.x >= frame.origin.x && mouse.x <= frame.origin.x + frame.size.width;
        let in_y = mouse.y >= frame.origin.y && mouse.y <= frame.origin.y + frame.size.height;
        if in_x && in_y {
            matched_vis = Some(screen.visibleFrame());
            break;
        }
    }

    let vis = matched_vis
        .or_else(|| NSScreen::mainScreen(mtm).map(|s| s.visibleFrame()))
        .unwrap_or_else(|| NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));

    if surface_id == SURFACE_ASSISTANT {
        let cx = (vis.origin.x + (vis.size.width - w) * 0.5)
            .max(vis.origin.x + 12.0)
            .round();
        let cy = (vis.origin.y + (vis.size.height - h) * 0.5)
            .max(vis.origin.y + 12.0)
            .round();
        return (cx, cy);
    }

    if surface_id == SURFACE_CAPSULE {
        match CAPSULE_ANCHOR_MODE.load(Ordering::Relaxed) {
            ANCHOR_BOTTOM_CENTER => {
                let cx = (vis.origin.x + (vis.size.width - w) * 0.5)
                    .max(vis.origin.x + 10.0)
                    .round();
                let cy = (vis.origin.y + 10.0).round();
                return (cx, cy);
            }
            ANCHOR_NOTCH => {
                // Hug the MacBook notch / menu-bar bottom edge dead-center (accounting for 16px canvas top shadow pad).
                let cx = (vis.origin.x + (vis.size.width - w) * 0.5)
                    .max(vis.origin.x + 10.0)
                    .round();
                let vis_top = vis.origin.y + vis.size.height;
                let cy = (vis_top - h + 10.0).max(vis.origin.y + 10.0).round();
                return (cx, cy);
            }
            _ => {}
        }
    }

    let pad = 10.0;
    let min_x = vis.origin.x + pad;
    let max_x = (vis.origin.x + vis.size.width - w - pad).max(min_x);
    let min_y = vis.origin.y + pad;
    let max_y = (vis.origin.y + vis.size.height - h - pad).max(min_y);

    let x = (mouse.x - w * 0.5).clamp(min_x, max_x).round();

    // Place gently above the cursor so it never covers the line being typed; flip below near top.
    let above_y = mouse.y + 18.0;
    let below_y = mouse.y - h - 14.0;
    let y = if above_y <= max_y {
        above_y.clamp(min_y, max_y).round()
    } else {
        below_y.clamp(min_y, max_y).round()
    };

    (x, y)
}

fn present_frame_on_main(mtm: MainThreadMarker, surface_id: u64, frame: CommittedFrame) {
    let w = frame.logical_width as f64;
    let h = frame.logical_height as f64;
    let auto_anchor = frame.origin_x < 0.0 || frame.origin_y < 0.0;
    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));

    MAIN_PANELS.with(|map| {
        let mut guard = map.borrow_mut();

        let (resolved_x, resolved_y, locked_anchor) = if let Some(dragged) =
            guard.get(&surface_id).and_then(|s| s.dragged_origin)
        {
            (dragged.0, dragged.1, Some(dragged))
        } else if auto_anchor {
            if let Some(existing) = guard.get(&surface_id).and_then(|s| s.anchored_origin) {
                (existing.0, existing.1, Some(existing))
            } else {
                let pos = resolve_mouse_anchored_cocoa_origin(mtm, surface_id, w, h);
                (pos.0, pos.1, Some(pos))
            }
        } else {
            // Clamp explicit coordinates (e.g. orb -> in-place capsule expansion) inside the
            // containing screen's visible frame so the pill never clips off monitor edges.
            let raw_x = frame.origin_x as f64;
            let raw_y = frame.origin_y as f64;
            let center_x = raw_x + w * 0.5;
            let center_y = raw_y + h * 0.5;
            let mut matched_vis = None;
            let screens = NSScreen::screens(mtm);
            for i in 0..screens.count() {
                let s = screens.objectAtIndex(i);
                let f = s.frame();
                if center_x >= f.origin.x
                    && center_x <= f.origin.x + f.size.width
                    && center_y >= f.origin.y
                    && center_y <= f.origin.y + f.size.height
                {
                    matched_vis = Some(s.visibleFrame());
                    break;
                }
            }
            let vis = matched_vis.or_else(|| NSScreen::mainScreen(mtm).map(|s| s.visibleFrame()));
            if let Some(vis) = vis {
                let min_x = vis.origin.x + 10.0;
                let max_x = (vis.origin.x + vis.size.width - w - 10.0).max(min_x);
                let min_y = vis.origin.y + 10.0;
                let max_y = (vis.origin.y + vis.size.height - h - 10.0).max(min_y);
                (
                    raw_x.clamp(min_x, max_x).round(),
                    raw_y.clamp(min_y, max_y).round(),
                    None,
                )
            } else {
                (raw_x, raw_y, None)
            }
        };

        let target_rect = NSRect::new(NSPoint::new(resolved_x, resolved_y), NSSize::new(w, h));

        let surface = guard
            .entry(surface_id)
            .or_insert_with(|| create_non_activating_surface(mtm, surface_id, target_rect));

        if surface.anchored_origin.is_none() {
            surface.anchored_origin = locked_anchor;
        }

        surface.draw_view.set_clickable_rects(frame.clickable_rects);

        if surface.last_frame != Some(target_rect) {
            surface.panel.setFrame_display(target_rect, false);
            surface.root_view.setFrame(bounds);
            surface.draw_view.setFrame(bounds);
            surface.last_frame = Some(target_rect);
        }

        record_active_overlay_frame(surface_id, target_rect);

        let draw_as_view: &NSView = &surface.draw_view;
        surface.glass.apply(
            &surface.panel,
            &surface.root_view,
            draw_as_view,
            frame.glass_mask.as_ref(),
            w,
            h,
            mtm,
        );

        if let Some(layer) = surface.draw_view.layer() {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            layer.setContentsScale(frame.scale);
            let raw_img: *const CGImage = &*frame.image.0;
            unsafe {
                layer.setContents(Some(&*(raw_img as *const AnyObject)));
            }
            CATransaction::commit();
        }

        surface.panel.orderFrontRegardless();
    });
}

fn create_non_activating_surface(
    mtm: MainThreadMarker,
    surface_id: u64,
    rect: NSRect,
) -> PanelSurface {
    ensure_sets_cursor_in_background();

    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        style,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setLevel(OVERLAY_WINDOW_LEVEL);
    panel.setHidesOnDeactivate(false);
    panel.setAcceptsMouseMovedEvents(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );

    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), rect.size);
    let root_view = NSView::initWithFrame(NSView::alloc(mtm), bounds);
    root_view.setWantsLayer(true);

    let draw_view = InteractiveOverlayView::new(mtm, bounds, surface_id);
    draw_view.setWantsLayer(true);
    root_view.addSubview(&draw_view);

    panel.setContentView(Some(&root_view));

    PanelSurface {
        panel,
        root_view,
        draw_view,
        glass: GlassBackdrop::default(),
        last_frame: Some(rect),
        anchored_origin: None,
        dragged_origin: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_rect_derives_bottom_left_right_autohide_and_negative_monitors() {
        // Standard primary display with bottom Dock (64pt) and top menu bar (25pt)
        assert_eq!(
            compute_dock_rect_from_screen((0.0, 0.0, 1440.0, 900.0), (0.0, 64.0, 1440.0, 811.0)),
            Some((0.0, 0.0, 1440.0, 64.0))
        );

        // Left-side Dock on a secondary display positioned to the left of primary (negative X & Y)
        assert_eq!(
            compute_dock_rect_from_screen(
                (-1920.0, -200.0, 1920.0, 1080.0),
                (-1850.0, -200.0, 1850.0, 1055.0)
            ),
            Some((-1920.0, -200.0, 70.0, 1080.0))
        );

        // Right-side Dock
        assert_eq!(
            compute_dock_rect_from_screen((0.0, 0.0, 1920.0, 1080.0), (0.0, 0.0, 1852.0, 1055.0)),
            Some((1852.0, 0.0, 68.0, 1080.0))
        );

        // Auto-hidden bottom Dock (4pt trigger inset expands to usable Dock band)
        assert_eq!(
            compute_dock_rect_from_screen((0.0, 0.0, 1440.0, 900.0), (0.0, 4.0, 1440.0, 871.0)),
            Some((0.0, 0.0, 1440.0, AUTOHIDE_DOCK_MIN_THICKNESS))
        );

        // Secondary display with only a menu bar and no Dock
        assert_eq!(
            compute_dock_rect_from_screen(
                (-1920.0, 0.0, 1920.0, 1080.0),
                (-1920.0, 0.0, 1920.0, 1055.0)
            ),
            None
        );
    }

    #[test]
    fn clickable_rect_hit_test_matches_interior_and_rejects_transparent_margins() {
        let rects = vec![PxRect::new(210.0, 16.0, 128.0, 36.0)];
        assert!(point_in_clickable_rects(274.0, 34.0, &rects));
        assert!(!point_in_clickable_rects(10.0, 10.0, &rects));
        assert!(!point_in_clickable_rects(400.0, 34.0, &rects));
    }

    #[test]
    fn active_overlay_frame_registry_tracks_insert_update_and_remove() {
        let id = 99_101;
        record_active_overlay_frame(
            id,
            NSRect::new(NSPoint::new(-500.0, -40.0), NSSize::new(46.0, 46.0)),
        );
        assert!(active_overlay_frames().contains(&(-500.0, -40.0, 46.0, 46.0)));
        remove_active_overlay_frame(id);
        assert!(!active_overlay_frames().contains(&(-500.0, -40.0, 46.0, 46.0)));
    }

    #[test]
    fn sets_cursor_in_background_is_callable_without_panicking() {
        // Returns true under an active macOS WindowServer session, or false in headless CI;
        // must never panic or invoke main-thread synchronous dispatch.
        let _ = enable_sets_cursor_in_background();
    }
}
