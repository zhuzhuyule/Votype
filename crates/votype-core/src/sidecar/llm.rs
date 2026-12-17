//! Async JSONL client for the isolated `votype-llm` sidecar process.

use crate::error::{CoreError, CoreResult};
use crate::protocol::{LlmRunOutcome, WarmPrefixOutcome};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot, Mutex};

enum StdinMessage {
    Command {
        line: String,
        ack: oneshot::Sender<std::io::Result<()>>,
    },
    Notify(String),
}

struct AsrGpuState {
    refcount: AtomicUsize,
    stdin_tx: StdMutex<Option<mpsc::UnboundedSender<StdinMessage>>>,
}

impl AsrGpuState {
    fn new() -> Self {
        Self {
            refcount: AtomicUsize::new(0),
            stdin_tx: StdMutex::new(None),
        }
    }

    fn is_busy(&self) -> bool {
        self.refcount.load(Ordering::SeqCst) > 0
    }

    fn refcount(&self) -> usize {
        self.refcount.load(Ordering::SeqCst)
    }

    fn set_busy(&self, busy: bool) -> bool {
        if busy {
            let prev = self.refcount.fetch_add(1, Ordering::SeqCst);
            if prev == 0 {
                self.notify_asr_gpu(true);
            }
            true
        } else {
            let mut cur = self.refcount.load(Ordering::SeqCst);
            let prev = loop {
                let next = cur.saturating_sub(1);
                match self
                    .refcount
                    .compare_exchange(cur, next, Ordering::SeqCst, Ordering::SeqCst)
                {
                    Ok(p) => break p,
                    Err(actual) => cur = actual,
                }
            };
            if prev == 1 {
                self.notify_asr_gpu(false);
            }
            prev > 1
        }
    }

    fn attach_stdin_and_sync(&self, tx: mpsc::UnboundedSender<StdinMessage>) {
        let mut guard = self.stdin_tx.lock().unwrap_or_else(|e| e.into_inner());
        let busy = self.is_busy();
        if busy {
            let _ = tx.send(StdinMessage::Notify(asr_gpu_jsonl(true)));
        }
        *guard = Some(tx);
    }

    fn sync_current_state(&self) {
        let guard = self.stdin_tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.as_ref() {
            let busy = self.is_busy();
            let _ = tx.send(StdinMessage::Notify(asr_gpu_jsonl(busy)));
        }
    }

    fn detach_stdin(&self) {
        let mut guard = self.stdin_tx.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    fn notify_asr_gpu(&self, busy: bool) {
        let guard = self.stdin_tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(StdinMessage::Notify(asr_gpu_jsonl(busy)));
        }
    }

