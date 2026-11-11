use crate::audio_toolkit::{
    audio::{AudioFrameCallback, LevelCallback},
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

fn set_mute(mute: bool) {
    #[cfg(target_os = "windows")]
    {
        unsafe {
            use windows::Win32::{
                Media::Audio::{
                    eMultimedia, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
                    MMDeviceEnumerator,
                },
                System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
            };

            macro_rules! unwrap_or_return {
                ($expr:expr) => {
                    match $expr {
                        Ok(val) => val,
                        Err(_) => return,
                    }
                };
            }

            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let all_devices: IMMDeviceEnumerator =
                unwrap_or_return!(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL));
            let default_device =
                unwrap_or_return!(all_devices.GetDefaultAudioEndpoint(eRender, eMultimedia));
            let volume_interface = unwrap_or_return!(
                default_device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            );

            let _ = volume_interface.SetMute(mute, std::ptr::null());
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::process::Command;

        let mute_val = if mute { "1" } else { "0" };
        let amixer_state = if mute { "mute" } else { "unmute" };

        if Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", mute_val])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return;
        }

        if Command::new("pactl")
            .args(["set-sink-mute", "@DEFAULT_SINK@", mute_val])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return;
        }

        let _ = Command::new("amixer")
            .args(["set", "Master", amixer_state])
            .output();
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let script = format!(
            "set volume output muted {}",
            if mute { "true" } else { "false" }
        );
        let _ = Command::new("osascript").args(["-e", &script]).output();
    }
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
    recorder: Recorder<CaptureSink>,
    failed: Arc<AtomicBool>,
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
    Ok(OpenMicrophone { recorder, failed })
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
    did_mute: Arc<Mutex<bool>>,
    current_transcription_id: Arc<AtomicU64>,
    speech_frame_tx: Arc<Mutex<Option<mpsc::Sender<Vec<f32>>>>>,
    online_transcription_rx: Arc<Mutex<Option<mpsc::Receiver<anyhow::Result<String>>>>>,
    auto_enhance_enabled: Arc<AtomicBool>,
    airpods_mode_enabled: Arc<AtomicBool>,
    close_generation: Arc<AtomicU64>,
    cached_device: Arc<Mutex<Option<(String, String)>>>,
    last_input_silent: Arc<AtomicBool>,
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
            did_mute: Arc::new(Mutex::new(false)),
            current_transcription_id: Arc::new(AtomicU64::new(0)),
            speech_frame_tx,
            online_transcription_rx: Arc::new(Mutex::new(None)),
            auto_enhance_enabled: Arc::new(AtomicBool::new(settings.audio_input_auto_enhance)),
            airpods_mode_enabled: Arc::new(AtomicBool::new(settings.airpods_mode)),
            close_generation: Arc::new(AtomicU64::new(0)),
            cached_device: Arc::new(Mutex::new(None)),
            last_input_silent: Arc::new(AtomicBool::new(false)),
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
        let mut did_mute_guard = self.did_mute.lock().unwrap();

        if settings.mute_while_recording && *self.is_open.lock().unwrap() {
            set_mute(true);
            *did_mute_guard = true;
            debug!("Mute applied");
        }
    }

    pub fn remove_mute(&self) {
        let mut did_mute_guard = self.did_mute.lock().unwrap();
        if *did_mute_guard {
            set_mute(false);
            *did_mute_guard = false;
            debug!("Mute removed");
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

        {
            let mut did_mute_guard = self.did_mute.lock().unwrap();
            if *did_mute_guard {
                set_mute(false);
                *did_mute_guard = false;
            }
        }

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

        if let Some(unavailable_name) = resolution.unavailable_selected_microphone {
            self.persist_default_microphone_after_fallback(&unavailable_name);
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
                let captured = stopped.sink.finish();
                self.return_vad(captured.vad);
                self.last_input_silent
                    .store(captured.input_silent, Ordering::Release);
                captured.samples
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

        {
            let mut did_mute_guard = self.did_mute.lock().unwrap();
            if *did_mute_guard {
                set_mute(false);
            }
            *did_mute_guard = false;
        }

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
                self.start_microphone_stream()?;
            }
            _ => {}
        }

        *self.mode.lock().unwrap() = new_mode;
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
            if let Err(e) = self.start_microphone_stream() {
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

            let (ready_tx, _ready_rx) = mpsc::channel();
            let sink = CaptureSink::new(
                vad,
                vad_policy,
                Arc::clone(&self.on_levels),
                Arc::clone(&self.on_audio),
                ready_tx,
            )
            .with_auto_enhance_flag(Arc::clone(&self.auto_enhance_enabled))
            .with_skip_frames(skip_frames);

            let recorder_guard = self.recorder.lock().unwrap();
            let Some(microphone) = recorder_guard.as_ref() else {
                drop(recorder_guard);
                self.return_vad(sink.into_vad());
                error!("Recorder not available");
                return false;
            };

            match microphone.recorder.start(sink) {
                Ok(()) => {
                    drop(recorder_guard);
                    *self.is_recording.lock().unwrap() = true;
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
                    self.return_vad(err.sink.into_vad());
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

    #[test]
    fn microphone_config_maps_settings() {
        let all = microphone_config(None, true, 512);
        assert_eq!(all.channels, Channels::MixToMono);
        assert_eq!(all.sample_rate, Some(16_000));
        assert_eq!(all.frames_per_chunk, Some(512));
        assert!(all.take_headset);
    }
}
