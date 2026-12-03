//! Native Rust Agent Client Protocol (ACP) client for local AI CLIs.
//!
//! Supports Tier 1 native ACP agents over Stdio NDJSON (`agy`, `opencode`, `gemini`)
//! in strict `shared_default` + `advisory` sandbox mode (no filesystem write,
//! no terminal execution, unconditional permission cancellation).

use crate::llm_client::FetchedModel;
use crate::settings::PostProcessProvider;
use log::{debug, info, warn};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// Sentinel model ID representing "follow whatever default model the local CLI picks".
pub const ACP_DEFAULT_MODEL_ID: &str = "default";

const CLIENT_NAME: &str = "votype";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const MODEL_SET_TIMEOUT: Duration = Duration::from_secs(10);
const STDERR_RING_LIMIT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AcpAgentKind {
    Antigravity,
    OpenCode,
    Gemini,
}

impl AcpAgentKind {
    pub fn canonical_id(&self) -> &'static str {
        match self {
            AcpAgentKind::Antigravity => "agy",
            AcpAgentKind::OpenCode => "opencode",
            AcpAgentKind::Gemini => "gemini",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            AcpAgentKind::Antigravity => "Antigravity (agy)",
            AcpAgentKind::OpenCode => "OpenCode",
            AcpAgentKind::Gemini => "Gemini CLI",
        }
    }

    pub fn default_binary_name(&self) -> &'static str {
        self.canonical_id()
    }

    /// Canonical advisory-mode ACP arguments per `acp-integration` v1.1.0.
    /// Never passes `--override_user_agent_name` to `agy`.
    pub fn acp_args(&self) -> &'static [&'static str] {
        match self {
            AcpAgentKind::Antigravity => &["acp", "--stdio", "--disable-telemetry", "--sandbox"],
            AcpAgentKind::OpenCode => &["acp"],
            AcpAgentKind::Gemini => &["--acp", "--allowed-mcp-server-names", ""],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpTarget {
    pub kind: AcpAgentKind,
    pub explicit_binary: Option<PathBuf>,
}

/// Output from a single ACP text prompt turn.
#[derive(Debug, Clone)]
pub struct AcpPromptOutput {
    pub content: String,
    pub reasoning: Option<String>,
    pub total_tokens: Option<i64>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ModelCostTier {
    Free = 1,
    FastIncluded = 2,
    Standard = 3,
    Advanced = 4,
}

/// Parses a provider `base_url` such as `acp://agy`, `acp://opencode`, `acp://gemini`,
/// `agy`, or an explicit executable path like `/Users/me/.local/bin/agy`.
pub fn parse_agent_target(base_url: &str) -> Result<AcpTarget, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err(
            "ACP agent target is empty. Use acp://agy, acp://opencode, or acp://gemini."
                .to_string(),
        );
    }

    let stripped = trimmed
        .strip_prefix("acp://")
        .or_else(|| trimmed.strip_prefix("ACP://"))
        .unwrap_or(trimmed)
        .trim()
        .trim_end_matches('/');

    let lower = stripped.to_ascii_lowercase();
    match lower.as_str() {
        "agy" | "antigravity" => Ok(AcpTarget {
            kind: AcpAgentKind::Antigravity,
            explicit_binary: None,
        }),
        "opencode" | "open-code" => Ok(AcpTarget {
            kind: AcpAgentKind::OpenCode,
            explicit_binary: None,
        }),
        "gemini" | "gemini-cli" => Ok(AcpTarget {
            kind: AcpAgentKind::Gemini,
            explicit_binary: None,
        }),
        _ => {
            // Check if the user supplied an explicit filesystem path to a supported CLI binary.
            let expanded = expand_tilde(stripped);
            let file_name = expanded
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let base_name = file_name
                .strip_suffix(".exe")
                .or_else(|| file_name.strip_suffix(".cmd"))
                .unwrap_or(&file_name);

            let kind = match base_name {
                "agy" | "antigravity" => AcpAgentKind::Antigravity,
                "opencode" => AcpAgentKind::OpenCode,
                "gemini" => AcpAgentKind::Gemini,
                _ => {
                    return Err(format!(
                        "Unsupported ACP agent '{}'. Supported targets: acp://agy, acp://opencode, acp://gemini (or full path to one of these binaries).",
                        trimmed
                    ));
                }
            };

            Ok(AcpTarget {
                kind,
                explicit_binary: Some(expanded),
            })
        }
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Resolves a CLI binary with native install paths prioritized ahead of `nvm`/`pnpm`
/// to avoid PATH version shadowing.
pub fn resolve_binary_path(target: &AcpTarget) -> Result<PathBuf, String> {
    if let Some(explicit) = &target.explicit_binary {
        if is_executable_file(explicit) {
            return Ok(explicit.clone());
        }
        return Err(format!(
            "Configured ACP binary '{}' does not exist or is not executable.",
            explicit.display()
        ));
    }

    let bin = target.kind.default_binary_name();
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join(".local/bin").join(bin));
        candidates.push(home.join(".opencode/bin").join(bin));
        candidates.push(home.join(".bun/bin").join(bin));
        candidates.push(home.join(".cargo/bin").join(bin));
    }

    candidates.push(PathBuf::from("/opt/homebrew/bin").join(bin));
    candidates.push(PathBuf::from("/usr/local/bin").join(bin));

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            candidates.push(dir.join(bin));
        }
    }

    for candidate in candidates {
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
    }

    Err(format!(
        "Local ACP CLI '{}' ({}) was not found in native install paths or PATH. Please install it first.",
        bin,
        target.kind.display_name()
    ))
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Ensures loopback addresses bypass any desktop HTTP proxy.
fn merged_loopback_no_proxy() -> String {
    let existing = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    let mut parts: Vec<String> = existing
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for entry in ["127.0.0.1", "localhost", "::1"] {
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(entry)) {
            parts.push(entry.to_string());
        }
    }
    parts.join(",")
}

