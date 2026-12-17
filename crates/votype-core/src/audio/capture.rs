use crate::audio::preroll::PrerollRingBuffer;
use crate::audio::SAMPLE_RATE_HZ;
use crate::error::{CoreError, CoreResult};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Cross-platform audio capture descriptor.
#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// Lists available input microphones via `cpal` without opening or playing any audio stream.
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.description().ok().map(|desc| desc.name().to_string()));
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|d| {
            let name = d.description().ok()?.name().to_string();
            let is_default = default_name.as_deref() == Some(name.as_str());
            Some(AudioDeviceInfo { name, is_default })
        })
        .collect()
}

/// Decodes a local WAV or FLAC audio file into 16 kHz mono f32 PCM in `[-1.0, 1.0]`.
pub fn decode_audio_to_16khz_mono(path: &Path) -> CoreResult<Vec<f32>> {
    if !path.is_file() {
        return Err(CoreError::NotFound(format!(
            "audio file not found: {}",
            path.display()
        )));
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (samples, sample_rate, channels) = if ext == "wav" {
        decode_wav(path)?
    } else {
        decode_via_symphonia(path)?
    };

    let mono = mix_to_mono(&samples, channels);
    Ok(resample_linear(&mono, sample_rate, SAMPLE_RATE_HZ))
}

fn decode_wav(path: &Path) -> CoreResult<(Vec<f32>, u32, usize)> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|e| CoreError::Audio(format!("wav open failed: {e}")))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .map(|s| s.map_err(|e| CoreError::Audio(e.to_string())))
            .collect::<CoreResult<Vec<_>>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            reader
                .samples::<i32>()
                .map(|s| {
                    s.map(|v| v as f32 / scale)
                        .map_err(|e| CoreError::Audio(e.to_string()))
                })
                .collect::<CoreResult<Vec<_>>>()?
        }
    };
    Ok((samples, spec.sample_rate, spec.channels as usize))
}

fn decode_via_symphonia(path: &Path) -> CoreResult<(Vec<f32>, u32, usize)> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| CoreError::Audio(format!("audio probe failed: {e}")))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| CoreError::Audio("no default audio track".into()))?;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(SAMPLE_RATE_HZ);
    let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(1);
    let track_id = track.id;

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| CoreError::Audio(format!("codec init failed: {e}")))?;

    let mut out = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => continue,
            Err(e) => return Err(CoreError::Audio(format!("packet read failed: {e}"))),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(CoreError::Audio(format!("decode failed: {e}"))),
        };
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
        buf.copy_interleaved_ref(decoded);
        out.extend_from_slice(buf.samples());
    }
    Ok((out, sample_rate, channels))
}

/// Threshold below which PCM samples are treated as digital-zero silence.
/// On macOS, when microphone permission (TCC) is denied, CoreAudio delivers
/// non-empty buffers filled with exact `0.0` (or sub-`1e-7` noise/dither).
pub const ALL_ZERO_SILENCE_EPSILON: f32 = 1e-7;

/// Returns `true` when `samples` is non-empty and every sample is finite with
/// `abs() <= ALL_ZERO_SILENCE_EPSILON` (`1e-7`).
///
/// Empty slices return `false` because no audio frames were captured.
pub fn is_all_zero_silence(samples: &[f32]) -> bool {
    !samples.is_empty()
        && samples
            .iter()
            .all(|&s| s.is_finite() && s.abs() <= ALL_ZERO_SILENCE_EPSILON)
}

pub fn mix_to_mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples.to_vec();
    }
    samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect()
}

pub fn resample_linear(samples: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if src_rate == dst_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((samples.len() as f64) / ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = samples[idx.min(samples.len() - 1)];
        let b = samples[(idx + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Thread-safe standby + active capture state backed by the 250 ms preroll ring.
#[derive(Debug, Default)]
pub struct CaptureSessionBuffer {
    preroll: Arc<Mutex<PrerollRingBuffer>>,
    active: Arc<Mutex<Vec<f32>>>,
}

impl CaptureSessionBuffer {
    pub fn new() -> Self {
        Self {
            preroll: Arc::new(Mutex::new(PrerollRingBuffer::default())),
            active: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn feed_standby(&self, pcm_16k: &[f32]) {
        if let Ok(mut guard) = self.preroll.lock() {
            guard.push_slice(pcm_16k);
        }
    }

    /// Transitions from standby to active recording, draining the 250 ms preroll first.
    pub fn begin_recording(&self) -> usize {
        let pre = self
            .preroll
            .lock()
            .map(|mut g| g.drain_chronological())
            .unwrap_or_default();
        let len = pre.len();
        if let Ok(mut act) = self.active.lock() {
            act.clear();
            act.extend_from_slice(&pre);
        }
        len
    }

    pub fn feed_active(&self, pcm_16k: &[f32]) {
        if let Ok(mut act) = self.active.lock() {
            act.extend_from_slice(pcm_16k);
        }
    }

    pub fn finish_recording(&self) -> Vec<f32> {
        self.active
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_session_prepends_preroll_before_active_samples() {
        let buf = CaptureSessionBuffer::new();
        buf.feed_standby(&[0.1, 0.2, 0.3]);
        let drained = buf.begin_recording();
        assert_eq!(drained, 3);
        buf.feed_active(&[0.4, 0.5]);
        assert_eq!(buf.finish_recording(), vec![0.1, 0.2, 0.3, 0.4, 0.5]);
    }

    #[test]
    fn all_zero_silence_returns_false_for_empty_slice() {
        assert!(!is_all_zero_silence(&[]));
    }

    #[test]
    fn all_zero_silence_detects_exact_zeros_and_sub_epsilon_values() {
        assert!(is_all_zero_silence(&[0.0; 1600]));
        assert!(is_all_zero_silence(&[0.0, -0.0, 1e-7, -1e-7, 5e-8]));
    }

    #[test]
    fn all_zero_silence_rejects_audible_above_epsilon_and_non_finite() {
        assert!(!is_all_zero_silence(&[0.0, 0.0, 2e-7, 0.0]));
        assert!(!is_all_zero_silence(&[0.0003; 320]));
        assert!(!is_all_zero_silence(&[0.0, f32::NAN, 0.0]));
        assert!(!is_all_zero_silence(&[0.0, f32::INFINITY, 0.0]));
    }
}
