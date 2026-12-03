// Re-export all audio components
mod archive;
mod decode;
mod device;
mod enhancer;
mod preroll;
mod resampler;
mod sink;
mod utils;
mod visualizer;

pub use archive::{
    archive_audio_samples, encode_flac_bytes, encode_normalized_wav_bytes, read_archived_audio,
    ArchivedAudio, AudioArchiveFormat,
};
pub use decode::decode_audio_file;
pub use device::{list_output_devices, output_device_name, OutputDeviceInfo};
pub use enhancer::AudioInputEnhancer;
pub use preroll::{
    pre_roll_capacity_for_frame, PreRollBuffer, PreRollSink, RecorderSink,
    DEFAULT_PRE_ROLL_SAMPLES, PRE_ROLL_DURATION_MS,
};
pub use resampler::FrameResampler;
pub use sink::{
    AudioFrameCallback, CaptureSink, CaptureVad, CapturedAudio, LevelCallback, VadPolicy,
};
pub use utils::{read_wav_file, save_wav_file, verify_wav_file};
pub use visualizer::AudioVisualiser;

pub fn is_no_input_device_error(error_message: &str) -> bool {
    let lower = error_message.to_ascii_lowercase();
    lower.contains("no input device")
        || lower.contains("no default input device")
        || lower.contains("deviceunavailable")
}

#[cfg(test)]
mod tests {
    use super::is_no_input_device_error;

    #[test]
    fn detects_no_input_device_messages() {
        assert!(is_no_input_device_error("No input device found"));
        assert!(is_no_input_device_error("no default input device"));
        assert!(!is_no_input_device_error("device busy"));
    }
}
