//! Input audio auto-enhancement:
//! 1) 1st-order 80Hz high-pass filter to strip DC offset and desk/AC low-frequency rumble.
//! 2) Soft-knee RMS AGC normalizer that lifts quiet microphones (e.g., RMS ~0.0006–0.003)
//!    up to an optimal speech RMS (~0.075) while preventing hard digital clipping.
//!
//! CER note:
//! Modern neural ASR backends (SenseVoice, Qwen3-ASR, Fun-ASR-Nano, Whisper) perform
//! internal log-Mel / variance normalization. Aggressive full-clip AGC (`max_gain = 45.0`,
//! +33 dB) raises pause noise floor and introduces soft-limiter harmonics, which can
//! worsen CER on already-audible microphones. Prefer keeping auto-enhancement OFF by
//! default (or using [`EnhancerConfig::gentle`] gated to genuinely quiet mics) unless
//! empirical CER evaluation on target hardware confirms a win.

use crate::audio::vad::EnergyVad;
use crate::audio::SAMPLE_RATE_HZ;

const TARGET_SPEECH_RMS: f32 = 0.075;
const MIN_SIGNAL_RMS: f32 = 0.00015;
const MAX_GAIN: f32 = 45.0;
const SOFT_LIMIT_CEIL: f32 = 0.92;

/// Tuning parameters for [`enhance_pcm_16k_with_config`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnhancerConfig {
    /// Target active-speech RMS level.
    pub target_speech_rms: f32,
    /// Minimum active-speech RMS required before applying gain (avoids boosting pure silence).
    pub min_signal_rms: f32,
    /// Optional upper active-speech RMS gate above which AGC gain is skipped (only HPF or bypass).
    pub quiet_mic_max_rms: Option<f32>,
    /// Maximum linear gain multiplier.
    pub max_gain: f32,
    /// Soft-knee limiter onset amplitude in `(0.0, 1.0)`.
    pub soft_limit_ceil: f32,
    /// Whether to apply the 80 Hz high-pass filter.
    pub high_pass_enabled: bool,
}

impl Default for EnhancerConfig {
    fn default() -> Self {
        Self {
            target_speech_rms: TARGET_SPEECH_RMS,
            min_signal_rms: MIN_SIGNAL_RMS,
            quiet_mic_max_rms: None,
            max_gain: MAX_GAIN,
            soft_limit_ceil: SOFT_LIMIT_CEIL,
            high_pass_enabled: true,
        }
    }
}

impl EnhancerConfig {
    /// Gentle profile intended for ultra-quiet microphones only:
    /// leaves normal-level speech (`active_rms >= 0.02`) untouched and caps gain at `8x` (+18 dB).
    pub fn gentle() -> Self {
        Self {
            target_speech_rms: 0.05,
            min_signal_rms: MIN_SIGNAL_RMS,
            quiet_mic_max_rms: Some(0.02),
            max_gain: 8.0,
            soft_limit_ceil: 0.95,
            high_pass_enabled: true,
        }
    }
}

/// Applies a zero-dependency high-pass filter + soft-knee RMS gain boost to 16 kHz mono PCM.
pub fn enhance_pcm_16k(samples: &[f32]) -> Vec<f32> {
    enhance_pcm_16k_with_config(samples, EnhancerConfig::default())
}

/// Applies configurable high-pass filtering and soft-knee RMS normalization to 16 kHz mono PCM.
pub fn enhance_pcm_16k_with_config(samples: &[f32], config: EnhancerConfig) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    // 1. Optional 1st-order RC high-pass filter (~80 Hz cutoff at 16 kHz)
    let mut filtered = if config.high_pass_enabled {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * 80.0);
        let dt = 1.0 / (SAMPLE_RATE_HZ as f32);
        let alpha = rc / (rc + dt);

        let mut out = Vec::with_capacity(samples.len());
        let mut prev_x = samples[0];
        let mut prev_y = 0.0_f32;
        for &x in samples {
            let y = alpha * (prev_y + x - prev_x);
            prev_x = x;
            prev_y = y;
            out.push(y);
        }
        out
    } else {
        samples.to_vec()
    };

    // 2. Measure active speech RMS (top 40% energy frames so leading/trailing silence
    //    doesn't bias the gain upward excessively).
    let frame_size = 320usize; // 20ms
    let mut frame_rms: Vec<f32> = filtered
        .chunks(frame_size)
        .map(EnergyVad::frame_rms)
        .filter(|&r| r > config.min_signal_rms * 0.5)
        .collect();
    if frame_rms.is_empty() {
        return filtered;
    }
    frame_rms.sort_by(|a, b| a.total_cmp(b));
    let start_idx = (frame_rms.len() * 60) / 100;
    let speech_slice = &frame_rms[start_idx..];
    let active_rms: f32 = speech_slice.iter().sum::<f32>() / (speech_slice.len().max(1) as f32);

    if active_rms < config.min_signal_rms {
        return filtered;
    }
    if let Some(max_rms) = config.quiet_mic_max_rms {
        if active_rms >= max_rms {
            return filtered;
        }
    }

    let desired_gain = (config.target_speech_rms / active_rms).clamp(1.0, config.max_gain.max(1.0));
    if (desired_gain - 1.0).abs() < 0.05 {
        return filtered;
    }

    // 3. Apply gain with smooth tanh soft-knee limiter so peaks never clip harshly.
    let ceil = config.soft_limit_ceil.clamp(0.5, 0.99);
    for s in &mut filtered {
        let boosted = *s * desired_gain;
        if boosted.abs() > ceil {
            let excess = boosted.abs() - ceil;
            let limited = ceil + (1.0 - ceil) * (excess * 4.0).tanh();
            *s = boosted.signum() * limited.min(0.99);
        } else {
            *s = boosted;
        }
    }
    filtered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boosts_low_gain_speech_without_clipping() {
        // Simulate a quiet 0.0008 RMS 440Hz sine wave with DC offset
        let samples: Vec<f32> = (0..16_000)
            .map(|i| {
                let t = i as f32 / 16_000.0;
                0.02 + 0.0011 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
            })
            .collect();
        let out = enhance_pcm_16k(&samples);
        let out_rms = EnergyVad::frame_rms(&out[1600..]);
        let peak = out.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(out_rms > 0.02, "expected boosted RMS, got {out_rms}");
        assert!(
            peak <= 0.99,
            "expected soft-limited peak <= 0.99, got {peak}"
        );
    }

    #[test]
    fn empty_and_all_zero_silence_stay_clean() {
        assert!(enhance_pcm_16k(&[]).is_empty());
        let zeros = vec![0.0_f32; 3200];
        let out = enhance_pcm_16k(&zeros);
        assert_eq!(out.len(), zeros.len());
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn gentle_config_skips_agc_for_already_audible_speech() {
        let samples: Vec<f32> = (0..16_000)
            .map(|i| {
                let t = i as f32 / 16_000.0;
                0.06 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
            })
            .collect();
        let in_rms = EnergyVad::frame_rms(&samples[1600..]);
        let gentle_out = enhance_pcm_16k_with_config(&samples, EnhancerConfig::gentle());
        let out_rms = EnergyVad::frame_rms(&gentle_out[1600..]);
        // Active RMS ~0.042 >= 0.02 gate, so gentle mode should not amplify it.
        assert!(
            (out_rms - in_rms).abs() < 0.008,
            "expected gentle mode to preserve normal speech RMS (in={in_rms}, out={out_rms})"
        );
    }
}
