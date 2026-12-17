//! Isolated `llama.cpp` Metal engine with:
//! - `warm_prefix` named KV-cache prefix preheating during recording
//! - `HEAD` / `BODY` prompt checkpoints
//! - GPU greedy sampling + dual-reference 4-gram speculative batch verification (`draft.rs`)

use crate::draft::{DualReference, Token};
use llama_cpp_sys_2 as sys;
use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString};
use std::ptr::null_mut;
use std::time::Instant;

const WORK_SEQ: i32 = 0;
const SHORT_DRAFT: usize = 7;
const HEAD_MARGIN: usize = 2;
pub(crate) const SPECULATIVE_PREFILL_CHUNK: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadRequest {
    pub model: String,
    #[serde(default = "default_true")]
    pub gpu: bool,
    #[serde(default = "default_threads")]
    pub threads: i32,
    #[serde(default = "default_ctx")]
    pub context_tokens: u32,
    #[serde(default = "default_draft")]
    pub draft_tokens: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmPrefixRequest {
    pub prefix_key: String,
    pub prefix: String,
    #[serde(default = "default_true")]
    pub speculative: bool,
}

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WarmPrefixOutcome {
    pub cancelled: bool,
    pub hit: bool,
    pub prefix_tokens: usize,
    pub elapsed_ms: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub head: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub tail: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub previous: String,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: usize,
    #[serde(default)]
    pub speculative: bool,
    #[serde(default)]
    pub stop: Vec<String>,
    #[serde(default)]
    pub prefix_key: Option<String>,
}

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunOutcome {
    pub text: String,
    pub cancelled: bool,
    pub prompt_tokens: usize,
    pub prompt_evaluated: usize,
    pub output_tokens: usize,
    pub forward_passes: usize,
    pub prompt_ms: f64,
    pub generate_ms: f64,
}

struct NamedCheckpoint {
    key: String,
    tokens: Vec<Token>,
    state: Vec<u8>,
}

#[derive(Default)]
struct CheckpointStore {
    prefix_checkpoint: Option<NamedCheckpoint>,
    head_checkpoint: Option<(Vec<Token>, Vec<u8>)>,
}

impl CheckpointStore {
    fn has_exact_prefix(&self, key: &str, tokens: &[Token]) -> bool {
        self.prefix_checkpoint
            .as_ref()
            .is_some_and(|cp| cp.key == key && cp.tokens == tokens)
    }

    fn best_match(
        &self,
        prompt_tokens: &[Token],
        prefix_key: Option<&str>,
    ) -> Option<(usize, &[u8])> {
        let mut best: Option<(usize, &[u8])> = None;

        if let Some(key) = prefix_key {
            if let Some(cp) = &self.prefix_checkpoint {
                if cp.key == key && !cp.tokens.is_empty() && prompt_tokens.starts_with(&cp.tokens) {
                    best = Some((cp.tokens.len(), cp.state.as_slice()));
                }
            }
        }

        if let Some((cp_toks, cp_state)) = &self.head_checkpoint {
            if !cp_toks.is_empty()
                && prompt_tokens.starts_with(cp_toks)
                && best.is_none_or(|(best_len, _)| cp_toks.len() > best_len)
            {
                best = Some((cp_toks.len(), cp_state.as_slice()));
            }
        }

        best
    }

    fn save_prefix(&mut self, key: &str, tokens: Vec<Token>, state: Vec<u8>) {
        if tokens.is_empty() {
            return;
        }
        let keep_existing_prefix = self.prefix_checkpoint.as_ref().is_some_and(|cp| {
            cp.key == key && cp.tokens.len() > tokens.len() && cp.tokens.starts_with(&tokens)
        });
        if !keep_existing_prefix {
            self.prefix_checkpoint = Some(NamedCheckpoint {
                key: key.to_string(),
                tokens: tokens.clone(),
                state: state.clone(),
            });
        }
        let keep_existing_head = self
            .head_checkpoint
            .as_ref()
            .is_some_and(|(t, _)| t.len() > tokens.len() && t.starts_with(&tokens));
        if !keep_existing_head {
            self.head_checkpoint = Some((tokens, state));
        }
    }

    fn save_head(&mut self, tokens: Vec<Token>, state: Vec<u8>, prefix_key: Option<&str>) {
        if tokens.is_empty() {
            return;
        }
        let keep_existing_head = self
            .head_checkpoint
            .as_ref()
            .is_some_and(|(t, _)| t.len() > tokens.len() && t.starts_with(&tokens));
        if !keep_existing_head {
            self.head_checkpoint = Some((tokens.clone(), state.clone()));
        }
        if let Some(key) = prefix_key {
            let keep_existing_prefix = self.prefix_checkpoint.as_ref().is_some_and(|cp| {
                cp.key == key && cp.tokens.len() > tokens.len() && cp.tokens.starts_with(&tokens)
            });
            if !keep_existing_prefix {
                self.prefix_checkpoint = Some(NamedCheckpoint {
                    key: key.to_string(),
                    tokens,
                    state,
                });
            }
        }
    }
}

trait PrefillBackend {
    fn clear_kv(&mut self);
    fn truncate_kv(&mut self, keep_pos: usize);
    fn decode_prompt_slice(&mut self, tokens: &[Token], start_pos: usize) -> Result<(), String>;
    fn save_kv_state(&self) -> Result<Vec<u8>, String>;
    fn restore_kv_state(&mut self, state: &[u8]) -> Result<(), String>;
}

struct LlamaPrefillView<'a> {
    context: *mut sys::llama_context,
    batch: &'a mut sys::llama_batch,
}

