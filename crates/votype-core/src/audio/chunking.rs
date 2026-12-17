//! Long-form audio chunking for recordings or imported media > 28 seconds.
//! Finds natural low-energy pauses near the target chunk boundary and stitches
//! adjacent chunk transcripts while deduplicating minor boundary overlap.

use crate::audio::vad::EnergyVad;
use crate::audio::SAMPLE_RATE_HZ;

/// Default maximum chunk length (28 seconds at 16 kHz) for offline GGUF ASR models.
pub const DEFAULT_CHUNK_MAX_SAMPLES: usize = (SAMPLE_RATE_HZ as usize) * 28;
const MIN_CHUNK_SAMPLES: usize = (SAMPLE_RATE_HZ as usize) * 14;
const SEARCH_WINDOW_SAMPLES: usize = (SAMPLE_RATE_HZ as usize) * 6;
const OVERLAP_SAMPLES: usize = (SAMPLE_RATE_HZ as usize) * 35 / 100; // 350ms

/// Splits a long 16 kHz mono buffer into energy-aligned chunks (<= 28s each).
/// Short audio (<= 28s) is returned untouched as a single chunk.
pub fn split_long_audio_16k(samples: &[f32]) -> Vec<Vec<f32>> {
    if samples.len() <= DEFAULT_CHUNK_MAX_SAMPLES {
        return vec![samples.to_vec()];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    let total = samples.len();

    while start < total {
        let remaining = total - start;
        if remaining <= DEFAULT_CHUNK_MAX_SAMPLES {
            chunks.push(samples[start..total].to_vec());
            break;
        }

        let target_end = start + DEFAULT_CHUNK_MAX_SAMPLES;
        let search_lo = target_end
            .saturating_sub(SEARCH_WINDOW_SAMPLES)
            .max(start + MIN_CHUNK_SAMPLES);
        let split_at = find_quietest_split(samples, search_lo, target_end);

        chunks.push(samples[start..split_at].to_vec());
        // Slight overlap ensures words right near the pause boundary are never clipped
        start = split_at.saturating_sub(OVERLAP_SAMPLES).max(start + 1600);
    }

    chunks
}

fn find_quietest_split(samples: &[f32], lo: usize, hi: usize) -> usize {
    let win = 320usize; // 20ms
    if hi <= lo + win {
        return hi;
    }
    let mut best_pos = hi;
    let mut best_rms = f32::MAX;
    let mut pos = lo;
    while pos + win <= hi {
        let rms = EnergyVad::frame_rms(&samples[pos..pos + win]);
        if rms < best_rms {
            best_rms = rms;
            best_pos = pos + win / 2;
        }
        pos += win / 2;
    }
    best_pos
}

/// Stitches consecutive chunk transcripts cleanly while collapsing tiny boundary
/// character overlap (1–6 chars) caused by the 350ms overlap window.
pub fn stitch_chunk_transcripts(parts: &[String]) -> String {
    let mut merged = String::new();
    for raw in parts {
        let piece = raw.trim();
        if piece.is_empty() {
            continue;
        }
        if merged.is_empty() {
            merged.push_str(piece);
            continue;
        }

        let tail_chars: Vec<char> = merged
            .chars()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let head_chars: Vec<char> = piece.chars().take(8).collect();
        let max_overlap = tail_chars.len().min(head_chars.len());
        let mut overlap = 0usize;
        for k in (2..=max_overlap).rev() {
            if tail_chars[tail_chars.len() - k..] == head_chars[..k] {
                overlap = k;
                break;
            }
        }

        let deduped: String = piece.chars().skip(overlap).collect();
        let need_space = merged
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric())
            && deduped
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        if need_space {
            merged.push(' ');
        }
        merged.push_str(&deduped);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_long_audio_at_silence_and_stitches_overlap() {
        // 45 seconds of speech with a 1-second silence gap around 25s
        let mut pcm = vec![0.05_f32; 16_000 * 45];
        for s in &mut pcm[16_000 * 24..16_000 * 26] {
            *s = 0.0;
        }
        let chunks = split_long_audio_16k(&pcm);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].len() <= DEFAULT_CHUNK_MAX_SAMPLES);
        assert!(chunks[0].len() >= 16_000 * 24 && chunks[0].len() <= 16_000 * 26);

        let joined = stitch_chunk_transcripts(&[
            "今天下午我们讨论一下架构方案".into(),
            "架构方案需要支持长音频自动分段。".into(),
        ]);
        assert_eq!(
            joined,
            "今天下午我们讨论一下架构方案需要支持长音频自动分段。"
        );
    }
}