/// Checks whether `version` (e.g. `"1.5.20"` or `"v1.5.1-beta"`) is `>= (major, minor, patch)`.
pub(crate) fn semver_gte(version: &str, min_major: u64, min_minor: u64, min_patch: u64) -> bool {
    let cleaned = version.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+', ' ']).next().unwrap_or("");
    let mut nums = core.split('.').map(|part| part.parse::<u64>().ok());
    let Some(Some(maj)) = nums.next() else {
        return false;
    };
    let min = nums.next().flatten().unwrap_or(0);
    let pat = nums.next().flatten().unwrap_or(0);
    (maj, min, pat) >= (min_major, min_minor, min_patch)
}

/// Redacts common API keys and OAuth tokens before logging or returning diagnostics.
pub fn redact_secrets(input: &str) -> String {
    static SECRET_PATTERNS: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
        vec![
            (
                Regex::new(r"(?i)Bearer\s+[A-Za-z0-9._\-]{8,}").unwrap(),
                "Bearer [REDACTED]",
            ),
            (
                Regex::new(r"\bsk-[A-Za-z0-9_\-]{12,}\b").unwrap(),
                "[REDACTED_SK]",
            ),
            (
                Regex::new(r"\bAIza[0-9A-Za-z_\-]{20,}\b").unwrap(),
                "[REDACTED_GOOGLE_KEY]",
            ),
            (
                Regex::new(r"\bya29\.[0-9A-Za-z_\-]{16,}\b").unwrap(),
                "[REDACTED_OAUTH]",
            ),
            (
                Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{16,}\b").unwrap(),
                "[REDACTED_GH]",
            ),
        ]
    });

    let mut out = input.to_string();
    for (re, replacement) in SECRET_PATTERNS.iter() {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

/// Classifies a model ID into the 4 free-first cost tiers defined by `acp-integration` v1.2.0.
fn classify_model_tier(model_id: &str, display_name: &str, is_cli_default: bool) -> ModelCostTier {
    let id_lower = model_id.trim().to_ascii_lowercase();
    let label_lower = display_name.trim().to_ascii_lowercase();

    // Tier 1: Free / Zero-cost / Local runtimes
    if id_lower.ends_with("-free")
        || id_lower.ends_with(":free")
        || id_lower.ends_with("/free")
        || id_lower.contains("free")
        || label_lower.contains("free")
        || id_lower.starts_with("ollama/")
        || id_lower.starts_with("omlx/")
        || id_lower.starts_with("lmstudio/")
        || id_lower.starts_with("local/")
    {
        return ModelCostTier::Free;
    }

    // Tier 4 checked ahead of Standard/Fast so e.g. `claude-sonnet-5-5-high` ranks as Advanced.
    if [
        "high",
        "xhigh",
        "opus",
        "max",
        "thinking",
        "orchestrator",
        "ultra",
    ]
    .iter()
    .any(|tok| contains_token(&id_lower, tok) || contains_token(&label_lower, tok))
    {
        return ModelCostTier::Advanced;
    }

    // Tier 2: Fast lightweight / CLI default
    if is_cli_default
        || ["flash", "mini", "haiku", "low", "fast", "lite", "nano"]
            .iter()
            .any(|tok| contains_token(&id_lower, tok) || contains_token(&label_lower, tok))
    {
        return ModelCostTier::FastIncluded;
    }

    // Tier 3: Standard workhorse
    ModelCostTier::Standard
}

fn contains_token(haystack: &str, token: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

fn rank_models(mut models: Vec<FetchedModel>, cli_default_id: Option<&str>) -> Vec<FetchedModel> {
    // Deduplicate preserving first occurrence
    let mut seen = HashSet::new();
    models.retain(|m| !m.id.trim().is_empty() && seen.insert(m.id.clone()));

    models.sort_by(|a, b| {
        let a_default = cli_default_id.map(|d| d == a.id).unwrap_or(false);
        let b_default = cli_default_id.map(|d| d == b.id).unwrap_or(false);
        let ta = classify_model_tier(&a.id, &a.display_name, a_default);
        let tb = classify_model_tier(&b.id, &b.display_name, b_default);
        ta.cmp(&tb)
            .then_with(|| b_default.cmp(&a_default))
            .then_with(|| a.id.to_ascii_lowercase().cmp(&b.id.to_ascii_lowercase()))
    });

    // Always pin "Follow CLI Default" first so users get zero-config execution.
    let mut result = Vec::with_capacity(models.len() + 1);
    let default_label = match cli_default_id {
        Some(id) if !id.is_empty() => format!("Follow CLI Default ({})", id),
        _ => "Follow CLI Default".to_string(),
    };
    result.push(FetchedModel {
        id: ACP_DEFAULT_MODEL_ID.to_string(),
        display_name: default_label,
    });
    result.extend(models);
    result
}

/// Extracts `(models, current_model_id)` from an ACP `session/new` result payload.
pub(crate) fn extract_models_from_session_new(
    result: &Value,
) -> (Vec<FetchedModel>, Option<String>) {
    let mut models: Vec<FetchedModel> = Vec::new();
    let mut current_model_id: Option<String> = None;

    if let Some(models_obj) = result.get("models") {
        if let Some(cur) = models_obj.get("currentModelId").and_then(|v| v.as_str()) {
            current_model_id = Some(cur.to_string());
        }
        if let Some(arr) = models_obj.get("availableModels").and_then(|v| v.as_array()) {
            for item in arr {
                let id = item
                    .get("modelId")
                    .or_else(|| item.get("id"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if id.is_empty() {
                    continue;
                }
                let name = item
                    .get("name")
                    .or_else(|| item.get("displayName"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(id);
                models.push(FetchedModel {
                    id: id.to_string(),
                    display_name: name.to_string(),
                });
            }
        }
    }

    // Fallback or supplement from `configOptions[id="model"]` (used by OpenCode and ACP v2)
    if let Some(options) = result.get("configOptions").and_then(|v| v.as_array()) {
        for opt in options {
            let is_model_opt = opt.get("id").and_then(|v| v.as_str()) == Some("model")
                || opt.get("category").and_then(|v| v.as_str()) == Some("model");
            if !is_model_opt {
                continue;
            }
            if current_model_id.is_none() {
                if let Some(cur) = opt.get("currentValue").and_then(|v| v.as_str()) {
                    current_model_id = Some(cur.to_string());
                }
            }
            if let Some(choices) = opt.get("options").and_then(|v| v.as_array()) {
                for choice in choices {
                    // Handle flat options `{ value, name }` or grouped `{ group, options: [...] }`
                    if let Some(nested) = choice.get("options").and_then(|v| v.as_array()) {
                        for sub in nested {
                            push_config_option_model(&mut models, sub);
                        }
                    } else {
                        push_config_option_model(&mut models, choice);
                    }
                }
            }
        }
    }

    (models, current_model_id)
}

fn push_config_option_model(models: &mut Vec<FetchedModel>, item: &Value) {
    let id = item
        .get("value")
        .or_else(|| item.get("id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if id.is_empty() {
        return;
    }
    let name = item
        .get("name")
        .or_else(|| item.get("label"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(id);
    if !models.iter().any(|m| m.id == id) {
        models.push(FetchedModel {
            id: id.to_string(),
            display_name: name.to_string(),
        });
    }
}

/// Converts OpenAI-style `{role, content}` messages into a single clean advisory prompt.
pub fn format_messages_for_acp(messages: &[Value]) -> String {
    let mut system_parts: Vec<String> = Vec::new();
    let mut convo_parts: Vec<String> = Vec::new();

    for msg in messages {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("user");
        let content = msg
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .trim();
        if content.is_empty() {
            continue;
        }
        match role {
            "system" | "developer" => system_parts.push(content.to_string()),
            "assistant" => convo_parts.push(format!("[Assistant]\n{}", content)),
            _ => convo_parts.push(content.to_string()),
        }
    }

    if system_parts.is_empty() {
        return convo_parts.join("\n\n");
    }
    if convo_parts.is_empty() {
        return system_parts.join("\n\n");
    }

    format!(
        "<instructions>\n{}\n</instructions>\n\n{}",
        system_parts.join("\n\n"),
        convo_parts.join("\n\n")
    )
}

/// Stateful resident ACP worker wrapping a single CLI subprocess.
struct AcpWorker {
    kind: AcpAgentKind,
    binary: PathBuf,
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<String>>,
    next_id: u64,
    session_id: String,
    current_model: Option<String>,
    available_models: Vec<FetchedModel>,
}

impl AcpWorker {
    async fn spawn(kind: AcpAgentKind, binary: PathBuf) -> Result<Self, String> {
        let mut cmd = Command::new(&binary);
        cmd.args(kind.acp_args())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let no_proxy = merged_loopback_no_proxy();
        cmd.env("NO_PROXY", &no_proxy).env("no_proxy", &no_proxy);

        // Place child in its own process group on Unix so cleanup kills the entire tree.
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Failed to spawn ACP CLI '{}' ({}): {}",
                binary.display(),
                kind.display_name(),
                e
            )
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to attach stdin to ACP child process".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to attach stdout to ACP child process".to_string())?;
        let stderr = child.stderr.take();

        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr_pipe) = stderr {
            let tail_ref = stderr_tail.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr_pipe);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let mut guard = tail_ref.lock().await;
                    guard.push_str(&line);
                    if guard.len() > STDERR_RING_LIMIT {
                        let excess = guard.len() - STDERR_RING_LIMIT;
                        let mut cut = excess;
                        while !guard.is_char_boundary(cut) && cut < guard.len() {
                            cut += 1;
                        }
                        guard.drain(..cut);
                    }
                    line.clear();
                }
            });
        }

        let mut worker = Self {
            kind,
            binary,
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
            stderr_tail,
            next_id: 1,
            session_id: String::new(),
            current_model: None,
            available_models: Vec::new(),
        };

        if let Err(err) = worker.handshake().await {
            worker.shutdown().await;
            return Err(err);
        }

        Ok(worker)
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    async fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("ACP stdin is already closed".to_string());
        };
        let mut line = serde_json::to_string(value)
            .map_err(|e| format!("Failed to serialize ACP JSON-RPC frame: {}", e))?;
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("Failed to write to ACP stdin: {}", e))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("Failed to flush ACP stdin: {}", e))?;
        Ok(())
    }

    async fn handle_reverse_request(&mut self, id: Value, method: &str) -> Result<(), String> {
        if method == "session/request_permission" {
            debug!(
                "[ACP:{}] Denying session/request_permission in advisory sandbox",
                self.kind.canonical_id()
            );
            let reply = json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "outcome": { "outcome": "cancelled" }
                }
            });
            return self.send_json(&reply).await;
        }

        debug!(
            "[ACP:{}] Rejecting unsupported reverse RPC method '{}' in advisory mode",
            self.kind.canonical_id(),
            method
        );
        let reply = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method '{}' is disabled in Votype advisory mode", method)
            }
        });
        self.send_json(&reply).await
    }

    async fn read_until_response<F>(
        &mut self,
        expected_id: u64,
        timeout: Duration,
        mut on_notification: F,
    ) -> Result<Value, String>
    where
        F: FnMut(&str, &Value),
    {
        let deadline = Instant::now() + timeout;
        let mut line = String::new();

        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "ACP request timed out after {}s ({})",
                    timeout.as_secs(),
                    self.kind.display_name()
                ));
            }

            line.clear();
            let read_res = tokio::time::timeout(remaining, self.stdout.read_line(&mut line)).await;
            let bytes = match read_res {
                Ok(Ok(n)) => n,
                Ok(Err(e)) => {
                    return Err(format!(
                        "ACP stdout read error ({}): {}",
                        self.kind.display_name(),
                        e
                    ));
                }
                Err(_) => {
                    return Err(format!(
                        "ACP request timed out after {}s ({})",
                        timeout.as_secs(),
                        self.kind.display_name()
                    ));
                }
            };

            if bytes == 0 {
                let tail = self.stderr_tail.lock().await.trim().to_string();
                let suffix = if tail.is_empty() {
                    String::new()
                } else {
                    format!(": {}", redact_secrets(&tail))
                };
                return Err(format!(
                    "ACP process exited unexpectedly ({}){}",
                    self.kind.display_name(),
                    suffix
                ));
            }

            let trimmed = line.trim();
            if trimmed.is_empty() || !trimmed.starts_with('{') {
                // Ignore any non-JSON preamble noise emitted to stdout.
                continue;
            }

            let Ok(frame) = serde_json::from_str::<Value>(trimmed) else {
                debug!(
                    "[ACP:{}] Skipping non-JSON stdout line",
                    self.kind.canonical_id()
                );
                continue;
            };

            let has_method = frame.get("method").and_then(|m| m.as_str());
            let frame_id = frame.get("id");

            if let Some(method) = has_method {
                if let Some(req_id) = frame_id {
                    // Agent -> Client reverse JSON-RPC request
                    self.handle_reverse_request(req_id.clone(), method).await?;
                } else {
                    // JSON-RPC notification (e.g. session/update)
                    let params = frame.get("params").unwrap_or(&Value::Null);
                    on_notification(method, params);
                }
                continue;
            }

            if let Some(id_val) = frame_id {
                if id_val.as_u64() == Some(expected_id) {
                    if let Some(err) = frame.get("error") {
                        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
                        let msg = err
                            .get("message")
                            .and_then(|m| m.as_str())
                            .unwrap_or("Unknown ACP error");
                        return Err(format!("ACP RPC error ({}): {}", code, redact_secrets(msg)));
                    }
                    return Ok(frame.get("result").cloned().unwrap_or(Value::Null));
                }
            }
        }
    }

    async fn handshake(&mut self) -> Result<(), String> {
        // 1. initialize (honest clientInfo, advisory clientCapabilities)
        let init_id = self.alloc_id();
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": init_id,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": {
                    "name": CLIENT_NAME,
                    "version": CLIENT_VERSION
                }
            }
        });
        self.send_json(&init_req).await?;
        let init_res = self
            .read_until_response(init_id, HANDSHAKE_TIMEOUT, |_, _| {})
            .await?;

        // Enforce `agy >= 1.5.1` open-model compliance rule
        if self.kind == AcpAgentKind::Antigravity {
            if let Some(ver) = init_res
                .get("agentInfo")
                .and_then(|i| i.get("version"))
                .and_then(|v| v.as_str())
            {
                if !semver_gte(ver, 1, 5, 1) {
                    return Err(format!(
                        "Antigravity CLI version {} is below minimum required 1.5.1. Please upgrade `agy` instead of spoofing clientInfo.",
                        ver
                    ));
                }
                info!("[ACP:agy] Initialized Antigravity ACP Server v{}", ver);
            }
        }

        // 2. session/new with empty mcpServers and temp cwd
        let cwd = std::env::temp_dir().to_string_lossy().to_string();
        let new_id = self.alloc_id();
        let new_req = json!({
            "jsonrpc": "2.0",
            "id": new_id,
            "method": "session/new",
            "params": {
                "cwd": cwd,
                "mcpServers": []
            }
        });
        self.send_json(&new_req).await?;
        let new_res = self
            .read_until_response(new_id, HANDSHAKE_TIMEOUT, |_, _| {})
            .await?;

        let session_id = new_res
            .get("sessionId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!(
                    "ACP session/new did not return a sessionId ({})",
                    self.kind.display_name()
                )
            })?
            .to_string();

        let (raw_models, current_model) = extract_models_from_session_new(&new_res);
        self.session_id = session_id;
        self.current_model = current_model.clone();
        self.available_models = rank_models(raw_models, current_model.as_deref());

        info!(
            "[ACP:{}] Session ready (models={}, default={:?}, bin={})",
            self.kind.canonical_id(),
            self.available_models.len(),
            self.current_model,
            self.binary.display()
        );
        Ok(())
    }

    async fn maybe_select_model(&mut self, requested_model: &str) -> Result<(), String> {
        let trimmed = requested_model.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(ACP_DEFAULT_MODEL_ID) {
            return Ok(());
        }
        if self.current_model.as_deref() == Some(trimmed) {
            return Ok(());
        }

        // Preferred ACP v1/v2 way: `session/set_config_option`
        let req_id = self.alloc_id();
        let req = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "session/set_config_option",
            "params": {
                "sessionId": self.session_id,
                "configId": "model",
                "value": trimmed
            }
        });
        self.send_json(&req).await?;
        match self
            .read_until_response(req_id, MODEL_SET_TIMEOUT, |_, _| {})
            .await
        {
            Ok(_) => {
                self.current_model = Some(trimmed.to_string());
                return Ok(());
            }
            Err(first_err) => {
                debug!(
                    "[ACP:{}] session/set_config_option failed ({}), trying session/set_model",
                    self.kind.canonical_id(),
                    first_err
                );
            }
        }

        // Legacy fallback: `session/set_model`
        let fallback_id = self.alloc_id();
        let fallback_req = json!({
            "jsonrpc": "2.0",
            "id": fallback_id,
            "method": "session/set_model",
            "params": {
                "sessionId": self.session_id,
                "modelId": trimmed
            }
        });
        self.send_json(&fallback_req).await?;
        match self
            .read_until_response(fallback_id, MODEL_SET_TIMEOUT, |_, _| {})
            .await
        {
            Ok(_) => {
                self.current_model = Some(trimmed.to_string());
            }
            Err(err) => {
                warn!(
                    "[ACP:{}] Unable to switch model to '{}' ({}); continuing with CLI active model",
                    self.kind.canonical_id(),
                    trimmed,
                    err
                );
            }
        }
        Ok(())
    }

    async fn prompt(
        &mut self,
        model: &str,
        prompt_text: &str,
        timeout: Duration,
    ) -> Result<AcpPromptOutput, String> {
        let start = Instant::now();
        self.maybe_select_model(model).await?;

        let prompt_id = self.alloc_id();
        let req = json!({
            "jsonrpc": "2.0",
            "id": prompt_id,
            "method": "session/prompt",
            "params": {
                "sessionId": self.session_id,
                "prompt": [
                    {
                        "type": "text",
                        "text": prompt_text
                    }
                ]
            }
        });
        self.send_json(&req).await?;

        let mut content = String::new();
        let mut reasoning = String::new();
        let mut total_tokens: Option<i64> = None;
        let mut stream_error: Option<String> = None;

        let res = self
            .read_until_response(prompt_id, timeout, |method, params| {
                if method != "session/update" {
                    return;
                }
                let update = params.get("update").unwrap_or(params);
                let kind = update
                    .get("sessionUpdate")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match kind {
                    "agent_message_chunk" => {
                        extract_chunk_text(update, &mut content);
                    }
                    "agent_thought_chunk" => {
                        extract_chunk_text(update, &mut reasoning);
                    }
                    "usage_update" => {
                        if let Some(t) = update
                            .get("totalTokens")
                            .or_else(|| update.get("usage").and_then(|u| u.get("totalTokens")))
                            .and_then(|v| v.as_i64())
                        {
                            total_tokens = Some(t);
                        }
                    }
                    "error" => {
                        if let Some(msg) = update
                            .get("message")
                            .or_else(|| update.get("error"))
                            .and_then(|v| v.as_str())
                        {
                            stream_error = Some(redact_secrets(msg));
                        }
                    }
                    _ => {}
                }
            })
            .await;

        if let Err(err) = res {
            // Best-effort cancel before caller tears down the worker
            let _ = self
                .send_json(&json!({
                    "jsonrpc": "2.0",
                    "method": "session/cancel",
                    "params": { "sessionId": self.session_id }
                }))
                .await;
            return Err(err);
        }

        if content.trim().is_empty() {
            if let Some(err) = stream_error {
                return Err(format!("ACP stream error: {}", err));
            }
            return Err(format!(
                "ACP agent ({}) returned an empty response.",
                self.kind.display_name()
            ));
        }

        let reasoning_opt = if reasoning.trim().is_empty() {
            None
        } else {
            Some(reasoning)
        };

        Ok(AcpPromptOutput {
            content,
            reasoning: reasoning_opt,
            total_tokens,
            duration_ms: start.elapsed().as_millis() as u64,
        })
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Guardrail D: graceful process-tree cleanup (`close stdin -> 400ms -> SIGTERM -> SIGKILL`).
    async fn shutdown(&mut self) {
        self.stdin.take();

        if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(400), self.child.wait()).await
        {
            return;
        }

        #[cfg(unix)]
        if let Some(pid) = self.child.id() {
            let pgid = -(pid as libc::pid_t);
            unsafe {
                libc::kill(pgid, libc::SIGTERM);
            }
            if let Ok(Ok(_)) =
                tokio::time::timeout(Duration::from_millis(400), self.child.wait()).await
            {
                return;
            }
            unsafe {
                libc::kill(pgid, libc::SIGKILL);
            }
        }

        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

fn extract_chunk_text(update: &Value, out: &mut String) {
    if let Some(content) = update.get("content") {
        if let Some(text) = content.get("text").and_then(|v| v.as_str()) {
            out.push_str(text);
            return;
        }
        if let Some(text) = content.as_str() {
            out.push_str(text);
            return;
        }
        if let Some(arr) = content.as_array() {
            for item in arr {
                if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                    out.push_str(text);
                }
            }
            return;
        }
    }
    if let Some(text) = update.get("text").and_then(|v| v.as_str()) {
        out.push_str(text);
    }
}