    fn sender(&self) -> Option<mpsc::UnboundedSender<StdinMessage>> {
        self.stdin_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

fn asr_gpu_jsonl(busy: bool) -> String {
    format!("{{\"op\":\"asrGpu\",\"busy\":{busy}}}\n")
}

/// RAII guard holding an active local Metal ASR GPU turn against `votype-llm`.
///
/// While at least one `AsrGpuGuard` is alive, `votype-llm` is kept in `asrGpu: true`
/// mode so speculative LLM prefills yield in 64-token chunks while formal polish requests
/// continue unimpeded. Dropping the last active guard automatically decrements the atomic
/// refcount to 0 and sends `{"op":"asrGpu","busy":false}` out-of-band.
pub struct AsrGpuGuard {
    state: Arc<AsrGpuState>,
}

impl Drop for AsrGpuGuard {
    fn drop(&mut self) {
        self.state.set_busy(false);
    }
}

pub struct LlmSidecarClient {
    binary_path: PathBuf,
    idle_timeout_secs: u64,
    next_id: AtomicU64,
    asr_gpu: Arc<AsrGpuState>,
    proc: Mutex<Option<RunningLlmProc>>,
}

struct RunningLlmProc {
    child: Child,
    stdout: BufReader<ChildStdout>,
    loaded_model: Option<PathBuf>,
}

impl LlmSidecarClient {
    pub fn new(binary_path: PathBuf, idle_timeout_secs: u64) -> Self {
        Self {
            binary_path,
            idle_timeout_secs,
            next_id: AtomicU64::new(1),
            asr_gpu: Arc::new(AsrGpuState::new()),
            proc: Mutex::new(None),
        }
    }

    /// Refcounted process-side ASR GPU contention toggle.
    ///
    /// - `busy = true` increments the atomic refcount and sends `{"op":"asrGpu","busy":true}`
    ///   out-of-band on the `0 -> 1` transition.
    /// - `busy = false` saturating-decrements the refcount and sends `{"op":"asrGpu","busy":false}`
    ///   out-of-band on the `1 -> 0` transition.
    ///
    /// Returns whether ASR GPU is currently marked busy after this call.
    pub fn set_asr_gpu_busy(&self, busy: bool) -> bool {
        self.asr_gpu.set_busy(busy)
    }

    /// Acquires an owned RAII `AsrGpuGuard` for a local Metal ASR call.
    pub fn asr_gpu_turn(&self) -> AsrGpuGuard {
        self.asr_gpu.set_busy(true);
        AsrGpuGuard {
            state: Arc::clone(&self.asr_gpu),
        }
    }

    /// Returns true if one or more local Metal ASR GPU turns are active.
    pub fn is_asr_gpu_busy(&self) -> bool {
        self.asr_gpu.is_busy()
    }

    /// Returns the current active ASR GPU refcount.
    pub fn asr_gpu_refcount(&self) -> usize {
        self.asr_gpu.refcount()
    }

    async fn ensure_running(&self, guard: &mut Option<RunningLlmProc>) -> CoreResult<bool> {
        if let Some(p) = guard.as_mut() {
            if p.child.try_wait()?.is_none() {
                return Ok(false);
            }
        }
        self.asr_gpu.detach_stdin();
        *guard = None;

        if !self.binary_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "votype-llm sidecar missing: {}",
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
            .ok_or_else(|| CoreError::Sidecar("failed to open votype-llm stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Sidecar("failed to open votype-llm stdout".into()))?;

        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(stdin_writer_loop(stdin, rx));
        self.asr_gpu.attach_stdin_and_sync(tx);

        *guard = Some(RunningLlmProc {
            child,
            stdout: BufReader::new(stdout),
            loaded_model: None,
        });
        Ok(true)
    }

    async fn send_command(
        &self,
        guard: &mut Option<RunningLlmProc>,
        mut payload: Value,
    ) -> CoreResult<Value> {
        self.ensure_running(guard).await?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        payload["id"] = json!(id);

        let mut line = serde_json::to_string(&payload)?;
        line.push('\n');

        let tx = self
            .asr_gpu
            .sender()
            .ok_or_else(|| CoreError::Sidecar("votype-llm stdin channel unavailable".into()))?;
        let (ack_tx, ack_rx) = oneshot::channel();
        tx.send(StdinMessage::Command { line, ack: ack_tx })
            .map_err(|_| CoreError::Sidecar("votype-llm stdin writer closed".into()))?;

        match ack_rx.await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                self.asr_gpu.detach_stdin();
                *guard = None;
                return Err(err.into());
            }
            Err(_) => {
                self.asr_gpu.detach_stdin();
                *guard = None;
                return Err(CoreError::Sidecar(
                    "votype-llm stdin writer terminated unexpectedly".into(),
                ));
            }
        }

        let proc = guard.as_mut().unwrap();
        let mut resp_line = String::new();
        let n = proc.stdout.read_line(&mut resp_line).await?;
        if n == 0 {
            self.asr_gpu.detach_stdin();
            *guard = None;
            return Err(CoreError::Sidecar(
                "votype-llm closed stdout unexpectedly".into(),
            ));
        }
        let resp: Value = serde_json::from_str(resp_line.trim())?;
        if let Some(err) = resp.get("error").and_then(Value::as_str) {
            return Err(CoreError::Sidecar(err.to_string()));
        }
        Ok(resp)
    }

    pub async fn ensure_model_loaded(&self, model_path: &Path, gpu: bool) -> CoreResult<()> {
        let mut guard = self.proc.lock().await;
        if let Some(p) = guard.as_mut() {
            if p.child.try_wait()?.is_none() && p.loaded_model.as_deref() == Some(model_path) {
                return Ok(());
            }
        }
        let was_running = guard
            .as_mut()
            .is_some_and(|p| p.child.try_wait().ok().flatten().is_none());
        let _ = self
            .send_command(
                &mut guard,
                json!({
                    "op": "load",
                    "model": model_path.to_string_lossy(),
                    "gpu": gpu,
                    "threads": 4,
                    "contextTokens": 4096,
                    "draftTokens": 15
                }),
            )
            .await?;
        if let Some(p) = guard.as_mut() {
            p.loaded_model = Some(model_path.to_path_buf());
        }
        if was_running {
            self.asr_gpu.sync_current_state();
        }
        Ok(())
    }

    pub async fn warm_prefix(
        &self,
        prefix_key: &str,
        prefix: &str,
    ) -> CoreResult<WarmPrefixOutcome> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "warm_prefix",
                    "prefixKey": prefix_key,
                    "prefix": prefix,
                    "speculative": true
                }),
            )
            .await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    /// Head-only speculative KV-cache prewarm (`op: "run"`, `maxTokens: 0`, `speculative: true`).
    ///
    /// Prefills only the reusable head prefix in 64-token chunks while yielding to local Metal ASR
    /// whenever `asrGpu` is busy, and preserves partial progress if preempted by a formal polish.
    pub async fn warm_prefix_only(
        &self,
        head: &str,
        prefix_key: Option<&str>,
    ) -> CoreResult<LlmRunOutcome> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "run",
                    "head": head,
                    "body": "",
                    "tail": "",
                    "source": "",
                    "previous": "",
                    "maxTokens": 0,
                    "speculative": true,
                    "prefixKey": prefix_key
                }),
            )
            .await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn run_polish(
        &self,
        head: &str,
        body: &str,
        tail: &str,
        source: &str,
        previous: &str,
        max_tokens: usize,
        prefix_key: Option<&str>,
    ) -> CoreResult<LlmRunOutcome> {
        let mut guard = self.proc.lock().await;
        let resp = self
            .send_command(
                &mut guard,
                json!({
                    "op": "run",
                    "head": head,
                    "body": body,
                    "tail": tail,
                    "source": source,
                    "previous": previous,
                    "maxTokens": max_tokens,
                    "speculative": false,
                    "prefixKey": prefix_key
                }),
            )
            .await?;
        Ok(serde_json::from_value(
            resp.get("result").cloned().unwrap_or(resp),
        )?)
    }

    pub async fn shutdown(&self) {
        let mut guard = self.proc.lock().await;
        self.asr_gpu.detach_stdin();
        if let Some(mut proc) = guard.take() {
            let _ = proc.child.kill().await;
        }
    }
}

