use crate::audio_toolkit::chunking;
use crate::audio_toolkit::text::{
    apply_custom_words, apply_spoken_formatting, is_vocabulary_echo_hallucination,
};
use crate::audio_toolkit::{
    detect_output_language, normalize_transcription_output, remove_filler_words,
    OutputLanguageEvidence,
};
use crate::engine_supervisor::{
    DeviceSelector, EngineError, EngineKind, EngineSupervisor, LoadSpec, LoadedInfo, StreamProgress,
};
use crate::language_detection::{
    speech::speech_head, DetectFallback, IdentifyError, LanguageDecision, LanguageDetector,
    LanguageSource, Plan,
};
use crate::managers::model::{EngineType, ModelManager};
use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::overlay;
use crate::settings::{get_settings, AppSettings, ModelUnloadTimeout};
use anyhow::Result;
use log::{debug, error, info, warn};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use transcribe_cpp::{Backend, DeviceType, RunOptions, StreamOptions, Task, Transcript};

/// How long `finalize_stream` waits for the stream worker to flush before it
/// gives up (the worker may still hold the engine — batch fallback is unsafe).
const STREAM_FINALIZE_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Interval for the periodic live-preview performance debug log.
const STREAM_PERF_LOG_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Serialize)]
pub struct ModelStateEvent {
    pub event_type: String,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub error: Option<String>,
}

/// Live transcription snapshot emitted to the overlay during a streaming run.
/// `committed` is the append-only, flicker-free prefix; `tentative` is the
/// volatile suffix the model may still rewrite.
#[derive(Clone, Debug, Serialize)]
pub struct StreamTextEvent {
    pub committed: String,
    pub tentative: String,
}

/// Phase of the streaming overlay card, emitted to drive its UI state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
// `Listening` is the frontend's initial phase (Rust never emits it);
// `Polishing` is reserved for post-process working states.
#[allow(dead_code)]
pub enum StreamPhase {
    /// Receiving audio / live text. Rust does not emit this; the frontend
    /// starts in this phase and only observes transitions away from it.
    Listening,
    /// Finalizing or post-processing — show a spinner.
    Working,
}

/// Semantic kind of "working" phase, used to localize the spinner label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)] // `Polishing` is emitted once post-process phases are wired
pub enum StreamWorkKind {
    Transcribing,
    Polishing,
}

/// Emitted to switch the streaming overlay to a working spinner.
#[derive(Clone, Debug, Serialize)]
pub struct StreamPhaseEvent {
    pub phase: StreamPhase,
    /// Present only when `phase` is `Working`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<StreamWorkKind>,
}

/// Commands sent to the streaming worker thread. Audio frames and the finalize
/// request travel the same channel so FIFO ordering guarantees every fed frame
/// is processed before finalize runs.
enum StreamCmd {
    Feed(Vec<f32>),
    /// Flush the stream and reply with the final text, or `None` if no stream
    /// was ever active (caller should fall back to batch transcription).
    Finalize(mpsc::Sender<Option<FinalizedStreamText>>),
    Cancel,
}

struct FinalizedStreamText {
    text: String,
    /// Language the streaming model detected on its own (audio LID), if any.
    /// Feeds the same output-language evidence chain as the batch path.
    model_language: Option<String>,
    /// Pre-stream language plan decision resolved before audio arrived.
    language_decision: LanguageDecision,
    /// Whether custom words were already supplied via model vocabulary.
    custom_words_prompted: bool,
    /// Runtime ASR vocabulary fed to the engine (hotwords + custom_words + screen terms).
    runtime_vocabulary: Vec<String>,
}

/// Routes real-time audio frames to the active streaming worker. Shared between
/// the [`TranscriptionManager`] (opens/closes the route) and the audio recorder's
/// per-frame callback (feeds frames). The recorder holds an `Arc<StreamRouter>`
/// directly, so a frame with no stream pending costs a single relaxed atomic
/// load — no Tauri state lookup, no mutex lock.
pub struct StreamRouter {
    /// Command channel to the active streaming worker, present from
    /// `start_stream` until `finalize_stream`/`cancel_stream`.
    tx: Mutex<Option<mpsc::Sender<StreamCmd>>>,
    /// True while a stream is pending or active (channel is open). The audio
    /// callback checks this first to avoid the mutex lock when no stream runs.
    open: Arc<AtomicBool>,
}

impl StreamRouter {
    fn new() -> Self {
        Self {
            tx: Mutex::new(None),
            open: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Open a fresh command channel for a new streaming session, returning the
    /// receiver the worker should drain. Caller must ensure no prior channel is
    /// still open.
    fn open(&self) -> mpsc::Receiver<StreamCmd> {
        let (tx, rx) = mpsc::channel::<StreamCmd>();
        *self.tx.lock().unwrap() = Some(tx);
        self.open.store(true, Ordering::Relaxed);
        rx
    }

    /// Take the sender out (closing the channel to new feeds). Returns the
    /// sender so the caller can send the final `Finalize`/`Cancel` command.
    fn take(&self) -> Option<mpsc::Sender<StreamCmd>> {
        self.open.store(false, Ordering::Relaxed);
        self.tx.lock().unwrap().take()
    }

    /// Drop the channel and mark closed without sending a final command (used
    /// when the worker exits without a finalize/cancel handshake).
    fn clear(&self) {
        self.open.store(false, Ordering::Relaxed);
        *self.tx.lock().unwrap() = None;
    }

    /// Forward a 16 kHz frame to the active streaming worker. Cheap no-op (a
    /// single relaxed atomic load) when no stream is pending.
    pub fn feed(&self, frame: &[f32]) {
        if !self.open.load(Ordering::Relaxed) {
            return;
        }
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(StreamCmd::Feed(frame.to_vec()));
        }
    }

    /// Whether a stream is pending or active.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }
}

/// RAII guard that clears the streaming worker/lease flags on any worker exit -
/// normal return, early return, or a panic in an engine call that unwinds the
/// detached worker thread. Tokens prevent an older worker from clearing a newer
/// worker's state if a start/finalize race ever slips through.
struct StreamWorkerGuard {
    worker_id: u64,
    active_stream_worker: Arc<AtomicU64>,
    active_engine_lease: Arc<AtomicU64>,
    stream_active: Arc<AtomicBool>,
}

impl Drop for StreamWorkerGuard {
    fn drop(&mut self) {
        if self.active_stream_worker.load(Ordering::Acquire) == self.worker_id {
            self.stream_active.store(false, Ordering::Release);
        }
        let _ = self.active_engine_lease.compare_exchange(
            self.worker_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        let _ = self.active_stream_worker.compare_exchange(
            self.worker_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

/// Drain a stream command channel, ignoring fed audio, until the caller
/// finalizes or cancels. Used when streaming can't actually run (model not
/// loaded / not streaming-capable) so the finalize handshake still completes
/// and the caller falls back to batch transcription.
fn drain_until_finalize(rx: mpsc::Receiver<StreamCmd>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            StreamCmd::Feed(_) => {}
            StreamCmd::Finalize(reply) => {
                let _ = reply.send(None);
                break;
            }
            StreamCmd::Cancel => break,
        }
    }
}

/// Rolling statistics for one live-preview stream: how much audio was fed vs.
/// how much model compute it cost, plus the latest snapshot revision timings.
struct StreamPerf {
    feed_count: u64,
    emit_count: u64,
    streamed_samples: u64,
    stream_compute_elapsed: Duration,
    last_log: Instant,
    latest_revision: i32,
    latest_input_received_ms: i64,
    latest_audio_committed_ms: i64,
    latest_buffered_ms: i64,
}

impl StreamPerf {
    fn new() -> Self {
        Self {
            feed_count: 0,
            emit_count: 0,
            streamed_samples: 0,
            stream_compute_elapsed: Duration::ZERO,
            last_log: Instant::now(),
            latest_revision: 0,
            latest_input_received_ms: 0,
            latest_audio_committed_ms: 0,
            latest_buffered_ms: 0,
        }
    }

    fn record_feed(&mut self, samples: usize) {
        self.feed_count += 1;
        self.streamed_samples += samples as u64;
    }

    fn record_compute(&mut self, elapsed: Duration) {
        self.stream_compute_elapsed += elapsed;
    }

    fn record_update(
        &mut self,
        revision: i32,
        input_received_ms: i64,
        audio_committed_ms: i64,
        buffered_ms: i64,
    ) {
        self.latest_revision = revision;
        self.latest_input_received_ms = input_received_ms;
        self.latest_audio_committed_ms = audio_committed_ms;
        self.latest_buffered_ms = buffered_ms;
    }

    fn record_emit(&mut self) {
        self.emit_count += 1;
    }

    fn maybe_log(&mut self) {
        if self.last_log.elapsed() < STREAM_PERF_LOG_INTERVAL {
            return;
        }

        let audio_secs = self.audio_secs();
        let compute_secs = self.compute_secs();
        debug!(
            "Live preview perf: {:.2}s streamed audio, {:.2}s model compute ({:.2}x real-time), \
             input_received={:.2}s, committed_audio={:.2}s, buffered={}ms, revision={}, \
             {} frames fed, {} updates emitted",
            audio_secs,
            compute_secs,
            real_time_factor(audio_secs, compute_secs),
            self.latest_input_received_ms as f64 / 1000.0,
            self.latest_audio_committed_ms as f64 / 1000.0,
            self.latest_buffered_ms,
            self.latest_revision,
            self.feed_count,
            self.emit_count,
        );
        self.last_log = Instant::now();
    }

    fn log_finalized(&self, chars: usize) {
        let audio_secs = self.audio_secs();
        let compute_secs = self.compute_secs();
        info!(
            "Live preview finalized in {:.2}s model compute for {:.2}s streamed audio ({:.2}x real-time): \
             input_received={:.2}s, committed_audio={:.2}s, buffered={}ms, revision={}, \
             {} frames fed, {} updates emitted, {} chars",
            compute_secs,
            audio_secs,
            real_time_factor(audio_secs, compute_secs),
            self.latest_input_received_ms as f64 / 1000.0,
            self.latest_audio_committed_ms as f64 / 1000.0,
            self.latest_buffered_ms,
            self.latest_revision,
            self.feed_count,
            self.emit_count,
            chars
        );
    }

    fn audio_secs(&self) -> f64 {
        self.streamed_samples as f64 / 16_000.0
    }

    fn compute_secs(&self) -> f64 {
        self.stream_compute_elapsed.as_secs_f64()
    }
}

fn real_time_factor(audio_secs: f64, compute_secs: f64) -> f64 {
    if compute_secs > 0.0 {
        audio_secs / compute_secs
    } else {
        0.0
    }
}

const RUNTIME_ASR_VOCAB_MAX_TERMS: usize = 64;
const HOTWORD_ASR_VOCAB_MAX_TERMS: usize = 40;
const SCREEN_ASR_VOCAB_MAX_TERMS: usize = 24;

/// Gather temporary + persisted vocabulary terms for ASR biasing and hallucination filtering:
/// 1. User's HotwordManager entries (ordered by frequency/recency)
/// 2. User's `settings.custom_words`
/// 3. Bounded visible domain terms from the active window (when enabled, ephemeral 15s cache)
fn collect_runtime_asr_vocabulary(app_handle: &AppHandle, settings: &AppSettings) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut vocab = Vec::new();

    let mut push_term = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() || vocab.len() >= RUNTIME_ASR_VOCAB_MAX_TERMS {
            return;
        }
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            vocab.push(trimmed.to_string());
        }
    };

