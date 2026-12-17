use std::collections::VecDeque;

/// Cross-platform pure-Rust VAD trait (no C++/ONNX dependency in `votype-core`).
pub trait VadEngine: Send {
    fn frame_samples(&self) -> usize;
    fn is_speech(&mut self, frame: &[f32]) -> bool;
    fn reset(&mut self);
}

/// Lightweight energy + adaptive noise-floor VAD operating on 16 kHz mono frames.
#[derive(Debug, Clone)]
pub struct EnergyVad {
    frame_samples: usize,
    base_threshold_rms: f32,
    noise_floor_rms: f32,
    snr_ratio: f32,
}

impl EnergyVad {
    pub fn new(frame_samples: usize, base_threshold_rms: f32) -> Self {
        Self {
            frame_samples: frame_samples.max(64),
            base_threshold_rms: base_threshold_rms.max(0.002),
            noise_floor_rms: base_threshold_rms * 0.5,
            snr_ratio: 2.2,
        }
    }

    pub fn frame_rms(frame: &[f32]) -> f32 {
        if frame.is_empty() {
            return 0.0;
        }
        let sum_sq: f32 = frame.iter().map(|&x| x * x).sum();
        (sum_sq / frame.len() as f32).sqrt()
    }
}

impl Default for EnergyVad {
    fn default() -> Self {
        // 30 ms @ 16 kHz = 480 samples
        Self::new(480, 0.012)
    }
}

impl VadEngine for EnergyVad {
    fn frame_samples(&self) -> usize {
        self.frame_samples
    }

    fn is_speech(&mut self, frame: &[f32]) -> bool {
        let rms = Self::frame_rms(frame);
        let dynamic_threshold =
            (self.noise_floor_rms * self.snr_ratio).max(self.base_threshold_rms);
        let speech = rms >= dynamic_threshold;
        if !speech {
            self.noise_floor_rms = self.noise_floor_rms * 0.95 + rms * 0.05;
        }
        speech
    }

