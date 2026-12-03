use crate::audio_toolkit::{
    audio::{
        pre_roll_capacity_for_frame, AudioFrameCallback, LevelCallback, PreRollSink, RecorderSink,
        DEFAULT_PRE_ROLL_SAMPLES,
    },
    vad::{
        frames_for_duration_ms, EarshotVad, SmoothedVad, VAD_OFFLINE_HANGOVER_MS, VAD_ONSET_MS,
        VAD_PREFILL_MS, VAD_STREAMING_HANGOVER_MS,
    },
    CaptureSink, CaptureVad, SileroVad, SpeechScorer, VadPolicy, VoiceActivityDetector,
};
use crate::helpers::clamshell;
use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::settings::{get_settings, write_settings, AppSettings, VadBackend};
use crate::utils;
use handy_recorder::{Channels, EndReason, ErrorKind, Recorder, RecorderConfig};
use log::{debug, error, info, trace, warn};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

const SILERO_VAD_THRESHOLD: f32 = 0.3;
const EARSHOT_VAD_THRESHOLD: f32 = 0.5;

/// RAII macOS IOKit power-assertion guard preventing system idle sleep while recording.
struct IdleSleepGuard {
    #[cfg(target_os = "macos")]
    assertion_id: u32,
}

impl IdleSleepGuard {
    fn acquire() -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            use core_foundation::base::TCFType;
            use core_foundation::string::{CFString, CFStringRef};

            #[link(name = "IOKit", kind = "framework")]
            extern "C" {
                fn IOPMAssertionCreateWithName(
                    assertion_type: CFStringRef,
                    assertion_level: u32,
                    assertion_name: CFStringRef,
                    assertion_id: *mut u32,
                ) -> i32;
            }

            const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;
            let assertion_type = CFString::new("PreventUserIdleSystemSleep");
            let assertion_name = CFString::new("Votype voice dictation");
            let mut assertion_id: u32 = 0;
            let rc = unsafe {
                IOPMAssertionCreateWithName(
                    assertion_type.as_concrete_TypeRef(),
                    K_IOPM_ASSERTION_LEVEL_ON,
                    assertion_name.as_concrete_TypeRef(),
                    &mut assertion_id,
                )
            };
            if rc == 0 && assertion_id != 0 {
                debug!("Acquired macOS idle-sleep assertion id={}", assertion_id);
                Some(Self { assertion_id })
            } else {
                warn!("Failed to acquire macOS idle-sleep assertion (rc={})", rc);
                None
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

impl Drop for IdleSleepGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            #[link(name = "IOKit", kind = "framework")]
            extern "C" {
                fn IOPMAssertionRelease(assertion_id: u32) -> i32;
            }
            if self.assertion_id != 0 {
                let rc = unsafe { IOPMAssertionRelease(self.assertion_id) };
                debug!(
                    "Released macOS idle-sleep assertion id={} (rc={})",
                    self.assertion_id, rc
                );
            }
        }
    }
}