    for term in crate::managers::hotword::build_asr_vocabulary_via_state(
        app_handle,
        HOTWORD_ASR_VOCAB_MAX_TERMS,
    ) {
        push_term(&term);
    }

    for word in &settings.custom_words {
        push_term(word);
    }

    if settings.screen_vocabulary_enabled {
        for term in crate::ax_snapshot::capture_screen_vocabulary_cached(SCREEN_ASR_VOCAB_MAX_TERMS)
        {
            push_term(&term);
        }
    }

    vocab
}

/// Custom words for transcribe-cpp's `vocabulary` slot, in priority order.
/// Empty for models without `Feature::Vocabulary`, which rely on fuzzy
/// post-correction instead.
fn vocabulary_for_model(supports_vocabulary: bool, custom_words: &[String]) -> Vec<String> {
    if supports_vocabulary {
        custom_words.to_vec()
    } else {
        Vec::new()
    }
}

/// The language every chunk's model reported, if they all agree.
fn agreed_language(transcripts: &[Transcript]) -> Option<String> {
    let mut detected = transcripts.iter().map(|t| t.language.clone());
    detected
        .next()
        .flatten()
        .filter(|first| detected.all(|language| language.as_ref() == Some(first)))
}

fn join_chunks(transcripts: Vec<Transcript>) -> (String, Option<String>) {
    let language = agreed_language(&transcripts);
    let text = match <[Transcript; 1]>::try_from(transcripts) {
        Ok([one]) => one.text,
        Err(many) => {
            chunking::join_transcripts(&many.iter().map(|t| t.text.as_str()).collect::<Vec<_>>())
        }
    };
    (text, language)
}

fn build_run_options(
    app_handle: &AppHandle,
    settings: &AppSettings,
    info: &LoadedInfo,
    include_timestamps: bool,
    language_intent: &str,
) -> (RunOptions, bool, Vec<String>) {
    let runtime_vocabulary = collect_runtime_asr_vocabulary(app_handle, settings);
    let vocabulary = vocabulary_for_model(info.supports_vocabulary, &runtime_vocabulary);
    let custom_words_prompted = !vocabulary.is_empty();
    let task = if settings.translate_to_english {
        if info.capabilities.supports_translate {
            Task::Translate
        } else {
            log::warn!(
                "Model '{}' does not support native Task::Translate (supports_translate=false); falling back to Task::Transcribe",
                info.arch
            );
            Task::Transcribe
        }
    } else {
        Task::Transcribe
    };

    let mut run_options = RunOptions {
        task,
        language: normalize_language(language_intent),
        vocabulary,
        ..Default::default()
    };
    if include_timestamps {
        run_options.timestamps = info.capabilities.max_timestamp_kind;
    }
    (run_options, custom_words_prompted, runtime_vocabulary)
}

/// Normalize the user's selected language into the ISO hint transcribe.cpp
/// expects: `auto` → autodetect (`None`), Chinese script variants → `zh`.
fn normalize_language(selected: &str) -> Option<String> {
    match selected {
        "auto" | "" => None,
        "zh-Hans" | "zh-Hant" => Some("zh".to_string()),
        other => Some(other.to_string()),
    }
}

/// Choose the language label persisted to history: preserve explicit user
/// selections (such as `zh-Hans`/`en`), and replace `"auto"` with the actual
/// resolved language when available.
pub fn resolved_history_language(selected_language: &str, detected: Option<String>) -> String {
    if selected_language == "auto" || selected_language.trim().is_empty() {
        detected
            .filter(|lang| !lang.trim().is_empty() && lang != "auto")
            .unwrap_or_else(|| selected_language.to_string())
    } else {
        selected_language.to_string()
    }
}

/// Short noise clips zero-padded to ~1.25s often make Whisper return just "."
/// or "?". Treat transcripts with no alphanumeric characters as empty so they
/// neither trigger post-processing nor get pasted/saved.
fn discard_punctuation_only(text: String) -> String {
    if text.chars().any(char::is_alphanumeric) {
        text
    } else {
        String::new()
    }
}

fn is_sentence_ending_punctuation(ch: char) -> bool {
    matches!(ch, '。' | '！' | '？' | '!' | '?' | '.' | '…')
}

fn is_clause_punctuation(ch: char) -> bool {
    matches!(ch, '，' | '、' | '；' | '：' | ',' | ';' | ':')
}

fn is_wrapping_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '"' | '\'' | ')' | ']' | '}' | '）' | '】' | '」' | '』' | '》' | '〉' | '”' | '’'
    )
}

fn ends_with_sentence_punctuation(text: &str) -> bool {
    let trimmed = text.trim_end();
    if trimmed.is_empty() {
        return false;
    }

    for ch in trimmed.chars().rev() {
        if is_wrapping_punctuation(ch) {
            continue;
        }
        return is_sentence_ending_punctuation(ch);
    }

    false
}

