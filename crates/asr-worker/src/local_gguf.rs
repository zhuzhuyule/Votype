//! Local offline & streaming GGUF ASR via `transcribe-cpp` (Metal on Apple Silicon).
//! Supports SenseVoice, Qwen3-ASR, Fun-ASR-Nano, Whisper GGUF, Moonshine Streaming,
//! and Nemotron Streaming inside the isolated `votype-asr` sidecar process.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use transcribe_cpp::{CommitPolicy, Feature, Model, RunOptions, StreamOptions};
use votype_core::audio::capture::decode_audio_to_16khz_mono;
use votype_core::protocol::TranscriptDelta;
use votype_core::sidecar::asr::AsrTranscribeOptions;

/// Builds `transcribe-cpp` [`RunOptions`] from language hint and decoding options,
/// gating vocabulary/context-prompt injection on model feature support.
///
/// NOTE: `transcribe-cpp` 0.6.0 does not yet expose a `draft` hypothesis text parameter
/// on `RunOptions` for Qwen3-ASR preview-as-draft verification decoding. `options.draft`
/// is accepted cleanly through the protocol and treated as a safe no-op until backend
/// support lands.
pub fn build_run_options_for_model(
    language: Option<&str>,
    options: &AsrTranscribeOptions,
    supports_vocabulary: bool,
    supports_context_prompt: bool,
) -> RunOptions {
    let norm = options.normalized();
    let mut opts = RunOptions::default();
    if let Some(lang) = language.filter(|l| !l.is_empty() && *l != "auto") {
        opts.language = Some(lang.to_string());
    }
    if supports_vocabulary && !norm.vocabulary.is_empty() {
        opts.vocabulary = norm.vocabulary;
    }
    if supports_context_prompt {
        opts.prompt = norm.prompt;
    }
    // Safe no-op until `transcribe-cpp` exposes a draft-text verification field.
    let _ = norm.draft;
    opts
}