async fn stdin_writer_loop(mut stdin: ChildStdin, mut rx: mpsc::UnboundedReceiver<StdinMessage>) {
    while let Some(msg) = rx.recv().await {
        match msg {
            StdinMessage::Command { line, ack } => {
                let res = async {
                    stdin.write_all(line.as_bytes()).await?;
                    stdin.flush().await
                }
                .await;
                let failed = res.is_err();
                let _ = ack.send(res);
                if failed {
                    break;
                }
            }
            StdinMessage::Notify(line) => {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tempfile::tempdir;

    #[cfg(unix)]
    fn write_mock_sidecar(dir: &Path, log_path: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script_path = dir.join("mock-votype-llm.sh");
        let script = format!(
            r#"#!/bin/sh
LOG="{}"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  case "$line" in
    *'"op":"asrGpu"'*)
      continue
      ;;
    *'"op":"load"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{{"id":%s,"result":{{"gpu":true,"stagesMs":[1,1,1]}}}}\n' "$id"
      ;;
    *'"op":"run"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{{"id":%s,"result":{{"text":"","cancelled":false,"promptTokens":10,"promptEvaluated":8,"outputTokens":0,"forwardPasses":0,"promptMs":1.5,"generateMs":0.0}}}}\n' "$id"
      ;;
    *)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{{"id":%s,"result":{{"ok":true}}}}\n' "$id"
      ;;
  esac
done
"#,
            log_path.display()
        );
        std::fs::write(&script_path, script).unwrap();
        let mut perms = std::fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script_path, perms).unwrap();
        script_path
    }

    #[test]
    fn refcount_and_raii_guard_nest_and_prevent_underflow() {
        let client = LlmSidecarClient::new(PathBuf::from("/nonexistent/votype-llm"), 60);
        assert!(!client.is_asr_gpu_busy());
        assert_eq!(client.asr_gpu_refcount(), 0);

        // Underflow guard: releasing at 0 stays at 0
        assert!(!client.set_asr_gpu_busy(false));
        assert_eq!(client.asr_gpu_refcount(), 0);

        let g1 = client.asr_gpu_turn();
        assert!(client.is_asr_gpu_busy());
        assert_eq!(client.asr_gpu_refcount(), 1);

        {
            let g2 = client.asr_gpu_turn();
            assert!(client.is_asr_gpu_busy());
            assert_eq!(client.asr_gpu_refcount(), 2);

            assert!(client.set_asr_gpu_busy(true));
            assert_eq!(client.asr_gpu_refcount(), 3);
            assert!(client.set_asr_gpu_busy(false));
            assert_eq!(client.asr_gpu_refcount(), 2);
            drop(g2);
        }

        // g1 still alive -> still busy
        assert!(client.is_asr_gpu_busy());
        assert_eq!(client.asr_gpu_refcount(), 1);

        drop(g1);
        assert!(!client.is_asr_gpu_busy());
        assert_eq!(client.asr_gpu_refcount(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sidecar_receives_asr_gpu_transitions_resyncs_on_restart_and_reload_and_supports_warm_prefix_only(
    ) {
        let dir = tempdir().unwrap();
        let log_path = dir.path().join("stdin.log");
        let bin = write_mock_sidecar(dir.path(), &log_path);
        let client = LlmSidecarClient::new(bin, 60);

        // Hold an ASR GPU guard BEFORE sidecar starts: spawn must auto-send busy:true first
        let guard1 = client.asr_gpu_turn();
        client
            .ensure_model_loaded(Path::new("/tmp/model-a.gguf"), true)
            .await
            .unwrap();

        // Nested guard must NOT duplicate busy:true
        let guard2 = client.asr_gpu_turn();
        drop(guard2);
        // Reloading a different model must re-sync current busy:true state
        client
            .ensure_model_loaded(Path::new("/tmp/model-b.gguf"), true)
            .await
            .unwrap();

        // Dropping the last guard must send busy:false
        drop(guard1);
        // Trigger warm_prefix_only (maxTokens: 0)
        let warm = client
            .warm_prefix_only("<|im_start|>system\nhi", Some("live-dictation"))
            .await
            .unwrap();
        assert_eq!(warm.output_tokens, 0);
        assert_eq!(warm.prompt_evaluated, 8);

        // Now acquire guard, shut down sidecar, and restart it: restarted sidecar must receive busy:true
        let _guard3 = client.asr_gpu_turn();
        client.shutdown().await;
        client
            .ensure_model_loaded(Path::new("/tmp/model-b.gguf"), true)
            .await
            .unwrap();

        tokio::time::sleep(Duration::from_millis(50)).await;
        client.shutdown().await;

        let lines: Vec<Value> = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect();

        // Line 0: initial spawn synced busy:true before load
        assert_eq!(lines[0]["op"], "asrGpu");
        assert_eq!(lines[0]["busy"], true);
        assert_eq!(lines[1]["op"], "load");

        // Reload of model-b triggered a busy:true resync
        let load_b_idx = lines
            .iter()
            .position(|v| v["op"] == "load" && v["model"] == "/tmp/model-b.gguf")
            .unwrap();
        assert!(lines[load_b_idx + 1..]
            .iter()
            .any(|v| v["op"] == "asrGpu" && v["busy"] == true));
        assert!(lines
            .iter()
            .any(|v| v["op"] == "asrGpu" && v["busy"] == false));

        // warm_prefix_only sent op:run with maxTokens:0 and speculative:true
        let warm_cmd = lines.iter().find(|v| v["op"] == "run").unwrap();
        assert_eq!(warm_cmd["maxTokens"], 0);
        assert_eq!(warm_cmd["speculative"], true);
        assert_eq!(warm_cmd["prefixKey"], "live-dictation");

        // After shutdown & restart while _guard3 was held, busy:true appeared before the final load
        let last_load_idx = lines.iter().rposition(|v| v["op"] == "load").unwrap();
        assert!(last_load_idx > 0);
        assert_eq!(lines[last_load_idx - 1]["op"], "asrGpu");
        assert_eq!(lines[last_load_idx - 1]["busy"], true);
    }
}
