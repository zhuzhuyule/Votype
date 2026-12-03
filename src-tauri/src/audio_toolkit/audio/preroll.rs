use handy_recorder::{AudioChunk, Sink};

use crate::audio_toolkit::{audio::CaptureSink, constants, vad::frames_for_duration_ms};

/// Target pre-roll duration buffered while idle in `AlwaysOn` mode.
pub const PRE_ROLL_DURATION_MS: u64 = 300;

/// Default 16 kHz mono pre-roll capacity (~300 ms = 4800 samples).
pub const DEFAULT_PRE_ROLL_SAMPLES: usize =
    (constants::WHISPER_SAMPLE_RATE as usize * PRE_ROLL_DURATION_MS as usize) / 1000;

/// Compute a VAD-frame-aligned pre-roll sample capacity covering at least
/// [`PRE_ROLL_DURATION_MS`] at 16 kHz mono.
pub const fn pre_roll_capacity_for_frame(frame_samples: usize) -> usize {
    if frame_samples == 0 {
        return DEFAULT_PRE_ROLL_SAMPLES;
    }
    frames_for_duration_ms(PRE_ROLL_DURATION_MS, frame_samples) * frame_samples
}

/// Fixed-capacity ring buffer storing the most recent mono `f32` audio samples
/// in chronological order (oldest -> newest) without per-push heap allocations.
#[derive(Debug, Clone)]
pub struct PreRollBuffer {
    buf: Vec<f32>,
    capacity: usize,
    /// Next write position in `0..capacity`.
    write_pos: usize,
    /// Number of valid samples stored (`0..=capacity`).
    len: usize,
}

impl PreRollBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0.0; capacity],
            capacity,
            write_pos: 0,
            len: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        self.write_pos = 0;
        self.len = 0;
    }

    /// Append samples, overwriting the oldest entries once full.
    pub fn push_slice(&mut self, samples: &[f32]) {
        if self.capacity == 0 || samples.is_empty() {
            return;
        }

        if samples.len() >= self.capacity {
            let tail = &samples[samples.len() - self.capacity..];
            self.buf.copy_from_slice(tail);
            self.write_pos = 0;
            self.len = self.capacity;
            return;
        }

        let first_part = (self.capacity - self.write_pos).min(samples.len());
        self.buf[self.write_pos..self.write_pos + first_part]
            .copy_from_slice(&samples[..first_part]);
        let remaining = samples.len() - first_part;
        if remaining > 0 {
            self.buf[..remaining].copy_from_slice(&samples[first_part..]);
        }

        self.write_pos = (self.write_pos + samples.len()) % self.capacity;
        self.len = (self.len + samples.len()).min(self.capacity);
    }

    /// Export buffered samples in chronological order (oldest -> newest)
    /// without clearing the ring.
    pub fn to_vec(&self) -> Vec<f32> {
        if self.len == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(self.len);
        let read_start = (self.write_pos + self.capacity - self.len) % self.capacity;
        let first_len = self.len.min(self.capacity - read_start);
        out.extend_from_slice(&self.buf[read_start..read_start + first_len]);
        let second_len = self.len - first_len;
        if second_len > 0 {
            out.extend_from_slice(&self.buf[..second_len]);
        }
        out
    }

    /// Export buffered samples in chronological order and clear the ring.
    pub fn drain_to_vec(&mut self) -> Vec<f32> {
        let out = self.to_vec();
        self.clear();
        out
    }
}

/// Lightweight standby sink used while idle in `AlwaysOn` mode. Keeps only the
/// latest ~300 ms of real 16 kHz mono audio (excluding final zero-padding).
pub struct PreRollSink {
    buffer: PreRollBuffer,
}

impl PreRollSink {
    pub fn new(capacity: usize) -> Self {
        Self {
            buffer: PreRollBuffer::new(capacity),
        }
    }

    pub fn into_samples(mut self) -> Vec<f32> {
        self.buffer.drain_to_vec()
    }
}

impl Sink for PreRollSink {
    fn process_chunk(&mut self, chunk: AudioChunk<'_>) {
        let valid = chunk.valid_frames.min(chunk.samples.len());
        if valid > 0 {
            self.buffer.push_slice(&chunk.samples[..valid]);
        }
    }
}

/// Sink handed to `handy_recorder::Recorder`: either capturing standby pre-roll
/// audio in `AlwaysOn` mode or running an active dictation recording.
pub enum RecorderSink {
    Standby(PreRollSink),
    Capture(CaptureSink),
}

