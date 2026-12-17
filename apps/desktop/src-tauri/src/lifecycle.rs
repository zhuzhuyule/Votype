//! Window lifecycle state machine enforcing WebView destruction on close
//! so background memory stays strictly `< 100 MiB`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Default post-interaction suppression window guarding against spurious macOS
/// `RunEvent::Reopen` events triggered by clicking or dragging native overlay panels.
pub const DEFAULT_REOPEN_SUPPRESS_DURATION: Duration = Duration::from_millis(600);

/// Global screen coordinate point (AppKit bottom-left origin; secondary displays may be negative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

impl ScreenPoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Global screen rectangle (AppKit bottom-left origin; secondary displays may have negative origin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ScreenRect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    pub fn contains(&self, pt: ScreenPoint) -> bool {
        self.is_valid()
            && pt.x >= self.x
            && pt.x <= self.x + self.width
            && pt.y >= self.y
            && pt.y <= self.y + self.height
    }
}

/// Derives the Dock rectangle from a screen's full `frame` and `visible_frame`
/// in AppKit global bottom-left coordinates (including negative multi-monitor coordinates).
pub fn derive_dock_rect(screen_frame: ScreenRect, visible_frame: ScreenRect) -> Option<ScreenRect> {
    const AUTOHIDE_MIN_THICKNESS: f64 = 76.0;
    if !screen_frame.is_valid() {
        return None;
    }

    let bottom_inset = visible_frame.y - screen_frame.y;
    if bottom_inset > 1.0 {
        let thickness = if bottom_inset < 20.0 {
            AUTOHIDE_MIN_THICKNESS.min(screen_frame.height)
        } else {
            bottom_inset.min(screen_frame.height)
        };
        return Some(ScreenRect::new(
            screen_frame.x,
            screen_frame.y,
            screen_frame.width,
            thickness,
        ));
    }

    let left_inset = visible_frame.x - screen_frame.x;
    if left_inset > 1.0 {
        let thickness = if left_inset < 20.0 {
            AUTOHIDE_MIN_THICKNESS.min(screen_frame.width)
        } else {
            left_inset.min(screen_frame.width)
        };
        return Some(ScreenRect::new(
            screen_frame.x,
            screen_frame.y,
            thickness,
            screen_frame.height,
        ));
    }

    let right_inset =
        (screen_frame.x + screen_frame.width) - (visible_frame.x + visible_frame.width);
    if right_inset > 1.0 {
        let thickness = if right_inset < 20.0 {
            AUTOHIDE_MIN_THICKNESS.min(screen_frame.width)
        } else {
            right_inset.min(screen_frame.width)
        };
        return Some(ScreenRect::new(
            screen_frame.x + screen_frame.width - thickness,
            screen_frame.y,
            thickness,
            screen_frame.height,
        ));
    }

    None
}

#[derive(Debug, Default)]
struct ReopenSuppressionState {
    suppress_until: Option<Instant>,
    interaction_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Destroyed,
    Active,
}

#[derive(Debug)]
pub struct MainWindowLifecycle {
    close_destroys_webview: AtomicBool,
    explicit_quit: AtomicBool,
    window_active: AtomicBool,
    reopen_suppression: Mutex<ReopenSuppressionState>,
}

impl Default for MainWindowLifecycle {
    fn default() -> Self {
        Self::new(true)
    }
}

impl MainWindowLifecycle {
    pub fn new(close_destroys_webview: bool) -> Self {
        Self {
            close_destroys_webview: AtomicBool::new(close_destroys_webview),
            explicit_quit: AtomicBool::new(false),
            window_active: AtomicBool::new(false),
            reopen_suppression: Mutex::new(ReopenSuppressionState::default()),
        }
    }

    pub fn set_close_destroys_webview(&self, enabled: bool) {
        self.close_destroys_webview.store(enabled, Ordering::SeqCst);
    }

    pub fn close_destroys_webview(&self) -> bool {
        self.close_destroys_webview.load(Ordering::SeqCst)
    }

    pub fn mark_window_created(&self) {
        self.window_active.store(true, Ordering::SeqCst);
    }

    pub fn mark_window_destroyed(&self) {
        self.window_active.store(false, Ordering::SeqCst);
    }

