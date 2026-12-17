//! `votype-llm` isolated sidecar binary (`llama.cpp` + Metal + `warm_prefix` + 4-gram draft).
//! Runs as a JSONL stdin/stdout server with automatic idle exit to release memory,
//! plus `--self-check`, `--bench-draft`, and `--bench-model <gguf>` headless verification flags.

mod draft;
mod engine;

use clap::Parser;
use draft::DualReference;
use engine::{Engine, LoadRequest, RunRequest, WarmPrefixRequest};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Debug, Parser)]
#[command(name = "votype-llm", about = "Votype isolated LLM sidecar")]
struct Args {
    /// Headless backend & speculative draft self-check (JSON).
    #[arg(long)]
    self_check: bool,

    /// Microbenchmark dual-reference 4-gram draft alignment (< 1ms target).
    #[arg(long)]
    bench_draft: bool,

    /// Run an end-to-end real GGUF Metal warm_prefix + speculative polish benchmark.
    #[arg(long)]
    bench_model: Option<PathBuf>,

    /// Automatically exit when idle for this many seconds to free Metal/RAM memory.
    #[arg(long, default_value_t = 600)]
    idle_timeout_secs: u64,
}

fn main() {
    let args = Args::parse();

    if args.self_check {
        let gpu = engine::gpu_offload_supported();
        println!(
            "{}",
            json!({
                "ok": true,
                "binary": "votype-llm",
                "gpuOffloadSupported": gpu,
                "speculativeDraftMaxMatch": draft::MAX_MATCH,
                "idleTimeoutSecs": args.idle_timeout_secs,
            })
        );
        return;
    }

    if args.bench_draft {
        run_bench_draft();
        return;
    }

    if let Some(model_path) = args.bench_model {
        if let Err(err) = run_bench_model(&model_path) {
            eprintln!("bench-model error: {err}");
            std::process::exit(1);
        }
        return;
    }

    run_jsonl_server(Duration::from_secs(args.idle_timeout_secs));
}