/// Global resident ACP worker pool keyed by `(kind, binary_path)`.
/// Each worker is guarded by its own async `Mutex` so turns serialize per session
/// without blocking other agents.
struct AcpSessionPool {
    workers: Mutex<HashMap<(AcpAgentKind, PathBuf), Arc<Mutex<Option<AcpWorker>>>>>,
}

static ACP_POOL: Lazy<AcpSessionPool> = Lazy::new(|| AcpSessionPool {
    workers: Mutex::new(HashMap::new()),
});

async fn get_worker_slot(kind: AcpAgentKind, binary: PathBuf) -> Arc<Mutex<Option<AcpWorker>>> {
    let mut map = ACP_POOL.workers.lock().await;
    map.entry((kind, binary))
        .or_insert_with(|| Arc::new(Mutex::new(None)))
        .clone()
}

/// Fallback CLI model discovery when `session/new` returns no explicit model catalog
/// (e.g. `opencode models` or `gemini --list-models`).
async fn probe_cli_models_fallback(kind: AcpAgentKind, binary: &Path) -> Vec<FetchedModel> {
    let args: &[&str] = match kind {
        AcpAgentKind::OpenCode => &["models"],
        AcpAgentKind::Gemini => &["--list-models"],
        AcpAgentKind::Antigravity => return Vec::new(),
    };

    let output = tokio::time::timeout(
        Duration::from_secs(15),
        Command::new(binary).args(args).output(),
    )
    .await;

    let Ok(Ok(out)) = output else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut models = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("Available")
            || line.starts_with("Model")
            || line.starts_with('-')
            || line.starts_with('#')
        {
            continue;
        }
        // Take first whitespace-separated token as model ID
        if let Some(id) = line.split_whitespace().next() {
            if id.len() >= 3 && id.chars().all(|c| !c.is_control()) {
                models.push(FetchedModel {
                    id: id.to_string(),
                    display_name: id.to_string(),
                });
            }
        }
    }
    models
}

