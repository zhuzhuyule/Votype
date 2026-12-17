//! Async wrappers for macOS native Swift helpers (`VotypeAppleSpeech` and `VotypeVisionOcr`).

use crate::error::{CoreError, CoreResult};
use crate::protocol::{TranscriptDelta, VisionOcrOutput};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct VisionOcrClient {
    binary_path: PathBuf,
}

impl VisionOcrClient {
    pub fn new(binary_path: PathBuf) -> Self {
        Self { binary_path }
    }

    pub async fn recognize_image(&self, image_path: &Path) -> CoreResult<VisionOcrOutput> {
        if !self.binary_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "VotypeVisionOcr helper missing: {}",
                self.binary_path.display()
            )));
        }
        let output = Command::new(&self.binary_path)
            .arg("--image")
            .arg(image_path)
            .output()
            .await?;
        if !output.status.success() {
            return Err(CoreError::Sidecar(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(serde_json::from_str(stdout.trim())?)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleSpeechJsonEvent {
    kind: String,
    #[serde(default)]
    committed: String,
    #[serde(default)]
    tentative: String,
    #[serde(default)]
    is_final: bool,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    locale: Option<String>,
}

/// Live streaming session piping 16 kHz mono f32 LE PCM directly into macOS native
/// `VotypeAppleSpeech --stream` and emitting stitched `TranscriptDelta` frames.
pub struct AppleSpeechStreamHandle {
    pcm_tx: mpsc::UnboundedSender<Vec<u8>>,
    latest: Arc<Mutex<TranscriptDelta>>,
    done_rx: tokio::sync::oneshot::Receiver<TranscriptDelta>,
    child: Arc<tokio::sync::Mutex<Option<Child>>>,
}

impl AppleSpeechStreamHandle {
    pub fn spawn<F>(binary_path: &Path, locale: &str, on_delta: F) -> CoreResult<Self>
    where
        F: Fn(TranscriptDelta) + Send + Sync + 'static,
    {
        if !binary_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "VotypeAppleSpeech helper missing: {}",
                binary_path.display()
            )));
        }

        let mut child = Command::new(binary_path)
            .arg("--stream")
            .arg("--locale")
            .arg(locale)
            .arg("--sample-rate")
            .arg("16000")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;

        let mut stdin: ChildStdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::Sidecar("failed to open VotypeAppleSpeech stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Sidecar("failed to open VotypeAppleSpeech stdout".into()))?;

        let (pcm_tx, mut pcm_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let latest = Arc::new(Mutex::new(TranscriptDelta::default()));
        let latest_for_reader = Arc::clone(&latest);
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<TranscriptDelta>();
        let child_arc = Arc::new(tokio::sync::Mutex::new(Some(child)));

        // Writer task: forwards raw f32 LE PCM chunks and closes stdin cleanly when sender drops.
        tokio::spawn(async move {
            while let Some(bytes) = pcm_rx.recv().await {
                if stdin.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        });

        // Reader task: parses stitched JSONL deltas from VotypeAppleSpeech stdout.
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let mut last_delta = TranscriptDelta::default();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(evt) = serde_json::from_str::<AppleSpeechJsonEvent>(trimmed) {
                    if evt.kind == "delta" || !evt.committed.is_empty() || !evt.tentative.is_empty()
                    {
                        let delta = TranscriptDelta {
                            committed: evt.committed,
                            tentative: evt.tentative,
                            is_final: evt.is_final,
                            revision: evt.revision,
                            language: evt.locale,
                        };
                        last_delta = delta.clone();
                        if let Ok(mut g) = latest_for_reader.lock() {
                            *g = delta.clone();
                        }
                        on_delta(delta);
                    }
                }
            }
            let _ = done_tx.send(last_delta);
        });

        Ok(Self {
            pcm_tx,
            latest,
            done_rx,
            child: child_arc,
        })
    }

    /// Feeds 16 kHz mono f32 PCM samples (safe to call from audio callback thread).
    pub fn feed_f32(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for &s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let _ = self.pcm_tx.send(bytes);
    }

    pub fn latest_text(&self) -> String {
        self.latest
            .lock()
            .map(|g| g.full_text())
            .unwrap_or_default()
    }

    /// Closes stdin to signal end-of-speech and waits up to 5s for the final stitched transcript.
    pub async fn finish(self) -> TranscriptDelta {
        let Self {
            pcm_tx,
            latest,
            done_rx,
            child,
        } = self;
        drop(pcm_tx);
        let result = match tokio::time::timeout(std::time::Duration::from_secs(5), done_rx).await {
            Ok(Ok(delta)) => delta,
            _ => latest.lock().map(|g| g.clone()).unwrap_or_default(),
        };
        if let Some(mut c) = child.lock().await.take() {
            let _ = c.kill().await;
        }
        result
    }
}