#[cfg(test)]
pub fn build_run_options(language: Option<&str>, options: &AsrTranscribeOptions) -> RunOptions {
    build_run_options_for_model(language, options, true, true)
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProbeInfo {
    pub path: String,
    pub arch: String,
    pub supports_streaming: bool,
    pub supports_translation: bool,
    pub supports_language_detection: bool,
}

/// Resident loaded GGUF ASR model held in memory across live rolling streaming previews
/// and final dictation pass to eliminate ~400ms per-call reload latency.
pub struct LoadedAsrEngine {
    model_path: PathBuf,
    arch: String,
    supports_streaming: bool,
    supports_vocabulary: bool,
    supports_context_prompt: bool,
    model: Model,
}

impl LoadedAsrEngine {
    pub fn load(model_path: &Path) -> Result<Self> {
        let model = Model::load(model_path)
            .with_context(|| format!("failed to load GGUF ASR model {}", model_path.display()))?;
        let caps = model.capabilities()?;
        let arch = model.arch();
        let supports_vocabulary = model.supports(Feature::Vocabulary);
        let supports_context_prompt = model.supports(Feature::ContextPrompt);
        Ok(Self {
            model_path: model_path.to_path_buf(),
            arch,
            supports_streaming: caps.supports_streaming,
            supports_vocabulary,
            supports_context_prompt,
            model,
        })
    }

    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    pub fn arch(&self) -> &str {
        &self.arch
    }

    pub fn supports_streaming(&self) -> bool {
        self.supports_streaming
    }

    /// Runs direct in-memory 16 kHz mono f32 PCM transcription (used by incremental
    /// streaming sessions in `votype-asr` without disk WAV round-trips).
    pub fn transcribe_pcm_slice(
        &self,
        pcm_16k: &[f32],
        language: Option<&str>,
    ) -> Result<TranscriptDelta> {
        self.transcribe_pcm_slice_with_options(pcm_16k, language, &AsrTranscribeOptions::default())
    }

    pub fn transcribe_pcm_slice_with_options(
        &self,
        pcm_16k: &[f32],
        language: Option<&str>,
        options: &AsrTranscribeOptions,
    ) -> Result<TranscriptDelta> {
        if pcm_16k.is_empty() {
            return Ok(TranscriptDelta::default());
        }
        let mut session = self.model.session()?;
        let opts = build_run_options_for_model(
            language,
            options,
            self.supports_vocabulary,
            self.supports_context_prompt,
        );
        if self.supports_streaming {
            let s_opts = StreamOptions {
                commit_policy: CommitPolicy::Auto,
                ..Default::default()
            };
            let mut stream = session.stream(&opts, &s_opts)?;
            for chunk in pcm_16k.chunks(1600) {
                let _ = stream.feed(chunk)?;
            }
            let _ = stream.finalize()?;
            let txt = stream.text();
            return Ok(TranscriptDelta {
                committed: txt.committed.trim().to_string(),
                tentative: txt.tentative.trim().to_string(),
                is_final: false,
                revision: 1,
                language: language.map(String::from),
            });
        }
        let transcript = session.run(pcm_16k, &opts)?;
        Ok(TranscriptDelta {
            committed: transcript.text.trim().to_string(),
            tentative: String::new(),
            is_final: false,
            revision: 1,
            language: language.map(String::from),
        })
    }

    #[allow(dead_code)]
    pub fn transcribe_file<F>(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        prefer_stream: bool,
        on_delta: F,
    ) -> Result<TranscriptDelta>
    where
        F: FnMut(&TranscriptDelta),
    {
        self.transcribe_file_with_options(
            audio_path,
            language,
            prefer_stream,
            &AsrTranscribeOptions::default(),
            on_delta,
        )
    }

    pub fn transcribe_file_with_options<F>(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        prefer_stream: bool,
        options: &AsrTranscribeOptions,
        mut on_delta: F,
    ) -> Result<TranscriptDelta>
    where
        F: FnMut(&TranscriptDelta),
    {
        let pcm = decode_audio_to_16khz_mono(audio_path)
            .map_err(|e| anyhow::anyhow!("audio decode error: {e}"))?;
        if pcm.is_empty() {
            bail!("decoded audio buffer is empty");
        }

        let mut session = self.model.session()?;
        let opts = build_run_options_for_model(
            language,
            options,
            self.supports_vocabulary,
            self.supports_context_prompt,
        );

        if prefer_stream && self.supports_streaming {
            let s_opts = StreamOptions {
                commit_policy: CommitPolicy::Auto,
                ..Default::default()
            };
            let mut stream = session.stream(&opts, &s_opts)?;
            let mut rev = 0u64;
            for chunk in pcm.chunks(1600) {
                let upd = stream.feed(chunk)?;
                if upd.committed_changed || upd.tentative_changed {
                    rev += 1;
                    let txt = stream.text();
                    let delta = TranscriptDelta {
                        committed: txt.committed.trim().to_string(),
                        tentative: txt.tentative.trim().to_string(),
                        is_final: false,
                        revision: rev,
                        language: language.map(String::from),
                    };
                    on_delta(&delta);
                }
            }
            let _ = stream.finalize()?;
            let final_txt = stream.text();
            let final_delta = TranscriptDelta {
                committed: final_txt.full.trim().to_string(),
                tentative: String::new(),
                is_final: true,
                revision: rev + 1,
                language: language.map(String::from),
            };
            on_delta(&final_delta);
            return Ok(final_delta);
        }

        let transcript = session.run(&pcm, &opts)?;
        let delta = TranscriptDelta {
            committed: transcript.text.trim().to_string(),
            tentative: String::new(),
            is_final: true,
            revision: 1,
            language: language.map(String::from),
        };
        on_delta(&delta);
        Ok(delta)
    }
}

pub fn probe_gguf_model(model_path: &Path) -> Result<ModelProbeInfo> {
    let model = Model::load(model_path)
        .with_context(|| format!("failed to load GGUF ASR model {}", model_path.display()))?;
    let caps = model.capabilities()?;
    Ok(ModelProbeInfo {
        path: model_path.display().to_string(),
        arch: model.arch(),
        supports_streaming: caps.supports_streaming,
        supports_translation: caps.supports_translate,
        supports_language_detection: caps.supports_language_detect,
    })
}

/// Runs one-shot local offline or streaming GGUF transcription and invokes `on_delta` with
/// unified `TranscriptDelta { committed, tentative, is_final }` frames.
#[allow(dead_code)]
pub fn transcribe_gguf_file<F>(
    model_path: &Path,
    audio_path: &Path,
    language: Option<&str>,
    prefer_stream: bool,
    on_delta: F,
) -> Result<TranscriptDelta>
where
    F: FnMut(&TranscriptDelta),
{
    transcribe_gguf_file_with_options(
        model_path,
        audio_path,
        language,
        prefer_stream,
        &AsrTranscribeOptions::default(),
        on_delta,
    )
}

pub fn transcribe_gguf_file_with_options<F>(
    model_path: &Path,
    audio_path: &Path,
    language: Option<&str>,
    prefer_stream: bool,
    options: &AsrTranscribeOptions,
    on_delta: F,
) -> Result<TranscriptDelta>
where
    F: FnMut(&TranscriptDelta),
{
    let engine = LoadedAsrEngine::load(model_path)?;
    engine.transcribe_file_with_options(audio_path, language, prefer_stream, options, on_delta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_run_options_forwards_supported_hints_and_ignores_draft_safely() {
        let opts = AsrTranscribeOptions {
            vocabulary: vec![" Votype ".into(), "".into(), "Qwen3-ASR".into()],
            prompt: Some("  上一句上下文 ".into()),
            draft: Some("  预览文本草稿 ".into()),
        };

        let run_opts = build_run_options(Some("zh"), &opts);
        assert_eq!(run_opts.language.as_deref(), Some("zh"));
        assert_eq!(run_opts.vocabulary, vec!["Votype", "Qwen3-ASR"]);
        assert_eq!(run_opts.prompt.as_deref(), Some("上一句上下文"));

        // "auto" language is normalized to None
        let auto_opts = build_run_options(Some("auto"), &opts);
        assert_eq!(auto_opts.language, None);

        // Unsupported model features drop vocabulary & prompt cleanly without error
        let gated = build_run_options_for_model(Some("en"), &opts, false, false);
        assert_eq!(gated.language.as_deref(), Some("en"));
        assert!(gated.vocabulary.is_empty());
        assert_eq!(gated.prompt, None);
    }
}