impl Sink for RecorderSink {
    fn process_chunk(&mut self, chunk: AudioChunk<'_>) {
        match self {
            Self::Standby(sink) => sink.process_chunk(chunk),
            Self::Capture(sink) => sink.process_chunk(chunk),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_capacity_matches_300ms_at_16khz() {
        assert_eq!(DEFAULT_PRE_ROLL_SAMPLES, 4800);
        // Silero 512-sample frames: ceil(4800 / 512) = 10 frames = 5120 samples (320 ms)
        assert_eq!(pre_roll_capacity_for_frame(512), 5120);
        // Earshot 256-sample frames: ceil(4800 / 256) = 19 frames = 4864 samples (304 ms)
        assert_eq!(pre_roll_capacity_for_frame(256), 4864);
        assert_eq!(pre_roll_capacity_for_frame(0), 4800);
    }

    #[test]
    fn buffer_under_capacity_preserves_order() {
        let mut ring = PreRollBuffer::new(6);
        assert!(ring.is_empty());
        assert_eq!(ring.capacity(), 6);
        assert_eq!(ring.to_vec(), Vec::<f32>::new());

        ring.push_slice(&[1.0, 2.0]);
        ring.push_slice(&[3.0, 4.0]);
        assert_eq!(ring.len(), 4);
        assert!(!ring.is_empty());
        assert_eq!(ring.to_vec(), vec![1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn buffer_wraparound_keeps_most_recent_samples_in_order() {
        let mut ring = PreRollBuffer::new(5);
        ring.push_slice(&[1.0, 2.0, 3.0]);
        ring.push_slice(&[4.0, 5.0, 6.0]);
        assert_eq!(ring.len(), 5);
        assert_eq!(ring.to_vec(), vec![2.0, 3.0, 4.0, 5.0, 6.0]);

        // Second wrap-around across the boundary
        ring.push_slice(&[7.0, 8.0, 9.0, 10.0]);
        assert_eq!(ring.len(), 5);
        assert_eq!(ring.to_vec(), vec![6.0, 7.0, 8.0, 9.0, 10.0]);
    }

    #[test]
    fn buffer_oversized_push_keeps_exact_tail() {
        let mut ring = PreRollBuffer::new(4);
        ring.push_slice(&[1.0, 2.0]);
        ring.push_slice(&[10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.to_vec(), vec![30.0, 40.0, 50.0, 60.0]);

        // Subsequent small push wraps cleanly from index 0
        ring.push_slice(&[70.0]);
        assert_eq!(ring.to_vec(), vec![40.0, 50.0, 60.0, 70.0]);
    }

    #[test]
    fn buffer_clear_and_drain_reset_state() {
        let mut ring = PreRollBuffer::new(4);
        ring.push_slice(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(ring.drain_to_vec(), vec![2.0, 3.0, 4.0, 5.0]);
        assert!(ring.is_empty());
        assert_eq!(ring.len(), 0);
        assert_eq!(ring.to_vec(), Vec::<f32>::new());

        ring.push_slice(&[9.0, 10.0]);
        assert_eq!(ring.to_vec(), vec![9.0, 10.0]);
        ring.clear();
        assert!(ring.is_empty());
        assert_eq!(ring.to_vec(), Vec::<f32>::new());
    }

    #[test]
    fn buffer_zero_capacity_is_noop() {
        let mut ring = PreRollBuffer::new(0);
        ring.push_slice(&[1.0, 2.0, 3.0]);
        assert!(ring.is_empty());
        assert_eq!(ring.drain_to_vec(), Vec::<f32>::new());
    }

    #[test]
    fn preroll_sink_ignores_zero_padding_in_final_chunk() {
        let mut sink = PreRollSink::new(6);
        sink.process_chunk(AudioChunk {
            samples: &[1.0, 2.0, 3.0, 4.0],
            sample_rate: 16_000,
            channels: 1,
            valid_frames: 4,
        });
        // Final stop-tail chunk: 2 valid frames + 2 zero-padding frames
        sink.process_chunk(AudioChunk {
            samples: &[5.0, 6.0, 0.0, 0.0],
            sample_rate: 16_000,
            channels: 1,
            valid_frames: 2,
        });
        assert_eq!(sink.into_samples(), vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }
}