fn should_skip_auto_punctuation(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    if ends_with_sentence_punctuation(trimmed) {
        return true;
    }

    let mut semantic_chars = 0usize;
    let mut sentence_endings = 0usize;
    let mut clause_marks = 0usize;

    for ch in trimmed.chars() {
        if ch.is_whitespace() || is_wrapping_punctuation(ch) {
            continue;
        }

        if is_sentence_ending_punctuation(ch) {
            sentence_endings += 1;
        } else if is_clause_punctuation(ch) {
            clause_marks += 1;
        } else {
            semantic_chars += 1;
        }
    }

    if sentence_endings >= 2 || (sentence_endings >= 1 && clause_marks >= 1) {
        return true;
    }

    // List-like or already segmented short content usually does not benefit from
    // another punctuation pass and is more likely to be over-processed.
    clause_marks >= 3 && semantic_chars <= 24
}

#[derive(Clone)]
pub struct TranscriptionManager {
    supervisor: Arc<EngineSupervisor>,
    model_manager: Arc<ModelManager>,
    app_handle: AppHandle,
    current_model_id: Arc<Mutex<Option<String>>>,
    last_activity: Arc<AtomicU64>,
    shutdown_signal: Arc<AtomicBool>,
    watcher_handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
    is_loading: Arc<Mutex<bool>>,
    loading_condvar: Arc<Condvar>,
    /// Standalone CT-Transformer punctuation model (transcribe-rs `punct`
    /// feature). Independent of the ASR engine — restores punctuation on raw
    /// transcripts from models that emit none (e.g. Moonshine).
    punct_model: Arc<Mutex<Option<transcribe_rs::punct::PunctModel>>>,
    engine_in_use: Arc<AtomicBool>,
    /// Routes real-time audio frames to the active streaming worker; see
    /// [`StreamRouter`]. Shared with the audio recorder so per-frame feeds skip
    /// Tauri state and the manager lock.
    router: Arc<StreamRouter>,
    /// True only while a transcribe-cpp `Stream` is actually in flight. Used
    /// for overlay/UI decisions.
    stream_active: Arc<AtomicBool>,
    next_stream_worker_id: Arc<AtomicU64>,
    active_stream_worker: Arc<AtomicU64>,
    active_engine_lease: Arc<AtomicU64>,
    unload_generation: Arc<AtomicU64>,
    /// Spoken-language detector model, loaded lazily in-process on CPU and
    /// unloaded alongside the active transcription model.
    language_detector: Arc<LanguageDetector>,
    /// Resolved output language from the most recent `transcribe` or
    /// `finalize_stream` call, so history entries do not record raw `"auto"`.
    last_resolved_language: Arc<Mutex<Option<String>>>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

impl TranscriptionManager {
    pub fn touch_activity(&self) {
        self.last_activity.store(now_ms(), Ordering::Relaxed);
    }

    pub fn last_resolved_language(&self) -> Option<String> {
        self.last_resolved_language
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn new(app_handle: &AppHandle, model_manager: Arc<ModelManager>) -> Result<Self> {
        let gpu_allowed = cfg!(any(
            target_os = "windows",
            target_os = "linux",
            all(target_os = "macos", target_arch = "aarch64")
        ));
        let supervisor = match app_handle.path().app_data_dir() {
            Ok(dir) => Arc::new(EngineSupervisor::new_with_failure_state_path(
                gpu_allowed,
                dir.join("gpu-failures.json"),
            )),
            Err(_) => Arc::new(EngineSupervisor::new(gpu_allowed)),
        };
        let manager = Self {
            supervisor,
            model_manager,
            app_handle: app_handle.clone(),
            current_model_id: Arc::new(Mutex::new(None)),
            last_activity: Arc::new(AtomicU64::new(now_ms())),
            shutdown_signal: Arc::new(AtomicBool::new(false)),
            watcher_handle: Arc::new(Mutex::new(None)),
            is_loading: Arc::new(Mutex::new(false)),
            loading_condvar: Arc::new(Condvar::new()),
            punct_model: Arc::new(Mutex::new(None)),
            engine_in_use: Arc::new(AtomicBool::new(false)),
            router: Arc::new(StreamRouter::new()),
            stream_active: Arc::new(AtomicBool::new(false)),
            next_stream_worker_id: Arc::new(AtomicU64::new(1)),
            active_stream_worker: Arc::new(AtomicU64::new(0)),
            active_engine_lease: Arc::new(AtomicU64::new(0)),
            unload_generation: Arc::new(AtomicU64::new(0)),
            language_detector: Arc::new(LanguageDetector::default()),
            last_resolved_language: Arc::new(Mutex::new(None)),
        };

        // Start the idle watcher
        {
            let app_handle_cloned = app_handle.clone();
            let manager_cloned = manager.clone();
            let shutdown_signal = manager.shutdown_signal.clone();
            let handle = thread::spawn(move || {
                while !shutdown_signal.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(10)); // Check every 10 seconds

                    // Check shutdown signal again after sleep
                    if shutdown_signal.load(Ordering::Relaxed) {
                        break;
                    }

                    let settings = get_settings(&app_handle_cloned);
                    let timeout_seconds = settings.model_unload_timeout.to_seconds();

                    if let Some(limit_seconds) = timeout_seconds {
                        // Skip polling-based unloading for immediate timeout since it's handled directly in transcribe()
                        if matches!(
                            settings.model_unload_timeout,
                            ModelUnloadTimeout::Immediately
                        ) {
                            continue;
                        }

                        // Keep model loaded while recording is active
                        let is_recording = app_handle_cloned
                            .try_state::<Arc<crate::managers::audio::AudioRecordingManager>>()
                            .map_or(false, |a| a.is_recording());
                        if is_recording {
                            manager_cloned.touch_activity();
                            continue;
                        }

                        let last = manager_cloned.last_activity.load(Ordering::Relaxed);
                        let now_ms = now_ms();
                        let idle_ms = now_ms.saturating_sub(last);
                        let limit_ms = limit_seconds * 1000;

                        if idle_ms > limit_ms && manager_cloned.is_model_loaded() {
                            info!(
                                "Model idle for {}s (limit {}s), unloading",
                                idle_ms / 1000,
                                limit_ms / 1000
                            );
                            match manager_cloned.unload_model() {
                                Ok(()) => {
                                    let _ = app_handle_cloned.emit(
                                        "model-state-changed",
                                        ModelStateEvent {
                                            event_type: "unloaded".to_string(),
                                            model_id: None,
                                            model_name: None,
                                            error: None,
                                        },
                                    );
                                }
                                Err(e) => error!("Failed to unload idle model: {}", e),
                            }
                        }
                    }
                }
                debug!("Idle watcher thread shutting down gracefully");
            });
            *manager.watcher_handle.lock().unwrap() = Some(handle);
        }

        Ok(manager)
    }

    pub fn is_model_loaded(&self) -> bool {
        self.supervisor.loaded().is_some()
    }

    pub fn unload_model(&self) -> Result<()> {
        let unload_start = std::time::Instant::now();
        debug!("Starting to unload model");

        // Invalidate any in-flight background load so it won't reinstall.
        self.unload_generation.fetch_add(1, Ordering::Release);

        let _unloading = self.supervisor.unload();
        self.language_detector.unload();
        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = None;
        }

