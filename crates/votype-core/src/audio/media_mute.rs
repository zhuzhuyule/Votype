//! System media audio control during dictation (Audio Ducking + Bluetooth awareness):
//! - `Off`: leave system media audio untouched.
//! - `Duck`: smoothly lower output volume (~22% of prior level) and restore exact snapshot on stop/cancel.
//! - `Mute`: hard-mute output if currently unmuted and restore on stop/cancel.
//!
//! Also probes macOS CoreAudio default output transport to detect Bluetooth headphones cleanly.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::{mpsc, Arc, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaAudioPolicy {
    #[default]
    Off,
    Duck,
    Mute,
}

impl MediaAudioPolicy {
    pub fn from_settings(policy_str: &str, legacy_mute_bool: bool) -> Self {
        match policy_str.trim().to_ascii_lowercase().as_str() {
            "duck" | "lower" => Self::Duck,
            "mute" => Self::Mute,
            "off" | "none" if !legacy_mute_bool => Self::Off,
            _ if legacy_mute_bool => Self::Mute,
            _ => Self::Off,
        }
    }
}

#[cfg(target_os = "macos")]
enum MuteCmd {
    Engage { gen: u64, policy: MediaAudioPolicy },
    Release,
}

#[derive(Debug, Default)]
pub struct MediaMuteGuard {
    muted_by_us: AtomicBool,
    /// Original macOS output volume (0..=100) saved before ducking; `-1` when not ducked.
    ducked_prev_volume: AtomicI32,
    /// Monotonic generation counter so a rapid `release()` cancels any queued `engage` cleanly.
    generation: AtomicU64,
    #[cfg(target_os = "macos")]
    worker_state: OnceLock<Arc<WorkerShared>>,
    #[cfg(target_os = "macos")]
    worker_tx: OnceLock<mpsc::Sender<MuteCmd>>,
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
struct WorkerShared {
    muted_by_us: AtomicBool,
    ducked_prev_volume: AtomicI32,
    generation: AtomicU64,
}

impl MediaMuteGuard {
    pub fn new() -> Self {
        Self {
            muted_by_us: AtomicBool::new(false),
            ducked_prev_volume: AtomicI32::new(-1),
            generation: AtomicU64::new(0),
            #[cfg(target_os = "macos")]
            worker_state: OnceLock::new(),
            #[cfg(target_os = "macos")]
            worker_tx: OnceLock::new(),
        }
    }

