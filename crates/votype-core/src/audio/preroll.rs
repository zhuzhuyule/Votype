use crate::audio::SAMPLE_RATE_HZ;

/// 250 ms circular pre-buffer @ 16 kHz = 4,000 samples to prevent swallowing the
/// first syllable when the user starts speaking right as they press the hotkey.
pub const DEFAULT_PREROLL_MS: usize = 250;
pub const DEFAULT_PREROLL_SAMPLES: usize = (SAMPLE_RATE_HZ as usize * DEFAULT_PREROLL_MS) / 1000;

/// Fixed-capacity ring buffer storing the most recent `capacity` PCM samples.
#[derive(Debug, Clone)]
pub struct PrerollRingBuffer {
    buf: Vec<f32>,
    write_pos: usize,
    filled: usize,
}

impl PrerollRingBuffer {
    pub fn with_duration_ms(sample_rate_hz: u32, duration_ms: usize) -> Self {
        let cap = ((sample_rate_hz as usize) * duration_ms / 1000).max(1);
        Self::with_capacity(cap)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            buf: vec![0.0; cap],
            write_pos: 0,
            filled: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.filled
    }

    pub fn is_empty(&self) -> bool {
        self.filled == 0
    }

    /// Pushes audio samples into the ring, overwriting oldest samples on overflow.
    pub fn push_slice(&mut self, samples: &[f32]) {
        let cap = self.buf.len();
        if samples.is_empty() {
            return;
        }
        if samples.len() >= cap {
            let tail = &samples[samples.len() - cap..];
            self.buf.copy_from_slice(tail);
            self.write_pos = 0;
            self.filled = cap;
            return;
        }
        let first_part = (cap - self.write_pos).min(samples.len());
        self.buf[self.write_pos..self.write_pos + first_part]
            .copy_from_slice(&samples[..first_part]);
        let remaining = samples.len() - first_part;
        if remaining > 0 {
            self.buf[..remaining].copy_from_slice(&samples[first_part..]);
        }
        self.write_pos = (self.write_pos + samples.len()) % cap;
        self.filled = (self.filled + samples.len()).min(cap);
    }

    /// Drains all buffered samples in chronological order (oldest -> newest)
    /// and resets the ring for the next standby cycle.
    pub fn drain_chronological(&mut self) -> Vec<f32> {
        let out = self.snapshot();
        self.clear();
        out
    }

    /// Returns buffered samples in chronological order without clearing.
    pub fn snapshot(&self) -> Vec<f32> {
        let cap = self.buf.len();
        let mut out = Vec::with_capacity(self.filled);
        if self.filled == 0 {
            return out;
        }
        if self.filled < cap {
            out.extend_from_slice(&self.buf[..self.filled]);
        } else {
            out.extend_from_slice(&self.buf[self.write_pos..]);
            out.extend_from_slice(&self.buf[..self.write_pos]);
        }
        out
    }

    pub fn clear(&mut self) {
        self.write_pos = 0;
        self.filled = 0;
    }
}

impl Default for PrerollRingBuffer {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_PREROLL_SAMPLES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_capacity_is_250ms_at_16khz() {
        let ring = PrerollRingBuffer::default();
        assert_eq!(ring.capacity(), 4000);
        assert!(ring.is_empty());
    }

    #[test]
    fn wraps_and_drains_chronologically_preserving_newest_tail() {
        let mut ring = PrerollRingBuffer::with_capacity(5);
        ring.push_slice(&[1.0, 2.0, 3.0]);
        assert_eq!(ring.snapshot(), vec![1.0, 2.0, 3.0]);
        ring.push_slice(&[4.0, 5.0, 6.0, 7.0]);
        assert_eq!(ring.drain_chronological(), vec![3.0, 4.0, 5.0, 6.0, 7.0]);
        assert!(ring.is_empty());
    }
}