/// Fetches available models for an ACP provider via a real `initialize` + `session/new` handshake.
pub async fn fetch_models(provider: &PostProcessProvider) -> Result<Vec<FetchedModel>, String> {
    let target = parse_agent_target(&provider.base_url)?;
    let binary = resolve_binary_path(&target)?;
    let slot = get_worker_slot(target.kind, binary.clone()).await;

    let mut guard = slot.lock().await;
    let need_spawn = match guard.as_mut() {
        Some(w) => !w.is_alive(),
        None => true,
    };
    if need_spawn {
        if let Some(mut old) = guard.take() {
            old.shutdown().await;
        }
        let worker = AcpWorker::spawn(target.kind, binary.clone()).await?;
        *guard = Some(worker);
    }

    let worker = guard
        .as_mut()
        .ok_or_else(|| "ACP worker missing after spawn".to_string())?;

    // If session/new only yielded the synthetic "default" entry, try CLI fallback listing.
    if worker.available_models.len() <= 1 {
        let fallback = probe_cli_models_fallback(target.kind, &binary).await;
        if !fallback.is_empty() {
            worker.available_models = rank_models(fallback, worker.current_model.as_deref());
        }
    }

    Ok(worker.available_models.clone())
}

/// Executes a single-turn text prompt against a local ACP CLI agent.
pub async fn send_prompt(
    provider: &PostProcessProvider,
    model: &str,
    prompt_text: &str,
    timeout_secs: u64,
) -> Result<AcpPromptOutput, String> {
    let target = parse_agent_target(&provider.base_url)?;
    let binary = resolve_binary_path(&target)?;
    let slot = get_worker_slot(target.kind, binary.clone()).await;

    let mut guard = slot.lock().await;
    let need_spawn = match guard.as_mut() {
        Some(w) => !w.is_alive(),
        None => true,
    };
    if need_spawn {
        if let Some(mut old) = guard.take() {
            old.shutdown().await;
        }
        let worker = AcpWorker::spawn(target.kind, binary).await?;
        *guard = Some(worker);
    }

    let worker = guard
        .as_mut()
        .ok_or_else(|| "ACP worker missing after spawn".to_string())?;

    let result = worker
        .prompt(model, prompt_text, Duration::from_secs(timeout_secs))
        .await;

    if result.is_err() {
        // Tear down potentially wedged/corrupted worker so the next turn starts clean.
        if let Some(mut broken) = guard.take() {
            broken.shutdown().await;
        }
    }

    result
}

