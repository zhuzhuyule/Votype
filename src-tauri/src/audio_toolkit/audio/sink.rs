use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use handy_recorder::{AudioChunk, Sink};

use crate::audio_toolkit::{
    audio::{AudioInputEnhancer, AudioVisualiser},
    constants,
    vad::{VadFrame, VoiceActivityDetector},
};

/// How 16 kHz mono frames should be filtered for one recording session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VadPolicy {
    /// Bypass VAD and forward every frame.
    Disabled,
    /// Current offline-tuned VAD profile.
    Offline,
    /// VAD profile with a longer post-speech tail for streaming-capable models.
    Streaming,
}

/// A single VAD engine plus the two hangover-tail lengths its smoothing wrapper
/// should use.
pub struct CaptureVad {
    detector: Box<dyn VoiceActivityDetector>,
    offline_hangover_frames: usize,
    streaming_hangover_frames: usize,
}

impl CaptureVad {
    pub fn new(
        detector: Box<dyn VoiceActivityDetector>,
        offline_hangover_frames: usize,
        streaming_hangover_frames: usize,
    ) -> Self {
        assert!(
            detector.frame_samples() > 0,
            "VAD frame size must be non-zero"
        );
        Self {
            detector,
            offline_hangover_frames,
            streaming_hangover_frames,
        }
    }

    /// Samples per detector frame; the recorder delivers chunks of this size.
    pub fn frame_samples(&self) -> usize {
        self.detector.frame_samples()
    }

    /// Post-speech hangover tail (in detector frames) for the given policy.
    fn hangover_for(&self, policy: VadPolicy) -> usize {
        match policy {
            VadPolicy::Streaming => self.streaming_hangover_frames,
            VadPolicy::Offline | VadPolicy::Disabled => self.offline_hangover_frames,
        }
    }
}

/// Receives spectrum levels for the recording overlay.
pub type LevelCallback = Arc<dyn Fn(Vec<f32>) + Send + Sync + 'static>;
/// Receives each 16 kHz mono frame that passes the recording's VAD policy, in
/// order.
pub type AudioFrameCallback = Arc<dyn Fn(&[f32]) + Send + Sync + 'static>;

/// What a finished recording hands back.
pub struct CapturedAudio {
    /// 16 kHz mono samples that passed the VAD policy.
    pub samples: Vec<f32>,
    /// Every sample received (pre-VAD) was exactly zero, e.g. a muted mic.
    pub input_silent: bool,
    /// The detector the recording borrowed, for the next one.
    pub vad: CaptureVad,
}

/// One recording's consumer of 16 kHz mono audio from handy-recorder.
pub struct CaptureSink {
    vad: CaptureVad,
    policy: VadPolicy,
    visualizer: AudioVisualiser,
    on_levels: LevelCallback,
    on_audio: AudioFrameCallback,
    ready: Option<mpsc::Sender<()>>,
    samples: Vec<f32>,
    heard_sound: bool,
    skip_remaining: usize,
    pre_roll: Option<Vec<f32>>,
    auto_enhance_flag: Option<Arc<AtomicBool>>,
    enhancer: AudioInputEnhancer,
    enhanced_buf: Vec<f32>,
}

const VISUALIZER_WINDOW: usize = 512;
const VISUALIZER_BUCKETS: usize = 16;

impl CaptureSink {
    pub fn new(
        mut vad: CaptureVad,
        policy: VadPolicy,
        on_levels: LevelCallback,
        on_audio: AudioFrameCallback,
        ready: mpsc::Sender<()>,
    ) -> Self {
        if policy != VadPolicy::Disabled {
            let hangover = vad.hangover_for(policy);
            vad.detector.set_hangover_frames(hangover);
            vad.detector.reset();
        }
        Self {
            vad,
            policy,
            visualizer: AudioVisualiser::new(
                constants::WHISPER_SAMPLE_RATE,
                VISUALIZER_WINDOW,
                VISUALIZER_BUCKETS,
                400.0,
                4000.0,
            ),
            on_levels,
            on_audio,
            ready: Some(ready),
            samples: Vec::new(),
            heard_sound: false,
            skip_remaining: 0,
            pre_roll: None,
            auto_enhance_flag: None,
            enhancer: AudioInputEnhancer::new(),
            enhanced_buf: Vec::new(),
        }
    }