impl PrefillBackend for LlamaPrefillView<'_> {
    fn clear_kv(&mut self) {
        unsafe {
            let mem = sys::llama_get_memory(self.context);
            sys::llama_memory_clear(mem, true);
        }
    }

    fn truncate_kv(&mut self, keep_pos: usize) {
        unsafe {
            let mem = sys::llama_get_memory(self.context);
            sys::llama_memory_seq_rm(mem, WORK_SEQ, keep_pos as i32, -1);
        }
    }

    fn decode_prompt_slice(&mut self, tokens: &[Token], start_pos: usize) -> Result<(), String> {
        decode_slice_raw(self.context, self.batch, tokens, start_pos, false)
    }

    fn save_kv_state(&self) -> Result<Vec<u8>, String> {
        save_kv_state_raw(self.context)
    }

    fn restore_kv_state(&mut self, state: &[u8]) -> Result<(), String> {
        restore_kv_state_raw(self.context, state)
    }
}

struct PrefillRunResult {
    cancelled: bool,
    prompt_evaluated: usize,
    prefill_only_complete: bool,
}

fn warm_prefix_with_backend<B, FC, FW>(
    backend: &mut B,
    checkpoints: &mut CheckpointStore,
    prefix_key: &str,
    tokens: Vec<Token>,
    speculative: bool,
    cancelled: &FC,
    wait_turn: &FW,
) -> Result<WarmPrefixOutcome, String>
where
    B: PrefillBackend,
    FC: Fn() -> bool,
    FW: Fn(),
{
    let started = Instant::now();
    if tokens.is_empty() {
        return Ok(WarmPrefixOutcome {
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            ..Default::default()
        });
    }

    if checkpoints.has_exact_prefix(prefix_key, &tokens) {
        return Ok(WarmPrefixOutcome {
            cancelled: false,
            hit: true,
            prefix_tokens: tokens.len(),
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        });
    }

    let eval_from =
        if let Some((matched_len, state)) = checkpoints.best_match(&tokens, Some(prefix_key)) {
            let state_owned = state.to_vec();
            backend.restore_kv_state(&state_owned)?;
            matched_len
        } else {
            backend.clear_kv();
            0
        };

    let mut pos = eval_from;
    while pos < tokens.len() {
        if cancelled() {
            if pos > eval_from && pos > 0 {
                if let Ok(state) = backend.save_kv_state() {
                    checkpoints.save_prefix(prefix_key, tokens[..pos].to_vec(), state);
                }
            }
            return Ok(WarmPrefixOutcome {
                cancelled: true,
                hit: false,
                prefix_tokens: pos,
                elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            });
        }
        if speculative {
            wait_turn();
            if cancelled() {
                if pos > eval_from && pos > 0 {
                    if let Ok(state) = backend.save_kv_state() {
                        checkpoints.save_prefix(prefix_key, tokens[..pos].to_vec(), state);
                    }
                }
                return Ok(WarmPrefixOutcome {
                    cancelled: true,
                    hit: false,
                    prefix_tokens: pos,
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                });
            }
        }
        let end = if speculative {
            (pos + SPECULATIVE_PREFILL_CHUNK).min(tokens.len())
        } else {
            tokens.len()
        };
        backend.decode_prompt_slice(&tokens[pos..end], pos)?;
        pos = end;
    }

    let state = backend.save_kv_state()?;
    let n = tokens.len();
    checkpoints.save_prefix(prefix_key, tokens, state);

    Ok(WarmPrefixOutcome {
        cancelled: false,
        hit: false,
        prefix_tokens: n,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

#[allow(clippy::too_many_arguments)]
fn prefill_run_with_backend<B, FC, FW>(
    backend: &mut B,
    checkpoints: &mut CheckpointStore,
    prompt_tokens: &[Token],
    head_save_at: usize,
    max_tokens: usize,
    head_only_prewarm: bool,
    speculative: bool,
    prefix_key: Option<&str>,
    cancelled: &FC,
    wait_turn: &FW,
) -> Result<PrefillRunResult, String>
where
    B: PrefillBackend,
    FC: Fn() -> bool,
    FW: Fn(),
{
    let prefill_target = if head_only_prewarm && head_save_at > 0 {
        head_save_at.min(prompt_tokens.len())
    } else {
        prompt_tokens.len()
    };

    let matched = checkpoints
        .best_match(prompt_tokens, prefix_key)
        .map(|(len, state)| (len, state.to_vec()));

    if head_only_prewarm {
        if let Some((matched_len, _)) = &matched {
            if *matched_len >= prefill_target {
                return Ok(PrefillRunResult {
                    cancelled: false,
                    prompt_evaluated: 0,
                    prefill_only_complete: true,
                });
            }
        }
    }

    let mut eval_from = if let Some((matched_len, state)) = matched {
        backend.restore_kv_state(&state)?;
        matched_len
    } else {
        backend.clear_kv();
        0
    };

    if max_tokens > 0 && eval_from >= prompt_tokens.len() {
        eval_from = prompt_tokens.len().saturating_sub(1);
        backend.truncate_kv(eval_from);
    }

    let mut saved_head = head_save_at > 0 && eval_from >= head_save_at;
    let mut pos = eval_from;

    while pos < prefill_target {
        if cancelled() {
            if !saved_head && pos > eval_from && pos > 0 {
                let save_len = if head_save_at > 0 {
                    pos.min(head_save_at)
                } else {
                    pos
                };
                if save_len == pos {
                    if let Ok(state) = backend.save_kv_state() {
                        checkpoints.save_head(prompt_tokens[..pos].to_vec(), state, prefix_key);
                    }
                }
            }
            return Ok(PrefillRunResult {
                cancelled: true,
                prompt_evaluated: pos - eval_from,
                prefill_only_complete: false,
            });
        }
        if speculative {
            wait_turn();
            if cancelled() {
                if !saved_head && pos > eval_from && pos > 0 {
                    let save_len = if head_save_at > 0 {
                        pos.min(head_save_at)
                    } else {
                        pos
                    };
                    if save_len == pos {
                        if let Ok(state) = backend.save_kv_state() {
                            checkpoints.save_head(prompt_tokens[..pos].to_vec(), state, prefix_key);
                        }
                    }
                }
                return Ok(PrefillRunResult {
                    cancelled: true,
                    prompt_evaluated: pos - eval_from,
                    prefill_only_complete: false,
                });
            }
        }

        let mut chunk_end = if speculative {
            (pos + SPECULATIVE_PREFILL_CHUNK).min(prefill_target)
        } else {
            prefill_target
        };
        if !saved_head && head_save_at > pos && head_save_at < chunk_end {
            chunk_end = head_save_at;
        }
        backend.decode_prompt_slice(&prompt_tokens[pos..chunk_end], pos)?;
        pos = chunk_end;

        if !saved_head && pos == head_save_at && head_save_at > 0 {
            if let Ok(state) = backend.save_kv_state() {
                checkpoints.save_head(prompt_tokens[..head_save_at].to_vec(), state, prefix_key);
                saved_head = true;
            }
        }
    }

    if max_tokens == 0 && !saved_head && pos > 0 {
        if let Ok(state) = backend.save_kv_state() {
            checkpoints.save_head(prompt_tokens[..pos].to_vec(), state, prefix_key);
        }
    }

    Ok(PrefillRunResult {
        cancelled: false,
        prompt_evaluated: pos - eval_from,
        prefill_only_complete: max_tokens == 0,
    })
}

pub struct Engine {
    model: *mut sys::llama_model,
    context: *mut sys::llama_context,
    vocab: *const sys::llama_vocab,
    sampler: *mut sys::llama_sampler,
    batch: sys::llama_batch,
    context_tokens: usize,
    draft_tokens: usize,
    on_gpu: bool,
    checkpoints: CheckpointStore,
    load_stages_ms: [u64; 3],
}

unsafe extern "C" fn quiet_llama_log(
    level: sys::ggml_log_level,
    text: *const std::os::raw::c_char,
    _: *mut std::os::raw::c_void,
) {
    if text.is_null() {
        return;
    }
    if level == sys::GGML_LOG_LEVEL_ERROR {
        eprint!("{}", CStr::from_ptr(text).to_string_lossy());
    }
}

pub fn gpu_offload_supported() -> bool {
    unsafe {
        sys::llama_log_set(Some(quiet_llama_log), null_mut());
        sys::llama_backend_init();
        sys::llama_supports_gpu_offload()
    }
}

impl Engine {
    pub fn on_gpu(&self) -> bool {
        self.on_gpu
    }

    pub fn load_stages_ms(&self) -> [u64; 3] {
        self.load_stages_ms
    }

    pub fn load(req: &LoadRequest) -> Result<Self, String> {
        if !(256..=131_072).contains(&req.context_tokens) {
            return Err(format!("invalid context_tokens: {}", req.context_tokens));
        }
        let draft_tokens = req.draft_tokens.clamp(1, 31);
        let c_path = CString::new(req.model.as_str()).map_err(|_| "model path contains NUL")?;

        unsafe {
            sys::llama_log_set(Some(quiet_llama_log), null_mut());
            sys::llama_backend_init();

            let on_gpu = req.gpu && sys::llama_supports_gpu_offload();
            let mut mparams = sys::llama_model_default_params();
            mparams.n_gpu_layers = if on_gpu { 999 } else { 0 };

            let t0 = Instant::now();
            let model = sys::llama_model_load_from_file(c_path.as_ptr(), mparams);
            if model.is_null() {
                return Err(format!("failed to load GGUF model: {}", req.model));
            }
            let model_ms = t0.elapsed().as_millis() as u64;

            let sampler = sys::llama_sampler_chain_init(sys::llama_sampler_chain_default_params());
            sys::llama_sampler_chain_add(sampler, sys::llama_sampler_init_greedy());

            let mut cparams = sys::llama_context_default_params();
            cparams.n_ctx = req.context_tokens;
            cparams.n_batch = req.context_tokens;
            cparams.n_seq_max = 1;
            cparams.n_rs_seq = draft_tokens;
            cparams.n_threads = req.threads.max(1);
            cparams.n_threads_batch = req.threads.max(1);
            cparams.no_perf = true;
            let mut sampler_cfg = sys::llama_sampler_seq_config {
                seq_id: WORK_SEQ,
                sampler,
            };
            cparams.samplers = &mut sampler_cfg;
            cparams.n_samplers = 1;
            cparams.n_outputs_max_per_seq = draft_tokens + 1;
            cparams.n_outputs_max = draft_tokens + 1;

            let t_ctx = Instant::now();
            let context = sys::llama_init_from_model(model, cparams);
            if context.is_null() {
                sys::llama_sampler_free(sampler);
                sys::llama_model_free(model);
                return Err("failed to initialize llama context".into());
            }
            let ctx_ms = t_ctx.elapsed().as_millis() as u64;

            let vocab = sys::llama_model_get_vocab(model);
            let batch = sys::llama_batch_init(req.context_tokens as i32, 0, 1);

            let mut engine = Self {
                model,
                context,
                vocab,
                sampler,
                batch,
                context_tokens: req.context_tokens as usize,
                draft_tokens: draft_tokens as usize,
                on_gpu,
                checkpoints: CheckpointStore::default(),
                load_stages_ms: [model_ms, ctx_ms, 0],
            };

            let t_warm = Instant::now();
            engine.warm_up()?;
            engine.load_stages_ms[2] = t_warm.elapsed().as_millis() as u64;
            Ok(engine)
        }
    }

    fn warm_up(&mut self) -> Result<(), String> {
        let filler = self.tokenize("。", false);
        let tok = *filler.first().unwrap_or(&1);
        let short = SHORT_DRAFT.min(self.draft_tokens);
        for batch_size in [1usize, 1 + short, 1 + self.draft_tokens] {
            self.clear_kv();
            let toks = vec![tok; batch_size];
            self.decode_slice(&toks, 0, true)?;
        }
        self.clear_kv();
        Ok(())
    }

    pub fn warm_prefix<FC, FW>(
        &mut self,
        req: &WarmPrefixRequest,
        cancelled: &FC,
        wait_turn: &FW,
    ) -> Result<WarmPrefixOutcome, String>
    where
        FC: Fn() -> bool,
        FW: Fn(),
    {
        let mut tokens = self.tokenize(&req.prefix, true);
        if tokens.len() > HEAD_MARGIN {
            tokens.truncate(tokens.len() - HEAD_MARGIN);
        }
        if tokens.len() + 64 >= self.context_tokens {
            tokens.truncate(self.context_tokens.saturating_sub(64));
        }
        let mut view = LlamaPrefillView {
            context: self.context,
            batch: &mut self.batch,
        };
        warm_prefix_with_backend(
            &mut view,
            &mut self.checkpoints,
            &req.prefix_key,
            tokens,
            req.speculative,
            cancelled,
            wait_turn,
        )
    }

    pub fn run<FC, FW>(
        &mut self,
        req: &RunRequest,
        cancelled: &FC,
        wait_turn: &FW,
    ) -> Result<RunOutcome, String>
    where
        FC: Fn() -> bool,
        FW: Fn(),
    {
        let prompt_start = Instant::now();
        let full_prompt = format!("{}{}{}", req.head, req.body, req.tail);
        let prompt_tokens = self.tokenize(&full_prompt, true);
        if prompt_tokens.is_empty() {
            return Err("empty prompt tokens".into());
        }
        if prompt_tokens.len() + 16 >= self.context_tokens {
            return Err(format!(
                "prompt ({} tokens) exceeds context limit ({})",
                prompt_tokens.len(),
                self.context_tokens
            ));
        }

        let head_tokens = self.tokenize(&req.head, true);
        let head_save_at = head_tokens.len().saturating_sub(HEAD_MARGIN);
        let head_only_prewarm = req.max_tokens == 0 && req.body.is_empty() && req.tail.is_empty();

        let prefill = {
            let mut view = LlamaPrefillView {
                context: self.context,
                batch: &mut self.batch,
            };
            prefill_run_with_backend(
                &mut view,
                &mut self.checkpoints,
                &prompt_tokens,
                head_save_at,
                req.max_tokens,
                head_only_prewarm,
                req.speculative,
                req.prefix_key.as_deref(),
                cancelled,
                wait_turn,
            )?
        };

        let prompt_ms = prompt_start.elapsed().as_secs_f64() * 1000.0;
        let prompt_evaluated = prefill.prompt_evaluated;

        if prefill.cancelled {
            return Ok(RunOutcome {
                cancelled: true,
                prompt_tokens: prompt_tokens.len(),
                prompt_evaluated,
                prompt_ms,
                ..Default::default()
            });
        }

        if prefill.prefill_only_complete || req.max_tokens == 0 {
            return Ok(RunOutcome {
                text: String::new(),
                cancelled: false,
                prompt_tokens: prompt_tokens.len(),
                prompt_evaluated,
                output_tokens: 0,
                forward_passes: 0,
                prompt_ms,
                generate_ms: 0.0,
            });
        }

        let gen_start = Instant::now();

        let source_tokens = self.tokenize(&req.source, false);
        let previous_tokens = self.tokenize(&req.previous, false);
        let mut dual_ref = DualReference::new(&previous_tokens, &source_tokens);

        let last_batch_idx = (self.batch.n_tokens - 1).max(0);
        let mut next_token = self.sampled_token_at(last_batch_idx);

        let mut output_tokens: Vec<Token> = Vec::with_capacity(req.max_tokens.min(512));
        let mut raw_bytes: Vec<u8> = Vec::with_capacity(req.max_tokens.min(512) * 3);
        let mut forward_passes = 0usize;
        let mut prev_streak = false;

        let max_gen = req
            .max_tokens
            .min(self.context_tokens - prompt_tokens.len() - 2);
        let mut kv_pos = prompt_tokens.len();

        while output_tokens.len() < max_gen {
            if cancelled() {
                return Ok(RunOutcome {
                    text: String::from_utf8_lossy(&raw_bytes).into_owned(),
                    cancelled: true,
                    prompt_tokens: prompt_tokens.len(),
                    prompt_evaluated,
                    output_tokens: output_tokens.len(),
                    forward_passes,
                    prompt_ms,
                    generate_ms: gen_start.elapsed().as_secs_f64() * 1000.0,
                });
            }
            if self.is_eog(next_token) {
                break;
            }
            output_tokens.push(next_token);
            self.append_token_bytes(next_token, &mut raw_bytes);

            if !req.stop.is_empty() {
                let decoded = String::from_utf8_lossy(&raw_bytes);
                if let Some(trimmed) = trim_at_stop(&decoded, &req.stop) {
                    return Ok(RunOutcome {
                        text: trimmed.to_string(),
                        cancelled: false,
                        prompt_tokens: prompt_tokens.len(),
                        prompt_evaluated,
                        output_tokens: output_tokens.len(),
                        forward_passes,
                        prompt_ms,
                        generate_ms: gen_start.elapsed().as_secs_f64() * 1000.0,
                    });
                }
            }
            if output_tokens.len() >= max_gen {
                break;
            }
            if req.speculative {
                wait_turn();
                if cancelled() {
                    return Ok(RunOutcome {
                        text: String::from_utf8_lossy(&raw_bytes).into_owned(),
                        cancelled: true,
                        prompt_tokens: prompt_tokens.len(),
                        prompt_evaluated,
                        output_tokens: output_tokens.len(),
                        forward_passes,
                        prompt_ms,
                        generate_ms: gen_start.elapsed().as_secs_f64() * 1000.0,
                    });
                }
            }

            let proposal = dual_ref.propose(&output_tokens);
            let use_draft = proposal
                .filter(|p| p.from_previous || self.on_gpu)
                .filter(|_| kv_pos + self.draft_tokens + 2 < self.context_tokens);

            if let Some(draft) = use_draft {
                let target_draft_len = if draft.from_previous && draft.matched >= 2 && prev_streak {
                    self.draft_tokens
                } else {
                    SHORT_DRAFT.min(self.draft_tokens)
                };
                let max_rem = max_gen.saturating_sub(output_tokens.len());
                let real_draft_len = draft.tokens.len().min(target_draft_len).min(max_rem);

                if real_draft_len > 0 {
                    let mut step = Vec::with_capacity(1 + real_draft_len);
                    step.push(next_token);
                    step.extend_from_slice(&draft.tokens[..real_draft_len]);

                    self.decode_slice(&step, kv_pos, true)?;
                    forward_passes += 1;

                    let mut accepted = 0usize;
                    let mut final_next = self.sampled_token_at(0);
                    let mut hit_stop_text: Option<String> = None;
                    for i in 0..real_draft_len {
                        let predicted = self.sampled_token_at(i as i32);
                        if predicted == draft.tokens[i] {
                            accepted += 1;
                            output_tokens.push(predicted);
                            self.append_token_bytes(predicted, &mut raw_bytes);
                            final_next = self.sampled_token_at((i + 1) as i32);
                            if self.is_eog(predicted) {
                                break;
                            }
                            if !req.stop.is_empty() {
                                let decoded = String::from_utf8_lossy(&raw_bytes);
                                if let Some(trimmed) = trim_at_stop(&decoded, &req.stop) {
                                    hit_stop_text = Some(trimmed.to_string());
                                    break;
                                }
                            }
                        } else {
                            final_next = predicted;
                            break;
                        }
                    }

                    let keep_end = kv_pos + 1 + accepted;
                    if accepted < real_draft_len {
                        self.truncate_kv(keep_end);
                        prev_streak = false;
                    } else {
                        prev_streak = draft.from_previous;
                    }
                    kv_pos = keep_end;
                    next_token = final_next;

                    if let Some(stopped) = hit_stop_text {
                        return Ok(RunOutcome {
                            text: stopped,
                            cancelled: false,
                            prompt_tokens: prompt_tokens.len(),
                            prompt_evaluated,
                            output_tokens: output_tokens.len(),
                            forward_passes,
                            prompt_ms,
                            generate_ms: gen_start.elapsed().as_secs_f64() * 1000.0,
                        });
                    }
                    continue;
                }
            }

            self.decode_slice(&[next_token], kv_pos, true)?;
            forward_passes += 1;
            kv_pos += 1;
            next_token = self.sampled_token_at(0);
            prev_streak = false;
        }

        let mut text = String::from_utf8_lossy(&raw_bytes).into_owned();
        if let Some(trimmed) = trim_at_stop(&text, &req.stop) {
            text = trimmed.to_string();
        }

        Ok(RunOutcome {
            text,
            cancelled: false,
            prompt_tokens: prompt_tokens.len(),
            prompt_evaluated,
            output_tokens: output_tokens.len(),
            forward_passes,
            prompt_ms,
            generate_ms: gen_start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn tokenize(&self, text: &str, add_special: bool) -> Vec<Token> {
        if text.is_empty() {
            return Vec::new();
        }
        let bytes = text.as_bytes();
        let mut cap = bytes.len() + 16;
        let mut out = vec![0i32; cap];
        let n = unsafe {
            sys::llama_tokenize(
                self.vocab,
                bytes.as_ptr() as *const i8,
                bytes.len() as i32,
                out.as_mut_ptr(),
                cap as i32,
                add_special,
                true,
            )
        };
        if n < 0 {
            cap = (-n) as usize;
            out.resize(cap, 0);
            let n2 = unsafe {
                sys::llama_tokenize(
                    self.vocab,
                    bytes.as_ptr() as *const i8,
                    bytes.len() as i32,
                    out.as_mut_ptr(),
                    cap as i32,
                    add_special,
                    true,
                )
            };
            out.truncate(n2.max(0) as usize);
        } else {
            out.truncate(n as usize);
        }
        out
    }

    fn decode_slice(
        &mut self,
        tokens: &[Token],
        start_pos: usize,
        all_logits: bool,
    ) -> Result<(), String> {
        decode_slice_raw(self.context, &mut self.batch, tokens, start_pos, all_logits)
    }

    fn sampled_token_at(&self, batch_idx: i32) -> Token {
        unsafe { sys::llama_get_sampled_token_ith(self.context, batch_idx) }
    }

    fn is_eog(&self, token: Token) -> bool {
        unsafe { sys::llama_vocab_is_eog(self.vocab, token) }
    }

    fn append_token_bytes(&self, token: Token, out: &mut Vec<u8>) {
        let mut buf = [0u8; 256];
        let n = unsafe {
            sys::llama_token_to_piece(
                self.vocab,
                token,
                buf.as_mut_ptr() as *mut i8,
                buf.len() as i32,
                0,
                false,
            )
        };
        if n > 0 {
            let len = (n as usize).min(buf.len());
            out.extend_from_slice(&buf[..len]);
        }
    }

    fn clear_kv(&self) {
        unsafe {
            let mem = sys::llama_get_memory(self.context);
            sys::llama_memory_clear(mem, true);
        }
    }

    fn truncate_kv(&self, keep_pos: usize) {
        unsafe {
            let mem = sys::llama_get_memory(self.context);
            sys::llama_memory_seq_rm(mem, WORK_SEQ, keep_pos as i32, -1);
        }
    }
}

fn decode_slice_raw(
    context: *mut sys::llama_context,
    batch: &mut sys::llama_batch,
    tokens: &[Token],
    start_pos: usize,
    all_logits: bool,
) -> Result<(), String> {
    if tokens.is_empty() {
        return Ok(());
    }
    unsafe {
        batch.n_tokens = tokens.len() as i32;
        for (i, &tok) in tokens.iter().enumerate() {
            *batch.token.add(i) = tok;
            *batch.pos.add(i) = (start_pos + i) as i32;
            *batch.n_seq_id.add(i) = 1;
            *(*batch.seq_id.add(i)) = WORK_SEQ;
            let want_logit = all_logits || i + 1 == tokens.len();
            *batch.logits.add(i) = if want_logit { 1 } else { 0 };
        }
        let rc = sys::llama_decode(context, *batch);
        if rc != 0 {
            return Err(format!("llama_decode failed with code {rc}"));
        }
    }
    Ok(())
}

fn save_kv_state_raw(context: *mut sys::llama_context) -> Result<Vec<u8>, String> {
    unsafe {
        let size = sys::llama_state_seq_get_size(context, WORK_SEQ);
        if size == 0 {
            return Err("empty llama sequence state".into());
        }
        let mut buf = vec![0u8; size];
        let written = sys::llama_state_seq_get_data(context, buf.as_mut_ptr(), size, WORK_SEQ);
        buf.truncate(written);
        Ok(buf)
    }
}

fn restore_kv_state_raw(context: *mut sys::llama_context, state: &[u8]) -> Result<(), String> {
    unsafe {
        let mem = sys::llama_get_memory(context);
        sys::llama_memory_clear(mem, true);
        let read = sys::llama_state_seq_set_data(context, state.as_ptr(), state.len(), WORK_SEQ);
        if read == 0 {
            return Err("failed to restore KV prefix state".into());
        }
        Ok(())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            sys::llama_batch_free(self.batch);
            sys::llama_free(self.context);
            sys::llama_sampler_free(self.sampler);
            sys::llama_model_free(self.model);
        }
    }
}

fn trim_at_stop<'a>(text: &'a str, stops: &[String]) -> Option<&'a str> {
    let mut earliest: Option<usize> = None;
    for s in stops {
        if s.is_empty() {
            continue;
        }
        if let Some(idx) = text.find(s.as_str()) {
            earliest = Some(earliest.map_or(idx, |prev| prev.min(idx)));
        }
    }
    earliest.map(|i| &text[..i])
}

fn default_true() -> bool {
    true
}
fn default_threads() -> i32 {
    4
}
fn default_ctx() -> u32 {
    4096
}
fn default_draft() -> u32 {
    if cfg!(target_os = "macos") {
        15
    } else {
        7
    }
}
fn default_max_tokens() -> usize {
    512
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct MockPrefillBackend {
        kv_tokens: Vec<Token>,
        decoded_chunks: Vec<(usize, usize)>,
        clear_calls: usize,
        restore_calls: usize,
    }

    impl MockPrefillBackend {
        fn encode_state(tokens: &[Token]) -> Vec<u8> {
            let mut out = Vec::with_capacity(tokens.len() * 4);
            for &t in tokens {
                out.extend_from_slice(&t.to_le_bytes());
            }
            out
        }

        fn decode_state(state: &[u8]) -> Vec<Token> {
            state
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        }
    }

    impl PrefillBackend for MockPrefillBackend {
        fn clear_kv(&mut self) {
            self.clear_calls += 1;
            self.kv_tokens.clear();
        }

        fn truncate_kv(&mut self, keep_pos: usize) {
            self.kv_tokens.truncate(keep_pos);
        }

        fn decode_prompt_slice(
            &mut self,
            tokens: &[Token],
            start_pos: usize,
        ) -> Result<(), String> {
            assert_eq!(self.kv_tokens.len(), start_pos);
            self.decoded_chunks.push((start_pos, tokens.len()));
            self.kv_tokens.extend_from_slice(tokens);
            Ok(())
        }

        fn save_kv_state(&self) -> Result<Vec<u8>, String> {
            if self.kv_tokens.is_empty() {
                return Err("empty kv".into());
            }
            Ok(Self::encode_state(&self.kv_tokens))
        }

        fn restore_kv_state(&mut self, state: &[u8]) -> Result<(), String> {
            self.restore_calls += 1;
            self.kv_tokens = Self::decode_state(state);
            Ok(())
        }
    }

    #[test]
    fn speculative_prefill_yields_in_64_token_chunks_while_formal_never_yields() {
        let mut backend = MockPrefillBackend::default();
        let mut checkpoints = CheckpointStore::default();
        let tokens: Vec<Token> = (1..=150).collect();

        let wait_calls = Cell::new(0usize);
        let res = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &tokens,
            148,
            0,
            true,
            true,
            Some("live-dictation"),
            &|| false,
            &|| wait_calls.set(wait_calls.get() + 1),
        )
        .unwrap();

        assert!(!res.cancelled);
        assert!(res.prefill_only_complete);
        assert_eq!(res.prompt_evaluated, 148);
        // 148 tokens = 64 + 64 + 20 -> 3 chunks, 3 yield checks
        assert_eq!(backend.decoded_chunks, vec![(0, 64), (64, 64), (128, 20)]);
        assert_eq!(wait_calls.get(), 3);

        // Formal polish request with extended body/tail NEVER calls wait_turn and reuses checkpoint!
        let mut formal_prompt = tokens.clone();
        formal_prompt.extend(151..=200);
        backend.decoded_chunks.clear();
        let formal_waits = Cell::new(0usize);

        let formal = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &formal_prompt,
            148,
            128,
            false,
            false,
            Some("live-dictation"),
            &|| false,
            &|| formal_waits.set(formal_waits.get() + 1),
        )
        .unwrap();

        assert!(!formal.cancelled);
        assert!(!formal.prefill_only_complete);
        assert_eq!(formal_waits.get(), 0, "formal polish must never yield");
        assert_eq!(formal.prompt_evaluated, 52);
        assert_eq!(backend.decoded_chunks, vec![(148, 52)]);
        assert_eq!(backend.restore_calls, 1);
    }

    #[test]
    fn max_tokens_zero_head_prewarm_leaves_reusable_checkpoint_and_hits_on_repeat() {
        let mut backend = MockPrefillBackend::default();
        let mut checkpoints = CheckpointStore::default();
        let head_tokens: Vec<Token> = (10..110).collect(); // 100 tokens
        let head_save_at = head_tokens.len() - HEAD_MARGIN; // 98

        let first = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &head_tokens,
            head_save_at,
            0,
            true,
            true,
            Some("session-a"),
            &|| false,
            &|| {},
        )
        .unwrap();
        assert!(!first.cancelled);
        assert!(first.prefill_only_complete);
        assert_eq!(first.prompt_evaluated, 98);
        assert_eq!(backend.decoded_chunks, vec![(0, 64), (64, 34)]);

        // Second maxTokens: 0 call with same head is an instant 0-token cache hit
        backend.decoded_chunks.clear();
        let second = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &head_tokens,
            head_save_at,
            0,
            true,
            true,
            Some("session-a"),
            &|| false,
            &|| {},
        )
        .unwrap();
        assert!(!second.cancelled);
        assert!(second.prefill_only_complete);
        assert_eq!(second.prompt_evaluated, 0);
        assert!(backend.decoded_chunks.is_empty());
    }

    #[test]
    fn interrupted_speculative_prewarm_preserves_partial_checkpoint_for_formal_request() {
        let mut backend = MockPrefillBackend::default();
        let mut checkpoints = CheckpointStore::default();
        let head_tokens: Vec<Token> = (1..=200).collect();
        let head_save_at = head_tokens.len() - HEAD_MARGIN; // 198

        // Interrupt speculative prewarm right after 2 chunks (128 tokens) when wait_turn runs for chunk 3
        let wait_count = Cell::new(0usize);
        let preempted = Cell::new(false);
        let prewarm = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &head_tokens,
            head_save_at,
            0,
            true,
            true,
            Some("live-dictation"),
            &|| preempted.get(),
            &|| {
                let n = wait_count.get() + 1;
                wait_count.set(n);
                if n == 3 {
                    // Formal request arrived while waiting on chunk 3
                    preempted.set(true);
                }
            },
        )
        .unwrap();

        assert!(prewarm.cancelled);
        assert_eq!(prewarm.prompt_evaluated, 128);
        assert_eq!(backend.decoded_chunks, vec![(0, 64), (64, 64)]);

        // Formal request arrives immediately after and continues from token 128!
        let mut formal_prompt = head_tokens.clone();
        formal_prompt.extend(201..=230);
        backend.decoded_chunks.clear();
        let formal = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &formal_prompt,
            head_save_at,
            160,
            false,
            false,
            Some("live-dictation"),
            &|| false,
            &|| panic!("formal request must not yield"),
        )
        .unwrap();

        assert!(!formal.cancelled);
        // Should resume at 128, stop at 198 to upgrade full head checkpoint, then finish 198..230
        assert_eq!(backend.decoded_chunks, vec![(128, 70), (198, 32)]);
        assert_eq!(formal.prompt_evaluated, 102);

        // Verify the upgraded 198-token checkpoint is now stored for future turns
        let (matched_len, _) = checkpoints
            .best_match(&formal_prompt, Some("live-dictation"))
            .unwrap();
        assert_eq!(matched_len, 198);
    }

    #[test]
    fn interrupted_warm_prefix_preserves_partial_checkpoint_instead_of_clearing() {
        let mut backend = MockPrefillBackend::default();
        let mut checkpoints = CheckpointStore::default();
        let prefix_tokens: Vec<Token> = (1..=192).collect();

        let chunks_seen = Cell::new(0usize);
        let out = warm_prefix_with_backend(
            &mut backend,
            &mut checkpoints,
            "live-dictation",
            prefix_tokens.clone(),
            true,
            &|| chunks_seen.get() >= 2,
            &|| chunks_seen.set(chunks_seen.get() + 1),
        )
        .unwrap();

        assert!(out.cancelled);
        assert_eq!(out.prefix_tokens, 64);
        assert_eq!(backend.decoded_chunks, vec![(0, 64)]);

        // Formal request continues from token 64 instead of 0!
        let mut full_prompt = prefix_tokens;
        full_prompt.extend(193..=210);
        backend.decoded_chunks.clear();

        let formal = prefill_run_with_backend(
            &mut backend,
            &mut checkpoints,
            &full_prompt,
            192,
            160,
            false,
            false,
            Some("live-dictation"),
            &|| false,
            &|| panic!("formal request must not yield"),
        )
        .unwrap();

        assert!(!formal.cancelled);
        assert_eq!(backend.decoded_chunks, vec![(64, 128), (192, 18)]);
        assert_eq!(formal.prompt_evaluated, 146);
    }
}