/// Snapshot required to restore system output mute state after Votype mutes it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum MuteToken {
    /// macOS CoreAudio device ID plus the exact `(element, previous_u32_value)`
    /// pairs that Votype changed from unmuted to muted.
    #[cfg(target_os = "macos")]
    CoreAudio {
        device_id: u32,
        previous_values: Vec<(u32, u32)>,
    },
    /// Generic boolean restore (Windows, Linux, macOS `osascript` fallback, or tests).
    Generic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MuteApplyOutcome {
    Muted,
    AlreadyActive,
    SkippedDisabledOrClosed,
    SkippedHeadphones,
    SkippedAlreadyMuted,
    Failed,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum MuteGuardState {
    #[default]
    Inactive,
    MutedByUs(MuteToken),
}

trait MuteBackend {
    fn is_default_output_headphones(&self) -> bool;
    /// Inspects current mute state and mutes output if not already muted.
    /// - `Ok(Some(token))`: output was unmuted; muted by us and must be restored with `token`.
    /// - `Ok(None)`: output was already muted; skipped without modifying system state.
    /// - `Err(())`: failed to query or apply mute.
    fn capture_and_mute(&self) -> Result<Option<MuteToken>, ()>;
    fn restore(&self, token: MuteToken);
}

#[derive(Debug, Default)]
struct MuteStateMachine {
    state: MuteGuardState,
}

impl MuteStateMachine {
    fn apply(
        &mut self,
        mute_while_recording: bool,
        mute_speakers_only: bool,
        stream_is_open: bool,
        backend: &impl MuteBackend,
    ) -> MuteApplyOutcome {
        if !mute_while_recording || !stream_is_open {
            return MuteApplyOutcome::SkippedDisabledOrClosed;
        }
        if matches!(self.state, MuteGuardState::MutedByUs(_)) {
            return MuteApplyOutcome::AlreadyActive;
        }
        if mute_speakers_only && backend.is_default_output_headphones() {
            return MuteApplyOutcome::SkippedHeadphones;
        }
        match backend.capture_and_mute() {
            Ok(Some(token)) => {
                self.state = MuteGuardState::MutedByUs(token);
                MuteApplyOutcome::Muted
            }
            Ok(None) => MuteApplyOutcome::SkippedAlreadyMuted,
            Err(()) => MuteApplyOutcome::Failed,
        }
    }

    fn remove(&mut self, backend: &impl MuteBackend) -> bool {
        match std::mem::take(&mut self.state) {
            MuteGuardState::MutedByUs(token) => {
                backend.restore(token);
                true
            }
            MuteGuardState::Inactive => false,
        }
    }

    #[cfg(test)]
    fn is_muted_by_us(&self) -> bool {
        matches!(self.state, MuteGuardState::MutedByUs(_))
    }
}

#[cfg(target_os = "macos")]
mod macos_audio {
    use super::MuteToken;
    use log::{debug, warn};
    use std::ffi::c_void;
    use std::mem;
    use std::process::Command;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[repr(C)]
    struct AudioBuffer {
        number_channels: u32,
        data_byte_size: u32,
        data: *mut c_void,
    }

    #[repr(C)]
    struct AudioBufferListHeader {
        number_buffers: u32,
        first_buffer: AudioBuffer,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectHasProperty(object_id: u32, address: *const AudioObjectPropertyAddress)
            -> u8;

        fn AudioObjectIsPropertySettable(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            out_is_settable: *mut u8,
        ) -> i32;

        fn AudioObjectGetPropertyDataSize(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            out_data_size: *mut u32,
        ) -> i32;

        fn AudioObjectGetPropertyData(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;

        fn AudioObjectSetPropertyData(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            in_data_size: u32,
            in_data: *const c_void,
        ) -> i32;
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
    const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: u32 = u32::from_be_bytes(*b"dOut");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT: u32 = u32::from_be_bytes(*b"outp");
    const K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE: u32 = u32::from_be_bytes(*b"tran");
    const K_AUDIO_DEVICE_PROPERTY_DATA_SOURCE: u32 = u32::from_be_bytes(*b"ssrc");
    const K_AUDIO_DEVICE_PROPERTY_MUTE: u32 = u32::from_be_bytes(*b"mute");
    const K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION: u32 = u32::from_be_bytes(*b"slay");
    const K_AUDIO_DEVICE_PROPERTY_PREFERRED_CHANNELS_FOR_STEREO: u32 = u32::from_be_bytes(*b"dch2");
    const K_TRANSPORT_BLUETOOTH: u32 = u32::from_be_bytes(*b"blue");
    const K_TRANSPORT_BLUETOOTH_LE: u32 = u32::from_be_bytes(*b"blea");
    const K_TRANSPORT_AIRPLAY: u32 = u32::from_be_bytes(*b"airp");
    const K_TRANSPORT_BUILTIN: u32 = u32::from_be_bytes(*b"bltn");
    const K_SOURCE_HEADPHONES: u32 = u32::from_be_bytes(*b"hdpn");
    const MAX_INSPECTED_CHANNELS: u32 = 64;

    pub(super) fn default_output_device_id() -> Option<u32> {
        let mut device_id: u32 = 0;
        let mut size = mem::size_of::<u32>() as u32;
        let addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let status = unsafe {
            AudioObjectGetPropertyData(
                K_AUDIO_OBJECT_SYSTEM_OBJECT,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                &mut device_id as *mut u32 as *mut c_void,
            )
        };
        if status == 0 && device_id != 0 {
            Some(device_id)
        } else {
            None
        }
    }

    /// Returns true on macOS when the default audio output device appears to be
    /// headphones/earbuds (Bluetooth/AirPlay or built-in wired headphone jack).
    pub(super) fn is_default_output_headphones() -> bool {
        let Some(device_id) = default_output_device_id() else {
            return false;
        };

        unsafe {
            let mut transport: u32 = 0;
            let mut t_size = mem::size_of::<u32>() as u32;
            let t_addr = AudioObjectPropertyAddress {
                selector: K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE,
                scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            if AudioObjectGetPropertyData(
                device_id,
                &t_addr,
                0,
                std::ptr::null(),
                &mut t_size,
                &mut transport as *mut u32 as *mut c_void,
            ) == 0
            {
                if matches!(
                    transport,
                    K_TRANSPORT_BLUETOOTH | K_TRANSPORT_BLUETOOTH_LE | K_TRANSPORT_AIRPLAY
                ) {
                    return true;
                }
                if transport == K_TRANSPORT_BUILTIN {
                    let mut source: u32 = 0;
                    let mut src_size = mem::size_of::<u32>() as u32;
                    let s_addr = AudioObjectPropertyAddress {
                        selector: K_AUDIO_DEVICE_PROPERTY_DATA_SOURCE,
                        scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                        element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
                    };
                    if AudioObjectGetPropertyData(
                        device_id,
                        &s_addr,
                        0,
                        std::ptr::null(),
                        &mut src_size,
                        &mut source as *mut u32 as *mut c_void,
                    ) == 0
                        && source == K_SOURCE_HEADPHONES
                    {
                        return true;
                    }
                }
            }
            false
        }
    }

    fn mute_address(element: u32) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            selector: K_AUDIO_DEVICE_PROPERTY_MUTE,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            element,
        }
    }

    fn has_settable_mute(device_id: u32, element: u32) -> bool {
        let addr = mute_address(element);
        unsafe {
            if AudioObjectHasProperty(device_id, &addr) == 0 {
                return false;
            }
            let mut settable: u8 = 0;
            AudioObjectIsPropertySettable(device_id, &addr, &mut settable) == 0 && settable != 0
        }
    }

    fn output_channel_count(device_id: u32) -> u32 {
        let addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        unsafe {
            let mut size: u32 = 0;
            if AudioObjectGetPropertyDataSize(device_id, &addr, 0, std::ptr::null(), &mut size) != 0
                || (size as usize) < mem::size_of::<u32>()
            {
                return 0;
            }
            // Allocate 8-byte-aligned storage for AudioBufferList (which contains `*mut c_void`).
            let words = (size as usize).div_ceil(mem::size_of::<u64>());
            let mut storage = vec![0u64; words];
            let mut actual_size = size;
            if AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut actual_size,
                storage.as_mut_ptr() as *mut c_void,
            ) != 0
                || (actual_size as usize) < mem::size_of::<u32>()
            {
                return 0;
            }

            let base = storage.as_ptr() as *const u8;
            let num_buffers = *(base as *const u32) as usize;
            let first_offset = mem::offset_of!(AudioBufferListHeader, first_buffer);
            let max_buffers =
                (actual_size as usize).saturating_sub(first_offset) / mem::size_of::<AudioBuffer>();
            let count = num_buffers.min(max_buffers);
            let buffers_ptr = base.add(first_offset) as *const AudioBuffer;

            let mut total_channels: u32 = 0;
            for idx in 0..count {
                total_channels =
                    total_channels.saturating_add((*buffers_ptr.add(idx)).number_channels);
            }
            total_channels
        }
    }

    fn preferred_stereo_channels(device_id: u32) -> Option<[u32; 2]> {
        let addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_DEVICE_PROPERTY_PREFERRED_CHANNELS_FOR_STEREO,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut channels = [0u32; 2];
        let mut size = mem::size_of::<[u32; 2]>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                channels.as_mut_ptr() as *mut c_void,
            )
        };
        if status == 0 && size as usize == mem::size_of::<[u32; 2]>() {
            Some(channels)
        } else {
            None
        }
    }

    pub(super) fn discover_mute_elements(device_id: u32) -> Vec<u32> {
        if has_settable_mute(device_id, K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN) {
            return vec![K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN];
        }

        let mut elements = Vec::new();
        let channel_count = output_channel_count(device_id).min(MAX_INSPECTED_CHANNELS);
        for ch in 1..=channel_count {
            if has_settable_mute(device_id, ch) {
                elements.push(ch);
            }
        }

        if elements.is_empty() {
            let candidates = preferred_stereo_channels(device_id).unwrap_or([1, 2]);
            for ch in candidates {
                if ch > 0 && !elements.contains(&ch) && has_settable_mute(device_id, ch) {
                    elements.push(ch);
                }
            }
        }

        elements
    }

    fn get_mute_value(device_id: u32, element: u32) -> Option<u32> {
        let addr = mute_address(element);
        let mut value: u32 = 0;
        let mut size = mem::size_of::<u32>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                &mut value as *mut u32 as *mut c_void,
            )
        };
        if status == 0 && size as usize == mem::size_of::<u32>() {
            Some(value)
        } else {
            None
        }
    }

    fn set_mute_value(device_id: u32, element: u32, value: u32) -> bool {
        let addr = mute_address(element);
        let size = mem::size_of::<u32>() as u32;
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                size,
                &value as *const u32 as *const c_void,
            )
        };
        status == 0
    }

    fn capture_and_mute_coreaudio() -> Result<Option<MuteToken>, ()> {
        let device_id = default_output_device_id().ok_or(())?;
        let elements = discover_mute_elements(device_id);
        if elements.is_empty() {
            debug!(
                "Default output device {} exposes no settable CoreAudio mute property; falling back",
                device_id
            );
            return Err(());
        }

        let mut snapshots = Vec::with_capacity(elements.len());
        for element in elements {
            let current = get_mute_value(device_id, element).ok_or(())?;
            snapshots.push((element, current));
        }

        if snapshots.iter().all(|&(_, muted)| muted != 0) {
            return Ok(None);
        }

        let mut mutated = Vec::with_capacity(snapshots.len());
        for (element, prev) in snapshots {
            if prev == 0 {
                if set_mute_value(device_id, element, 1) {
                    mutated.push((element, prev));
                } else {
                    // Roll back any channels we already muted before reporting failure.
                    for (done_el, done_prev) in mutated {
                        let _ = set_mute_value(device_id, done_el, done_prev);
                    }
                    return Err(());
                }
            }
        }

        if mutated.is_empty() {
            Ok(None)
        } else {
            Ok(Some(MuteToken::CoreAudio {
                device_id,
                previous_values: mutated,
            }))
        }
    }

    fn restore_coreaudio(device_id: u32, previous_values: &[(u32, u32)]) -> bool {
        let mut all_ok = true;
        for &(element, prev) in previous_values {
            if !set_mute_value(device_id, element, prev) {
                warn!(
                    "CoreAudio failed to restore mute={} on device {} element {}",
                    prev, device_id, element
                );
                all_ok = false;
            }
        }
        all_ok
    }

    fn osascript_is_output_muted() -> Option<bool> {
        let output = Command::new("osascript")
            .args(["-e", "output muted of (get volume settings)"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        match String::from_utf8_lossy(&output.stdout).trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    fn osascript_set_mute(mute: bool) -> bool {
        let script = format!(
            "set volume output muted {}",
            if mute { "true" } else { "false" }
        );
        Command::new("osascript")
            .args(["-e", &script])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    pub(super) fn capture_and_mute() -> Result<Option<MuteToken>, ()> {
        match capture_and_mute_coreaudio() {
            Ok(token) => Ok(token),
            Err(()) => {
                if osascript_is_output_muted() == Some(true) {
                    return Ok(None);
                }
                if osascript_set_mute(true) {
                    Ok(Some(MuteToken::Generic))
                } else {
                    Err(())
                }
            }
        }
    }

    pub(super) fn restore(token: MuteToken) {
        match token {
            MuteToken::CoreAudio {
                device_id,
                previous_values,
            } => {
                if !restore_coreaudio(device_id, &previous_values)
                    && default_output_device_id() == Some(device_id)
                {
                    let _ = osascript_set_mute(false);
                }
            }
            MuteToken::Generic => {
                let _ = osascript_set_mute(false);
            }
        }
    }
}

struct PlatformMuteBackend;

impl MuteBackend for PlatformMuteBackend {
    fn is_default_output_headphones(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            macos_audio::is_default_output_headphones()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn capture_and_mute(&self) -> Result<Option<MuteToken>, ()> {
        #[cfg(target_os = "macos")]
        {
            macos_audio::capture_and_mute()
        }

        #[cfg(target_os = "windows")]
        {
            unsafe {
                use windows::Win32::{
                    Media::Audio::{
                        eMultimedia, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
                        MMDeviceEnumerator,
                    },
                    System::Com::{
                        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
                    },
                };

                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let all_devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|_| ())?;
                let default_device = all_devices
                    .GetDefaultAudioEndpoint(eRender, eMultimedia)
                    .map_err(|_| ())?;
                let volume_interface = default_device
                    .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                    .map_err(|_| ())?;

                if volume_interface
                    .GetMute()
                    .map(|b| b.as_bool())
                    .unwrap_or(false)
                {
                    return Ok(None);
                }

                volume_interface
                    .SetMute(true, std::ptr::null())
                    .map_err(|_| ())?;
                Ok(Some(MuteToken::Generic))
            }
        }

        #[cfg(target_os = "linux")]
        {
            if linux_set_mute(true) {
                Ok(Some(MuteToken::Generic))
            } else {
                Err(())
            }
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            Err(())
        }
    }

    fn restore(&self, token: MuteToken) {
        #[cfg(target_os = "macos")]
        {
            macos_audio::restore(token);
        }

        #[cfg(target_os = "windows")]
        {
            let _ = token;
            unsafe {
                use windows::Win32::{
                    Media::Audio::{
                        eMultimedia, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
                        MMDeviceEnumerator,
                    },
                    System::Com::{
                        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
                    },
                };

                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let Ok(all_devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(
                    &MMDeviceEnumerator,
                    None,
                    CLSCTX_ALL,
                ) else {
                    return;
                };
                let Ok(default_device) = all_devices.GetDefaultAudioEndpoint(eRender, eMultimedia)
                else {
                    return;
                };
                let Ok(volume_interface) =
                    default_device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                else {
                    return;
                };
                let _ = volume_interface.SetMute(false, std::ptr::null());
            }
        }

        #[cfg(target_os = "linux")]
        {
            let _ = token;
            let _ = linux_set_mute(false);
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = token;
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_set_mute(mute: bool) -> bool {
    use std::process::Command;

    let mute_val = if mute { "1" } else { "0" };
    let amixer_state = if mute { "mute" } else { "unmute" };

    if Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SINK@", mute_val])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return true;
    }

    if Command::new("pactl")
        .args(["set-sink-mute", "@DEFAULT_SINK@", mute_val])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return true;
    }

    Command::new("amixer")
        .args(["set", "Master", amixer_state])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

const WHISPER_SAMPLE_RATE: usize = 16000;
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/* ──────────────────────────────────────────────────────────────── */

#[derive(Clone, Debug)]
pub enum RecordingState {
    Idle,
    Recording { binding_id: String },
    Stopping,
}

#[derive(Clone, Debug)]
pub enum MicrophoneMode {
    AlwaysOn,
    OnDemand,
}

/* ──────────────────────────────────────────────────────────────── */

enum DesiredMicrophone {
    Default,
    Selected(String),
    Clamshell(String),
}

struct MicrophoneResolution {
    device: Option<String>,
    from_cache: bool,
    unavailable_selected_microphone: Option<String>,
}

enum VadSlot {
    Unloaded,
    Idle(CaptureVad),
    Lent { frame_samples: usize },
}

struct OpenMicrophone {
    recorder: Recorder<RecorderSink>,
    failed: Arc<AtomicBool>,
    standby_active: AtomicBool,
}

impl OpenMicrophone {
    fn needs_reopen(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

/* ──────────────────────────────────────────────────────────────── */

pub(crate) fn create_detector(
    backend: VadBackend,
    app_handle: &tauri::AppHandle,
) -> Result<Box<dyn SpeechScorer>, anyhow::Error> {
    match backend {
        VadBackend::Silero => {
            let vad_path = app_handle
                .path()
                .resolve(
                    "resources/models/silero-vad-v6.2-F32.gguf",
                    tauri::path::BaseDirectory::Resource,
                )
                .map_err(|e| anyhow::anyhow!("Failed to resolve VAD path: {e}"))?;
            Ok(Box::new(
                SileroVad::new(vad_path, SILERO_VAD_THRESHOLD)
                    .map_err(|e| anyhow::anyhow!("Failed to create SileroVad: {e}"))?,
            ))
        }
        VadBackend::Earshot => Ok(Box::new(
            EarshotVad::new(EARSHOT_VAD_THRESHOLD)
                .map_err(|e| anyhow::anyhow!("Failed to create EarshotVad: {e}"))?,
        )),
    }
}

pub(crate) fn create_smoothed_detector(
    backend: VadBackend,
    app_handle: &tauri::AppHandle,
) -> Result<SmoothedVad, anyhow::Error> {
    let detector: Box<dyn VoiceActivityDetector> = create_detector(backend, app_handle)?;
    let frame_samples = detector.frame_samples();
    let prefill_frames = frames_for_duration_ms(VAD_PREFILL_MS, frame_samples);
    let offline_hangover_frames = frames_for_duration_ms(VAD_OFFLINE_HANGOVER_MS, frame_samples);
    let onset_frames = frames_for_duration_ms(VAD_ONSET_MS, frame_samples);

    Ok(SmoothedVad::new(
        detector,
        prefill_frames,
        offline_hangover_frames,
        onset_frames,
    ))
}

fn create_capture_vad(
    backend: VadBackend,
    app_handle: &tauri::AppHandle,
) -> Result<CaptureVad, anyhow::Error> {
    let smoothed_vad = create_smoothed_detector(backend, app_handle)?;
    let frame_samples = smoothed_vad.frame_samples();
    let offline_hangover_frames = frames_for_duration_ms(VAD_OFFLINE_HANGOVER_MS, frame_samples);
    let streaming_hangover_frames =
        frames_for_duration_ms(VAD_STREAMING_HANGOVER_MS, frame_samples);

    info!(
        "Initialized {:?} VAD backend ({} samples/frame)",
        backend, frame_samples
    );

    Ok(CaptureVad::new(
        Box::new(smoothed_vad),
        offline_hangover_frames,
        streaming_hangover_frames,
    ))
}

fn microphone_config(
    device: Option<String>,
    take_headset: bool,
    frames_per_chunk: usize,
) -> RecorderConfig {
    RecorderConfig {
        device,
        channels: Channels::MixToMono,
        frames_per_chunk: Some(frames_per_chunk),
        take_headset,
        ..RecorderConfig::speech()
    }
}

fn open_microphone(config: RecorderConfig) -> Result<OpenMicrophone, handy_recorder::Error> {
    let failed = Arc::new(AtomicBool::new(false));
    let recorder = Recorder::open_with_failure_handler(config, {
        let failed = Arc::clone(&failed);
        move |_| failed.store(true, Ordering::Release)
    })?;
    Ok(OpenMicrophone {
        recorder,
        failed,
        standby_active: AtomicBool::new(false),
    })
}

fn take_standby_preroll(microphone: &OpenMicrophone) -> Result<Option<Vec<f32>>, ()> {
    if !microphone.standby_active.swap(false, Ordering::AcqRel) {
        return Ok(None);
    }
    match microphone.recorder.stop() {
        Ok(stopped) => match stopped.end_reason {
            EndReason::StopCalled => match stopped.sink {
                RecorderSink::Standby(pre_roll_sink) => {
                    let samples = pre_roll_sink.into_samples();
                    debug!("Captured {} standby pre-roll samples", samples.len());
                    Ok(Some(samples))
                }
                RecorderSink::Capture(_) => {
                    warn!("Expected Standby sink while taking pre-roll, found Capture sink");
                    Ok(None)
                }
            },
            EndReason::RecorderFailed(error) => {
                warn!("AlwaysOn standby pre-roll stream failed: {error}");
                microphone.failed.store(true, Ordering::Release);
                Err(())
            }
            EndReason::SinkPanicked(message) => {
                error!("AlwaysOn standby pre-roll sink panicked: {message}");
                Ok(None)
            }
        },
        Err(error) => {
            warn!("Failed to stop AlwaysOn standby pre-roll: {error}");
            if error.kind() != ErrorKind::NotRecording {
                microphone.failed.store(true, Ordering::Release);
                Err(())
            } else {
                Ok(None)
            }
        }
    }
}

/* ──────────────────────────────────────────────────────────────── */

#[derive(Clone)]
pub struct AudioRecordingManager {
    state: Arc<Mutex<RecordingState>>,
    mode: Arc<Mutex<MicrophoneMode>>,
    app_handle: tauri::AppHandle,

    recorder: Arc<Mutex<Option<OpenMicrophone>>>,
    vad: Arc<Mutex<VadSlot>>,
    on_levels: LevelCallback,
    on_audio: AudioFrameCallback,
    is_open: Arc<Mutex<bool>>,
    recording_active: Arc<AtomicBool>,
    is_recording: Arc<Mutex<bool>>,
    mute_state: Arc<Mutex<MuteStateMachine>>,
    current_transcription_id: Arc<AtomicU64>,
    speech_frame_tx: Arc<Mutex<Option<mpsc::Sender<Vec<f32>>>>>,
    online_transcription_rx: Arc<Mutex<Option<mpsc::Receiver<anyhow::Result<String>>>>>,
    auto_enhance_enabled: Arc<AtomicBool>,
    airpods_mode_enabled: Arc<AtomicBool>,
    close_generation: Arc<AtomicU64>,
    cached_device: Arc<Mutex<Option<(String, String)>>>,
    last_input_silent: Arc<AtomicBool>,
    sleep_guard: Arc<Mutex<Option<IdleSleepGuard>>>,
}

impl AudioRecordingManager {
    pub fn new(
        app: &tauri::AppHandle,
        stream_router: Arc<crate::managers::transcription::StreamRouter>,
    ) -> Result<Self, anyhow::Error> {
        let settings = get_settings(app);
        let mode = if settings.always_on_microphone {
            MicrophoneMode::AlwaysOn
        } else {
            MicrophoneMode::OnDemand
        };

        let speech_frame_tx: Arc<Mutex<Option<mpsc::Sender<Vec<f32>>>>> =
            Arc::new(Mutex::new(None));
        let on_levels: LevelCallback = {
            let app_handle = app.clone();
            Arc::new(move |levels| utils::emit_levels(&app_handle, &levels))
        };
        let on_audio: AudioFrameCallback = {
            let speech_frame_tx = Arc::clone(&speech_frame_tx);
            Arc::new(move |frame| {
                stream_router.feed(frame);
                if let Ok(guard) = speech_frame_tx.lock() {
                    if let Some(tx) = guard.as_ref() {
                        let _ = tx.send(frame.to_vec());
                    }
                }
            })
        };

        let manager = Self {
            state: Arc::new(Mutex::new(RecordingState::Idle)),
            mode: Arc::new(Mutex::new(mode.clone())),
            app_handle: app.clone(),

            recorder: Arc::new(Mutex::new(None)),
            vad: Arc::new(Mutex::new(VadSlot::Unloaded)),
            on_levels,
            on_audio,
            is_open: Arc::new(Mutex::new(false)),
            recording_active: Arc::new(AtomicBool::new(false)),
            is_recording: Arc::new(Mutex::new(false)),
            mute_state: Arc::new(Mutex::new(MuteStateMachine::default())),
            current_transcription_id: Arc::new(AtomicU64::new(0)),
            speech_frame_tx,
            online_transcription_rx: Arc::new(Mutex::new(None)),
            auto_enhance_enabled: Arc::new(AtomicBool::new(settings.audio_input_auto_enhance)),
            airpods_mode_enabled: Arc::new(AtomicBool::new(settings.airpods_mode)),
            close_generation: Arc::new(AtomicU64::new(0)),
            cached_device: Arc::new(Mutex::new(None)),
            last_input_silent: Arc::new(AtomicBool::new(false)),
            sleep_guard: Arc::new(Mutex::new(None)),
        };

        if matches!(mode, MicrophoneMode::AlwaysOn) {
            manager.start_microphone_stream()?;
        }

        Ok(manager)
    }

    pub fn set_speech_frame_sender(&self, tx: Option<mpsc::Sender<Vec<f32>>>) {
        *self.speech_frame_tx.lock().unwrap() = tx;
    }

    pub fn set_online_transcription_receiver(
        &self,
        rx: Option<mpsc::Receiver<anyhow::Result<String>>>,
    ) {
        *self.online_transcription_rx.lock().unwrap() = rx;
    }

    #[allow(dead_code)]
    pub fn take_online_transcription_receiver(
        &self,
    ) -> Option<mpsc::Receiver<anyhow::Result<String>>> {
        self.online_transcription_rx.lock().unwrap().take()
    }

    pub fn set_auto_enhance_enabled(&self, enabled: bool) {
        self.auto_enhance_enabled.store(enabled, Ordering::Relaxed);
        info!("Audio auto-enhance set to: {}", enabled);
    }

    pub fn update_airpods_mode(&self, enabled: bool) -> Result<(), anyhow::Error> {
        let state = self.state.lock().unwrap();
        if !matches!(*state, RecordingState::Idle) {
            return Err(anyhow::anyhow!(
                "Cannot change AirPods mode while recording"
            ));
        }
        let previous = self.airpods_mode_enabled.swap(enabled, Ordering::AcqRel);
        if previous == enabled {
            return Ok(());
        }
        let was_open = *self.is_open.lock().unwrap();
        if was_open {
            self.close_generation.fetch_add(1, Ordering::SeqCst);
            self.stop_microphone_stream();
            if let Err(err) = self.start_microphone_stream() {
                self.airpods_mode_enabled.store(previous, Ordering::Release);
                return Err(err);
            }
        }
        info!("AirPods mode set to: {}", enabled);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn last_input_silent(&self) -> bool {
        self.last_input_silent.load(Ordering::Acquire)
    }

    fn set_state(&self, guard: &mut RecordingState, new_state: RecordingState) {
        *guard = new_state;
        self.recording_active.store(
            matches!(
                *guard,
                RecordingState::Recording { .. } | RecordingState::Stopping
            ),
            Ordering::SeqCst,
        );
    }

    fn invalidate_device_cache(&self) {
        *self.cached_device.lock().unwrap() = None;
    }

    fn vad_frame_samples(&self) -> Result<usize, anyhow::Error> {
        self.preload_vad()?;
        match &*self.vad.lock().unwrap() {
            VadSlot::Idle(vad) => Ok(vad.frame_samples()),
            VadSlot::Lent { frame_samples } => Ok(*frame_samples),
            VadSlot::Unloaded => Err(anyhow::anyhow!("VAD did not load")),
        }
    }

    fn take_vad(&self) -> Result<CaptureVad, anyhow::Error> {
        self.preload_vad()?;
        let mut slot = self.vad.lock().unwrap();
        match std::mem::replace(&mut *slot, VadSlot::Unloaded) {
            VadSlot::Idle(vad) => {
                *slot = VadSlot::Lent {
                    frame_samples: vad.frame_samples(),
                };
                Ok(vad)
            }
            other => {
                *slot = other;
                Err(anyhow::anyhow!("VAD is already in use"))
            }
        }
    }

    fn return_vad(&self, vad: CaptureVad) {
        *self.vad.lock().unwrap() = VadSlot::Idle(vad);
    }

    fn desired_microphone(&self, settings: &AppSettings) -> DesiredMicrophone {
        if let Some(clamshell_microphone) = &settings.clamshell_microphone {
            let is_clamshell = clamshell::is_clamshell().unwrap_or(false);
            if is_clamshell {
                return DesiredMicrophone::Clamshell(clamshell_microphone.clone());
            }
        }
        match &settings.selected_microphone {
            Some(name) => DesiredMicrophone::Selected(name.clone()),
            None => DesiredMicrophone::Default,
        }
    }

    fn resolve_microphone_device(&self, settings: &AppSettings) -> MicrophoneResolution {
        let desired = self.desired_microphone(settings);
        let (device_name, selected_microphone) = match desired {
            DesiredMicrophone::Default => {
                debug!("device resolve: no mic configured -> system default");
                return MicrophoneResolution {
                    device: None,
                    from_cache: false,
                    unavailable_selected_microphone: None,
                };
            }
            DesiredMicrophone::Selected(name) => (name.clone(), Some(name)),
            DesiredMicrophone::Clamshell(name) => (name, None),
        };

        if let Some((cached_name, id)) = self.cached_device.lock().unwrap().as_ref() {
            if *cached_name == device_name {
                debug!("device resolve: cache hit for '{}'", device_name);
                return MicrophoneResolution {
                    device: Some(id.clone()),
                    from_cache: true,
                    unavailable_selected_microphone: None,
                };
            }
        }

        let (device, enumeration_succeeded) = match handy_recorder::list_input_devices() {
            Ok(devices) => (
                devices
                    .into_iter()
                    .find(|d| d.name == device_name)
                    .map(|d| d.id),
                true,
            ),
            Err(e) => {
                debug!("Failed to list devices, using default: {}", e);
                (None, false)
            }
        };
        if let Some(id) = &device {
            *self.cached_device.lock().unwrap() = Some((device_name, id.clone()));
        }

        let unavailable_selected_microphone = if enumeration_succeeded && device.is_none() {
            selected_microphone
        } else {
            None
        };
        MicrophoneResolution {
            device,
            from_cache: false,
            unavailable_selected_microphone,
        }
    }

    fn persist_default_microphone_after_fallback(&self, unavailable_name: &str) {
        let mut settings = get_settings(&self.app_handle);
        if settings.selected_microphone.as_deref() != Some(unavailable_name) {
            return;
        }

        settings.selected_microphone = None;
        write_settings(&self.app_handle, settings);
        let _ = self.app_handle.emit(
            "settings-changed",
            serde_json::json!({
                "setting": "selected_microphone",
                "value": "Default"
            }),
        );
    }

    pub fn apply_mute(&self) {
        let settings = get_settings(&self.app_handle);
        let is_open = *self.is_open.lock().unwrap();
        let mut mute_state = self.mute_state.lock().unwrap();

        match mute_state.apply(
            settings.mute_while_recording,
            settings.mute_speakers_only,
            is_open,
            &PlatformMuteBackend,
        ) {
            MuteApplyOutcome::Muted => debug!("Mute applied"),
            MuteApplyOutcome::SkippedAlreadyMuted => {
                debug!("Skipping mute: default output is already muted");
            }
            MuteApplyOutcome::SkippedHeadphones => {
                debug!(
                    "Skipping mute: default output is headphones and mute_speakers_only is enabled"
                );
            }
            MuteApplyOutcome::SkippedDisabledOrClosed | MuteApplyOutcome::AlreadyActive => {}
            MuteApplyOutcome::Failed => {
                warn!("Failed to apply output mute; leaving mute state unchanged");
            }
        }
    }

    pub fn remove_mute(&self) {
        let mut mute_state = self.mute_state.lock().unwrap();
        if mute_state.remove(&PlatformMuteBackend) {
            debug!("Mute removed");
        }
    }

    fn should_use_standby_preroll(&self) -> bool {
        matches!(*self.mode.lock().unwrap(), MicrophoneMode::AlwaysOn)
            && !self.airpods_mode_enabled.load(Ordering::Acquire)
    }

    fn pre_roll_capacity(&self) -> usize {
        match self.vad_frame_samples() {
            Ok(frame_samples) => pre_roll_capacity_for_frame(frame_samples),
            Err(_) => DEFAULT_PRE_ROLL_SAMPLES,
        }
    }

    fn arm_standby_preroll(&self) {
        if !self.should_use_standby_preroll() || self.recording_active.load(Ordering::SeqCst) {
            return;
        }

        let capacity = self.pre_roll_capacity();
        let recorder_guard = self.recorder.lock().unwrap();
        if self.recording_active.load(Ordering::SeqCst) || *self.is_recording.lock().unwrap() {
            return;
        }
        let Some(microphone) = recorder_guard.as_ref() else {
            return;
        };
        if microphone.needs_reopen() || microphone.standby_active.load(Ordering::Acquire) {
            return;
        }

        match microphone
            .recorder
            .start(RecorderSink::Standby(PreRollSink::new(capacity)))
        {
            Ok(()) => {
                microphone.standby_active.store(true, Ordering::Release);
                debug!(
                    "Armed AlwaysOn pre-roll standby buffer ({} samples)",
                    capacity
                );
            }
            Err(err) => {
                if err.error.kind() != ErrorKind::AlreadyRecording
                    && err.error.kind() != ErrorKind::PermissionDenied
                {
                    microphone.failed.store(true, Ordering::Release);
                }
                warn!(
                    "Failed to arm AlwaysOn pre-roll standby buffer: {}",
                    err.error
                );
            }
        }
    }

    pub fn preload_vad(&self) -> Result<(), anyhow::Error> {
        let mut slot = self.vad.lock().unwrap();
        if !matches!(*slot, VadSlot::Unloaded) {
            return Ok(());
        }
        let settings = get_settings(&self.app_handle);
        let vad = create_capture_vad(settings.vad_backend, &self.app_handle)?;
        *slot = VadSlot::Idle(vad);
        Ok(())
    }

    pub fn start_microphone_stream(&self) -> Result<(), anyhow::Error> {
        self.start_microphone_stream_inner(true)
    }

    fn start_microphone_stream_inner(&self, arm_standby: bool) -> Result<(), anyhow::Error> {
        let mut open_flag = self.is_open.lock().unwrap();
        if *open_flag {
            let needs_reopen = self
                .recorder
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|rec| rec.needs_reopen());

            if !needs_reopen {
                trace!("Microphone stream already active");
                drop(open_flag);
                if arm_standby {
                    self.arm_standby_preroll();
                }
                return Ok(());
            }

            warn!("Microphone stream is no longer running (device disconnected?); reopening");
            if let Some(microphone) = self.recorder.lock().unwrap().take() {
                self.close_microphone(microphone);
            }
            if let Ok(mut state) = self.state.try_lock() {
                if matches!(*state, RecordingState::Recording { .. }) {
                    self.set_state(&mut state, RecordingState::Idle);
                }
            }
            *open_flag = false;
            self.invalidate_device_cache();
        }

        let start_time = Instant::now();

        self.remove_mute();

        let settings = get_settings(&self.app_handle);
        let mut resolution = self.resolve_microphone_device(&settings);
        let frames_per_chunk = self.vad_frame_samples()?;
        let take_headset = self.airpods_mode_enabled.load(Ordering::Acquire);

        let microphone = match open_microphone(microphone_config(
            resolution.device.clone(),
            take_headset,
            frames_per_chunk,
        )) {
            Err(first_err) if resolution.from_cache => {
                warn!("Recorder open failed ({first_err}); re-resolving device and retrying once");
                self.invalidate_device_cache();
                resolution = self.resolve_microphone_device(&settings);
                open_microphone(microphone_config(
                    resolution.device.clone(),
                    take_headset,
                    frames_per_chunk,
                ))
            }
            result => result,
        }
        .map_err(|err| {
            let msg = format!("{err}");
            let code = match err.kind() {
                ErrorKind::PermissionDenied => NoticeCode::MicPermissionDenied,
                ErrorKind::DeviceUnavailable => NoticeCode::NoMicrophone,
                _ if crate::audio_toolkit::is_no_input_device_error(&msg) => {
                    NoticeCode::NoMicrophone
                }
                _ => NoticeCode::RecordingFailed,
            };
            if code == NoticeCode::NoMicrophone {
                let _ = self.app_handle.emit(
                    "recording-error",
                    serde_json::json!({
                        "error_type": "no_input_device",
                        "detail": msg.clone(),
                    }),
                );
            }
            notices::raise(
                &self.app_handle,
                Notice::new(code, NoticeSource::Dictation).with_detail(msg),
            );
            anyhow::anyhow!("Failed to open recorder: {}", err)
        })?;

        *self.recorder.lock().unwrap() = Some(microphone);
        *open_flag = true;
        drop(open_flag);

        if let Some(unavailable_name) = resolution.unavailable_selected_microphone {
            self.persist_default_microphone_after_fallback(&unavailable_name);
        }

        if arm_standby {
            self.arm_standby_preroll();
        }

        info!(
            "Microphone stream initialized in {:?}",
            start_time.elapsed()
        );
        Ok(())
    }

    fn close_microphone(&self, microphone: OpenMicrophone) {
        let mut is_recording = self.is_recording.lock().unwrap();
        if *is_recording {
            let _ = self.collect_recording(&microphone);
            *is_recording = false;
            self.set_speech_frame_sender(None);
        }
        microphone.standby_active.store(false, Ordering::Release);
        if let Err(e) = microphone.recorder.close() {
            warn!("Closing the microphone failed: {e}");
        }
    }

    fn collect_recording(&self, microphone: &OpenMicrophone) -> Vec<f32> {
        match microphone.recorder.stop() {
            Ok(stopped) => {
                match &stopped.end_reason {
                    EndReason::StopCalled => {}
                    EndReason::RecorderFailed(error) => {
                        microphone.failed.store(true, Ordering::Release);
                        warn!(
                            "Recording cut short by a microphone failure; keeping the audio before it: {error}"
                        );
                    }
                    EndReason::SinkPanicked(message) => {
                        error!("Recording cut short; audio processing panicked: {message}");
                    }
                }
                if stopped.dropped_frames > 0 {
                    warn!(
                        "Recording completed after dropping {} microphone frames",
                        stopped.dropped_frames
                    );
                }
                match stopped.sink {
                    RecorderSink::Capture(capture_sink) => {
                        let captured = capture_sink.finish();
                        self.return_vad(captured.vad);
                        self.last_input_silent
                            .store(captured.input_silent, Ordering::Release);
                        captured.samples
                    }
                    RecorderSink::Standby(_) => {
                        warn!("Expected CaptureSink during collect_recording, found Standby sink");
                        self.last_input_silent.store(false, Ordering::Release);
                        Vec::new()
                    }
                }
            }
            Err(e) => {
                error!("Failed to stop recording: {e}");
                self.last_input_silent.store(false, Ordering::Release);
                if e.kind() != ErrorKind::NotRecording {
                    microphone.failed.store(true, Ordering::Release);
                }
                *self.vad.lock().unwrap() = VadSlot::Unloaded;
                Vec::new()
            }
        }
    }

    fn schedule_lazy_close(&self) {
        let gen = self.close_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let close_gen = self.close_generation.clone();
        let manager = self.clone();

        std::thread::spawn(move || {
            std::thread::sleep(STREAM_IDLE_TIMEOUT);
            if close_gen.load(Ordering::SeqCst) != gen {
                return;
            }
            if manager.recording_active.load(Ordering::SeqCst) {
                return;
            }
            manager.stop_microphone_stream();
            info!(
                "Closed idle microphone stream after {:?}",
                STREAM_IDLE_TIMEOUT
            );
        });
    }

    pub fn stop_microphone_stream(&self) {
        let mut open_flag = self.is_open.lock().unwrap();
        if !*open_flag {
            return;
        }

        self.remove_mute();

        let microphone = self.recorder.lock().unwrap().take();
        if let Some(microphone) = microphone {
            self.close_microphone(microphone);
        }

        *open_flag = false;
        debug!("Microphone stream stopped");
    }

    pub fn update_mode(&self, new_mode: MicrophoneMode) -> Result<(), anyhow::Error> {
        let cur_mode = self.mode.lock().unwrap().clone();

        match (cur_mode, &new_mode) {
            (MicrophoneMode::AlwaysOn, MicrophoneMode::OnDemand) => {
                if matches!(*self.state.lock().unwrap(), RecordingState::Idle) {
                    self.close_generation.fetch_add(1, Ordering::SeqCst);
                    self.stop_microphone_stream();
                }
            }
            (MicrophoneMode::OnDemand, MicrophoneMode::AlwaysOn) => {
                self.close_generation.fetch_add(1, Ordering::SeqCst);
                self.start_microphone_stream_inner(false)?;
            }
            _ => {}
        }

        *self.mode.lock().unwrap() = new_mode.clone();

        if matches!(new_mode, MicrophoneMode::AlwaysOn)
            && matches!(*self.state.lock().unwrap(), RecordingState::Idle)
        {
            self.arm_standby_preroll();
        }
        Ok(())
    }

    pub fn try_start_recording(
        &self,
        binding_id: &str,
        skip_frames: usize,
        vad_policy: VadPolicy,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        if !matches!(*state, RecordingState::Idle) {
            return false;
        }

        self.close_generation.fetch_add(1, Ordering::SeqCst);

        let mut reopened = false;
        loop {
            if let Err(e) = self.start_microphone_stream_inner(false) {
                error!("Failed to open microphone stream: {e}");
                return false;
            }

            let vad = match self.take_vad() {
                Ok(vad) => vad,
                Err(e) => {
                    error!("Failed to acquire VAD for recording: {e}");
                    return false;
                }
            };

            let recorder_guard = self.recorder.lock().unwrap();
            let Some(microphone) = recorder_guard.as_ref() else {
                drop(recorder_guard);
                self.return_vad(vad);
                error!("Recorder not available");
                return false;
            };

            let pre_roll = match take_standby_preroll(microphone) {
                Ok(samples) => samples.unwrap_or_default(),
                Err(()) => {
                    drop(recorder_guard);
                    self.return_vad(vad);
                    if !reopened {
                        warn!("Standby pre-roll stream failed before start; reopening once");
                        reopened = true;
                        continue;
                    }
                    error!("Failed to recover microphone stream from standby pre-roll");
                    notices::raise(
                        &self.app_handle,
                        Notice::new(NoticeCode::RecordingFailed, NoticeSource::Dictation),
                    );
                    return false;
                }
            };

            let (ready_tx, _ready_rx) = mpsc::channel();
            let sink = CaptureSink::new(
                vad,
                vad_policy,
                Arc::clone(&self.on_levels),
                Arc::clone(&self.on_audio),
                ready_tx,
            )
            .with_auto_enhance_flag(Arc::clone(&self.auto_enhance_enabled))
            .with_skip_frames(skip_frames)
            .with_pre_roll(pre_roll);

            match microphone.recorder.start(RecorderSink::Capture(sink)) {
                Ok(()) => {
                    *self.is_recording.lock().unwrap() = true;
                    drop(recorder_guard);
                    *self.sleep_guard.lock().unwrap() = IdleSleepGuard::acquire();
                    self.set_state(
                        &mut state,
                        RecordingState::Recording {
                            binding_id: binding_id.to_string(),
                        },
                    );
                    debug!("Recording started for binding {binding_id}");
                    return true;
                }
                Err(err) => {
                    microphone.failed.store(true, Ordering::Release);
                    drop(recorder_guard);
                    if let RecorderSink::Capture(sink) = err.sink {
                        self.return_vad(sink.into_vad());
                    }
                    if !reopened && err.error.kind() != ErrorKind::PermissionDenied {
                        warn!(
                            "Microphone stream failed before start ({}); reopening once",
                            err.error
                        );
                        reopened = true;
                        continue;
                    }
                    error!("Failed to start recorder: {}", err.error);
                    let code = match err.error.kind() {
                        ErrorKind::PermissionDenied => NoticeCode::MicPermissionDenied,
                        ErrorKind::DeviceUnavailable => NoticeCode::NoMicrophone,
                        _ => NoticeCode::RecordingFailed,
                    };
                    notices::raise(
                        &self.app_handle,
                        Notice::new(code, NoticeSource::Dictation)
                            .with_detail(err.error.to_string()),
                    );
                    return false;
                }
            }
        }
    }

    pub fn update_selected_device(&self) -> Result<(), anyhow::Error> {
        self.close_generation.fetch_add(1, Ordering::SeqCst);
        self.invalidate_device_cache();
        if *self.is_open.lock().unwrap() {
            self.stop_microphone_stream();
            self.start_microphone_stream()?;
        }
        Ok(())
    }

    pub fn update_vad_backend(&self, backend: VadBackend) -> Result<(), anyhow::Error> {
        let state = self.state.lock().unwrap();
        if !matches!(*state, RecordingState::Idle) {
            return Err(anyhow::anyhow!(
                "Cannot change the VAD backend while recording"
            ));
        }

        let new_vad = create_capture_vad(backend, &self.app_handle)?;
        let previous_vad =
            std::mem::replace(&mut *self.vad.lock().unwrap(), VadSlot::Idle(new_vad));

        let was_open = *self.is_open.lock().unwrap();
        self.close_generation.fetch_add(1, Ordering::SeqCst);
        if was_open {
            self.stop_microphone_stream();
            if let Err(change_error) = self.start_microphone_stream() {
                *self.vad.lock().unwrap() = previous_vad;
                if let Err(rollback_error) = self.start_microphone_stream() {
                    error!(
                        "Failed to restore microphone stream after VAD backend change failed: {rollback_error}"
                    );
                }
                return Err(anyhow::anyhow!(
                    "Failed to reopen microphone with {:?} VAD: {change_error}",
                    backend
                ));
            }
        }

        info!("VAD backend changed to {:?}", backend);
        drop(state);
        Ok(())
    }

    pub fn stop_recording(&self, binding_id: &str) -> Option<Vec<f32>> {
        let mut state = self.state.lock().unwrap();

        match *state {
            RecordingState::Recording {
                binding_id: ref active,
            } if active == binding_id => {
                self.set_state(&mut state, RecordingState::Stopping);
                drop(state);

                let settings = get_settings(&self.app_handle);
                if settings.extra_recording_buffer_ms > 0 {
                    debug!(
                        "Extra recording buffer: sleeping {}ms before stopping",
                        settings.extra_recording_buffer_ms
                    );
                    std::thread::sleep(Duration::from_millis(settings.extra_recording_buffer_ms));
                }

                let samples = match self.recorder.lock().unwrap().as_ref() {
                    Some(microphone) => self.collect_recording(microphone),
                    None => {
                        error!("Recorder not available");
                        self.last_input_silent.store(false, Ordering::Release);
                        Vec::new()
                    }
                };

                *self.is_recording.lock().unwrap() = false;
                *self.sleep_guard.lock().unwrap() = None;
                let mut state = self.state.lock().unwrap();
                self.set_state(&mut state, RecordingState::Idle);
                drop(state);
                self.set_speech_frame_sender(None);

                if matches!(*self.mode.lock().unwrap(), MicrophoneMode::OnDemand) {
                    if get_settings(&self.app_handle).lazy_stream_close {
                        self.schedule_lazy_close();
                    } else {
                        self.stop_microphone_stream();
                    }
                } else {
                    self.arm_standby_preroll();
                }

                let s_len = samples.len();
                if s_len < WHISPER_SAMPLE_RATE && s_len > 0 {
                    let mut padded = samples;
                    padded.resize(WHISPER_SAMPLE_RATE * 5 / 4, 0.0);
                    Some(padded)
                } else {
                    Some(samples)
                }
            }
            _ => None,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording_active.load(Ordering::SeqCst)
    }

    pub fn cancel_recording(&self) {
        let mut state = self.state.lock().unwrap();

        if let RecordingState::Recording { .. } = *state {
            self.set_state(&mut state, RecordingState::Stopping);
            drop(state);

            if let Some(microphone) = self.recorder.lock().unwrap().as_ref() {
                let _ = self.collect_recording(microphone);
            }

            *self.is_recording.lock().unwrap() = false;
            *self.sleep_guard.lock().unwrap() = None;
            let mut state = self.state.lock().unwrap();
            self.set_state(&mut state, RecordingState::Idle);
            drop(state);
            self.set_speech_frame_sender(None);
            self.set_online_transcription_receiver(None);

            if matches!(*self.mode.lock().unwrap(), MicrophoneMode::OnDemand) {
                if get_settings(&self.app_handle).lazy_stream_close {
                    self.schedule_lazy_close();
                } else {
                    self.stop_microphone_stream();
                }
            } else {
                self.arm_standby_preroll();
            }
        }
    }

    pub fn get_current_transcription_id(&self) -> u64 {
        self.current_transcription_id.load(Ordering::Relaxed)
    }

    pub fn increment_transcription_id(&self) -> u64 {
        self.current_transcription_id
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeMuteBackend {
        headphones: bool,
        /// Current channel mute states: `(element, is_muted)`.
        initially_muted: bool,
        fail_capture: bool,
        token_to_return: MuteToken,
        capture_calls: RefCell<usize>,
        restored_tokens: RefCell<Vec<MuteToken>>,
    }

    impl FakeMuteBackend {
        fn new(initially_muted: bool, headphones: bool) -> Self {
            Self {
                headphones,
                initially_muted,
                fail_capture: false,
                token_to_return: MuteToken::Generic,
                capture_calls: RefCell::new(0),
                restored_tokens: RefCell::new(Vec::new()),
            }
        }
    }

    impl MuteBackend for FakeMuteBackend {
        fn is_default_output_headphones(&self) -> bool {
            self.headphones
        }

        fn capture_and_mute(&self) -> Result<Option<MuteToken>, ()> {
            *self.capture_calls.borrow_mut() += 1;
            if self.fail_capture {
                return Err(());
            }
            if self.initially_muted {
                Ok(None)
            } else {
                Ok(Some(self.token_to_return.clone()))
            }
        }

        fn restore(&self, token: MuteToken) {
            self.restored_tokens.borrow_mut().push(token);
        }
    }

    #[test]
    fn microphone_config_maps_settings() {
        let all = microphone_config(None, true, 512);
        assert_eq!(all.channels, Channels::MixToMono);
        assert_eq!(all.sample_rate, Some(16_000));
        assert_eq!(all.frames_per_chunk, Some(512));
        assert!(all.take_headset);
    }

    #[test]
    fn mute_state_machine_mutes_and_restores_when_originally_unmuted() {
        let mut sm = MuteStateMachine::default();
        let backend = FakeMuteBackend::new(false, false);

        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::Muted
        );
        assert!(sm.is_muted_by_us());
        assert_eq!(*backend.capture_calls.borrow(), 1);

        // Idempotent re-apply does not re-query or overwrite saved state.
        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::AlreadyActive
        );
        assert_eq!(*backend.capture_calls.borrow(), 1);

        assert!(sm.remove(&backend));
        assert!(!sm.is_muted_by_us());
        assert_eq!(
            backend.restored_tokens.borrow().as_slice(),
            &[MuteToken::Generic]
        );

        // Second remove is a no-op.
        assert!(!sm.remove(&backend));
        assert_eq!(backend.restored_tokens.borrow().len(), 1);
    }

    #[test]
    fn mute_state_machine_preserves_existing_system_mute() {
        let mut sm = MuteStateMachine::default();
        let backend = FakeMuteBackend::new(true, false);

        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::SkippedAlreadyMuted
        );
        assert!(!sm.is_muted_by_us());
        assert_eq!(*backend.capture_calls.borrow(), 1);

        // Ending recording must NOT unmute a user who was already muted.
        assert!(!sm.remove(&backend));
        assert!(backend.restored_tokens.borrow().is_empty());
    }

    #[test]
    fn mute_state_machine_respects_mute_speakers_only_for_headphones() {
        let mut sm = MuteStateMachine::default();
        let backend = FakeMuteBackend::new(false, true);

        // mute_speakers_only = true -> skip headphones without muting
        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::SkippedHeadphones
        );
        assert!(!sm.is_muted_by_us());
        assert_eq!(*backend.capture_calls.borrow(), 0);
        assert!(!sm.remove(&backend));

        // mute_speakers_only = false -> mute headphones and restore later
        assert_eq!(
            sm.apply(true, false, true, &backend),
            MuteApplyOutcome::Muted
        );
        assert!(sm.is_muted_by_us());
        assert_eq!(*backend.capture_calls.borrow(), 1);
        assert!(sm.remove(&backend));
        assert_eq!(backend.restored_tokens.borrow().len(), 1);
    }

    #[test]
    fn mute_state_machine_skips_when_disabled_or_stream_closed_or_backend_fails() {
        let mut sm = MuteStateMachine::default();
        let mut backend = FakeMuteBackend::new(false, false);

        assert_eq!(
            sm.apply(false, true, true, &backend),
            MuteApplyOutcome::SkippedDisabledOrClosed
        );
        assert_eq!(
            sm.apply(true, true, false, &backend),
            MuteApplyOutcome::SkippedDisabledOrClosed
        );
        assert_eq!(*backend.capture_calls.borrow(), 0);

        backend.fail_capture = true;
        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::Failed
        );
        assert!(!sm.is_muted_by_us());
        assert!(!sm.remove(&backend));
        assert!(backend.restored_tokens.borrow().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mute_state_machine_restores_exact_coreaudio_multichannel_token() {
        let mut sm = MuteStateMachine::default();
        let mut backend = FakeMuteBackend::new(false, false);
        let token = MuteToken::CoreAudio {
            device_id: 42,
            previous_values: vec![(1, 0), (2, 0)],
        };
        backend.token_to_return = token.clone();

        assert_eq!(
            sm.apply(true, true, true, &backend),
            MuteApplyOutcome::Muted
        );
        assert!(sm.remove(&backend));
        assert_eq!(backend.restored_tokens.borrow().as_slice(), &[token]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_coreaudio_readonly_query_does_not_panic() {
        // Strictly read-only query against host CoreAudio; never alters system mute state.
        if let Some(device_id) = macos_audio::default_output_device_id() {
            let _ = macos_audio::discover_mute_elements(device_id);
        }
        let _ = macos_audio::is_default_output_headphones();
    }
}
