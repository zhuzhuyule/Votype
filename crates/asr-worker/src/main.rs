//! `votype-asr` isolated sidecar binary.
//! Encapsulates `transcribe-cpp` (SenseVoice / Qwen3-ASR / Fun-ASR-Nano / Whisper /
//! Moonshine Streaming / Nemotron Streaming), Stream-ASR directory detection, and
//! online ASR HTTP dispatch — keeping main `votype-desktop` 100% free of ggml/ORT/MNN.

mod local_gguf;
mod online;

use clap::Parser;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use votype_core::sidecar::asr::AsrTranscribeOptions;

#[derive(Debug, Parser)]
#[command(name = "votype-asr", about = "Votype isolated ASR sidecar")]
struct Args {
    /// Print available backends & capabilities as JSON and exit.
    #[arg(long)]
    self_check: bool,

    /// Probe a GGUF model or Stream-ASR directory without running audio.
    #[arg(long)]
    probe: Option<PathBuf>,

    /// Transcribe a local audio file using the given model path (emits TranscriptDelta JSONL).
    #[arg(long, num_args = 2, value_names = ["MODEL", "AUDIO"])]
    transcribe: Option<Vec<PathBuf>>,

    /// Optional language hint (e.g. zh, en, auto).
    #[arg(long)]
    language: Option<String>,

    /// Optional speculative-decode draft hypothesis (e.g. Qwen3-ASR preview text).
    #[arg(long)]
    draft: Option<String>,

    /// Prefer streaming incremental output when model supports streaming.
    #[arg(long)]
    stream: bool,

    /// Idle timeout in seconds for JSONL resident daemon mode (0 disables auto-exit).
    #[arg(long, default_value_t = 300)]
    idle_timeout_secs: u64,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();

    if args.self_check {
        let backends = transcribe_cpp::allowed_backends();
        let devices = transcribe_cpp::devices();
        let device_names: Vec<String> = devices.iter().map(|d| format!("{d:?}")).collect();
        println!(
            "{}",
            json!({
                "ok": true,
                "binary": "votype-asr",
                "transcribeCppVersion": transcribe_cpp::version(),
                "backends": format!("{backends:?}"),
                "deviceCount": devices.len(),
                "devices": device_names,
                "supportedFamilies": [
                    "SenseVoice", "Qwen3-ASR", "Fun-ASR-Nano", "Whisper",
                    "Moonshine-Streaming", "Nemotron-Streaming", "Stream-ASR", "Online-ASR"
                ]
            })
        );
        return;
    }

