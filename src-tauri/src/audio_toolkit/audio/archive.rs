//! Lossless FLAC archiving for 16 kHz mono recordings with atomic persistence,
//! graceful WAV fallback, and transparent reading for both `.flac` and legacy `.wav`.

use anyhow::{anyhow, Context, Result};
use flacenc::bitsink::ByteSink;
use flacenc::component::BitRepr;
use flacenc::error::Verify;
use hound::{WavSpec, WavWriter};
use log::{debug, warn};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::audio_toolkit::audio::{decode_audio_file, read_wav_file, verify_wav_file};
use crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE;

const ARCHIVE_CHANNELS: usize = 1;
const ARCHIVE_BITS_PER_SAMPLE: usize = 16;

static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioArchiveFormat {
    Flac,
    Wav,
}

impl AudioArchiveFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Wav => "wav",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArchivedAudio {
    pub file_name: String,
    pub path: PathBuf,
    pub format: AudioArchiveFormat,
}

/// Convert a normalized `f32` sample (`-1.0..=1.0`) to 16-bit signed PCM.
#[inline]
fn f32_to_i16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

/// Encode 16 kHz mono `f32` samples to a lossless 16-bit FLAC bitstream in memory.
pub fn encode_flac_bytes(samples: &[f32]) -> Result<Vec<u8>> {
    if samples.is_empty() {
        return Err(anyhow!("Cannot FLAC-encode empty audio sample slice"));
    }

    let pcm_i32: Vec<i32> = samples.iter().map(|&s| f32_to_i16(s) as i32).collect();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| anyhow!("Invalid FLAC encoder config: {:?}", e))?;
    let source = flacenc::source::MemSource::from_samples(
        &pcm_i32,
        ARCHIVE_CHANNELS,
        ARCHIVE_BITS_PER_SAMPLE,
        WHISPER_SAMPLE_RATE as usize,
    );
    let mut flac_stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow!("FLAC encoding failed: {:?}", e))?;
    // RFC 9639 §8.2: fixed-blocksize FLAC streams must report
    // min_block_size == max_block_size == block_size in STREAMINFO (the final
    // frame is allowed to be shorter). `flacenc`'s `update_frame_info` shrinks
    // `min_block_size` on a short trailing frame, which causes strict decoders
    // like Symphonia to classify the stream as variable-blocksize and reject
    // fixed-strategy frame headers.
    flac_stream
        .stream_info_mut()
        .set_block_sizes(config.block_size, config.block_size)
        .map_err(|e| anyhow!("Failed to set FLAC fixed block sizes: {:?}", e))?;

    let mut sink = ByteSink::new();
    flac_stream
        .write(&mut sink)
        .map_err(|e| anyhow!("FLAC bitstream serialization failed: {:?}", e))?;

    let bytes = sink.as_slice().to_vec();
    if bytes.len() < 4 || &bytes[..4] != b"fLaC" {
        return Err(anyhow!("FLAC encoder produced invalid stream header"));
    }
    Ok(bytes)
}

