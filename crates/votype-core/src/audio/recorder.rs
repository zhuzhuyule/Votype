//! Live cross-platform microphone recorder built on `cpal`.
//! - Owns the non-`Send` `cpal::Stream` on a dedicated audio control thread.
//! - Supports optional 250ms standby `PrerollRingBuffer` so the first syllable
//!   is never swallowed when pressing the hotkey.
//! - Supports preferred input device selection, live 16 kHz PCM chunk streaming (for Apple Speech),
//!   real-time RMS waveform levels, and VAD-driven silence auto-stop.

pub use crate::audio::capture::{is_all_zero_silence, ALL_ZERO_SILENCE_EPSILON};
use crate::audio::capture::{mix_to_mono, resample_linear};
use crate::audio::preroll::{PrerollRingBuffer, DEFAULT_PREROLL_MS};
use crate::audio::vad::EnergyVad;
use crate::audio::SAMPLE_RATE_HZ;
use crate::error::{CoreError, CoreResult};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_TAIL_VOICE_PAD_MS: u64 = 200;
const TAIL_PAD_POLL_SLICE: Duration = Duration::from_millis(15);
const TAIL_INITIAL_NOISE_FLOOR_CAP: f32 = 0.005;

pub type LevelCallback = Arc<dyn Fn(f32) + Send + Sync>;
pub type PcmChunkCallback = Arc<dyn Fn(&[f32]) + Send + Sync>;
pub type SilenceAutoStopCallback = Arc<dyn Fn() + Send + Sync>;

/// Configuration for the dynamic tail-voice capture pad applied when stopping a recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TailPadConfig {
    /// Maximum time to extend capture after `stop()` if voice was recently active.
    /// Set to `Duration::ZERO` to disable tail padding (e.g. on user cancel).
    pub max_pad: Duration,
    /// Minimum RMS threshold required to classify an audio block as voiced.
    pub min_voice_rms: f32,
    /// Multiplier over the adaptive noise floor used as the dynamic voice gate.
    pub noise_floor_multiplier: f32,
}

impl Default for TailPadConfig {
    fn default() -> Self {
        Self {
            max_pad: Duration::from_millis(DEFAULT_TAIL_VOICE_PAD_MS),
            min_voice_rms: 0.00045,
            noise_floor_multiplier: 2.5,
        }
    }
}

impl TailPadConfig {
    pub fn with_max_pad_ms(max_pad_ms: u64) -> Self {
        Self {
            max_pad: Duration::from_millis(max_pad_ms),
            ..Default::default()
        }
    }

    pub fn disabled() -> Self {
        Self {
            max_pad: Duration::ZERO,
            ..Default::default()
        }
    }
}

/// Computes how long capture should be extended at `now` given the most recent voiced
/// audio block timestamp `last_voice_at` and configured `max_pad`.
///
/// - Returns `Duration::ZERO` when `max_pad` is zero, no voice was detected (`None`),
///   or the user has already paused for at least `max_pad`.
/// - Otherwise returns `max_pad - (now - last_voice_at)`, bounded within `(0, max_pad]`.
pub fn compute_tail_pad_delay(
    last_voice_at: Option<Instant>,
    now: Instant,
    max_pad: Duration,
) -> Duration {
    if max_pad.is_zero() {
        return Duration::ZERO;
    }
    let Some(last_voice) = last_voice_at else {
        return Duration::ZERO;
    };
    let elapsed = now.saturating_duration_since(last_voice);
    max_pad.saturating_sub(elapsed)
}

/// Tracks the most recent timestamp (`last_voice_at`) when an incoming audio block
/// exceeded the adaptive noise floor, independently of silence auto-stop settings.
#[derive(Debug, Clone)]
pub struct TailVoiceTracker {
    noise_floor: f32,
    min_voice_rms: f32,
    noise_floor_multiplier: f32,
    initialized: bool,
    last_voice_at: Option<Instant>,
}

impl TailVoiceTracker {
    pub fn new(config: TailPadConfig) -> Self {
        Self {
            noise_floor: 0.0002,
            min_voice_rms: config.min_voice_rms.max(1e-6),
            noise_floor_multiplier: config.noise_floor_multiplier.max(1.0),
            initialized: false,
            last_voice_at: None,
        }
    }