/// Executes an OpenAI-style messages array against a local ACP CLI agent.
pub async fn send_chat_messages(
    provider: &PostProcessProvider,
    model: &str,
    messages: &[Value],
    timeout_secs: u64,
) -> Result<AcpPromptOutput, String> {
    let prompt_text = format_messages_for_acp(messages);
    send_prompt(provider, model, &prompt_text, timeout_secs).await
}

/// Shuts down all resident ACP child processes cleanly on application exit.
pub async fn shutdown_all_sessions() {
    let slots: Vec<Arc<Mutex<Option<AcpWorker>>>> = {
        let mut map = ACP_POOL.workers.lock().await;
        map.drain().map(|(_, v)| v).collect()
    };
    for slot in slots {
        let mut guard = slot.lock().await;
        if let Some(mut worker) = guard.take() {
            worker.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_and_path_targets() {
        assert_eq!(
            parse_agent_target("acp://agy").unwrap().kind,
            AcpAgentKind::Antigravity
        );
        assert_eq!(
            parse_agent_target("acp://opencode").unwrap().kind,
            AcpAgentKind::OpenCode
        );
        assert_eq!(
            parse_agent_target("gemini").unwrap().kind,
            AcpAgentKind::Gemini
        );
        let path_target = parse_agent_target("/opt/homebrew/bin/agy").unwrap();
        assert_eq!(path_target.kind, AcpAgentKind::Antigravity);
        assert_eq!(
            path_target.explicit_binary,
            Some(PathBuf::from("/opt/homebrew/bin/agy"))
        );
        assert!(parse_agent_target("acp://unknown-cli").is_err());
    }

    #[test]
    fn enforces_semver_threshold() {
        assert!(semver_gte("1.5.20", 1, 5, 1));
        assert!(semver_gte("1.5.1", 1, 5, 1));
        assert!(semver_gte("v2.0.0", 1, 5, 1));
        assert!(!semver_gte("1.5.0", 1, 5, 1));
        assert!(!semver_gte("1.3.9", 1, 5, 1));
    }

    #[test]
    fn ranks_models_free_first_with_default_pinned() {
        let raw = vec![
            FetchedModel {
                id: "claude-opus-5-5-high".into(),
                display_name: "Claude Opus 5.5 (High)".into(),
            },
            FetchedModel {
                id: "gemini-4-neon-medium".into(),
                display_name: "Gemini 4 Neon (Medium)".into(),
            },
            FetchedModel {
                id: "opencode/beam-free".into(),
                display_name: "Beam Free".into(),
            },
            FetchedModel {
                id: "gemini-4-flash".into(),
                display_name: "Gemini 4 Flash".into(),
            },
        ];
        let ranked = rank_models(raw, Some("gemini-4-flash"));
        assert_eq!(ranked[0].id, ACP_DEFAULT_MODEL_ID);
        assert_eq!(ranked[1].id, "opencode/beam-free");
        assert_eq!(ranked[2].id, "gemini-4-flash");
        assert_eq!(ranked[3].id, "gemini-4-neon-medium");
        assert_eq!(ranked[4].id, "claude-opus-5-5-high");
    }

    #[test]
    fn extracts_models_from_session_new_payload() {
        let payload = json!({
            "sessionId": "abc",
            "models": {
                "currentModelId": "gemini-4-neon-high",
                "availableModels": [
                    { "modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)" }
                ]
            },
            "configOptions": [
                {
                    "id": "model",
                    "currentValue": "gemini-4-neon-high",
                    "options": [
                        { "value": "opencode/beam-free", "name": "Beam Free" }
                    ]
                }
            ]
        });
        let (models, current) = extract_models_from_session_new(&payload);
        assert_eq!(current.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-4-neon-high");
        assert_eq!(models[1].id, "opencode/beam-free");
    }

    #[test]
    fn formats_messages_and_redacts_secrets() {
        let msgs = vec![
            json!({ "role": "system", "content": "Clean up ASR text." }),
            json!({ "role": "user", "content": "hello world" }),
        ];
        let prompt = format_messages_for_acp(&msgs);
        assert!(prompt.contains("<instructions>"));
        assert!(prompt.contains("Clean up ASR text."));
        assert!(prompt.contains("hello world"));

        let redacted = redact_secrets("Bearer eyJhbGciOiJIUzI1NiJ9 sk-1234567890abcdef");
        assert!(!redacted.contains("eyJhbGci"));
        assert!(!redacted.contains("sk-1234567890abcdef"));
    }
}