    if let Some(path) = args.probe {
        if path.is_dir() && is_stream_asr_dir(&path) {
            println!(
                "{}",
                json!({
                    "path": path.display().to_string(),
                    "arch": "stream-asr-v1",
                    "supportsStreaming": true,
                    "format": "directory-pack"
                })
            );
            return;
        }
        match local_gguf::probe_gguf_model(&path) {
            Ok(info) => println!("{}", serde_json::to_string(&info).unwrap()),
            Err(err) => {
                eprintln!("probe error: {err:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(pair) = args.transcribe {
        let model = &pair[0];
        let audio = &pair[1];
        let started = Instant::now();
        let cli_opts = AsrTranscribeOptions::default().with_draft(args.draft.clone());
        let res = local_gguf::transcribe_gguf_file_with_options(
            model,
            audio,
            args.language.as_deref(),
            args.stream,
            &cli_opts,
            |delta| {
                if let Ok(line) = serde_json::to_string(delta) {
                    println!("{line}");
                }
            },
        );
        match res {
            Ok(final_delta) => {
                eprintln!(
                    "votype-asr completed in {} ms (chars={})",
                    started.elapsed().as_millis(),
                    final_delta.committed.chars().count()
                );
            }
            Err(err) => {
                eprintln!("transcribe error: {err:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    run_jsonl_daemon(args.idle_timeout_secs).await;
}

fn is_stream_asr_dir(path: &Path) -> bool {
    path.join("stream").is_dir()
        && (path.join("stream/encoder.mnn").is_file() || path.join("stream/decoder.mnn").is_file())
}

fn parse_transcribe_options(cmd: &Value) -> AsrTranscribeOptions {
    let vocabulary = cmd
        .get("vocabulary")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let prompt = cmd.get("prompt").and_then(Value::as_str).map(String::from);
    let draft = cmd.get("draft").and_then(Value::as_str).map(String::from);
    AsrTranscribeOptions {
        vocabulary,
        prompt,
        draft,
    }
    .normalized()
}

async fn run_jsonl_daemon(idle_timeout_secs: u64) {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let stdout = io::stdout();
    let mut loaded: Option<local_gguf::LoadedAsrEngine> = None;
    let mut stream_pcm_buf: Vec<f32> = Vec::new();
    let mut stream_lang: Option<String> = None;
    let mut stream_rev: u64 = 0;

    loop {
        let line = if idle_timeout_secs > 0 {
            match rx.recv_timeout(Duration::from_secs(idle_timeout_secs)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(l) => l,
                Err(_) => break,
            }
        };

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(cmd) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = cmd.get("id").cloned().unwrap_or(Value::Null);
        let resp = match cmd["op"].as_str() {
            Some("ping") => json!({ "id": id, "result": { "ok": true } }),
            Some("load") => {
                let model = PathBuf::from(cmd["model"].as_str().unwrap_or(""));
                if loaded.as_ref().map(|e| e.model_path()) == Some(model.as_path()) {
                    let eng = loaded.as_ref().unwrap();
                    json!({
                        "id": id,
                        "result": {
                            "ok": true,
                            "arch": eng.arch(),
                            "supportsStreaming": eng.supports_streaming(),
                            "cached": true
                        }
                    })
                } else {
                    match local_gguf::LoadedAsrEngine::load(&model) {
                        Ok(eng) => {
                            let info = json!({
                                "ok": true,
                                "arch": eng.arch(),
                                "supportsStreaming": eng.supports_streaming(),
                                "cached": false
                            });
                            loaded = Some(eng);
                            json!({ "id": id, "result": info })
                        }
                        Err(err) => json!({ "id": id, "error": err.to_string() }),
                    }
                }
            }
            Some("unload") => {
                loaded = None;
                stream_pcm_buf.clear();
                json!({ "id": id, "result": { "ok": true } })
            }
            Some("stream_begin") => {
                stream_pcm_buf.clear();
                stream_lang = cmd["language"].as_str().map(String::from);
                stream_rev = 0;
                let native_stream = loaded
                    .as_ref()
                    .map(|e| e.supports_streaming())
                    .unwrap_or(false);
                json!({
                    "id": id,
                    "result": { "ok": true, "nativeIncremental": native_stream }
                })
            }
            Some("stream_feed") => {
                if let Some(arr) = cmd["pcm"].as_array() {
                    stream_pcm_buf.reserve(arr.len());
                    for v in arr {
                        if let Some(f) = v.as_f64() {
                            stream_pcm_buf.push(f as f32);
                        }
                    }
                }
                if let Some(eng) = loaded.as_ref() {
                    // Keep rolling tail bounded to 30s for constant-time incremental updates
                    let max_win = 16_000 * 30;
                    let slice = if stream_pcm_buf.len() > max_win {
                        &stream_pcm_buf[stream_pcm_buf.len() - max_win..]
                    } else {
                        &stream_pcm_buf[..]
                    };
                    match eng.transcribe_pcm_slice(slice, stream_lang.as_deref()) {
                        Ok(mut delta) => {
                            stream_rev += 1;
                            delta.revision = stream_rev;
                            json!({ "id": id, "result": delta })
                        }
                        Err(err) => json!({ "id": id, "error": err.to_string() }),
                    }
                } else {
                    json!({ "id": id, "error": "no ASR model loaded" })
                }
            }
            Some("stream_finish") => {
                let opts = parse_transcribe_options(&cmd);
                let res = if let Some(eng) = loaded.as_ref() {
                    match eng.transcribe_pcm_slice_with_options(
                        &stream_pcm_buf,
                        stream_lang.as_deref(),
                        &opts,
                    ) {
                        Ok(mut delta) => {
                            stream_rev += 1;
                            delta.revision = stream_rev;
                            delta.is_final = true;
                            json!({ "id": id, "result": delta })
                        }
                        Err(err) => json!({ "id": id, "error": err.to_string() }),
                    }
                } else {
                    json!({ "id": id, "error": "no ASR model loaded" })
                };
                stream_pcm_buf.clear();
                res
            }
            Some("transcribe_wav") => {
                let audio = PathBuf::from(cmd["audio"].as_str().unwrap_or(""));
                let lang = cmd["language"].as_str().map(String::from);
                let stream = cmd["stream"].as_bool().unwrap_or(false);
                let opts = parse_transcribe_options(&cmd);
                if let Some(eng) = loaded.as_ref() {
                    match eng.transcribe_file_with_options(
                        &audio,
                        lang.as_deref(),
                        stream,
                        &opts,
                        |_| {},
                    ) {
                        Ok(delta) => json!({ "id": id, "result": delta }),
                        Err(err) => json!({ "id": id, "error": err.to_string() }),
                    }
                } else {
                    json!({ "id": id, "error": "no ASR model loaded" })
                }
            }
            Some("transcribe_file") => {
                let model = PathBuf::from(cmd["model"].as_str().unwrap_or(""));
                let audio = PathBuf::from(cmd["audio"].as_str().unwrap_or(""));
                let lang = cmd["language"].as_str().map(String::from);
                let stream = cmd["stream"].as_bool().unwrap_or(false);
                let opts = parse_transcribe_options(&cmd);
                let ensure_res = if loaded.as_ref().map(|e| e.model_path()) == Some(model.as_path())
                {
                    Ok(())
                } else {
                    match local_gguf::LoadedAsrEngine::load(&model) {
                        Ok(eng) => {
                            loaded = Some(eng);
                            Ok(())
                        }
                        Err(err) => Err(err),
                    }
                };
                match ensure_res {
                    Ok(()) => match loaded.as_ref().unwrap().transcribe_file_with_options(
                        &audio,
                        lang.as_deref(),
                        stream,
                        &opts,
                        |_| {},
                    ) {
                        Ok(delta) => json!({ "id": id, "result": delta }),
                        Err(err) => json!({ "id": id, "error": err.to_string() }),
                    },
                    Err(err) => json!({ "id": id, "error": err.to_string() }),
                }
            }
            Some("transcribe_online") => {
                let endpoint = cmd["endpoint"].as_str().unwrap_or("");
                let api_key = cmd["apiKey"].as_str().unwrap_or("");
                let model = cmd["model"].as_str().unwrap_or("");
                let audio = PathBuf::from(cmd["audio"].as_str().unwrap_or(""));
                let lang = cmd["language"].as_str();
                match online::transcribe_online(endpoint, api_key, model, &audio, lang).await {
                    Ok(delta) => json!({ "id": id, "result": delta }),
                    Err(err) => json!({ "id": id, "error": err.to_string() }),
                }
            }
            other => json!({ "id": id, "error": format!("unsupported op: {other:?}") }),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{resp}");
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use votype_core::sidecar::asr::{
        build_stream_finish_request, build_transcribe_file_request, build_transcribe_wav_request,
    };

    #[test]
    fn jsonl_daemon_parser_roundtrips_draft_vocab_and_prompt() {
        let expected = AsrTranscribeOptions::default()
            .with_vocabulary(vec!["Votype".into(), "Qwen3-ASR".into()])
            .with_prompt(Some("上一句上下文".into()))
            .with_draft(Some("实时预览文本".into()));

        for payload in [
            build_transcribe_wav_request(Path::new("/tmp/a.wav"), Some("zh"), false, &expected),
            build_transcribe_file_request(
                Path::new("/models/qwen3.gguf"),
                Path::new("/tmp/a.wav"),
                Some("zh"),
                false,
                &expected,
            ),
            build_stream_finish_request(&expected),
        ] {
            let line = serde_json::to_string(&payload).unwrap();
            let decoded: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(parse_transcribe_options(&decoded), expected);
        }

        // Legacy request without draft/vocab/prompt decodes cleanly to default
        let legacy = json!({
            "id": 1,
            "op": "transcribe_wav",
            "audio": "/tmp/a.wav",
            "language": "zh",
            "stream": false
        });
        assert_eq!(
            parse_transcribe_options(&legacy),
            AsrTranscribeOptions::default()
        );

        // Whitespace-only draft is normalized away cleanly
        let blank_draft = json!({
            "op": "transcribe_wav",
            "audio": "/tmp/a.wav",
            "draft": "   "
        });
        assert_eq!(parse_transcribe_options(&blank_draft).draft, None);
    }
}