    pub fn record_block(&mut self, samples: &[f32], now: Instant) -> bool {
        let rms = EnergyVad::frame_rms(samples);
        self.record_rms(rms, now)
    }

    pub fn record_rms(&mut self, rms: f32, now: Instant) -> bool {
        if !rms.is_finite() {
            return false;
        }
        if !self.initialized {
            self.noise_floor = rms.min(TAIL_INITIAL_NOISE_FLOOR_CAP);
            self.initialized = true;
            let voice_gate =
                (self.noise_floor * self.noise_floor_multiplier).max(self.min_voice_rms);
            if rms >= voice_gate {
                self.last_voice_at = Some(now);
                return true;
            }
            return false;
        }
        let voice_gate = (self.noise_floor * self.noise_floor_multiplier).max(self.min_voice_rms);
        if rms >= voice_gate {
            self.last_voice_at = Some(now);
            true
        } else {
            self.noise_floor = self.noise_floor * 0.90 + rms * 0.10;
            false
        }
    }

    pub fn last_voice_at(&self) -> Option<Instant> {
        self.last_voice_at
    }

    pub fn noise_floor(&self) -> f32 {
        self.noise_floor
    }

    pub fn remaining_pad_at(&self, now: Instant, max_pad: Duration) -> Duration {
        compute_tail_pad_delay(self.last_voice_at, now, max_pad)
    }
}

#[derive(Debug, Clone)]
pub struct RecordingResult {
    pub samples_16k: Vec<f32>,
    pub duration_ms: u64,
    pub sample_rate: u32,
    /// `true` when non-empty PCM frames were captured but every sample is `<= 1e-7`,
    /// indicating macOS microphone permission denial or a hard-muted silent input.
    pub all_zero_audio: bool,
    /// Actual dynamic tail-voice pad duration (in milliseconds) waited on `stop()`.
    pub tail_pad_ms: u64,
}

#[derive(Clone, Default)]
pub struct StartCaptureOptions {
    pub device_name: Option<String>,
    pub on_level: Option<LevelCallback>,
    pub on_pcm_16k: Option<PcmChunkCallback>,
    pub auto_stop_silence_ms: u32,
    pub on_silence_stop: Option<SilenceAutoStopCallback>,
}

enum AudioCmd {
    ArmPreroll {
        device_name: Option<String>,
        reply: Sender<CoreResult<()>>,
    },
    DisarmPreroll,
    Start {
        options: StartCaptureOptions,
        reply: Sender<CoreResult<()>>,
    },
    Snapshot {
        reply: Sender<CoreResult<Vec<f32>>>,
    },
    Stop {
        tail_pad: Duration,
        reply: Sender<CoreResult<RecordingResult>>,
    },
    Shutdown,
}

