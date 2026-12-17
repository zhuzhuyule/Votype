//! Persistent async JSONL client for the isolated `votype-asr` sidecar process.
//! Keeps the active Metal GGUF model resident during recording so live rolling
//! streaming previews run in ~40–80ms without model reload overhead, and relies on
//! `--idle-timeout-secs` to reclaim memory automatically when idle.

use crate::error::{CoreError, CoreResult};
use crate::protocol::TranscriptDelta;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// Optional per-transcription decoding hints sent over the `votype-asr` JSON-Lines protocol.
///
/// - `vocabulary`: Priority-ordered custom hotwords (`transcribe-cpp` `Feature::Vocabulary`).
/// - `prompt`: Rolling context text (`transcribe-cpp` `Feature::ContextPrompt`).
/// - `draft`: Optional speculative-decode draft hypothesis (e.g. Qwen3-ASR preview text
///   for draft verification decoding; safely ignored as a no-op if the active backend does
///   not yet expose a draft-text verification parameter).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsrTranscribeOptions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vocabulary: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
}

impl AsrTranscribeOptions {
    /// Returns a normalized copy with blank `prompt`/`draft` cleared and empty vocab terms dropped.
    pub fn normalized(&self) -> Self {
        Self {
            vocabulary: self
                .vocabulary
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect(),
            prompt: self
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            draft: self
                .draft
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
        }
    }

    pub fn with_vocabulary(mut self, vocabulary: Vec<String>) -> Self {
        self.vocabulary = vocabulary;
        self
    }

    pub fn with_prompt(mut self, prompt: Option<String>) -> Self {
        self.prompt = prompt;
        self
    }

    pub fn with_draft(mut self, draft: Option<String>) -> Self {
        self.draft = draft;
        self
    }
}

fn attach_transcribe_options(payload: &mut Value, options: &AsrTranscribeOptions) {
    let norm = options.normalized();
    if !norm.vocabulary.is_empty() {
        payload["vocabulary"] = json!(norm.vocabulary);
    }
    if let Some(prompt) = norm.prompt {
        payload["prompt"] = json!(prompt);
    }
    if let Some(draft) = norm.draft {
        payload["draft"] = json!(draft);
    }
}

/// Builds the JSON-Lines request payload for `transcribe_wav`.
pub fn build_transcribe_wav_request(
    audio_path: &Path,
    language: Option<&str>,
    prefer_stream: bool,
    options: &AsrTranscribeOptions,
) -> Value {
    let mut payload = json!({
        "op": "transcribe_wav",
        "audio": audio_path.to_string_lossy(),
        "language": language,
        "stream": prefer_stream,
    });
    attach_transcribe_options(&mut payload, options);
    payload
}

/// Builds the JSON-Lines request payload for `transcribe_file`.
pub fn build_transcribe_file_request(
    model_path: &Path,
    audio_path: &Path,
    language: Option<&str>,
    prefer_stream: bool,
    options: &AsrTranscribeOptions,
) -> Value {
    let mut payload = json!({
        "op": "transcribe_file",
        "model": model_path.to_string_lossy(),
        "audio": audio_path.to_string_lossy(),
        "language": language,
        "stream": prefer_stream,
    });
    attach_transcribe_options(&mut payload, options);
    payload
}

/// Builds the JSON-Lines request payload for `stream_finish`.
pub fn build_stream_finish_request(options: &AsrTranscribeOptions) -> Value {
    let mut payload = json!({ "op": "stream_finish" });
    attach_transcribe_options(&mut payload, options);
    payload
}

pub struct AsrSidecarClient {
    binary_path: PathBuf,
    idle_timeout_secs: u64,
    next_id: AtomicU64,
    proc: Mutex<Option<RunningAsrProc>>,
}

struct RunningAsrProc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    loaded_model: Option<PathBuf>,
}

impl AsrSidecarClient {
    pub fn new(binary_path: PathBuf) -> Self {
        Self::with_idle_timeout(binary_path, 300)
    }

    pub fn with_idle_timeout(binary_path: PathBuf, idle_timeout_secs: u64) -> Self {
        Self {
            binary_path,
            idle_timeout_secs,
            next_id: AtomicU64::new(1),
            proc: Mutex::new(None),
        }
    }