    pub fn with_auto_enhance_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.auto_enhance_flag = Some(flag);
        self
    }

    pub fn with_skip_frames(mut self, skip_frames: usize) -> Self {
        self.skip_remaining = skip_frames;
        self
    }

    /// Attach chronologically ordered 16 kHz mono pre-roll samples captured
    /// immediately before recording started (e.g. from `AlwaysOn` standby).
    /// Flushed once before the first non-skipped live chunk.
    pub fn with_pre_roll(mut self, samples: Vec<f32>) -> Self {
        if !samples.is_empty() {
            self.pre_roll = Some(samples);
        }
        self
    }

    pub fn into_vad(self) -> CaptureVad {
        self.vad
    }

    pub fn finish(self) -> CapturedAudio {
        if self.policy != VadPolicy::Disabled {
            if let Some(report) = self.vad.detector.tail_report() {
                log::debug!(
                    "VAD at stop: withheld tail {} frames (~{}ms, {} voiced), in_speech={}, onset_counter={}, hangover_counter={}",
                    report.withheld_frames,
                    report.withheld_frames * self.vad.frame_samples() * 1000
                        / constants::WHISPER_SAMPLE_RATE as usize,
                    report.withheld_voiced_frames,
                    report.in_speech,
                    report.onset_counter,
                    report.hangover_counter
                );
            }
        }
        CapturedAudio {
            samples: self.samples,
            input_silent: self.ready.is_none() && !self.heard_sound,
            vad: self.vad,
        }
    }

    fn emit(samples: &mut Vec<f32>, on_audio: &AudioFrameCallback, frame: &[f32]) {
        samples.extend_from_slice(frame);
        on_audio(frame);
    }

    fn process_audio_frame(&mut self, frame: &[f32], valid_frames: usize) {
        let enhance = self
            .auto_enhance_flag
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed));

        let full_frame: &[f32] = if enhance {
            self.enhanced_buf.clear();
            self.enhanced_buf.extend_from_slice(frame);
            self.enhancer.process(&mut self.enhanced_buf);
            &self.enhanced_buf
        } else {
            frame
        };

        if self.policy == VadPolicy::Disabled {
            Self::emit(
                &mut self.samples,
                &self.on_audio,
                &full_frame[..valid_frames],
            );
            return;
        }

        match self
            .vad
            .detector
            .push_frame(full_frame)
            .unwrap_or(VadFrame::Speech(full_frame))
        {
            VadFrame::Speech(out) => Self::emit(&mut self.samples, &self.on_audio, out),
            VadFrame::Noise => {}
        }
    }

    fn flush_pre_roll(&mut self) {
        let Some(pre_roll) = self.pre_roll.take() else {
            return;
        };
        if pre_roll.is_empty() {
            return;
        }
        if !self.heard_sound && pre_roll.iter().any(|&s| s != 0.0) {
            self.heard_sound = true;
        }

        let frame_samples = self.vad.frame_samples();
        if self.policy == VadPolicy::Disabled {
            for slice in pre_roll.chunks(frame_samples) {
                self.process_audio_frame(slice, slice.len());
            }
        } else {
            // VAD backends require exact `frame_samples` frames. If standby
            // stop left a partial frame, drop from the oldest front so the
            // newest samples right before the hotkey stay contiguous with the
            // first live chunk.
            let start = pre_roll.len() % frame_samples;
            for frame in pre_roll[start..].chunks_exact(frame_samples) {
                self.process_audio_frame(frame, frame_samples);
            }
        }
    }
}

impl Sink for CaptureSink {
    fn process_chunk(&mut self, chunk: AudioChunk<'_>) {
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        if !self.heard_sound && !chunk.is_digital_silence() {
            self.heard_sound = true;
        }

        // The meter always reflects the raw device signal before AGC.
        let real = &chunk.samples[..chunk.valid_frames];
        if let Some(levels) = self.visualizer.feed(real) {
            (self.on_levels)(levels);
        }

        if self.skip_remaining > 0 {
            self.skip_remaining -= 1;
            return;
        }

        self.flush_pre_roll();
        self.process_audio_frame(chunk.samples, chunk.valid_frames);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod preroll_tests {
    use super::*;
    use crate::audio_toolkit::vad::SmoothedVad;
    use std::sync::Mutex;

    struct EnergyThresholdVad {
        frame_samples: usize,
        threshold: f32,
    }

    impl VoiceActivityDetector for EnergyThresholdVad {
        fn frame_samples(&self) -> usize {
            self.frame_samples
        }

        fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> anyhow::Result<VadFrame<'a>> {
            if frame.iter().any(|&s| s.abs() >= self.threshold) {
                Ok(VadFrame::Speech(frame))
            } else {
                Ok(VadFrame::Noise)
            }
        }
    }

    fn make_smoothed_sink(
        frame_samples: usize,
        prefill_frames: usize,
        onset_frames: usize,
        policy: VadPolicy,
    ) -> (CaptureSink, Arc<Mutex<Vec<f32>>>) {
        let inner = Box::new(EnergyThresholdVad {
            frame_samples,
            threshold: 0.5,
        });
        let smoothed = SmoothedVad::new(inner, prefill_frames, 2, onset_frames);
        let fed = Arc::new(Mutex::new(Vec::new()));
        let on_audio: AudioFrameCallback = {
            let fed = Arc::clone(&fed);
            Arc::new(move |frame: &[f32]| fed.lock().unwrap().extend_from_slice(frame))
        };
        let on_levels: LevelCallback = Arc::new(|_| {});
        let (ready_tx, _ready_rx) = mpsc::channel();
        let sink = CaptureSink::new(
            CaptureVad::new(Box::new(smoothed), 2, 4),
            policy,
            on_levels,
            on_audio,
            ready_tx,
        );
        (sink, fed)
    }

    fn live_chunk(samples: &[f32]) -> AudioChunk<'_> {
        AudioChunk {
            samples,
            sample_rate: 16_000,
            channels: 1,
            valid_frames: samples.len(),
        }
    }