/// Lists human-readable names of all available microphone input devices.
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for dev in devices {
        if let Ok(desc) = dev.description() {
            let name = desc.name().to_string();
            if !name.trim().is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Thread-safe handle to a dedicated `cpal` microphone capture thread.
pub struct LiveMicrophoneRecorder {
    tx: Sender<AudioCmd>,
    handle: Option<JoinHandle<()>>,
}

impl LiveMicrophoneRecorder {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCmd>();
        let handle = thread::Builder::new()
            .name("votype-audio-capture".into())
            .spawn(move || {
                let mut active: Option<ActiveStream> = None;
                let mut standby: Option<StandbyPrerollStream> = None;

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        AudioCmd::ArmPreroll { device_name, reply } => {
                            if active.is_some() {
                                let _ = reply.send(Ok(()));
                                continue;
                            }
                            if let Some(ref sb) = standby {
                                if sb.device_name == device_name {
                                    let _ = reply.send(Ok(()));
                                    continue;
                                }
                            }
                            drop(standby.take());
                            match start_standby_preroll(device_name) {
                                Ok(sb) => {
                                    standby = Some(sb);
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err));
                                }
                            }
                        }
                        AudioCmd::DisarmPreroll => {
                            drop(standby.take());
                        }
                        AudioCmd::Start { options, reply } => {
                            drop(active.take());
                            // Drain 250ms preroll ring chronologically if standby was armed!
                            let preroll_16k =
                                standby.take().map(|sb| sb.drain_16k()).unwrap_or_default();

                            match start_input_capture(options, preroll_16k) {
                                Ok(s) => {
                                    active = Some(s);
                                    let _ = reply.send(Ok(()));
                                }
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                }
                            }
                        }
                        AudioCmd::Snapshot { reply } => {
                            let res = match active.as_ref() {
                                Some(s) => Ok(s.snapshot_16k()),
                                None => Ok(Vec::new()),
                            };
                            let _ = reply.send(res);
                        }
                        AudioCmd::Stop { tail_pad, reply } => {
                            let res = match active.take() {
                                Some(s) => Ok(s.finish(tail_pad)),
                                None => Ok(RecordingResult {
                                    samples_16k: Vec::new(),
                                    duration_ms: 0,
                                    sample_rate: SAMPLE_RATE_HZ,
                                    all_zero_audio: false,
                                    tail_pad_ms: 0,
                                }),
                            };
                            let _ = reply.send(res);
                        }
                        AudioCmd::Shutdown => {
                            drop(active.take());
                            drop(standby.take());
                            break;
                        }
                    }
                }
            })
            .expect("failed to spawn votype-audio-capture thread");

        Self {
            tx,
            handle: Some(handle),
        }
    }

    pub fn arm_preroll(&self, device_name: Option<String>) -> CoreResult<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::ArmPreroll {
                device_name,
                reply: reply_tx,
            })
            .map_err(|_| CoreError::Audio("audio capture thread closed".into()))?;
        reply_rx
            .recv()
            .map_err(|_| CoreError::Audio("audio preroll reply dropped".into()))?
    }

    pub fn disarm_preroll(&self) {
        let _ = self.tx.send(AudioCmd::DisarmPreroll);
    }

    pub fn start(&self, on_level: Option<LevelCallback>) -> CoreResult<()> {
        self.start_with_options(StartCaptureOptions {
            on_level,
            ..Default::default()
        })
    }

    pub fn start_with_options(&self, options: StartCaptureOptions) -> CoreResult<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Start {
                options,
                reply: reply_tx,
            })
            .map_err(|_| CoreError::Audio("audio capture thread closed".into()))?;
        reply_rx
            .recv()
            .map_err(|_| CoreError::Audio("audio start reply dropped".into()))?
    }

    pub fn snapshot_16k(&self) -> CoreResult<Vec<f32>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Snapshot { reply: reply_tx })
            .map_err(|_| CoreError::Audio("audio capture thread closed".into()))?;
        reply_rx
            .recv()
            .map_err(|_| CoreError::Audio("audio snapshot reply dropped".into()))?
    }

    /// Stops recording using the default 200ms dynamic tail-voice pad so trailing
    /// syllables aren't clipped when the hotkey is released mid-speech.
    pub fn stop(&self) -> CoreResult<RecordingResult> {
        self.stop_with_tail_pad(Duration::from_millis(DEFAULT_TAIL_VOICE_PAD_MS))
    }

    /// Stops recording with an explicit dynamic tail-voice pad window (`Duration::ZERO` disables).
    pub fn stop_with_tail_pad(&self, max_tail_pad: Duration) -> CoreResult<RecordingResult> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Stop {
                tail_pad: max_tail_pad,
                reply: reply_tx,
            })
            .map_err(|_| CoreError::Audio("audio capture thread closed".into()))?;
        reply_rx
            .recv()
            .map_err(|_| CoreError::Audio("audio stop reply dropped".into()))?
    }

    /// Stops recording immediately with zero tail-voice pad delay (ideal for cancel paths).
    pub fn stop_immediate(&self) -> CoreResult<RecordingResult> {
        self.stop_with_tail_pad(Duration::ZERO)
    }
}