    fn reset(&mut self) {
        self.noise_floor_rms = self.base_threshold_rms * 0.5;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadDecision {
    Silence,
    SpeechStart,
    SpeechContinue,
    SpeechEnd,
}

/// Smoothed VAD wrapper with onset hysteresis, prefill ring, and hangover tail
/// to prevent clipping speech starts or cutting off quiet endings.
pub struct SmoothedVad<V: VadEngine> {
    inner: V,
    onset_frames: usize,
    hangover_frames: usize,
    prefill_frames: usize,
    in_speech: bool,
    consecutive_voiced: usize,
    hangover_left: usize,
    prefill: VecDeque<Vec<f32>>,
}

impl<V: VadEngine> SmoothedVad<V> {
    pub fn new(
        inner: V,
        onset_frames: usize,
        hangover_frames: usize,
        prefill_frames: usize,
    ) -> Self {
        Self {
            inner,
            onset_frames: onset_frames.max(1),
            hangover_frames,
            prefill_frames,
            in_speech: false,
            consecutive_voiced: 0,
            hangover_left: 0,
            prefill: VecDeque::with_capacity(prefill_frames + 1),
        }
    }

    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    /// Processes a single frame and returns `(decision, emitted_samples)`.
    pub fn process_frame(&mut self, frame: &[f32]) -> (VadDecision, Vec<f32>) {
        let voiced = self.inner.is_speech(frame);
        if self.in_speech {
            if voiced {
                self.hangover_left = self.hangover_frames;
                return (VadDecision::SpeechContinue, frame.to_vec());
            }
            if self.hangover_left > 0 {
                self.hangover_left -= 1;
                return (VadDecision::SpeechContinue, frame.to_vec());
            }
            self.in_speech = false;
            self.consecutive_voiced = 0;
            return (VadDecision::SpeechEnd, frame.to_vec());
        }

        // Not currently in speech: keep prefill ring updated
        if self.prefill_frames > 0 {
            if self.prefill.len() == self.prefill_frames {
                self.prefill.pop_front();
            }
            self.prefill.push_back(frame.to_vec());
        }

        if voiced {
            self.consecutive_voiced += 1;
            if self.consecutive_voiced >= self.onset_frames {
                self.in_speech = true;
                self.hangover_left = self.hangover_frames;
                let mut out = Vec::new();
                while let Some(buf) = self.prefill.pop_front() {
                    out.extend_from_slice(&buf);
                }
                if out.is_empty() {
                    out.extend_from_slice(frame);
                }
                return (VadDecision::SpeechStart, out);
            }
        } else {
            self.consecutive_voiced = 0;
        }

        (VadDecision::Silence, Vec::new())
    }

    pub fn reset(&mut self) {
        self.inner.reset();
        self.in_speech = false;
        self.consecutive_voiced = 0;
        self.hangover_left = 0;
        self.prefill.clear();
    }
}

/// Scans a 16 kHz mono recording and returns midpoint timestamps (in ms) of distinct
/// internal pauses lasting at least `min_pause_ms` between voiced speech segments.
/// Used to give LLMs structural paragraphing cues on long dictations.
pub fn detect_long_pauses(samples_16k: &[f32], min_pause_ms: u64) -> Vec<u64> {
    const FRAME: usize = 480; // 30 ms @ 16 kHz
    if samples_16k.len() < FRAME * 4 || min_pause_ms < 200 {
        return Vec::new();
    }
    let min_pause_frames = (min_pause_ms as usize).div_ceil(30);
    let mut vad = EnergyVad::new(FRAME, 0.008);
    let mut pauses = Vec::new();
    let mut seen_speech = false;
    let mut silence_start: Option<usize> = None;

    for (idx, chunk) in samples_16k.as_chunks::<FRAME>().0.iter().enumerate() {
        let voiced = vad.is_speech(chunk);
        if voiced {
            if let Some(s_start) = silence_start.take() {
                let gap = idx.saturating_sub(s_start);
                if seen_speech && gap >= min_pause_frames {
                    let mid_frame = s_start + gap / 2;
                    pauses.push((mid_frame as u64) * 30);
                }
            }
            seen_speech = true;
        } else if seen_speech && silence_start.is_none() {
            silence_start = Some(idx);
        }
    }
    pauses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothed_vad_detects_speech_with_prefill_and_hangover() {
        let vad = EnergyVad::new(160, 0.02);
        let mut smoothed = SmoothedVad::new(vad, 2, 2, 2);

        let silence = vec![0.001f32; 160];
        let speech = vec![0.15f32; 160];

        assert_eq!(smoothed.process_frame(&silence).0, VadDecision::Silence);
        assert_eq!(smoothed.process_frame(&speech).0, VadDecision::Silence);

        let (dec, emitted) = smoothed.process_frame(&speech);
        assert_eq!(dec, VadDecision::SpeechStart);
        assert_eq!(emitted.len(), 320);

        assert_eq!(
            smoothed.process_frame(&silence).0,
            VadDecision::SpeechContinue
        );
        assert_eq!(
            smoothed.process_frame(&silence).0,
            VadDecision::SpeechContinue
        );
        assert_eq!(smoothed.process_frame(&silence).0, VadDecision::SpeechEnd);
    }

    #[test]
    fn detect_long_pauses_finds_internal_speech_breaks_only() {
        // 0.6s leading silence + 0.9s speech + 1.2s pause + 0.9s speech + 1.2s trailing silence
        let mut pcm = Vec::new();
        pcm.extend(std::iter::repeat_n(0.0005_f32, 16_000 * 6 / 10));
        pcm.extend(std::iter::repeat_n(0.12_f32, 16_000 * 9 / 10));
        pcm.extend(std::iter::repeat_n(0.0005_f32, 16_000 * 12 / 10));
        pcm.extend(std::iter::repeat_n(0.12_f32, 16_000 * 9 / 10));
        pcm.extend(std::iter::repeat_n(0.0005_f32, 16_000 * 12 / 10));

        let pauses = detect_long_pauses(&pcm, 850);
        assert_eq!(pauses.len(), 1);
        assert!(pauses[0] > 1400 && pauses[0] < 2800);
    }
}