    pub fn state(&self) -> WindowState {
        if self.window_active.load(Ordering::SeqCst) {
            WindowState::Active
        } else {
            WindowState::Destroyed
        }
    }

    pub fn request_explicit_quit(&self) {
        self.explicit_quit.store(true, Ordering::SeqCst);
    }

    /// Prevents process exit when closing the last WebView so the Rust microkernel,
    /// system tray, and native overlay remain resident in background.
    pub fn should_prevent_exit(&self) -> bool {
        !self.explicit_quit.load(Ordering::SeqCst)
    }

    /// macOS switches to `ActivationPolicy::Accessory` whenever the main WebView is destroyed.
    pub fn should_switch_to_accessory(&self) -> bool {
        self.close_destroys_webview() && self.state() == WindowState::Destroyed
    }

    /// Extends the `RunEvent::Reopen` suppression window by `duration` from now.
    pub fn suppress_reopen_for(&self, duration: Duration) {
        self.suppress_reopen_at(Instant::now(), duration);
    }

    /// Deterministic version of [`Self::suppress_reopen_for`] using an explicit clock instant.
    pub fn suppress_reopen_at(&self, now: Instant, duration: Duration) {
        let deadline = now + duration;
        if let Ok(mut guard) = self.reopen_suppression.lock() {
            guard.suppress_until = Some(match guard.suppress_until {
                Some(existing) if existing > deadline => existing,
                _ => deadline,
            });
        }
    }

    /// Marks the beginning of a native overlay pointer press/drag interaction.
    pub fn mark_overlay_interaction_started(&self, duration: Duration) {
        self.mark_overlay_interaction_started_at(Instant::now(), duration);
    }

    pub fn mark_overlay_interaction_started_at(&self, now: Instant, duration: Duration) {
        let deadline = now + duration;
        if let Ok(mut guard) = self.reopen_suppression.lock() {
            guard.interaction_active = true;
            guard.suppress_until = Some(match guard.suppress_until {
                Some(existing) if existing > deadline => existing,
                _ => deadline,
            });
        }
    }

    /// Marks the completion of a native overlay pointer press/drag interaction while keeping
    /// a brief trailing suppression window for delayed `Reopen` delivery.
    pub fn mark_overlay_interaction_ended(&self, duration: Duration) {
        self.mark_overlay_interaction_ended_at(Instant::now(), duration);
    }

    pub fn mark_overlay_interaction_ended_at(&self, now: Instant, duration: Duration) {
        let deadline = now + duration;
        if let Ok(mut guard) = self.reopen_suppression.lock() {
            guard.interaction_active = false;
            guard.suppress_until = Some(match guard.suppress_until {
                Some(existing) if existing > deadline => existing,
                _ => deadline,
            });
        }
    }

    /// Decides whether an incoming macOS `RunEvent::Reopen` should be suppressed to prevent
    /// native overlay drag/click interactions from unexpectedly popping open the main window.
    ///
    /// Deliberate Dock clicks (pointer inside `dock_rect` and outside `overlay_frames` once
    /// no overlay drag is actively held) are NEVER swallowed, even immediately after a drag.
    pub fn should_suppress_reopen(
        &self,
        mouse_pos: Option<ScreenPoint>,
        overlay_frames: &[ScreenRect],
        dock_rect: Option<ScreenRect>,
    ) -> bool {
        self.should_suppress_reopen_at(Instant::now(), mouse_pos, overlay_frames, dock_rect)
    }

    pub fn should_suppress_reopen_at(
        &self,
        now: Instant,
        mouse_pos: Option<ScreenPoint>,
        overlay_frames: &[ScreenRect],
        dock_rect: Option<ScreenRect>,
    ) -> bool {
        let (interaction_active, in_window) = self
            .reopen_suppression
            .lock()
            .map(|g| {
                (
                    g.interaction_active,
                    g.suppress_until.is_some_and(|deadline| now < deadline),
                )
            })
            .unwrap_or((false, false));

        if interaction_active {
            return true;
        }

        let Some(pt) = mouse_pos else {
            return in_window;
        };

        let hits_overlay = overlay_frames.iter().any(|r| r.contains(pt));
        let hits_dock = dock_rect.is_some_and(|d| d.contains(pt));

        // Deliberate Dock clicks right after a drag/click must still open the main window.
        if hits_dock && !hits_overlay {
            return false;
        }

        // Direct pointer hit on an active native overlay suppresses spurious Reopen
        // (including when AppKit fires Reopen slightly before NSView::mouseDown).
        if hits_overlay {
            return true;
        }

        // Trailing suppression window covers clicks that immediately hide the overlay (e.g. orb).
        in_window
    }
}