impl Drop for LiveMicrophoneRecorder {
    fn drop(&mut self) {
        let _ = self.tx.send(AudioCmd::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct StandbyPrerollStream {
    _stream: Stream,
    device_name: Option<String>,
    ring: Arc<Mutex<PrerollRingBuffer>>,
    src_rate: u32,
    channels: usize,
}

impl StandbyPrerollStream {
    fn drain_16k(self) -> Vec<f32> {
        drop(self._stream);
        let raw = self
            .ring
            .lock()
            .map(|mut g| g.drain_chronological())
            .unwrap_or_default();
        if raw.is_empty() {
            return Vec::new();
        }
        let mono = mix_to_mono(&raw, self.channels);
        resample_linear(&mono, self.src_rate, SAMPLE_RATE_HZ)
    }
}

struct ActiveStream {
    _stream: Stream,
    preroll_16k: Vec<f32>,
    captured: Arc<Mutex<Vec<f32>>>,
    voice_tracker: Arc<Mutex<TailVoiceTracker>>,
    src_rate: u32,
    channels: usize,
}

fn wait_for_tail_pad(
    max_tail_pad: Duration,
    mut get_last_voice: impl FnMut() -> Option<Instant>,
) -> Duration {
    if max_tail_pad.is_zero() {
        return Duration::ZERO;
    }
    let stop_started = Instant::now();
    let deadline = stop_started + max_tail_pad;
    let mut waited = false;
    loop {
        let now = Instant::now();
        let needed = compute_tail_pad_delay(get_last_voice(), now, max_tail_pad);
        let until_deadline = deadline.saturating_duration_since(now);
        let wait = needed.min(until_deadline);
        if wait.is_zero() {
            break;
        }
        waited = true;
        thread::sleep(wait.min(TAIL_PAD_POLL_SLICE));
    }
    if waited {
        stop_started.elapsed()
    } else {
        Duration::ZERO
    }
}

impl ActiveStream {
    fn snapshot_16k(&self) -> Vec<f32> {
        let raw = self.captured.lock().map(|g| g.clone()).unwrap_or_default();
        let mut out = self.preroll_16k.clone();
        if !raw.is_empty() {
            let mono = mix_to_mono(&raw, self.channels);
            let resampled = resample_linear(&mono, self.src_rate, SAMPLE_RATE_HZ);
            out.extend_from_slice(&resampled);
        }
        out
    }

    fn finish(self, max_tail_pad: Duration) -> RecordingResult {
        let applied_pad = wait_for_tail_pad(max_tail_pad, || {
            self.voice_tracker
                .lock()
                .ok()
                .and_then(|t| t.last_voice_at())
        });
        drop(self._stream);
        let raw = self
            .captured
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        let mut samples_16k = self.preroll_16k;
        if !raw.is_empty() {
            let mono = mix_to_mono(&raw, self.channels);
            let resampled = resample_linear(&mono, self.src_rate, SAMPLE_RATE_HZ);
            samples_16k.extend_from_slice(&resampled);
        }
        let all_zero_audio = is_all_zero_silence(&samples_16k);
        let duration_ms = ((samples_16k.len() as u64) * 1000) / (SAMPLE_RATE_HZ as u64);
        RecordingResult {
            samples_16k,
            duration_ms,
            sample_rate: SAMPLE_RATE_HZ,
            all_zero_audio,
            tail_pad_ms: applied_pad.as_millis() as u64,
        }
    }
}

fn select_input_device(preferred_name: Option<&str>) -> CoreResult<Device> {
    let host = cpal::default_host();
    if let Some(target) = preferred_name.filter(|s| !s.trim().is_empty()) {
        if let Ok(devices) = host.input_devices() {
            for dev in devices {
                if let Ok(desc) = dev.description() {
                    if desc.name() == target {
                        return Ok(dev);
                    }
                }
            }
        }
    }
    host.default_input_device()
        .ok_or_else(|| CoreError::Audio("未检测到可用麦克风输入设备".into()))
}

fn start_standby_preroll(device_name: Option<String>) -> CoreResult<StandbyPrerollStream> {
    let device = select_input_device(device_name.as_deref())?;
    let config = device
        .default_input_config()
        .map_err(|e| CoreError::Audio(format!("读取麦克风配置失败: {e}")))?;

    let src_rate = config.sample_rate();
    let channels = config.channels() as usize;
    let ring_cap = ((src_rate as usize) * channels * DEFAULT_PREROLL_MS / 1000).max(1600);
    let ring = Arc::new(Mutex::new(PrerollRingBuffer::with_capacity(ring_cap)));
    let ring_ref = Arc::clone(&ring);

    let err_fn = |err| {
        tracing::debug!("standby preroll stream warning: {err}");
    };

    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            config.into(),
            move |data: &[f32], _| {
                if let Ok(mut g) = ring_ref.lock() {
                    g.push_slice(data);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config.into(),
            move |data: &[i16], _| {
                let conv: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                if let Ok(mut g) = ring_ref.lock() {
                    g.push_slice(&conv);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            config.into(),
            move |data: &[i32], _| {
                let conv: Vec<f32> = data.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                if let Ok(mut g) = ring_ref.lock() {
                    g.push_slice(&conv);
                }
            },
            err_fn,
            None,
        ),
        other => {
            return Err(CoreError::Audio(format!(
                "不支持的麦克风采样格式: {other:?}"
            )));
        }
    }
    .map_err(|e| CoreError::Audio(format!("无法启动预缓冲监听流: {e}")))?;

    stream
        .play()
        .map_err(|e| CoreError::Audio(format!("激活预缓冲监听流失败: {e}")))?;

    Ok(StandbyPrerollStream {
        _stream: stream,
        device_name,
        ring,
        src_rate,
        channels,
    })
}

struct SilenceTracker {
    voiced_ms: f32,
    silence_ms: f32,
    threshold_ms: f32,
    noise_floor: f32,
    peak_speech: f32,
    initialized: bool,
    fired: Arc<AtomicBool>,
    on_stop: Option<SilenceAutoStopCallback>,
}

impl SilenceTracker {
    fn new(threshold_ms: u32, on_stop: Option<SilenceAutoStopCallback>) -> Self {
        Self {
            voiced_ms: 0.0,
            silence_ms: 0.0,
            threshold_ms: threshold_ms as f32,
            noise_floor: 0.0002,
            peak_speech: 0.0,
            initialized: false,
            fired: Arc::new(AtomicBool::new(false)),
            on_stop,
        }
    }

    fn ingest(&mut self, rms: f32, chunk_ms: f32) {
        if self.threshold_ms < 400.0 || self.fired.load(Ordering::Relaxed) {
            return;
        }
        if !self.initialized {
            self.noise_floor = rms.min(0.005);
            self.initialized = true;
            return;
        }
        let voice_gate = (self.noise_floor * 2.5)
            .max(self.peak_speech * 0.22)
            .max(0.00045);
        if rms >= voice_gate {
            self.voiced_ms += chunk_ms;
            self.silence_ms = 0.0;
            self.peak_speech = self.peak_speech.max(rms);
        } else {
            self.noise_floor = self.noise_floor * 0.90 + rms * 0.10;
            if self.voiced_ms >= 350.0 {
                self.silence_ms += chunk_ms;
                if self.silence_ms >= self.threshold_ms && !self.fired.swap(true, Ordering::SeqCst)
                {
                    if let Some(ref cb) = self.on_stop {
                        cb();
                    }
                }
            }
        }
    }
}

fn start_input_capture(
    options: StartCaptureOptions,
    preroll_16k: Vec<f32>,
) -> CoreResult<ActiveStream> {
    let device = select_input_device(options.device_name.as_deref())?;
    let config = device
        .default_input_config()
        .map_err(|e| CoreError::Audio(format!("读取默认麦克风配置失败: {e}")))?;

    let src_rate = config.sample_rate();
    let channels = config.channels() as usize;
    let captured = Arc::new(Mutex::new(Vec::<f32>::with_capacity(
        (src_rate as usize) * channels * 10,
    )));
    let buf_ref = Arc::clone(&captured);

    // Immediately forward preroll samples to streaming PCM consumer if present!
    if !preroll_16k.is_empty() {
        if let Some(ref pcm_cb) = options.on_pcm_16k {
            pcm_cb(&preroll_16k);
        }
    }

    let silence_tracker = Arc::new(Mutex::new(SilenceTracker::new(
        options.auto_stop_silence_ms,
        options.on_silence_stop,
    )));
    let voice_tracker = Arc::new(Mutex::new(TailVoiceTracker::new(TailPadConfig::default())));
    let voice_tracker_cb = Arc::clone(&voice_tracker);

    let err_fn = |err| {
        tracing::warn!("microphone stream error: {err}");
    };

    let on_level = options.on_level;
    let on_pcm_16k = options.on_pcm_16k;

    let process_f32 = move |samples: &[f32]| {
        let rms = EnergyVad::frame_rms(samples);
        if let Ok(mut g) = buf_ref.lock() {
            g.extend_from_slice(samples);
        }
        if let Ok(mut vt) = voice_tracker_cb.lock() {
            vt.record_rms(rms, Instant::now());
        }
        if let Some(ref f) = on_level {
            f(rms);
        }
        if let Some(ref pcm_cb) = on_pcm_16k {
            let mono = mix_to_mono(samples, channels);
            let resampled = resample_linear(&mono, src_rate, SAMPLE_RATE_HZ);
            if !resampled.is_empty() {
                pcm_cb(&resampled);
            }
        }
        if let Ok(mut tracker) = silence_tracker.lock() {
            let frames = samples.len() / channels.max(1);
            let chunk_ms = (frames as f32 * 1000.0) / (src_rate as f32).max(1.0);
            tracker.ingest(rms, chunk_ms);
        }
    };

    let stream = match config.sample_format() {
        SampleFormat::F32 => {
            let proc_fn = process_f32;
            device.build_input_stream(
                config.into(),
                move |data: &[f32], _| proc_fn(data),
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let proc_fn = process_f32;
            device.build_input_stream(
                config.into(),
                move |data: &[i16], _| {
                    let converted: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                    proc_fn(&converted);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I32 => {
            let proc_fn = process_f32;
            device.build_input_stream(
                config.into(),
                move |data: &[i32], _| {
                    let converted: Vec<f32> =
                        data.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                    proc_fn(&converted);
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(CoreError::Audio(format!(
                "不支持的麦克风采样格式: {other:?}"
            )));
        }
    }
    .map_err(|e| CoreError::Audio(format!("无法启动麦克风采集（请检查系统麦克风权限）: {e}")))?;

    stream
        .play()
        .map_err(|e| CoreError::Audio(format!("激活麦克风流失败: {e}")))?;

    Ok(ActiveStream {
        _stream: stream,
        preroll_16k,
        captured,
        voice_tracker,
        src_rate,
        channels,
    })
}

/// Persists 16 kHz mono f32 PCM samples as a standard 16-bit PCM WAV file.
pub fn write_pcm16_wav(path: &Path, samples_16k: &[f32]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE_HZ,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|e| CoreError::Audio(format!("create wav failed: {e}")))?;
    for &s in samples_16k {
        let clamped = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer
            .write_sample(clamped)
            .map_err(|e| CoreError::Audio(format!("write wav sample failed: {e}")))?;
    }
    writer
        .finalize()
        .map_err(|e| CoreError::Audio(format!("finalize wav failed: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::capture::decode_audio_to_16khz_mono;
    use tempfile::tempdir;

    #[test]
    fn writes_and_decodes_16khz_mono_wav_roundtrip() {
        let tmp = tempdir().unwrap();
        let wav = tmp.path().join("sample.wav");
        let pcm: Vec<f32> = (0..1600).map(|i| (i as f32 / 1600.0) * 0.5).collect();
        write_pcm16_wav(&wav, &pcm).unwrap();
        let decoded = decode_audio_to_16khz_mono(&wav).unwrap();
        assert_eq!(decoded.len(), 1600);
        assert!((decoded[800] - pcm[800]).abs() < 0.002);
    }

    #[test]
    fn silence_tracker_triggers_only_after_speech_and_silence_window() {
        let triggered = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&triggered);
        let mut tracker = SilenceTracker::new(
            1000,
            Some(Arc::new(move || {
                flag.store(true, Ordering::SeqCst);
            })),
        );
        // Pure silence before speech must NOT auto-stop
        for _ in 0..20 {
            tracker.ingest(0.001, 100.0);
        }
        assert!(!triggered.load(Ordering::SeqCst));

        // 400ms of speech followed by 1000ms of silence -> triggers once
        for _ in 0..4 {
            tracker.ingest(0.08, 100.0);
        }
        for _ in 0..10 {
            tracker.ingest(0.001, 100.0);
        }
        assert!(triggered.load(Ordering::SeqCst));
    }

    #[test]
    fn tail_pad_delay_zero_when_no_voice_or_already_paused_past_window() {
        let max_pad = Duration::from_millis(DEFAULT_TAIL_VOICE_PAD_MS);
        let now = Instant::now();
        // No voice observed
        assert_eq!(compute_tail_pad_delay(None, now, max_pad), Duration::ZERO);
        // Zero pad configured
        assert_eq!(
            compute_tail_pad_delay(Some(now), now, Duration::ZERO),
            Duration::ZERO
        );
        // Paused exactly 200ms or > 200ms
        let exact = now + max_pad;
        assert_eq!(
            compute_tail_pad_delay(Some(now), exact, max_pad),
            Duration::ZERO
        );
        let paused = now + Duration::from_millis(350);
        assert_eq!(
            compute_tail_pad_delay(Some(now), paused, max_pad),
            Duration::ZERO
        );
    }

    #[test]
    fn tail_pad_delay_extends_only_remaining_window_when_voice_recent() {
        let max_pad = Duration::from_millis(200);
        let voice_at = Instant::now();
        // Stopped 50ms after last voice -> need 150ms more
        let stop_at = voice_at + Duration::from_millis(50);
        assert_eq!(
            compute_tail_pad_delay(Some(voice_at), stop_at, max_pad),
            Duration::from_millis(150)
        );
        // Stopped immediately on voice -> full 200ms
        assert_eq!(
            compute_tail_pad_delay(Some(voice_at), voice_at, max_pad),
            Duration::from_millis(200)
        );
    }

    #[test]
    fn tail_voice_tracker_tracks_voice_above_noise_floor_and_ignores_silence() {
        let mut tracker = TailVoiceTracker::new(TailPadConfig::default());
        let t0 = Instant::now();

        // Ambient room noise initializes floor, does not mark voice
        assert!(!tracker.record_rms(0.001, t0));
        assert_eq!(tracker.last_voice_at(), None);
        assert!(!tracker.record_rms(0.0012, t0 + Duration::from_millis(20)));
        assert_eq!(tracker.last_voice_at(), None);

        // Speech exceeds noise floor * 2.5 -> updates last_voice_at
        let t_speech = t0 + Duration::from_millis(40);
        assert!(tracker.record_rms(0.04, t_speech));
        assert_eq!(tracker.last_voice_at(), Some(t_speech));

        // 80ms after speech -> 120ms tail pad remaining
        assert_eq!(
            tracker.remaining_pad_at(
                t_speech + Duration::from_millis(80),
                Duration::from_millis(200)
            ),
            Duration::from_millis(120)
        );

        // 250ms of trailing silence -> 0ms tail pad remaining
        assert!(!tracker.record_rms(0.001, t_speech + Duration::from_millis(250)));
        assert_eq!(
            tracker.remaining_pad_at(
                t_speech + Duration::from_millis(250),
                Duration::from_millis(200)
            ),
            Duration::ZERO
        );
    }

    #[test]
    fn tail_voice_tracker_handles_immediate_speech_and_denied_mic_zeros() {
        let t0 = Instant::now();

        // Immediate loud speech on the very first block must still record voice
        let mut loud_start = TailVoiceTracker::new(TailPadConfig::default());
        assert!(loud_start.record_rms(0.06, t0));
        assert_eq!(loud_start.last_voice_at(), Some(t0));

        // Denied macOS mic (all exact zeros) must never mark voice
        let mut denied = TailVoiceTracker::new(TailPadConfig::default());
        for i in 0..10 {
            assert!(!denied.record_block(&[0.0; 320], t0 + Duration::from_millis(i * 20)));
        }
        assert_eq!(denied.last_voice_at(), None);
    }

    #[test]
    fn wait_for_tail_pad_skips_when_paused_and_caps_when_voice_continuous() {
        // Already paused > max_pad -> returns Duration::ZERO immediately
        let old_voice = Instant::now().checked_sub(Duration::from_millis(500));
        let skipped = wait_for_tail_pad(Duration::from_millis(200), || old_voice);
        assert_eq!(skipped, Duration::ZERO);

        // Continuous voice during stop -> bounded tightly near max_pad (40ms in test)
        let cap = Duration::from_millis(40);
        let waited = wait_for_tail_pad(cap, || Some(Instant::now()));
        assert!(
            waited >= Duration::from_millis(35) && waited < Duration::from_millis(150),
            "expected bounded tail wait near 40ms, got {waited:?}"
        );
    }

    #[test]
    fn all_zero_silence_reexport_matches_capture_semantics() {
        assert!(!is_all_zero_silence(&[]));
        assert!(is_all_zero_silence(&[0.0; 4800]));
        assert!(is_all_zero_silence(&[1e-7, -1e-7, 0.0]));
        assert!(!is_all_zero_silence(&[0.0, 0.01, 0.0]));
    }
}
