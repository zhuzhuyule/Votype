//! Decodes an audio file (or a video file's audio track) to 16 kHz mono f32
//! samples, matching the format used by recordings and ASR engines.

use anyhow::{anyhow, Context, Result};
use log::{debug, warn};
use std::fs::File;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecRegistry, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia_adapter_libopus::OpusDecoder;

use crate::audio_toolkit::audio::FrameResampler;
use crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE;

/// Symphonia's built-in codecs plus libopus for `.ogg`/`.opus`/`.webm` voice notes.
fn codecs() -> &'static CodecRegistry {
    static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_all::<OpusDecoder>();
        registry
    });
    &CODECS
}

/// Decodes `path`'s first audio track, downmixing to mono and resampling to 16 kHz.
pub fn decode_audio_file(path: &Path) -> Result<Vec<f32>> {
    let file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }

    let mut format = symphonia::default::get_probe()
        .format(
            &hint,
            source,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| anyhow!("Not a supported audio or video file: {}", e))?
        .format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("The file has no audio track"))?;
    let track_id = track.id;

    let mut decoder = codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("The file's audio format is not supported: {}", e))?;

    let mut resampler: Option<(u32, Option<FrameResampler>)> = None;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let mut mono_scratch: Vec<f32> = Vec::new();
    let mut output: Vec<f32> = Vec::new();
    let mut input_frames: usize = 0;

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(anyhow!("Failed to read the file: {}", e)),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(e)) => {
                warn!("Skipping an undecodable packet: {}", e);
                continue;
            }
            Err(e) => return Err(anyhow!("Failed to decode the file: {}", e)),
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);

        let (_, active_resampler) = match &mut resampler {
            None => {
                // Fast lossless pass-through when the source is already at 16 kHz,
                // avoiding 30 ms frame-boundary zero-padding on flush.
                let inner = if spec.rate == WHISPER_SAMPLE_RATE {
                    None
                } else {
                    Some(FrameResampler::new(
                        spec.rate as usize,
                        WHISPER_SAMPLE_RATE as usize,
                        Duration::from_millis(30),
                    ))
                };
                resampler.insert((spec.rate, inner))
            }
            Some((rate, _)) if *rate != spec.rate => {
                return Err(anyhow!("The file's sample rate changes partway through"));
            }
            Some(existing) => existing,
        };

        let packet_frames = decoded.capacity() as u64;
        if buffer
            .as_ref()
            .is_none_or(|b| b.capacity() < decoded.capacity() * channels)
        {
            buffer = Some(SampleBuffer::new(packet_frames, spec));
        }
        let buffer = buffer.as_mut().expect("buffer was just sized");
        buffer.copy_interleaved_ref(decoded);

        mono_scratch.clear();
        mono_scratch.extend(
            buffer
                .samples()
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        input_frames += mono_scratch.len();
        if let Some(active_resampler) = active_resampler.as_mut() {
            active_resampler.push(&mono_scratch, |frame| output.extend_from_slice(frame));
        } else {
            output.extend_from_slice(&mono_scratch);
        }
    }

    let (rate, active_resampler) = resampler.ok_or_else(|| anyhow!("The file has no audio"))?;
    if let Some(mut active_resampler) = active_resampler {
        active_resampler.finish(|frame| output.extend_from_slice(frame));
    }

    debug!(
        "Decoded {:.1}s of audio at {} Hz -> {} samples (16 kHz) from {}",
        input_frames as f64 / rate as f64,
        rate,
        output.len(),
        path.display()
    );

    if output.is_empty() {
        return Err(anyhow!("The file has no usable audio"));
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::decode_audio_file;
    use std::f32::consts::TAU;

    #[test]
    fn decodes_stereo_44100_wav_to_16khz_mono() {
        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("tone.wav");

        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&wav_path, spec).unwrap();
        // Write 0.5s of a 440 Hz stereo sine wave
        for n in 0..22_050 {
            let sample = ((TAU * 440.0 * n as f32 / 44_100.0).sin() * 0.5 * i16::MAX as f32) as i16;
            writer.write_sample(sample).unwrap();
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let decoded = decode_audio_file(&wav_path).unwrap();
        // ~0.5s at 16 kHz = ~8000 samples; FrameResampler pads to 30ms (480-sample) frame boundaries on flush
        assert!(
            (7_500..=8_700).contains(&decoded.len()),
            "unexpected 16kHz sample count: {}",
            decoded.len()
        );
    }

    #[test]
    fn opus_voice_notes_decode_to_16k_mono() {
        use std::path::Path;

        for name in ["tone_440hz_mono.opus", "tone_440hz_stereo_120ms.webm"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name);

            let samples = decode_audio_file(&path).unwrap();
            assert!(
                (15_500..=18_500).contains(&samples.len()),
                "{}: {} samples",
                name,
                samples.len()
            );

            let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!((0.3..=0.8).contains(&peak), "{}: peak {}", name, peak);
        }
    }
}