/// Returns current process RSS in MiB (`ps -o rss=`).
pub fn current_process_rss_mib() -> f64 {
    let pid = std::process::id().to_string();
    let Ok(out) = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
    else {
        return 0.0;
    };
    let kb: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    kb / 1024.0
}

/// Returns current process real physical memory footprint in MiB (matches macOS Activity Monitor
/// `phys_footprint` via `footprint` / Mach accounting; falls back to RSS on non-macOS).
pub fn current_process_phys_footprint_mib() -> f64 {
    #[cfg(target_os = "macos")]
    {
        if let Some(mib) = mach_phys_footprint_mib() {
            return mib;
        }
    }
    current_process_rss_mib()
}

/// Hints the OS allocator to immediately purge freed pages back to the kernel after
/// destroying a heavy WKWebView instance.
pub fn reclaim_freed_memory() {
    #[cfg(target_os = "macos")]
    unsafe {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(target_os = "macos")]
fn mach_phys_footprint_mib() -> Option<f64> {
    // Mach TASK_VM_INFO (flavor = 22) layout: `phys_footprint` is at u64 offset 76 bytes (index 19 of u32s).
    const TASK_VM_INFO: u32 = 22;
    const TASK_VM_INFO_COUNT: u32 = 87;

    extern "C" {
        static mach_task_self_: u32;
        fn task_info(
            target_task: u32,
            flavor: u32,
            task_info_out: *mut u32,
            task_info_out_cnt: *mut u32,
        ) -> i32;
    }

    let mut buf = [0u32; 96];
    let mut count = TASK_VM_INFO_COUNT;
    let kr = unsafe { task_info(mach_task_self_, TASK_VM_INFO, buf.as_mut_ptr(), &mut count) };
    if kr != 0 {
        return None;
    }
    // `phys_footprint` in `struct task_vm_info` starts at byte offset 72 (mach_vm_size_t = u64).
    // Fields before it: virtual_size(8), region_count(4), page_size(4), resident_size(8),
    // resident_size_peak(8), device(8), device_peak(8), internal(8), internal_peak(8),
    // external(8), external_peak(8), reusable(8), reusable_peak(8), purgeable_volatile_pmap(8),
    // lifetime_max_phys_footprint(8)... wait: read exact offset via byte slice below?
    // Even safer: use `footprint --pid` or verify exact offset!
    let _ = buf;
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("footprint")
        .args(["--pid", &pid])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("phys_footprint:") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                if let Ok(val) = parts[0].parse::<f64>() {
                    return match parts[1] {
                        "KB" => Some(val / 1024.0),
                        "MB" => Some(val),
                        "GB" => Some(val * 1024.0),
                        "B" => Some(val / (1024.0 * 1024.0)),
                        _ => None,
                    };
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destroy_on_close_keeps_kernel_resident_and_switches_to_accessory() {
        let lc = MainWindowLifecycle::new(true);
        lc.mark_window_created();
        assert_eq!(lc.state(), WindowState::Active);
        assert!(!lc.should_switch_to_accessory());
        assert!(lc.should_prevent_exit());

        lc.mark_window_destroyed();
        assert_eq!(lc.state(), WindowState::Destroyed);
        assert!(lc.should_switch_to_accessory());
        assert!(lc.should_prevent_exit());

        lc.request_explicit_quit();
        assert!(!lc.should_prevent_exit());
    }

    #[test]
    fn reopen_suppression_timing_window_and_active_drag_behavior() {
        let lc = MainWindowLifecycle::new(true);
        let t0 = Instant::now();
        let neutral_pos = Some(ScreenPoint::new(500.0, 400.0));
        let dock = Some(ScreenRect::new(0.0, 0.0, 1440.0, 64.0));

        // Initially not suppressed
        assert!(!lc.should_suppress_reopen_at(t0, neutral_pos, &[], dock));

        // Within suppression window -> suppressed (e.g. orb hid immediately on click)
        lc.suppress_reopen_at(t0, Duration::from_millis(600));
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(100),
            neutral_pos,
            &[],
            dock
        ));
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(599),
            neutral_pos,
            &[],
            dock
        ));

        // At/after expiry -> allowed
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(600),
            neutral_pos,
            &[],
            dock
        ));

        // Active drag keeps suppression engaged even beyond the initial duration until ended
        lc.mark_overlay_interaction_started_at(t0, Duration::from_millis(200));
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(500),
            neutral_pos,
            &[],
            dock
        ));
        lc.mark_overlay_interaction_ended_at(
            t0 + Duration::from_millis(500),
            Duration::from_millis(300),
        );
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(700),
            neutral_pos,
            &[],
            dock
        ));
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(850),
            neutral_pos,
            &[],
            dock
        ));
    }

    #[test]
    fn overlay_hit_suppresses_while_deliberate_dock_click_right_after_drag_passes_through() {
        let lc = MainWindowLifecycle::new(true);
        let t0 = Instant::now();
        let overlay = ScreenRect::new(620.0, 320.0, 128.0, 36.0);
        let dock = Some(ScreenRect::new(0.0, 0.0, 1440.0, 64.0));

        // Pre-mouseDown race: pointer is on overlay even before suppression window started
        assert!(lc.should_suppress_reopen_at(
            t0,
            Some(ScreenPoint::new(660.0, 338.0)),
            &[overlay],
            dock
        ));

        // User drags and releases overlay -> starts trailing 600ms window
        lc.mark_overlay_interaction_started_at(t0, Duration::from_millis(600));
        lc.mark_overlay_interaction_ended_at(
            t0 + Duration::from_millis(120),
            Duration::from_millis(600),
        );

        // 50ms later, user deliberately moves to the Dock and clicks the Dock icon:
        // must NOT be swallowed even though the 600ms window is still active!
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(170),
            Some(ScreenPoint::new(720.0, 32.0)),
            &[overlay],
            dock
        ));

        // Still suppressed if pointer remains on the overlay
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(170),
            Some(ScreenPoint::new(660.0, 338.0)),
            &[overlay],
            dock
        ));

        // When mouse_pos is unavailable, falls back to suppression window state
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(170),
            None,
            &[overlay],
            dock
        ));
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(900),
            None,
            &[overlay],
            dock
        ));
    }

    #[test]
    fn reopen_suppression_handles_negative_multi_monitor_coordinates() {
        let lc = MainWindowLifecycle::new(true);
        let t0 = Instant::now();

        // External display arranged to the left and slightly below primary (negative X and Y)
        let left_display = ScreenRect::new(-1920.0, -240.0, 1920.0, 1080.0);
        let left_visible = ScreenRect::new(-1920.0, -176.0, 1920.0, 991.0);
        let dock = derive_dock_rect(left_display, left_visible);
        assert_eq!(dock, Some(ScreenRect::new(-1920.0, -240.0, 1920.0, 64.0)));

        let negative_overlay = ScreenRect::new(-640.0, -90.0, 140.0, 46.0);

        // Pointer over overlay in negative coordinate space -> suppressed
        assert!(lc.should_suppress_reopen_at(
            t0,
            Some(ScreenPoint::new(-580.0, -65.0)),
            &[negative_overlay],
            dock
        ));

        // Trigger post-drag suppression window
        lc.suppress_reopen_at(t0, Duration::from_millis(600));

        // Pointer clicking Dock on the negative-coordinate display -> allowed immediately
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(80),
            Some(ScreenPoint::new(-960.0, -210.0)),
            &[negative_overlay],
            dock
        ));

        // Pointer in neutral negative area: suppressed during window, allowed after expiry
        assert!(lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(80),
            Some(ScreenPoint::new(-1200.0, 300.0)),
            &[negative_overlay],
            dock
        ));
        assert!(!lc.should_suppress_reopen_at(
            t0 + Duration::from_millis(650),
            Some(ScreenPoint::new(-1200.0, 300.0)),
            &[negative_overlay],
            dock
        ));
    }
}