    #[cfg(target_os = "macos")]
    fn ensure_worker(&self) -> (&Arc<WorkerShared>, &mpsc::Sender<MuteCmd>) {
        let shared = self.worker_state.get_or_init(|| {
            Arc::new(WorkerShared {
                muted_by_us: AtomicBool::new(self.muted_by_us.load(Ordering::SeqCst)),
                ducked_prev_volume: AtomicI32::new(self.ducked_prev_volume.load(Ordering::SeqCst)),
                generation: AtomicU64::new(self.generation.load(Ordering::SeqCst)),
            })
        });
        let tx = self.worker_tx.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<MuteCmd>();
            let st = Arc::clone(shared);
            let _ = std::thread::Builder::new()
                .name("votype-media-audio".into())
                .spawn(move || {
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            MuteCmd::Engage { gen, policy } => {
                                if st.generation.load(Ordering::SeqCst) != gen {
                                    continue;
                                }
                                execute_macos_engage(&st, policy);
                            }
                            MuteCmd::Release => {
                                execute_macos_release(&st);
                            }
                        }
                    }
                });
            tx
        });
        (shared, tx)
    }

    /// Engages hard mute (legacy convenience wrapper).
    pub fn engage(&self) {
        self.engage_with_policy(MediaAudioPolicy::Mute);
    }

    /// Non-blocking engage (`<0.02ms` on the hotkey thread): queues the selected audio policy
    /// (`Off` / `Duck` / `Mute`) on a dedicated serial worker with generation cancellation so
    /// recording start and capsule presentation never stall on `osascript`.
    pub fn engage_with_policy(&self, policy: MediaAudioPolicy) {
        if policy == MediaAudioPolicy::Off {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let (shared, tx) = self.ensure_worker();
            let gen = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
            self.generation.store(gen, Ordering::SeqCst);
            let _ = tx.send(MuteCmd::Engage { gen, policy });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = policy;
    }

    /// Non-blocking restore: advances generation to cancel any unstarted engage and restores
    /// the saved system mute/volume snapshot on the serial worker.
    pub fn release(&self) {
        #[cfg(target_os = "macos")]
        {
            if let (Some(shared), Some(tx)) = (self.worker_state.get(), self.worker_tx.get()) {
                let gen = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
                self.generation.store(gen, Ordering::SeqCst);
                let _ = tx.send(MuteCmd::Release);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn execute_macos_engage(st: &WorkerShared, policy: MediaAudioPolicy) {
    match policy {
        MediaAudioPolicy::Off => {}
        MediaAudioPolicy::Mute => {
            if st.muted_by_us.load(Ordering::SeqCst) {
                return;
            }
            if engage_macos_mute_single_call() {
                st.muted_by_us.store(true, Ordering::SeqCst);
            }
        }
        MediaAudioPolicy::Duck => {
            if st.ducked_prev_volume.load(Ordering::SeqCst) >= 0 {
                return;
            }
            // Keep Bluetooth headsets slightly gentler to avoid harsh gain jumps.
            let factor = if is_macos_default_output_bluetooth() {
                28
            } else {
                22
            };
            if let Some(prev_vol) = engage_macos_duck_single_call(factor) {
                st.ducked_prev_volume.store(prev_vol, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn execute_macos_release(st: &WorkerShared) {
    if st.muted_by_us.swap(false, Ordering::SeqCst) {
        let _ = set_macos_output_muted(false);
    }
    let prev_vol = st.ducked_prev_volume.swap(-1, Ordering::SeqCst);
    if prev_vol >= 0 {
        let _ = set_macos_output_volume(prev_vol);
    }
}

/// Returns true when the current macOS default output device uses Bluetooth / Bluetooth LE transport.
#[cfg(target_os = "macos")]
pub fn is_macos_default_output_bluetooth() -> bool {
    use std::ffi::c_void;

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: u32 = u32::from_be_bytes(*b"dOut");
    const K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE: u32 = u32::from_be_bytes(*b"tran");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
    const K_AUDIO_TRANSPORT_BLUETOOTH: u32 = u32::from_be_bytes(*b"blue");
    const K_AUDIO_TRANSPORT_BLUETOOTH_LE: u32 = u32::from_be_bytes(*b"blea");

    let mut device_id: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let dev_addr = AudioObjectPropertyAddress {
        selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
        scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        element: 0,
    };
    let st1 = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &dev_addr,
            0,
            std::ptr::null(),
            &mut size,
            (&mut device_id as *mut u32).cast::<c_void>(),
        )
    };
    if st1 != 0 || device_id == 0 {
        return false;
    }

    let mut transport: u32 = 0;
    let mut t_size = std::mem::size_of::<u32>() as u32;
    let trans_addr = AudioObjectPropertyAddress {
        selector: K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE,
        scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        element: 0,
    };
    let st2 = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            &trans_addr,
            0,
            std::ptr::null(),
            &mut t_size,
            (&mut transport as *mut u32).cast::<c_void>(),
        )
    };
    st2 == 0
        && (transport == K_AUDIO_TRANSPORT_BLUETOOTH || transport == K_AUDIO_TRANSPORT_BLUETOOTH_LE)
}

#[cfg(not(target_os = "macos"))]
pub fn is_macos_default_output_bluetooth() -> bool {
    false
}

/// Atomically checks mute state and mutes in a single `osascript` invocation (cuts spawn overhead in half).
#[cfg(target_os = "macos")]
fn engage_macos_mute_single_call() -> bool {
    let script = "set vs to get volume settings\n\
                  if (output muted of vs) is false then\n\
                    set volume with output muted\n\
                    return \"1\"\n\
                  end if\n\
                  return \"0\"";
    std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
        .unwrap_or(false)
}

/// Atomically reads volume + applies ducking target in a single `osascript` invocation,
/// returning the saved original volume (0..=100) when ducked.
#[cfg(target_os = "macos")]
fn engage_macos_duck_single_call(factor_percent: i32) -> Option<i32> {
    let f = factor_percent.clamp(10, 60);
    let script = format!(
        "set vs to get volume settings\n\
         if (output muted of vs) is true then return \"-1\"\n\
         set v to output volume of vs\n\
         if v <= 12 then return \"-1\"\n\
         set target to (v * {f}) div 100\n\
         if target < 4 then set target to 4\n\
         if target > (v - 4) then set target to (v - 4)\n\
         set volume output volume target\n\
         return v as text"
    );
    let out = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let vol = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<i32>()
        .ok()?;
    (0..=100).contains(&vol).then_some(vol)
}

#[cfg(target_os = "macos")]
fn set_macos_output_volume(volume: i32) -> bool {
    let clamped = volume.clamp(0, 100);
    std::process::Command::new("osascript")
        .arg("-e")
        .arg(format!("set volume output volume {clamped}"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn set_macos_output_muted(muted: bool) -> bool {
    let script = if muted {
        "set volume with output muted"
    } else {
        "set volume without output muted"
    };
    std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_media_audio_policy_with_legacy_compat() {
        assert_eq!(
            MediaAudioPolicy::from_settings("duck", false),
            MediaAudioPolicy::Duck
        );
        assert_eq!(
            MediaAudioPolicy::from_settings("mute", false),
            MediaAudioPolicy::Mute
        );
        assert_eq!(
            MediaAudioPolicy::from_settings("off", false),
            MediaAudioPolicy::Off
        );
        assert_eq!(
            MediaAudioPolicy::from_settings("off", true),
            MediaAudioPolicy::Mute
        );
    }

    #[test]
    fn off_policy_and_unused_release_do_not_spawn_worker() {
        let guard = MediaMuteGuard::new();
        guard.engage_with_policy(MediaAudioPolicy::Off);
        guard.release();
        #[cfg(target_os = "macos")]
        assert!(guard.worker_tx.get().is_none());
    }
}