    async fn ensure_running(&self, guard: &mut Option<RunningAsrProc>) -> CoreResult<()> {
        if let Some(p) = guard.as_mut() {
            if p.child.try_wait()?.is_none() {
                return Ok(());
            }
        }
        if !self.binary_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "votype-asr sidecar missing: {}",
                self.binary_path.display()
            )));
        }
        let mut child = Command::new(&self.binary_path)
            .arg("--idle-timeout-secs")
            .arg(self.idle_timeout_secs.to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::Sidecar("failed to open votype-asr stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Sidecar("failed to open votype-asr stdout".into()))?;

        *guard = Some(RunningAsrProc {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            loaded_model: None,
        });
        Ok(())
    }

    async fn send_command(
        &self,
        guard: &mut Option<RunningAsrProc>,
        mut payload: Value,
    ) -> CoreResult<Value> {
        self.ensure_running(guard).await?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        payload["id"] = json!(id);

        let proc = guard.as_mut().unwrap();
        let mut line = serde_json::to_string(&payload)?;
        line.push('\n');
        proc.stdin.write_all(line.as_bytes()).await?;
        proc.stdin.flush().await?;

        let mut resp_line = String::new();
        let n = proc.stdout.read_line(&mut resp_line).await?;
        if n == 0 {
            *guard = None;
            return Err(CoreError::Sidecar(
                "votype-asr closed stdout unexpectedly".into(),
            ));
        }
        let resp: Value = serde_json::from_str(resp_line.trim())?;
        if let Some(err) = resp.get("error").and_then(Value::as_str) {
            return Err(CoreError::Sidecar(err.to_string()));
        }
        Ok(resp)
    }

    pub async fn ensure_model_loaded(&self, model_path: &Path) -> CoreResult<()> {
        let mut guard = self.proc.lock().await;
        if let Some(p) = guard.as_ref() {
            if p.loaded_model.as_deref() == Some(model_path) {
                return Ok(());
            }
        }
        let _ = self
            .send_command(
                &mut guard,
                json!({
                    "op": "load",
                    "model": model_path.to_string_lossy(),
                }),
            )
            .await?;
        if let Some(p) = guard.as_mut() {
            p.loaded_model = Some(model_path.to_path_buf());
        }
        Ok(())
    }

    /// Transcribes `audio_path` using the already-loaded resident Metal model (~40–80ms).
    pub async fn transcribe_wav_loaded(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        prefer_stream: bool,
    ) -> CoreResult<TranscriptDelta> {
        self.transcribe_wav_loaded_with_options(
            audio_path,
            language,
            prefer_stream,
            &AsrTranscribeOptions::default(),
        )
        .await
    }

    /// Transcribes `audio_path` using the already-loaded resident Metal model with
    /// optional vocabulary, rolling-context prompt, and speculative `draft` hypothesis.
    pub async fn transcribe_wav_loaded_with_options(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        prefer_stream: bool,
        options: &AsrTranscribeOptions,
    ) -> CoreResult<TranscriptDelta> {
        let mut guard = self.proc.lock().await;
        let payload = build_transcribe_wav_request(audio_path, language, prefer_stream, options);
        let resp = self.send_command(&mut guard, payload).await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    /// Loads `model_path` if not already loaded and transcribes `audio_path` over the
    /// resident JSONL daemon.
    pub async fn transcribe_file(
        &self,
        model_path: &Path,
        audio_path: &Path,
        language: Option<&str>,
    ) -> CoreResult<TranscriptDelta> {
        self.transcribe_file_with_options(
            model_path,
            audio_path,
            language,
            &AsrTranscribeOptions::default(),
        )
        .await
    }

    /// Loads `model_path` if not already loaded and transcribes `audio_path` with
    /// optional vocabulary, rolling-context prompt, and speculative `draft` hypothesis.
    pub async fn transcribe_file_with_options(
        &self,
        model_path: &Path,
        audio_path: &Path,
        language: Option<&str>,
        options: &AsrTranscribeOptions,
    ) -> CoreResult<TranscriptDelta> {
        let mut guard = self.proc.lock().await;
        let payload =
            build_transcribe_file_request(model_path, audio_path, language, false, options);
        let resp = self.send_command(&mut guard, payload).await?;
        if let Some(p) = guard.as_mut() {
            p.loaded_model = Some(model_path.to_path_buf());
        }
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    /// Dispatches an audio file to an OpenAI / DashScope-compatible online ASR endpoint
    /// via the isolated `votype-asr` sidecar process.
    pub async fn transcribe_online(
        &self,
        endpoint: &str,
        api_key: &str,
        model: &str,
        audio_path: &Path,
        language: Option<&str>,
    ) -> CoreResult<TranscriptDelta> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "transcribe_online",
                    "endpoint": endpoint,
                    "apiKey": api_key,
                    "model": model,
                    "audio": audio_path.to_string_lossy(),
                    "language": language,
                }),
            )
            .await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    pub async fn stream_begin(&self, language: Option<&str>) -> CoreResult<bool> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "stream_begin",
                    "language": language,
                }),
            )
            .await?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("nativeIncremental"))
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub async fn stream_feed(&self, pcm_16k: &[f32]) -> CoreResult<TranscriptDelta> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "stream_feed",
                    "pcm": pcm_16k,
                }),
            )
            .await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    pub async fn stream_finish(&self) -> CoreResult<TranscriptDelta> {
        self.stream_finish_with_options(&AsrTranscribeOptions::default())
            .await
    }

    pub async fn stream_finish_with_options(
        &self,
        options: &AsrTranscribeOptions,
    ) -> CoreResult<TranscriptDelta> {
        let mut guard = self.proc.lock().await;
        let payload = build_stream_finish_request(options);
        let resp = self.send_command(&mut guard, payload).await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    pub async fn shutdown(&self) {
        let mut guard = self.proc.lock().await;
        if let Some(mut proc) = guard.take() {
            let _ = proc.child.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_normalize_and_roundtrip_serde() {
        let opts = AsrTranscribeOptions {
            vocabulary: vec![" Votype ".into(), "   ".into(), "Qwen3-ASR".into()],
            prompt: Some("  上一句上下文  ".into()),
            draft: Some("  预览文本草稿 ".into()),
        };
        let norm = opts.normalized();
        assert_eq!(norm.vocabulary, vec!["Votype", "Qwen3-ASR"]);
        assert_eq!(norm.prompt.as_deref(), Some("上一句上下文"));
        assert_eq!(norm.draft.as_deref(), Some("预览文本草稿"));

        let wire = serde_json::to_string(&norm).unwrap();
        let decoded: AsrTranscribeOptions = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded, norm);

        // Blank draft/prompt normalize to None and are omitted on the wire
        let blank = AsrTranscribeOptions {
            vocabulary: vec![],
            prompt: Some("   ".into()),
            draft: Some("\t\n".into()),
        }
        .normalized();
        assert_eq!(blank, AsrTranscribeOptions::default());
        assert_eq!(serde_json::to_string(&blank).unwrap(), "{}");
    }

    #[test]
    fn request_builders_include_optional_draft_vocab_and_prompt() {
        let opts = AsrTranscribeOptions::default()
            .with_vocabulary(vec!["Votype".into(), "SenseVoice".into()])
            .with_prompt(Some("我们在讨论架构".into()))
            .with_draft(Some("先跑一个预览草稿".into()));

        let wav_req =
            build_transcribe_wav_request(Path::new("/tmp/test.wav"), Some("zh"), false, &opts);
        assert_eq!(wav_req["op"], "transcribe_wav");
        assert_eq!(wav_req["audio"], "/tmp/test.wav");
        assert_eq!(wav_req["language"], "zh");
        assert_eq!(wav_req["stream"], false);
        assert_eq!(wav_req["draft"], "先跑一个预览草稿");
        assert_eq!(wav_req["prompt"], "我们在讨论架构");
        assert_eq!(wav_req["vocabulary"], json!(["Votype", "SenseVoice"]));

        // Round-trip through JSON-Lines string
        let line = serde_json::to_string(&wav_req).unwrap();
        let parsed: Value = serde_json::from_str(&line).unwrap();
        let decoded_opts: AsrTranscribeOptions = serde_json::from_value(parsed).unwrap();
        assert_eq!(decoded_opts, opts);

        let file_req = build_transcribe_file_request(
            Path::new("/models/qwen3-asr.gguf"),
            Path::new("/tmp/test.wav"),
            Some("auto"),
            false,
            &opts,
        );
        assert_eq!(file_req["op"], "transcribe_file");
        assert_eq!(file_req["model"], "/models/qwen3-asr.gguf");
        assert_eq!(file_req["draft"], "先跑一个预览草稿");

        let finish_req = build_stream_finish_request(&opts);
        assert_eq!(finish_req["op"], "stream_finish");
        assert_eq!(finish_req["draft"], "先跑一个预览草稿");

        // Default options omit draft/prompt/vocabulary for backward compatibility
        let minimal = build_transcribe_wav_request(
            Path::new("/tmp/test.wav"),
            None,
            false,
            &AsrTranscribeOptions::default(),
        );
        assert!(minimal.get("draft").is_none());
        assert!(minimal.get("prompt").is_none());
        assert!(minimal.get("vocabulary").is_none());
    }
}