        // Emit unloaded event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "unloaded".to_string(),
                model_id: None,
                model_name: None,
                error: None,
            },
        );

        let unload_duration = unload_start.elapsed();
        debug!(
            "Model unloaded manually (took {}ms)",
            unload_duration.as_millis()
        );
        Ok(())
    }

    /// Unloads the model immediately if the setting is enabled and the model is loaded
    pub fn maybe_unload_immediately(&self, context: &str) {
        let settings = get_settings(&self.app_handle);
        if settings.model_unload_timeout == ModelUnloadTimeout::Immediately
            && self.is_model_loaded()
        {
            info!("Immediately unloading model after {}", context);
            if let Err(e) = self.unload_model() {
                warn!("Failed to immediately unload model: {}", e);
            }
        }
    }

    pub fn load_model(&self, model_id: &str) -> Result<()> {
        let load_start = std::time::Instant::now();
        let gen_at_start = self.unload_generation.load(Ordering::Acquire);
        debug!("Starting to load model: {}", model_id);

        // Emit loading started event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_started".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: None,
                error: None,
            },
        );

        let model_info = match self.model_manager.get_model_info(model_id) {
            Some(info) => info,
            None => {
                let error_msg = format!("Model not found: {}", model_id);
                let _ = self.app_handle.emit(
                    "model-state-changed",
                    ModelStateEvent {
                        event_type: "loading_failed".to_string(),
                        model_id: Some(model_id.to_string()),
                        model_name: None,
                        error: Some(error_msg.clone()),
                    },
                );
                return Err(anyhow::anyhow!(error_msg));
            }
        };

        if !model_info.is_downloaded {
            let error_msg = "Model not downloaded";
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.to_string()),
                },
            );
            return Err(anyhow::anyhow!(error_msg));
        }

        let model_path = self.model_manager.get_model_path(model_id).map_err(|e| {
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(e.to_string()),
                },
            );
            e
        })?;

        let emit_load_failure = |e: &dyn std::fmt::Display| -> anyhow::Error {
            let error_msg = format!("Failed to load model {}: {}", model_id, e);
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.clone()),
                },
            );
            anyhow::anyhow!(error_msg)
        };

        let engine = match model_info.engine_type {
            EngineType::TranscribeCpp => EngineKind::TranscribeCpp,
            EngineType::StreamAsr => EngineKind::StreamAsr,
        };
        let backend = match engine {
            EngineKind::StreamAsr => Backend::Cpu,
            EngineKind::TranscribeCpp => Backend::Auto,
        };
        let info = self
            .supervisor
            .load(LoadSpec {
                engine,
                path: model_path,
                backend,
                device: DeviceSelector::Auto,
            })
            .map_err(|e| emit_load_failure(&e))?;

        info!(
            "Loaded model '{}' in worker (arch={}, variant={}, backend={}, device={}, on_gpu={}, max_ts={:?}, vocabulary={}, long_form={})",
            model_id,
            info.arch,
            info.variant,
            info.backend,
            info.device,
            info.on_gpu,
            info.capabilities.max_timestamp_kind,
            info.supports_vocabulary,
            info.supports_long_form,
        );

        // An unload requested while this load was in flight cancels the
        // install so we never resurrect an engine the user just freed.
        if self.unload_generation.load(Ordering::Acquire) != gen_at_start {
            info!(
                "Model '{}' finished loading after an unload request; unloading worker",
                model_id
            );
            self.supervisor.unload();
            return Ok(());
        }

        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = Some(model_id.to_string());
        }

        // Emit loading completed event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_completed".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: Some(model_info.name.clone()),
                error: None,
            },
        );
        for source in [NoticeSource::Dictation, NoticeSource::Model] {
            for code in [NoticeCode::ModelLoadFailed, NoticeCode::NoModelSelected] {
                notices::clear_matching(&self.app_handle, source, Some(code));
            }
        }

        self.touch_activity();

        let load_duration = load_start.elapsed();
        debug!(
            "Successfully loaded transcription model: {} (took {}ms)",
            model_id,
            load_duration.as_millis()
        );
        Ok(())
    }

    /// Kicks off the model loading in a background thread if the correct model isn't already loaded
    pub fn initiate_model_load(&self) {
        let settings = get_settings(&self.app_handle);
        self.initiate_model_load_for(&settings.selected_model);
    }

    /// Like `initiate_model_load`, but targets a specific model id (e.g. the
    /// secondary local model used for realtime preview while online ASR is primary).
    pub fn initiate_model_load_for(&self, desired_model: &str) {
        if desired_model.trim().is_empty() {
            log::warn!(
                "[TranscriptionManager] initiate_model_load_for called with empty model id — skipping"
            );
            return;
        }

        let mut is_loading = self.is_loading.lock().unwrap();
        if *is_loading {
            return;
        }

        if let Some(ref current) = *self.current_model_id.lock().unwrap() {
            if current == desired_model {
                return;
            }
            debug!(
                "Loaded model '{}' differs from desired '{}', reloading",
                current, desired_model
            );
        }

        *is_loading = true;
        let self_clone = self.clone();
        let desired_model = desired_model.to_string();
        let gen_at_start = self.unload_generation.load(Ordering::Acquire);
        thread::spawn(move || {
            log::info!(
                "[TranscriptionManager] loading local model '{}'",
                desired_model
            );
            if let Err(e) = self_clone.load_model(&desired_model) {
                error!("Failed to load local model '{}': {}", desired_model, e);
                self_clone.raise_model_load_failed(&desired_model, &e);
            } else if self_clone.unload_generation.load(Ordering::Acquire) != gen_at_start {
                // Unload was requested while this load was in flight; load_model
                // skipped its install step, so there is nothing left to do.
                info!(
                    "[TranscriptionManager] load of '{}' cancelled by unload during loading",
                    desired_model
                );
            }
            let mut is_loading = self_clone.is_loading.lock().unwrap();
            *is_loading = false;
            self_clone.loading_condvar.notify_all();
        });
    }

    pub fn model_load_notice(
        &self,
        model_id: &str,
        error: &anyhow::Error,
        source: NoticeSource,
    ) -> Notice {
        let detail = match self.model_manager.get_model_info(model_id) {
            Some(model) => format!("{}: {error}", model.name),
            None => error.to_string(),
        };
        Notice::new(NoticeCode::ModelLoadFailed, source).with_detail(detail)
    }

    pub fn raise_model_load_failed(&self, model_id: &str, error: &anyhow::Error) {
        let notice = self.model_load_notice(model_id, error, NoticeSource::Dictation);
        self.raise_dictation_notice(notice);
    }

    /// The selection is empty (e.g. its files were gone at startup), so there
    /// is nothing to load. Cleared when a model next loads.
    pub fn raise_no_model_selected(&self) {
        self.raise_dictation_notice(Notice::new(
            NoticeCode::NoModelSelected,
            NoticeSource::Dictation,
        ));
    }

    fn raise_dictation_notice(&self, notice: Notice) {
        if overlay::is_session_showing() {
            notices::raise_without_overlay(&self.app_handle, notice);
        } else {
            notices::raise(&self.app_handle, notice);
        }
    }

    pub fn get_current_model(&self) -> Option<String> {
        let current_model = self.current_model_id.lock().unwrap();
        current_model.clone()
    }

    /* ---------- live streaming (transcribe-cpp Session::stream) ------------- */

    /// Whether a live streaming run is currently in flight.
    pub fn is_streaming(&self) -> bool {
        self.stream_active.load(Ordering::Acquire)
    }

    /// Shared handle to the stream router, used by the audio recorder to feed
    /// real-time frames without going through Tauri state on every frame.
    pub fn stream_router(&self) -> Arc<StreamRouter> {
        Arc::clone(&self.router)
    }

    /// Begin a live streaming transcription on the held engine's session.
    /// Audio frames pushed via [`StreamRouter::feed`] (captured directly by the
    /// audio recorder) are decoded incrementally and emitted to the overlay as
    /// [`StreamTextEvent`].
    ///
    /// Non-blocking: spawns a worker that waits for any in-progress model load,
    /// verifies the model supports streaming, then begins the stream. If the
    /// model can't stream, the worker idles until finalize/cancel and reports
    /// `None` so the caller falls back to batch transcription. Frames sent
    /// before the stream begins queue on the channel and are not lost.
    pub fn start_stream(&self) {
        if self.router.is_open() || self.active_stream_worker.load(Ordering::Acquire) != 0 {
            warn!("start_stream called while a stream worker is already active");
            return;
        }
        let worker_id = self.next_stream_worker_id.fetch_add(1, Ordering::Relaxed);
        if self
            .active_stream_worker
            .compare_exchange(0, worker_id, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            warn!("start_stream lost a race with another stream worker");
            return;
        }
        let rx = self.router.open();
        self.stream_active.store(false, Ordering::Release);

        let manager = self.clone();
        thread::spawn(move || manager.run_stream_worker(rx, worker_id));
    }

    fn run_stream_worker(&self, rx: mpsc::Receiver<StreamCmd>, worker_id: u64) {
        let _worker = StreamWorkerGuard {
            worker_id,
            active_stream_worker: Arc::clone(&self.active_stream_worker),
            active_engine_lease: Arc::clone(&self.active_engine_lease),
            stream_active: Arc::clone(&self.stream_active),
        };

        // Wait for any in-progress model load to finish (start_stream races the
        // background load kicked off when recording starts).
        {
            let mut is_loading = self.is_loading.lock().unwrap();
            while *is_loading {
                is_loading = self.loading_condvar.wait(is_loading).unwrap();
            }
        }

        let model_id = self.get_current_model().unwrap_or_default();
        let Some(info) = self.supervisor.loaded() else {
            info!(
                "Live preview: model '{}' was unloaded before streaming could begin; \
                 falling back to batch transcription",
                model_id
            );
            self.router.clear();
            drain_until_finalize(rx);
            return;
        };

        let settings = get_settings(&self.app_handle);
        let supports_streaming = info.capabilities.supports_streaming;
        let use_live_chunking =
            !supports_streaming && settings.long_form_chunking && !info.supports_long_form;

        info!(
            "Live decode worker: model '{}' arch='{}' variant='{}' supports_streaming={} live_chunking={}",
            model_id, info.arch, info.variant, supports_streaming, use_live_chunking,
        );

        if !supports_streaming && !use_live_chunking {
            self.router.clear();
            drain_until_finalize(rx);
            return;
        }

        if use_live_chunking {
            self.run_live_chunked_worker(rx, &settings, &info, &model_id);
            return;
        }

        let language_decision = self.resolve_stream_language(&settings, &model_id, &info);
        let (run_options, custom_words_prompted, runtime_vocabulary) = build_run_options(
            &self.app_handle,
            &settings,
            &info,
            false,
            language_decision.intent(),
        );
        let perf = Arc::new(Mutex::new(StreamPerf::new()));
        let app_for_progress = self.app_handle.clone();
        let perf_for_progress = Arc::clone(&perf);

        let stream = match self.supervisor.start_stream(
            run_options,
            StreamOptions::default(),
            move |progress: StreamProgress| {
                let mut perf_guard = perf_for_progress.lock().unwrap_or_else(|e| e.into_inner());
                perf_guard.record_compute(progress.elapsed);
                perf_guard.record_update(
                    progress.update.revision,
                    progress.update.input_received_ms,
                    progress.update.audio_committed_ms,
                    progress.update.buffered_ms,
                );
                if let Some(text) = progress.text {
                    perf_guard.record_emit();
                    let _ = app_for_progress.emit(
                        "stream-text-event",
                        StreamTextEvent {
                            committed: text.committed,
                            tentative: text.tentative,
                        },
                    );
                }
                perf_guard.maybe_log();
            },
        ) {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to begin worker stream: {}", e);
                self.router.clear();
                drain_until_finalize(rx);
                return;
            }
        };

        self.stream_active.store(true, Ordering::Release);
        self.touch_activity();
        info!(
            "Live streaming transcription started (model '{}', backend '{}')",
            model_id, info.backend
        );

        let mut finalize_reply: Option<mpsc::Sender<Option<FinalizedStreamText>>> = None;
        let mut finalize_result: Option<Option<FinalizedStreamText>> = None;
        let mut dropped_on_cancel = false;

        while let Ok(cmd) = rx.recv() {
            match cmd {
                StreamCmd::Feed(pcm) => {
                    self.touch_activity();
                    perf.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record_feed(pcm.len());
                    stream.feed(pcm);
                }
                StreamCmd::Finalize(reply) => {
                    let result = match stream.finalize(true) {
                        Ok(Some(finalized)) => {
                            let mut perf_guard = perf.lock().unwrap_or_else(|e| e.into_inner());
                            perf_guard.record_compute(finalized.elapsed);
                            perf_guard.record_update(
                                finalized.update.revision,
                                finalized.update.input_received_ms,
                                finalized.update.audio_committed_ms,
                                finalized.update.buffered_ms,
                            );
                            perf_guard.log_finalized(finalized.text.full.len());
                            Some(FinalizedStreamText {
                                text: finalized.text.full,
                                model_language: finalized.language,
                                language_decision: language_decision.clone(),
                                custom_words_prompted,
                                runtime_vocabulary: runtime_vocabulary.clone(),
                            })
                        }
                        Ok(None) => None,
                        Err(e) => {
                            error!(
                                "stream finalize failed: {}; falling back to batch transcription",
                                e
                            );
                            None
                        }
                    };
                    finalize_reply = Some(reply);
                    finalize_result = Some(result);
                    break;
                }
                StreamCmd::Cancel => {
                    drop(stream);
                    dropped_on_cancel = true;
                    break;
                }
            }
        }

        if !dropped_on_cancel {
            if let (Some(reply), Some(result)) = (finalize_reply, finalize_result) {
                let _ = reply.send(result);
            }
        }
    }

    fn run_live_chunked_worker(
        &self,
        rx: mpsc::Receiver<StreamCmd>,
        settings: &AppSettings,
        info: &LoadedInfo,
        model_id: &str,
    ) {
        let language_decision = self.resolve_stream_language(settings, model_id, info);
        let (run_options, custom_words_prompted, runtime_vocabulary) = build_run_options(
            &self.app_handle,
            settings,
            info,
            true,
            language_decision.intent(),
        );
        let mark = self.supervisor.cancel_mark();
        let backend = settings.vad_backend;
        let app_handle = self.app_handle.clone();
        let mut chunker = chunking::Chunker::new(Box::new(move || {
            crate::managers::audio::create_detector(backend, &app_handle)
        }));
        let mut transcripts: Vec<Transcript> = Vec::new();
        let mut chunk_failed = false;

        self.touch_activity();
        info!("Live long-form chunking started (model '{}')", model_id);

        while let Ok(cmd) = rx.recv() {
            match cmd {
                StreamCmd::Feed(pcm) => {
                    self.touch_activity();
                    if chunk_failed {
                        continue;
                    }
                    for chunk in chunker.push(pcm) {
                        match self
                            .supervisor
                            .transcribe_since(mark, chunk, run_options.clone())
                        {
                            Ok(transcript) => transcripts.push(transcript),
                            Err(EngineError::Cancelled) => {
                                chunk_failed = true;
                                break;
                            }
                            Err(e) => {
                                warn!("Live chunk failed ({}); falling back to batch", e);
                                chunk_failed = true;
                                break;
                            }
                        }
                    }
                }
                StreamCmd::Finalize(reply) => {
                    if chunk_failed || chunker.samples() == 0 {
                        let _ = reply.send(None);
                        break;
                    }
                    let remaining = chunker.finish();
                    for chunk in remaining {
                        match self
                            .supervisor
                            .transcribe_since(mark, chunk, run_options.clone())
                        {
                            Ok(transcript) => transcripts.push(transcript),
                            Err(e) => {
                                warn!("Final live chunk failed ({}); falling back to batch", e);
                                chunk_failed = true;
                                break;
                            }
                        }
                    }
                    if chunk_failed || transcripts.is_empty() {
                        let _ = reply.send(None);
                    } else {
                        let (text, model_language) = join_chunks(transcripts);
                        let _ = reply.send(Some(FinalizedStreamText {
                            text,
                            model_language,
                            language_decision: language_decision.clone(),
                            custom_words_prompted,
                            runtime_vocabulary,
                        }));
                    }
                    break;
                }
                StreamCmd::Cancel => {
                    self.supervisor.cancel();
                    break;
                }
            }
        }
    }

    /// Flush the active stream and return its final, post-processed text.
    ///
    /// `Ok(None)` means no usable stream was active and the caller may fall
    /// back to batch transcription. `Err` means finalize itself failed or
    /// timed out. A timeout may still leave the worker holding the engine, so
    /// callers should surface it instead of immediately starting a batch
    /// fallback.
    pub fn finalize_stream(&self) -> Result<Option<String>> {
        *self
            .last_resolved_language
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        let Some(tx) = self.router.take() else {
            return Ok(None);
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(StreamCmd::Finalize(reply_tx)).is_err() {
            return Ok(None);
        }
        let finalized = match reply_rx.recv_timeout(STREAM_FINALIZE_REPLY_TIMEOUT) {
            Ok(Some(finalized)) => finalized,
            Ok(None) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stream_active.store(false, Ordering::Release);
                return Err(anyhow::anyhow!(
                    "Timed out waiting {:?} for live transcription to finalize",
                    STREAM_FINALIZE_REPLY_TIMEOUT
                ));
            }
        };

        let filtered = self.post_process_transcript(
            finalized.text,
            finalized.model_language,
            &finalized.language_decision,
            finalized.custom_words_prompted,
            &finalized.runtime_vocabulary,
        );

        self.maybe_unload_immediately("streaming transcription");
        Ok(Some(filtered))
    }

    /// Abandon any active stream without producing text (e.g. on cancel).
    pub fn cancel_stream(&self) {
        let had_route = self.router.take();
        let had_worker = self.active_stream_worker.load(Ordering::Acquire) != 0;
        if let Some(tx) = had_route {
            let _ = tx.send(StreamCmd::Cancel);
        } else if had_worker {
            self.supervisor.cancel();
        }
        self.stream_active.store(false, Ordering::Release);
    }

    /// Emit a working-phase event to the streaming overlay (spinner + label).
    pub fn emit_stream_working(&self, kind: StreamWorkKind) {
        let _ = self.app_handle.emit(
            "stream-phase-event",
            StreamPhaseEvent {
                phase: StreamPhase::Working,
                kind: Some(kind),
            },
        );
    }

    pub fn transcribe(&self, audio: Vec<f32>) -> Result<String> {
        *self
            .last_resolved_language
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        // Update last activity timestamp
        self.touch_activity();

        let st = std::time::Instant::now();

        debug!("Audio vector length: {}", audio.len());

        if audio.is_empty() {
            debug!("Empty audio vector");
            self.maybe_unload_immediately("empty audio");
            return Ok(String::new());
        }

        // Wait for realtime worker to release the engine if it's mid-transcription.
        // This avoids a race where stop() drops the speech-frame sender and spawns
        // the final transcription while the realtime worker still holds the engine.
        {
            let wait_start = std::time::Instant::now();
            while self.engine_in_use.load(Ordering::Acquire) {
                if wait_start.elapsed() > Duration::from_secs(5) {
                    return Err(anyhow::anyhow!(
                        "Timeout waiting for engine (realtime worker did not release)."
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        // Wait if a background model load is currently running, then check loaded state.
        let info = {
            let mut is_loading = self.is_loading.lock().unwrap();
            while *is_loading {
                is_loading = self.loading_condvar.wait(is_loading).unwrap();
            }

            self.supervisor
                .loaded()
                .ok_or_else(|| anyhow::anyhow!("Model is not loaded for transcription."))?
        };

        let settings = get_settings(&self.app_handle);
        let model_id = self.get_current_model().unwrap_or_default();
        let language_decision = self.resolve_batch_language(&info, &settings, &model_id, &audio);
        let (run_options, custom_words_prompted, runtime_vocabulary) = build_run_options(
            &self.app_handle,
            &settings,
            &info,
            true,
            language_decision.intent(),
        );
        let mark = self.supervisor.cancel_mark();

        let use_chunking = settings.long_form_chunking
            && !info.supports_long_form
            && !info.capabilities.supports_streaming;

        let chunks = if use_chunking {
            let backend = settings.vad_backend;
            let app_handle = self.app_handle.clone();
            let mut chunker = chunking::Chunker::new(Box::new(move || {
                crate::managers::audio::create_detector(backend, &app_handle)
            }));
            chunker.push(audio);
            chunker.finish()
        } else {
            vec![audio]
        };

        self.engine_in_use.store(true, Ordering::Release);
        let mut transcripts = Vec::with_capacity(chunks.len());
        let total_chunks = chunks.len();
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let chunk_start = Instant::now();
            let audio_secs = chunk.len() as f64 / 16_000.0;
            match self
                .supervisor
                .transcribe_since(mark, chunk, run_options.clone())
            {
                Ok(t) => {
                    if total_chunks > 1 {
                        let elapsed_secs = chunk_start.elapsed().as_secs_f64().max(1e-6);
                        info!(
                            "Decoded long-form chunk {}/{} ({:.1}s of audio) in {:.2}s ({:.0}x real time)",
                            idx + 1,
                            total_chunks,
                            audio_secs,
                            elapsed_secs,
                            audio_secs / elapsed_secs
                        );
                    }
                    transcripts.push(t);
                }
                Err(err) => {
                    self.engine_in_use.store(false, Ordering::Release);
                    if self.supervisor.loaded().is_none() {
                        {
                            let mut current_model = self
                                .current_model_id
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            *current_model = None;
                        }
                        let _ = self.app_handle.emit(
                            "model-state-changed",
                            ModelStateEvent {
                                event_type: "unloaded".to_string(),
                                model_id: None,
                                model_name: None,
                                error: Some(err.to_string()),
                            },
                        );
                    }
                    return Err(anyhow::anyhow!(err));
                }
            }
        }
        self.engine_in_use.store(false, Ordering::Release);

        let (raw_text, model_language) = join_chunks(transcripts);
        let final_result = self.post_process_transcript(
            raw_text,
            model_language,
            &language_decision,
            custom_words_prompted,
            &runtime_vocabulary,
        );

        let et = std::time::Instant::now();
        let translation_note = if settings.translate_to_english {
            " (translated)"
        } else {
            ""
        };
        if crate::DEBUG_LOG_TRANSCRIPTION.load(std::sync::atomic::Ordering::Relaxed) {
            info!(
                "Transcription completed in {}ms{}",
                (et - st).as_millis(),
                translation_note
            );

            if final_result.is_empty() {
                info!("Transcription result is empty");
            } else {
                let preview: String = final_result.chars().take(100).collect();
                let suffix = if final_result.chars().count() > 100 {
                    "…"
                } else {
                    ""
                };
                info!(
                    "Transcription result (len={}): {}{}",
                    final_result.chars().count(),
                    preview,
                    suffix
                );
            }
        }

        self.maybe_unload_immediately("transcription");

        Ok(final_result)
    }

    /// How a transcription on `model_id` picks its language, decided before
    /// any audio. Computed fresh each time and never written back to settings,
    /// so the persisted intent survives switching models and back.
    fn language_plan(&self, settings: &AppSettings, model_id: &str, info: &LoadedInfo) -> Plan {
        let model = self.model_manager.get_model_info(model_id);
        crate::language_detection::plan_for(
            settings,
            model.as_ref(),
            info.capabilities.supports_streaming,
        )
    }

    /// Pre-audio language resolution for streaming / live-chunked workers.
    fn resolve_stream_language(
        &self,
        settings: &AppSettings,
        model_id: &str,
        info: &LoadedInfo,
    ) -> LanguageDecision {
        match self.language_plan(settings, model_id, info) {
            Plan::Fixed { language, source } => LanguageDecision {
                language: Some(language),
                source,
            },
            Plan::Native => LanguageDecision {
                language: None,
                source: LanguageSource::Model,
            },
            Plan::Detect {
                languages,
                fallback,
                ..
            } => LanguageDecision {
                language: match fallback {
                    DetectFallback::FirstLanguage => languages.first().cloned(),
                    DetectFallback::Native => None,
                },
                source: LanguageSource::Fallback,
            },
        }
    }

    /// Resolves the language plan against captured `audio` (running the
    /// standalone detector only when `Plan::Detect` needs it).
    fn resolve_batch_language(
        &self,
        info: &LoadedInfo,
        settings: &AppSettings,
        model_id: &str,
        audio: &[f32],
    ) -> LanguageDecision {
        let plan = self.language_plan(settings, model_id, info);
        let speech = if !plan.detects() {
            Some(Vec::new())
        } else if self.model_manager.language_detector_path().is_some() {
            Some(self.detection_speech(settings, audio))
        } else {
            None
        };
        let decision = plan.decide(speech.as_deref(), |speech, allowed| {
            let path = self
                .model_manager
                .language_detector_path()
                .ok_or(IdentifyError::Missing)?;
            self.language_detector
                .identify(&path, speech, allowed)
                .map_err(IdentifyError::Failed)
        });
        info!(
            "Transcription language: {} ({:?})",
            decision.intent(),
            decision.source
        );
        decision
    }

    /// The first window of speech in `audio`: silence is cut out by smoothed
    /// VAD first, independent of `vad_enabled`, so the window is all speech.
    fn detection_speech(&self, settings: &AppSettings, audio: &[f32]) -> Vec<f32> {
        crate::managers::audio::create_smoothed_detector(settings.vad_backend, &self.app_handle)
            .and_then(|mut vad| {
                speech_head(
                    &mut vad,
                    audio,
                    settings.language_detection_window_samples(),
                )
            })
            .unwrap_or_else(|e| {
                warn!("Language detection: VAD failed: {e:#}");
                Vec::new()
            })
    }

    /// Shared text post-processing chain for raw engine output: hotword
    /// force-replacements → custom-word correction → evidence-gated filler
    /// removal → normalization → optional auto-punctuation. Used by both the
    /// batch path and finalized live streams so the two outputs stay identical.
    fn post_process_transcript(
        &self,
        raw_text: String,
        model_language: Option<String>,
        language_decision: &LanguageDecision,
        _custom_words_as_prompt: bool,
        runtime_vocabulary: &[String],
    ) -> String {
        let settings = get_settings(&self.app_handle);

        // Discard silence/noise prompt-echo hallucinations where the model simply
        // echoed back the injected vocabulary list or repeated a single term.
        if is_vocabulary_echo_hallucination(&raw_text, runtime_vocabulary) {
            info!(
                "Discarding vocabulary-echo ASR hallucination: {:?}",
                raw_text
            );
            return String::new();
        }

        // Apply hotword force replacements on the raw engine output BEFORE any
        // downstream text processing. This keeps the invariant: whatever the
        // ASR produced, force-replace runs first so custom_words matching,
        // filler filtering, punctuation, history persistence, and post-process
        // all see the already-substituted text.
        let raw_text = crate::managers::hotword::apply_force_replacements_via_state(
            &self.app_handle,
            raw_text,
        );

        // Apply fuzzy word correction whenever custom words are configured —
        // even if words were also passed to the ASR vocabulary prompt, since
        // prompting boosts recall while fuzzy correction fixes near-miss spelling.
        let corrected_result = if !settings.custom_words.is_empty() {
            apply_custom_words(
                &raw_text,
                &settings.custom_words,
                settings.word_correction_threshold,
            )
        } else {
            raw_text
        };

        // Two-tier filler removal driven by an output-language evidence chain
        // (upstream #1738 / #2331): an explicit/resolved user selection
        // outranks model/detector audio LID, which outranks text detection;
        // Unknown fails closed to universal-only fillers.
        let resolved_hint = normalize_language(language_decision.intent());
        let language_evidence = match language_decision.source {
            LanguageSource::Selected => match resolved_hint {
                Some(lang) => OutputLanguageEvidence::UserSelected(lang),
                None => match model_language {
                    Some(lang) => OutputLanguageEvidence::ModelDetected(lang),
                    None => match detect_output_language(&corrected_result, &[]) {
                        Some(lang) => OutputLanguageEvidence::TextDetected(lang),
                        None => OutputLanguageEvidence::Unknown,
                    },
                },
            },
            LanguageSource::Detected | LanguageSource::Model | LanguageSource::Fallback => {
                match model_language.or(resolved_hint) {
                    Some(lang) => OutputLanguageEvidence::ModelDetected(lang),
                    None => match detect_output_language(&corrected_result, &[]) {
                        Some(lang) => OutputLanguageEvidence::TextDetected(lang),
                        None => OutputLanguageEvidence::Unknown,
                    },
                }
            }
        };
        let resolved_for_history = match &language_evidence {
            OutputLanguageEvidence::UserSelected(lang)
            | OutputLanguageEvidence::ModelConstrained(lang)
            | OutputLanguageEvidence::ModelDetected(lang)
            | OutputLanguageEvidence::TextDetected(lang) => Some(lang.clone()),
            OutputLanguageEvidence::TranslatedToEnglish => Some("en".to_string()),
            OutputLanguageEvidence::Unknown => None,
        };
        *self
            .last_resolved_language
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = resolved_for_history;

        let without_fillers = remove_filler_words(
            &corrected_result,
            &language_evidence,
            &settings.custom_filler_words,
            settings.filler_word_removal_enabled,
        );
        let filtered_result =
            discard_punctuation_only(normalize_transcription_output(&without_fillers));
        if filtered_result.is_empty() {
            return filtered_result;
        }

        // Punctuation post-processing: when enabled, apply the standalone
        // CT-Transformer punct model to format the text with proper punctuation.
        // This is independent of the ASR engine — some models (e.g. Moonshine)
        // emit no punctuation, so this restores it on the raw transcript. The
        // punct model is lazy-loaded on first use; failures fall back to the
        // unpunctuated text without crashing.
        if settings.punctuation_enabled && !filtered_result.trim().is_empty() {
            if should_skip_auto_punctuation(&filtered_result) {
                debug!(
                    "Skipping auto-punctuation because transcript already looks punctuated: {}",
                    filtered_result
                );
                return if settings.spoken_formatting_enabled {
                    apply_spoken_formatting(&filtered_result)
                } else {
                    filtered_result
                };
            }
            let punct_model_id = &settings.punctuation_model;
            if !punct_model_id.is_empty() {
                if let Some(model_info) = self.model_manager.get_model_info(punct_model_id) {
                    if model_info.is_downloaded {
                        if let Ok(model_dir) = self.model_manager.get_model_path(punct_model_id) {
                            let mut punct_guard =
                                self.punct_model.lock().unwrap_or_else(|e| e.into_inner());
                            if punct_guard.is_none() {
                                info!(
                                    "Loading punctuation model '{}' (first use)...",
                                    punct_model_id
                                );
                                match transcribe_rs::punct::PunctModel::new(&model_dir) {
                                    Ok(model) => {
                                        *punct_guard = Some(model);
                                    }
                                    Err(e) => {
                                        warn!("Failed to load punctuation model: {}", e);
                                    }
                                }
                            }
                            if let Some(ref mut punct) = *punct_guard {
                                let punctuated = punct.add_punctuation(&filtered_result);
                                if punctuated != filtered_result {
                                    info!(
                                        "Auto-punctuation applied: [{}] -> [{}]",
                                        filtered_result, punctuated
                                    );
                                }
                                return if settings.spoken_formatting_enabled {
                                    apply_spoken_formatting(&punctuated)
                                } else {
                                    punctuated
                                };
                            }
                        }
                    }
                }
            }
        }
        if settings.spoken_formatting_enabled {
            apply_spoken_formatting(&filtered_result)
        } else {
            filtered_result
        }
    }

    /// Try to apply punctuation non-blockingly. Returns `None` if model not loaded or busy.
    pub fn try_add_punctuation(&self, text: &str) -> Option<String> {
        let settings = get_settings(&self.app_handle);
        if !settings.punctuation_enabled {
            return None;
        }
        if should_skip_auto_punctuation(text) {
            return Some(text.to_string());
        }
        if let Ok(mut guard) = self.punct_model.try_lock() {
            if let Some(ref mut punct) = *guard {
                return Some(punct.add_punctuation(text));
            }
        }
        None
    }

    /// Pre-load the punctuation model so it's ready when needed.
    pub fn ensure_punct_model_loaded(&self) {
        let settings = get_settings(&self.app_handle);
        if !settings.punctuation_enabled {
            return;
        }
        let punct_model_id = &settings.punctuation_model;
        if punct_model_id.is_empty() {
            return;
        }
        let model_info = match self.model_manager.get_model_info(punct_model_id) {
            Some(info) if info.is_downloaded => info,
            _ => return,
        };
        let model_dir = match self.model_manager.get_model_path(punct_model_id) {
            Ok(dir) => dir,
            Err(_) => return,
        };
        let mut punct_guard = self.punct_model.lock().unwrap_or_else(|e| e.into_inner());
        if punct_guard.is_some() {
            return;
        }
        info!("Pre-loading punctuation model for realtime preview...");
        match transcribe_rs::punct::PunctModel::new(&model_dir) {
            Ok(model) => {
                *punct_guard = Some(model);
                info!(
                    "Punctuation model '{}' pre-loaded successfully",
                    model_info.name
                );
            }
            Err(e) => {
                warn!("Failed to pre-load punctuation model: {}", e);
            }
        }
    }

    /// Non-blocking transcription for realtime preview.
    /// Returns `None` immediately if the engine is busy, not loaded, or audio is empty.
    /// Does not wait for model loading, update last_activity, or trigger auto-unload.
    pub fn try_transcribe_raw(&self, audio: Vec<f32>) -> Option<String> {
        if audio.is_empty() {
            return None;
        }
        if self.active_stream_worker.load(Ordering::Acquire) != 0 {
            return None;
        }
        if self
            .engine_in_use
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }

        let info = match self.supervisor.loaded() {
            Some(info) => info,
            None => {
                self.engine_in_use.store(false, Ordering::Release);
                return None;
            }
        };

        let run_options = RunOptions {
            timestamps: info.capabilities.max_timestamp_kind,
            ..Default::default()
        };

        let result = self.supervisor.transcribe(audio, run_options);
        self.engine_in_use.store(false, Ordering::Release);

        match result {
            Ok(transcription) => {
                let text = transcription.text.trim().to_string();
                if text.is_empty() {
                    None
                } else {
                    Some(text)
                }
            }
            Err(e) => {
                warn!("Realtime transcription error: {}", e);
                None
            }
        }
    }
}

impl Drop for TranscriptionManager {
    fn drop(&mut self) {
        // Only shut down if this is the last clone
        if Arc::strong_count(&self.shutdown_signal) > 1 {
            return;
        }

        debug!("Shutting down TranscriptionManager");

        // Signal the watcher thread to shutdown
        self.shutdown_signal.store(true, Ordering::Relaxed);

        // Wait for the thread to finish gracefully
        if let Some(handle) = self.watcher_handle.lock().unwrap().take() {
            if let Err(e) = handle.join() {
                warn!("Failed to join idle watcher thread: {:?}", e);
            } else {
                debug!("Idle watcher thread joined successfully");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Accelerator / GPU device settings
// ---------------------------------------------------------------------------

/// Apply the user's accelerator preferences to the transcribe-rs global atomics.
/// Called on startup and whenever the user changes the setting.
pub fn apply_accelerator_settings(_app: &tauri::AppHandle) {
    // transcribe.cpp selects its compute backend at model-load time (Metal on
    // macOS via the "metal" feature); there is no global accelerator toggle to
    // apply here, so this is a no-op retained for call-site compatibility.
}

#[derive(Serialize, Clone, Debug, specta::Type)]
pub struct GpuDeviceOption {
    pub id: i32,
    pub name: String,
    pub total_vram_mb: usize,
}

static GPU_DEVICES: std::sync::OnceLock<Vec<GpuDeviceOption>> = std::sync::OnceLock::new();

fn cached_gpu_devices() -> &'static [GpuDeviceOption] {
    GPU_DEVICES.get_or_init(|| {
        let gpu_allowed = cfg!(any(
            target_os = "windows",
            target_os = "linux",
            all(target_os = "macos", target_arch = "aarch64")
        ));
        EngineSupervisor::new(gpu_allowed)
            .devices()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.device_type != DeviceType::Cpu)
            .map(|d| GpuDeviceOption {
                id: d.index.map(|i| i as i32).unwrap_or(-1),
                name: d.label().to_string(),
                total_vram_mb: (d.memory_total / (1024 * 1024)) as usize,
            })
            .collect()
    })
}

#[derive(Serialize, Clone, Debug, specta::Type)]
pub struct AvailableAccelerators {
    pub whisper: Vec<String>,
    pub ort: Vec<String>,
    pub gpu_devices: Vec<GpuDeviceOption>,
}

/// Return which accelerators are compiled into this build.
pub fn get_available_accelerators() -> AvailableAccelerators {
    // transcribe.cpp uses a single unified backend chosen at load time; the
    // legacy whisper/ORT accelerator toggles no longer apply. We still surface
    // the discovered GPU devices for display.
    AvailableAccelerators {
        whisper: vec!["auto".to_string(), "cpu".to_string(), "gpu".to_string()],
        ort: Vec::new(),
        gpu_devices: cached_gpu_devices().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::{ends_with_sentence_punctuation, should_skip_auto_punctuation};

    #[test]
    fn detects_sentence_end_even_with_closing_quotes() {
        assert!(ends_with_sentence_punctuation("你好。"));
        assert!(ends_with_sentence_punctuation("你好。\""));
        assert!(ends_with_sentence_punctuation("你好。）」"));
    }

    #[test]
    fn skips_when_text_already_ends_cleanly() {
        assert!(should_skip_auto_punctuation("今天天气不错。"));
        assert!(should_skip_auto_punctuation("Hello, world."));
        assert!(should_skip_auto_punctuation("可以开始了吗？"));
    }
    #[test]
    fn skips_when_internal_punctuation_is_already_natural() {
        assert!(should_skip_auto_punctuation("你好，世界。欢迎使用。"));
        assert!(should_skip_auto_punctuation(
            "第一点：买菜；第二点：做饭；第三点：洗碗"
        ));
    }

    #[test]
    fn keeps_unpunctuated_text_eligible_for_model_processing() {
        assert!(!should_skip_auto_punctuation("今天天气不错我们出去走走"));
        assert!(!should_skip_auto_punctuation("hello world this is a test"));
        assert!(!should_skip_auto_punctuation("你好，今天怎么样"));
    }
}

#[cfg(test)]
mod stream_tests {
    use super::{drain_until_finalize, StreamCmd, StreamRouter};
    use std::sync::mpsc;

    #[test]
    fn router_feed_is_noop_until_open() {
        let router = StreamRouter::new();
        assert!(!router.is_open());
        // Must not panic or buffer with no channel present.
        router.feed(&[0.0f32; 160]);

        let rx = router.open();
        assert!(router.is_open());
        router.feed(&[0.0f32; 160]);
        assert!(matches!(
            rx.recv().unwrap(),
            StreamCmd::Feed(ref pcm) if pcm.len() == 160
        ));
    }

    #[test]
    fn take_closes_channel_and_yields_sender() {
        let router = StreamRouter::new();
        let _rx = router.open();
        let tx = router.take().expect("sender present while open");
        assert!(!router.is_open());
        // Feeds after take are dropped (single relaxed load path).
        router.feed(&[0.0f32; 160]);
        assert!(matches!(tx.send(StreamCmd::Cancel), Ok(())));
    }

    #[test]
    fn clear_drops_channel_without_commands() {
        let router = StreamRouter::new();
        let rx = router.open();
        router.clear();
        assert!(!router.is_open());
        // Sender was dropped → receiver sees disconnect.
        assert!(rx.recv().is_err());
    }

    #[test]
    fn drain_replies_none_so_caller_falls_back_to_batch() {
        let router = StreamRouter::new();
        let rx = router.open();
        let tx = router.tx.lock().unwrap().clone().unwrap();

        let drain = std::thread::spawn(move || drain_until_finalize(rx));

        router.feed(&[0.0f32; 160]);
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(StreamCmd::Finalize(reply_tx)).unwrap();

        assert!(reply_rx.recv().unwrap().is_none());
        drain.join().unwrap();
    }

    #[test]
    fn drain_exits_on_cancel_without_replying() {
        let router = StreamRouter::new();
        let rx = router.open();
        let tx = router.tx.lock().unwrap().clone().unwrap();

        let drain = std::thread::spawn(move || drain_until_finalize(rx));
        tx.send(StreamCmd::Cancel).unwrap();
        drain.join().unwrap();
    }

    #[test]
    fn resolved_history_language_replaces_auto_when_detected() {
        use super::resolved_history_language;
        assert_eq!(
            resolved_history_language("auto", Some("zh".to_string())),
            "zh"
        );
        assert_eq!(resolved_history_language("auto", None), "auto");
        assert_eq!(
            resolved_history_language("auto", Some("auto".to_string())),
            "auto"
        );
        assert_eq!(
            resolved_history_language("zh-Hant", Some("zh".to_string())),
            "zh-Hant"
        );
    }

    #[test]
    fn discard_punctuation_only_treats_lone_symbols_as_empty() {
        use super::discard_punctuation_only;
        assert_eq!(discard_punctuation_only(".".to_string()), "");
        assert_eq!(discard_punctuation_only("  ?! 。 ".to_string()), "");
        assert_eq!(discard_punctuation_only("Hello.".to_string()), "Hello.");
        assert_eq!(discard_punctuation_only("你好。".to_string()), "你好。");
    }
}