/// Encode 16 kHz mono `f32` samples as 16-bit PCM WAV bytes in memory.
fn encode_wav_bytes_raw(samples: &[f32]) -> Result<Vec<u8>> {
    let spec = WavSpec {
        channels: ARCHIVE_CHANNELS as u16,
        sample_rate: WHISPER_SAMPLE_RATE,
        bits_per_sample: ARCHIVE_BITS_PER_SAMPLE as u16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    {
        let mut writer = WavWriter::new(&mut cursor, spec)?;
        for &sample in samples {
            writer.write_sample(f32_to_i16(sample))?;
        }
        writer.finalize()?;
    }
    Ok(cursor.into_inner())
}

/// Encode 16 kHz mono `f32` samples as peak-normalized 16-bit PCM WAV bytes
/// for consistent playback loudness in WebView / Web Audio API.
pub fn encode_normalized_wav_bytes(samples: &[f32]) -> Result<Vec<u8>> {
    let mut pcm: Vec<i16> = samples.iter().map(|&s| f32_to_i16(s)).collect();
    if !pcm.is_empty() {
        let max_amp = pcm.iter().map(|&s| (s as i32).abs()).max().unwrap_or(0);
        if max_amp > 0 && max_amp < 20_000 {
            let gain = (26_000.0f32 / max_amp as f32).min(300.0);
            for s in &mut pcm {
                *s = (*s as f32 * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
            }
        }
    }

    let spec = WavSpec {
        channels: ARCHIVE_CHANNELS as u16,
        sample_rate: WHISPER_SAMPLE_RATE,
        bits_per_sample: ARCHIVE_BITS_PER_SAMPLE as u16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(44 + pcm.len() * 2));
    {
        let mut writer = WavWriter::new(&mut cursor, spec)?;
        for sample in pcm {
            writer.write_sample(sample)?;
        }
        writer.finalize()?;
    }
    Ok(cursor.into_inner())
}

/// Write `bytes` to a sibling temp file in the same directory, flush/sync,
/// and atomically rename to `target_path`. Cleans up the temp file on error.
fn atomic_write_file(target_path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target_path
        .parent()
        .ok_or_else(|| anyhow!("Target path has no parent directory: {:?}", target_path))?;
    if !parent.exists() {
        fs::create_dir_all(parent)?;
    }

    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio");
    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{}.{}.{}.tmp", file_name, std::process::id(), seq));

    let write_result = (|| -> Result<()> {
        let mut file = File::create(&tmp_path)
            .with_context(|| format!("Failed to create temp audio file {:?}", tmp_path))?;
        file.write_all(bytes)
            .with_context(|| format!("Failed to write temp audio file {:?}", tmp_path))?;
        file.sync_all()
            .with_context(|| format!("Failed to sync temp audio file {:?}", tmp_path))?;
        drop(file);
        fs::rename(&tmp_path, target_path).with_context(|| {
            format!(
                "Failed to atomically rename {:?} -> {:?}",
                tmp_path, target_path
            )
        })?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_result
}

/// Archive 16 kHz mono audio samples to `dir/<stem>.flac` via temp-file + atomic rename.
/// If FLAC encoding or FLAC persistence fails for any reason, transparently falls back
/// to `dir/<stem>.wav` so recorded audio is never lost.
pub fn archive_audio_samples<P: AsRef<Path>>(
    dir: P,
    stem: &str,
    samples: &[f32],
) -> Result<ArchivedAudio> {
    archive_audio_samples_with_encoder(dir.as_ref(), stem, samples, encode_flac_bytes)
}

fn archive_audio_samples_with_encoder<F>(
    dir: &Path,
    stem: &str,
    samples: &[f32],
    flac_encoder: F,
) -> Result<ArchivedAudio>
where
    F: FnOnce(&[f32]) -> Result<Vec<u8>>,
{
    let flac_file_name = format!("{}.{}", stem, AudioArchiveFormat::Flac.extension());
    let flac_path = dir.join(&flac_file_name);

    match flac_encoder(samples) {
        Ok(flac_bytes) => match atomic_write_file(&flac_path, &flac_bytes) {
            Ok(()) => {
                debug!(
                    "Archived {} samples as FLAC ({} bytes): {:?}",
                    samples.len(),
                    flac_bytes.len(),
                    flac_path
                );
                return Ok(ArchivedAudio {
                    file_name: flac_file_name,
                    path: flac_path,
                    format: AudioArchiveFormat::Flac,
                });
            }
            Err(err) => {
                warn!(
                    "Failed to persist FLAC archive {:?}, falling back to WAV: {}",
                    flac_path, err
                );
            }
        },
        Err(err) => {
            warn!(
                "FLAC encoding failed for stem '{}', falling back to WAV: {}",
                stem, err
            );
        }
    }

    let wav_file_name = format!("{}.{}", stem, AudioArchiveFormat::Wav.extension());
    let wav_path = dir.join(&wav_file_name);
    let wav_bytes = encode_wav_bytes_raw(samples)?;
    atomic_write_file(&wav_path, &wav_bytes)?;
    verify_wav_file(&wav_path, samples.len())?;

    debug!(
        "Archived {} samples as fallback WAV ({} bytes): {:?}",
        samples.len(),
        wav_bytes.len(),
        wav_path
    );
    Ok(ArchivedAudio {
        file_name: wav_file_name,
        path: wav_path,
        format: AudioArchiveFormat::Wav,
    })
}

/// Transparently read 16 kHz mono `f32` samples from an archived `.flac` or legacy `.wav` file.
pub fn read_archived_audio<P: AsRef<Path>>(path: P) -> Result<Vec<f32>> {
    let path = path.as_ref();
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("wav"))
        .unwrap_or(false);

    if is_wav {
        match read_wav_file(path) {
            Ok(samples) => return Ok(samples),
            Err(err) => {
                warn!(
                    "Direct WAV reader failed for {:?} ({}), retrying via Symphonia decoder",
                    path, err
                );
            }
        }
    }

    decode_audio_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine_samples(len: usize, freq_hz: f32, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|n| (TAU * freq_hz * n as f32 / WHISPER_SAMPLE_RATE as f32).sin() * amp)
            .collect()
    }

    #[test]
    fn flac_roundtrip_preserves_sample_count_and_waveform() {
        let dir = tempfile::tempdir().unwrap();
        // Deliberately non-multiple of FLAC block size (4096) and 30 ms frame (480)
        let original = sine_samples(17_123, 440.0, 0.45);

        let archived = archive_audio_samples(dir.path(), "votype-roundtrip", &original).unwrap();
        assert_eq!(archived.format, AudioArchiveFormat::Flac);
        assert_eq!(archived.file_name, "votype-roundtrip.flac");
        assert!(archived.path.exists());

        // Ensure no leftover temp files in directory
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["votype-roundtrip.flac".to_string()]);

        // FLAC should be smaller than uncompressed 16-bit PCM WAV
        let flac_size = fs::metadata(&archived.path).unwrap().len();
        let raw_wav_size = (44 + original.len() * 2) as u64;
        assert!(
            flac_size < raw_wav_size,
            "expected FLAC ({}) < raw WAV ({})",
            flac_size,
            raw_wav_size
        );

        let decoded = read_archived_audio(&archived.path).unwrap();
        assert_eq!(decoded.len(), original.len());

        // Compare within 16-bit PCM quantization tolerance (1 / 32767 ~= 3.1e-5,
        // plus Symphonia i16 -> f32 scaling by 32768 vs 32767 -> ~6.2e-5 max diff).
        let max_err = original
            .iter()
            .zip(decoded.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_err < 1.5e-4,
            "FLAC roundtrip max sample error too large: {}",
            max_err
        );
    }

    #[test]
    fn flac_encode_failure_falls_back_gracefully_to_wav() {
        let dir = tempfile::tempdir().unwrap();
        let original = sine_samples(8_000, 330.0, 0.6);

        let archived =
            archive_audio_samples_with_encoder(dir.path(), "votype-fallback", &original, |_| {
                Err(anyhow!("simulated encoder failure"))
            })
            .unwrap();

        assert_eq!(archived.format, AudioArchiveFormat::Wav);
        assert_eq!(archived.file_name, "votype-fallback.wav");
        assert!(archived.path.exists());
        assert!(!dir.path().join("votype-fallback.flac").exists());

        let decoded = read_archived_audio(&archived.path).unwrap();
        assert_eq!(decoded.len(), original.len());
        let max_err = original
            .iter()
            .zip(decoded.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1.5e-4, "fallback WAV max error: {}", max_err);
    }

    #[test]
    fn legacy_wav_and_normalized_wav_playback_bytes_work() {
        let dir = tempfile::tempdir().unwrap();
        // Low-volume recording to verify peak normalization boosts playback volume
        let quiet = sine_samples(4_800, 500.0, 0.05);
        let wav_path = dir.path().join("legacy.wav");
        let raw_wav = encode_wav_bytes_raw(&quiet).unwrap();
        fs::write(&wav_path, &raw_wav).unwrap();

        let decoded = read_archived_audio(&wav_path).unwrap();
        assert_eq!(decoded.len(), quiet.len());

        let normalized_bytes = encode_normalized_wav_bytes(&decoded).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(&normalized_bytes)).unwrap();
        let peak: i32 = reader
            .samples::<i16>()
            .map(|s| (s.unwrap() as i32).abs())
            .max()
            .unwrap_or(0);
        assert!(
            peak >= 24_000,
            "expected normalized WAV peak >= 24000, got {}",
            peak
        );
    }
}
