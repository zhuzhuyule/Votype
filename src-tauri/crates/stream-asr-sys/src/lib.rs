use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_float, c_int};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static ENGINE_LOADED: AtomicBool = AtomicBool::new(false);
static ENGINE_LOCK: Mutex<()> = Mutex::new(());

extern "C" {
    fn stream_asr_load_config_json(json_str: *const c_char) -> c_int;
    fn stream_asr_init(root_dir: *const c_char) -> c_int;
    fn stream_asr_unload();
    fn stream_asr_reset_stream();
    fn stream_asr_accept_waveform(samples: *const c_float, num_samples: c_int, is_final: c_int) -> *const c_char;
    fn stream_asr_decode_offline(samples: *const c_float, num_samples: c_int) -> *const c_char;
    fn stream_asr_reset_universal_stream();
    fn stream_asr_accept_waveform_universal(
        samples: *const c_float,
        num_samples: c_int,
        is_final: c_int,
    ) -> *const c_char;
    fn stream_asr_decode_universal(samples: *const c_float, num_samples: c_int) -> *const c_char;
    fn stream_asr_get_decoded_token_count() -> c_int;
    fn stream_asr_get_last_inference_ms() -> c_double;
    fn stream_asr_get_tail_vad_state() -> c_int;
    fn stream_asr_is_speech_active() -> c_int;
}

/// Safe handle to the process-global MNN `stream-asr` pipeline.
///
/// Only one `StreamAsrEngine` instance may be active per process because the
/// underlying C++ runtime maintains a single `gPipeline` state.
pub struct StreamAsrEngine {
    stream_active: bool,
}

impl StreamAsrEngine {
    /// Load `stream-asr` assets from `model_dir` (must contain `cmvn.txt`,
    /// `vocab.txt`, `stream/*`, and optionally `no_stream/*` and `vad.mnn`).
    pub fn load(model_dir: &Path, config_json: Option<&str>) -> Result<Self, String> {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if ENGINE_LOADED.load(Ordering::Acquire) {
            unsafe { stream_asr_unload() };
            ENGINE_LOADED.store(false, Ordering::Release);
        }

        if let Some(cfg) = config_json {
            let c_cfg = CString::new(cfg).map_err(|_| "config json contains NUL byte".to_string())?;
            let rc = unsafe { stream_asr_load_config_json(c_cfg.as_ptr()) };
            if rc != 0 {
                return Err(format!("stream_asr_load_config_json failed with code {rc}"));
            }
        }

        let dir_str = model_dir
            .to_str()
            .ok_or_else(|| format!("model directory path is not valid UTF-8: {}", model_dir.display()))?;
        let c_dir = CString::new(dir_str).map_err(|_| "model directory contains NUL byte".to_string())?;
        let rc = unsafe { stream_asr_init(c_dir.as_ptr()) };
        if rc != 0 {
            unsafe { stream_asr_unload() };
            return Err(format!("stream_asr_init failed with code {rc}"));
        }

        ENGINE_LOADED.store(true, Ordering::Release);
        Ok(Self {
            stream_active: false,
        })
    }

    /// Run batch / offline transcription on mono 16 kHz PCM samples.
    pub fn transcribe_offline(&mut self, pcm: &[f32]) -> Result<String, String> {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if pcm.is_empty() {
            return Ok(String::new());
        }
        let ptr = unsafe { stream_asr_decode_universal(pcm.as_ptr(), pcm.len() as c_int) };
        Ok(read_c_str(ptr))
    }

    /// Reset streaming encoder + decoder + VAD states before starting a session.
    pub fn reset_stream(&mut self) {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { stream_asr_reset_universal_stream() };
        self.stream_active = true;
    }

    /// Feed mono 16 kHz PCM samples into the universal VAD + streaming pipeline.
    /// Returns the full transcript accumulated so far in the current stream.
    pub fn accept_waveform(&mut self, pcm: &[f32], is_final: bool) -> String {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !self.stream_active {
            unsafe { stream_asr_reset_universal_stream() };
            self.stream_active = true;
        }
        let sample_ptr = if pcm.is_empty() {
            std::ptr::null()
        } else {
            pcm.as_ptr()
        };
        let ptr = unsafe {
            stream_asr_accept_waveform_universal(
                sample_ptr,
                pcm.len() as c_int,
                if is_final { 1 } else { 0 },
            )
        };
        if is_final {
            self.stream_active = false;
        }
        read_c_str(ptr)
    }

    /// Direct low-latency stream reset without neural VAD gating.
    pub fn reset_instant_stream(&mut self) {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { stream_asr_reset_stream() };
        self.stream_active = true;
    }

    /// Direct low-latency stream feed without neural VAD gating.
    pub fn accept_waveform_instant(&mut self, pcm: &[f32], is_final: bool) -> String {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !self.stream_active {
            unsafe { stream_asr_reset_stream() };
            self.stream_active = true;
        }
        let sample_ptr = if pcm.is_empty() {
            std::ptr::null()
        } else {
            pcm.as_ptr()
        };
        let ptr = unsafe {
            stream_asr_accept_waveform(
                sample_ptr,
                pcm.len() as c_int,
                if is_final { 1 } else { 0 },
            )
        };
        if is_final {
            self.stream_active = false;
        }
        read_c_str(ptr)
    }

    /// Raw offline recognition without VAD segmentation.
    pub fn decode_offline_raw(&mut self, pcm: &[f32]) -> String {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if pcm.is_empty() {
            return String::new();
        }
        let ptr = unsafe { stream_asr_decode_offline(pcm.as_ptr(), pcm.len() as c_int) };
        read_c_str(ptr)
    }

    pub fn last_inference_ms(&self) -> f64 {
        unsafe { stream_asr_get_last_inference_ms() }
    }

    pub fn decoded_token_count(&self) -> i32 {
        unsafe { stream_asr_get_decoded_token_count() }
    }

    pub fn is_speech_active(&self) -> bool {
        unsafe { stream_asr_is_speech_active() != 0 }
    }

    pub fn tail_vad_state(&self) -> i32 {
        unsafe { stream_asr_get_tail_vad_state() }
    }
}

impl Drop for StreamAsrEngine {
    fn drop(&mut self) {
        let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if ENGINE_LOADED.swap(false, Ordering::AcqRel) {
            unsafe { stream_asr_unload() };
        }
    }
}

fn read_c_str(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn loads_and_transcribes_when_local_weights_present() {
        let model_dir = PathBuf::from("/tmp/stream-asr-model");
        let wav_path = PathBuf::from("/tmp/stream-asr/tools/test.wav");
        if !model_dir.join("cmvn.txt").exists() || !wav_path.exists() {
            eprintln!("Skipping stream-asr live model test (local model/wav not staged)");
            return;
        }

        let wav = std::fs::read(&wav_path).unwrap();
        let pcm: Vec<f32> = wav[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
            .collect();

        let cfg = r#"{"mode":3,"num_threads":4,"enablePostSmooth":true,"vad":{"enabled":true}}"#;
        let mut engine = StreamAsrEngine::load(&model_dir, Some(cfg)).expect("load stream-asr");

        let offline = engine.transcribe_offline(&pcm).expect("offline");
        assert!(offline.contains("今天天气真不错"), "unexpected offline: {offline}");

        engine.reset_stream();
        for chunk in pcm.chunks(5120) {
            let _ = engine.accept_waveform(chunk, false);
        }
        let streamed = engine.accept_waveform(&[], true);
        assert!(streamed.contains("今天天气真不错"), "unexpected stream: {streamed}");
    }
}