    #[test]
    fn preroll_prepends_chronologically_with_disabled_vad() {
        let (sink, fed) = make_smoothed_sink(4, 3, 2, VadPolicy::Disabled);
        let mut sink = sink.with_pre_roll(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);

        sink.process_chunk(live_chunk(&[7.0, 8.0, 9.0, 10.0]));
        sink.process_chunk(live_chunk(&[11.0, 12.0, 13.0, 14.0]));

        let expected = vec![
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0,
        ];
        assert_eq!(*fed.lock().unwrap(), expected);
        assert_eq!(sink.finish().samples, expected);
    }

    #[test]
    fn preroll_coordinates_with_smoothed_vad_without_duplication_or_clipping() {
        // 4-sample frames, prefill=3 frames, onset=2 frames
        let (sink, fed) = make_smoothed_sink(4, 3, 2, VadPolicy::Offline);
        // Pre-roll: 1 silent frame followed by 1 speech frame right before hotkey
        let pre_roll = vec![
            0.0, 0.0, 0.0, 0.0, // frame 0 (silence)
            1.0, 1.0, 1.0, 1.0, // frame 1 (speech onset 1/2 right before hotkey)
        ];
        let mut sink = sink.with_pre_roll(pre_roll);

        // Live frame 2 completes onset (2/2) -> SmoothedVad emits [frame 0, frame 1, frame 2] ONCE!
        sink.process_chunk(live_chunk(&[2.0, 2.0, 2.0, 2.0]));
        // Live frame 3 continues speech -> emitted ONCE!
        sink.process_chunk(live_chunk(&[3.0, 3.0, 3.0, 3.0]));

        let expected = vec![
            0.0, 0.0, 0.0, 0.0, // pre-roll silence (prefill)
            1.0, 1.0, 1.0, 1.0, // pre-roll first syllable
            2.0, 2.0, 2.0, 2.0, // live chunk 0
            3.0, 3.0, 3.0, 3.0, // live chunk 1
        ];
        assert_eq!(*fed.lock().unwrap(), expected);
        assert_eq!(sink.finish().samples, expected);
    }

    #[test]
    fn preroll_unaligned_trims_oldest_front_not_newest_tail_under_vad() {
        let (sink, _) = make_smoothed_sink(4, 2, 1, VadPolicy::Offline);
        // 6 samples with frame_samples=4 -> oldest 2 samples [0.1, 0.2] dropped,
        // newest 4 samples [1.0, 1.1, 1.2, 1.3] kept right before live chunk!
        let mut sink = sink.with_pre_roll(vec![0.1, 0.2, 1.0, 1.1, 1.2, 1.3]);
        sink.process_chunk(live_chunk(&[2.0, 2.1, 2.2, 2.3]));

        let expected = vec![1.0, 1.1, 1.2, 1.3, 2.0, 2.1, 2.2, 2.3];
        assert_eq!(sink.finish().samples, expected);
    }

    #[test]
    fn preroll_is_not_eaten_by_skip_frames() {
        let (sink, _) = make_smoothed_sink(4, 2, 1, VadPolicy::Disabled);
        let mut sink = sink
            .with_skip_frames(1)
            .with_pre_roll(vec![1.0, 2.0, 3.0, 4.0]);

        // First live chunk skipped, pre-roll preserved
        sink.process_chunk(live_chunk(&[9.0, 9.0, 9.0, 9.0]));
        // Second live chunk triggers one-shot pre-roll flush + live audio
        sink.process_chunk(live_chunk(&[5.0, 6.0, 7.0, 8.0]));

        assert_eq!(
            sink.finish().samples,
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
        );
    }

    #[test]
    fn silent_preroll_with_no_speech_emits_nothing_under_vad() {
        let (sink, _) = make_smoothed_sink(4, 3, 2, VadPolicy::Offline);
        let mut sink = sink.with_pre_roll(vec![0.0; 12]);
        sink.process_chunk(live_chunk(&[0.0; 4]));
        sink.process_chunk(live_chunk(&[0.0; 4]));

        let captured = sink.finish();
        assert!(captured.samples.is_empty());
        assert!(captured.input_silent);
    }
}