fn run_bench_draft() {
    let source: Vec<i32> = (100..260).collect();
    let previous: Vec<i32> = (100..260).collect();
    let mut generated: Vec<i32> = Vec::with_capacity(160);
    let started = Instant::now();
    let mut hits = 0usize;
    let iterations = 1000usize;

    for _ in 0..iterations {
        generated.clear();
        let mut dual = DualReference::new(&previous, &source);
        for &tok in &source[..64] {
            generated.push(tok);
            if dual.propose(&generated).is_some() {
                hits += 1;
            }
        }
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let avg_us_per_step = (elapsed_ms * 1000.0) / ((iterations * 64) as f64);
    println!(
        "{}",
        json!({
            "bench": "draft",
            "iterations": iterations,
            "hits": hits,
            "totalMs": elapsed_ms,
            "avgUsPerStep": avg_us_per_step,
            "passed": avg_us_per_step < 1000.0
        })
    );
}

fn run_bench_model(model_path: &std::path::Path) -> Result<(), String> {
    let load_req = LoadRequest {
        model: model_path.to_string_lossy().to_string(),
        gpu: true,
        threads: 4,
        context_tokens: 4096,
        draft_tokens: 15,
    };
    let mut eng = Engine::load(&load_req)?;

    let head = "<|im_start|>system\n你是专业的中文语音听写润色助手，去除口语停顿和重复词，补全准确标点，保持原意不扩写，直接输出润色结果。<|im_end|>\n<|im_start|>user\n";
    let sample_asr = "嗯那个我们今天下午三点在三号会议室开一下架构评审会，主要是讨论一下那个语音流式转写和本地金属推理的延迟优化方案";
    let tail = "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n";

    let warm = eng.warm_prefix(
        &WarmPrefixRequest {
            prefix_key: "bench-session".into(),
            prefix: head.into(),
            speculative: false,
        },
        &|| false,
        &|| {},
    )?;

    let run_req = RunRequest {
        head: head.into(),
        body: sample_asr.into(),
        tail: tail.into(),
        source: sample_asr.into(),
        previous: String::new(),
        max_tokens: 160,
        speculative: false,
        stop: vec!["<|im_end|>".into()],
        prefix_key: Some("bench-session".into()),
    };
    let out = eng.run(&run_req, &|| false, &|| {})?;

    println!(
        "{}",
        json!({
            "bench": "model",
            "gpu": eng.on_gpu(),
            "loadStagesMs": eng.load_stages_ms(),
            "warmPrefix": warm,
            "run": out,
            "totalPolishMs": out.prompt_ms + out.generate_ms,
            "tokensPerForward": if out.forward_passes > 0 {
                out.output_tokens as f64 / out.forward_passes as f64
            } else { 0.0 }
        })
    );
    Ok(())
}

fn handle_control_op(
    cmd: &Value,
    order: u64,
    asr_busy: &AtomicBool,
    latest_final: &AtomicU64,
    cancel_target: &AtomicU64,
) -> bool {
    match cmd["op"].as_str() {
        Some("asrGpu") => {
            asr_busy.store(cmd["busy"].as_bool() == Some(true), Ordering::SeqCst);
            true
        }
        Some("cancel") => {
            if let Some(t) = cmd["target"].as_u64() {
                cancel_target.store(t, Ordering::SeqCst);
            }
            true
        }
        Some("run") if cmd["speculative"].as_bool() != Some(true) => {
            latest_final.store(order, Ordering::SeqCst);
            false
        }
        _ => false,
    }
}

fn should_cancel_request(
    speculative: bool,
    order: u64,
    req_id: Option<u64>,
    latest_final: &AtomicU64,
    cancel_target: &AtomicU64,
) -> bool {
    (speculative && latest_final.load(Ordering::SeqCst) > order)
        || req_id.is_some_and(|rid| cancel_target.load(Ordering::SeqCst) == rid)
}

fn run_jsonl_server(idle_timeout: Duration) {
    let asr_busy = Arc::new(AtomicBool::new(false));
    let latest_final = Arc::new(AtomicU64::new(0));
    let cancel_target = Arc::new(AtomicU64::new(0));
    let (tx, rx) = mpsc::channel::<(u64, Value)>();

    let reader_asr = Arc::clone(&asr_busy);
    let reader_final = Arc::clone(&latest_final);
    let reader_cancel = Arc::clone(&cancel_target);

    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut order = 0u64;
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(cmd) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            order += 1;
            if handle_control_op(&cmd, order, &reader_asr, &reader_final, &reader_cancel) {
                continue;
            }
            if tx.send((order, cmd)).is_err() {
                break;
            }
        }
    });

    let mut eng: Option<Engine> = None;
    let stdout = io::stdout();

    loop {
        let msg = if idle_timeout.is_zero() {
            rx.recv().ok()
        } else {
            match rx.recv_timeout(idle_timeout) {
                Ok(v) => Some(v),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    drop(eng);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
            }
        };

        let Some((order, cmd)) = msg else {
            break;
        };

        let id = cmd.get("id").cloned().unwrap_or(Value::Null);
        let req_id = id.as_u64();

        let res: Result<Value, String> = match cmd["op"].as_str() {
            Some("ping") => Ok(json!({ "ok": true, "loaded": eng.is_some() })),
            Some("unload") => {
                eng = None;
                Ok(json!({ "unloaded": true }))
            }
            Some("load") => serde_json::from_value::<LoadRequest>(cmd)
                .map_err(|e| e.to_string())
                .and_then(|req| {
                    eng = None;
                    let loaded = Engine::load(&req)?;
                    let info = json!({
                        "gpu": loaded.on_gpu(),
                        "stagesMs": loaded.load_stages_ms()
                    });
                    eng = Some(loaded);
                    Ok(info)
                }),
            Some("warm_prefix") => serde_json::from_value::<WarmPrefixRequest>(cmd)
                .map_err(|e| e.to_string())
                .and_then(|req| {
                    let e = eng.as_mut().ok_or("model not loaded")?;
                    let cancelled = || {
                        should_cancel_request(
                            req.speculative,
                            order,
                            req_id,
                            &latest_final,
                            &cancel_target,
                        )
                    };
                    let wait_turn = || {
                        while req.speculative && asr_busy.load(Ordering::SeqCst) && !cancelled() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    };
                    let out = e.warm_prefix(&req, &cancelled, &wait_turn)?;
                    serde_json::to_value(out).map_err(|err| err.to_string())
                }),
            Some("run") => serde_json::from_value::<RunRequest>(cmd)
                .map_err(|e| e.to_string())
                .and_then(|req| {
                    let e = eng.as_mut().ok_or("model not loaded")?;
                    let cancelled = || {
                        should_cancel_request(
                            req.speculative,
                            order,
                            req_id,
                            &latest_final,
                            &cancel_target,
                        )
                    };
                    let wait_turn = || {
                        while req.speculative && asr_busy.load(Ordering::SeqCst) && !cancelled() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    };
                    let out = e.run(&req, &cancelled, &wait_turn)?;
                    serde_json::to_value(out).map_err(|err| err.to_string())
                }),
            other => Err(format!("unsupported op: {other:?}")),
        };

        let envelope = match res {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(error) => json!({ "id": id, "error": error }),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{envelope}");
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ops_toggle_asr_gpu_and_formal_run_preempts_speculative() {
        let asr_busy = AtomicBool::new(false);
        let latest_final = AtomicU64::new(0);
        let cancel_target = AtomicU64::new(0);

        // asrGpu toggles out-of-band without queuing
        assert!(handle_control_op(
            &json!({"op": "asrGpu", "busy": true}),
            1,
            &asr_busy,
            &latest_final,
            &cancel_target,
        ));
        assert!(asr_busy.load(Ordering::SeqCst));

        // Speculative warm_prefix or run at order=2 is NOT cancelled yet
        assert!(!should_cancel_request(
            true,
            2,
            Some(10),
            &latest_final,
            &cancel_target
        ));

        // Formal run arrives at order=3 -> queues to worker AND advances latest_final
        assert!(!handle_control_op(
            &json!({"op": "run", "speculative": false}),
            3,
            &asr_busy,
            &latest_final,
            &cancel_target,
        ));
        // Earlier speculative request (order=2) is immediately preempted
        assert!(should_cancel_request(
            true,
            2,
            Some(10),
            &latest_final,
            &cancel_target
        ));
        // Formal request itself (order=3) is NEVER preempted by latest_final
        assert!(!should_cancel_request(
            false,
            3,
            Some(11),
            &latest_final,
            &cancel_target
        ));

        // asrGpu busy=false clears flag
        assert!(handle_control_op(
            &json!({"op": "asrGpu", "busy": false}),
            4,
            &asr_busy,
            &latest_final,
            &cancel_target,
        ));
        assert!(!asr_busy.load(Ordering::SeqCst));
    }
}
