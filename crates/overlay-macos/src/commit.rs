//! Thread-safe latest-frame commit slot transferring immutable `CFRetained<CGImage>`
//! from the dedicated render thread to the macOS main thread.
//! NEVER uses `dispatch_sync` onto the main queue — only `DispatchQueue::main().exec_async`.

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use overlay_core::geom::PxRect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Sendable wrapper for immutable `CFRetained<CGImage>`.
/// CoreGraphics guarantees `CGImage` is immutable and thread-safe for cross-thread sharing.
pub struct SendableCgImage(pub CFRetained<CGImage>);

unsafe impl Send for SendableCgImage {}
unsafe impl Sync for SendableCgImage {}

pub struct CommittedFrame {
    pub image: SendableCgImage,
    pub glass_mask: Option<SendableCgImage>,
    pub logical_width: f32,
    pub logical_height: f32,
    pub scale: f64,
    pub origin_x: f32,
    pub origin_y: f32,
    pub clickable_rects: Vec<PxRect>,
}

/// Coalescing latest-frame slot so main thread always presents the freshest image without backlog.
pub struct CommitSlot {
    latest: Mutex<Option<CommittedFrame>>,
    scheduled: AtomicBool,
}

impl CommitSlot {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            latest: Mutex::new(None),
            scheduled: AtomicBool::new(false),
        })
    }

    /// Publishes a frame and invokes `schedule_main_async` only if no drain is already queued.
    pub fn publish<F>(&self, frame: CommittedFrame, schedule_main_async: F)
    where
        F: FnOnce(),
    {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = Some(frame);
        }
        if !self.scheduled.swap(true, Ordering::AcqRel) {
            schedule_main_async();
        }
    }

    /// Called asynchronously on the main queue to consume the latest published frame.
    pub fn take_for_present(&self) -> Option<CommittedFrame> {
        self.scheduled.store(false, Ordering::Release);
        self.latest.lock().ok().and_then(|mut g| g.take())
    }
}
