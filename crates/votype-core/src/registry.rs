//! Single-source-of-truth ModelRegistry & ModelCapabilities.
//! Eliminates dual-track local LLM toggles: SayIt-Polish 1.7B/4B/9B, Apple Intelligence,
//! and online models sit as peers in one unified LLM pool, while local/streaming/online
//! ASR engines share the unified ASR pool.

use crate::downloader::{
    compute_file_sha256, lookup_cached_sha256_at, model_file_hashes_path, record_sha256_at,
};
use crate::error::CoreResult;
use crate::paths::{AppPaths, AssetOrigin};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MODELSCOPE_SAYIT_BASE: &str =
    "https://modelscope.cn/models/henjicc/SayIt-Polish-v2.2/resolve/master";
pub const HF_HANDY_BASE: &str = "https://huggingface.co/handy-computer";
pub const BLOB_HANDY_MIRROR: &str = "https://blob.handy.computer/handy-computer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Asr,
    Llm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRuntime {
    /// Local GGUF speech model executed inside `votype-asr` (`transcribe-cpp`).
    LocalAsrGguf,
    /// Local Stream-ASR directory model executed inside `votype-asr`.
    LocalStreamAsr,
    /// macOS native Apple Speech helper (`VotypeAppleSpeech`).
    AppleSpeech,
    /// Remote OpenAI / DashScope-compatible ASR endpoint.
    OnlineAsr,
    /// Local GGUF LLM executed inside `votype-llm` (`llama.cpp` + Metal).
    LocalLlmGguf,
    /// macOS native Apple Intelligence system foundation model.
    AppleIntelligence,
    /// Remote OpenAI / Anthropic-compatible LLM provider.
    OnlineLlm,
}

/// Capabilities driving automatic pipeline decisions (e.g., skipping redundant cloud pre-routing).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCapabilities {
    pub supports_streaming: bool,
    pub supports_intent_tags: bool,
    pub adaptive_think: bool,
    pub multi_task: bool,
    pub local_only: bool,
    /// When true, the model natively understands dictation/edit/translate/ask intent
    /// or executes on-device without needing a separate cloud pre-router roundtrip.
    pub handles_routing_natively: bool,
    pub languages: Vec<String>,
}

impl ModelCapabilities {
    /// Returns true if the pipeline should skip any redundant cloud pre-routing step.
    pub fn should_skip_cloud_pre_router(&self) -> bool {
        self.handles_routing_natively || (self.supports_intent_tags && self.multi_task)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelArtifact {
    pub file_name: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub urls: Vec<String>,
    pub is_directory: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDescriptor {
    pub id: String,
    pub display_name: String,
    pub provider_id: String,
    pub role: ModelRole,
    pub runtime: ModelRuntime,
    pub tier: String,
    pub description: String,
    pub artifact: Option<ModelArtifact>,
    pub capabilities: ModelCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedModelEntry {
    pub descriptor: ModelDescriptor,
    pub installed: bool,
    pub resolved_path: Option<PathBuf>,
    pub shared_from_legacy: bool,
    pub skip_cloud_pre_router: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVerificationOutcome {
    pub model_id: String,
    pub path: Option<PathBuf>,
    pub verified: bool,
    pub cache_hit: bool,
    pub actual_sha256: Option<String>,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ModelRegistry {
    entries: Vec<ModelDescriptor>,
}

impl Default for ModelRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ModelRegistry {
    pub fn builtin() -> Self {
        let mut entries = Vec::new();

        // === Unified LLM Pool (Local SayIt-Polish + Apple Intelligence + Online Peers) ===
        entries.push(ModelDescriptor {
            id: "sayit-polish-1.7b-q5".into(),
            display_name: "SayIt-Polish 1.7B（轻量极速）".into(),
            provider_id: "local_llm".into(),
            role: ModelRole::Llm,
            runtime: ModelRuntime::LocalLlmGguf,
            tier: "local-fast".into(),
            description: "本地 Metal 推测解码润色模型，支持前缀预热与原生意图标签，跳过前置云端路由。".into(),
            artifact: Some(ModelArtifact {
                file_name: "SayIt-Polish-v2.2-1.7B-Q5_K_M.gguf".into(),
                size_bytes: 1_257_880_064,
                sha256: Some(
                    "ecca85ae428abf7f386ecfbcb949b2991214b425e087822407a8f35e870c86bf".into(),
                ),
                urls: vec![format!(
                    "{MODELSCOPE_SAYIT_BASE}/SayIt-Polish-v2.2-1.7B-Q5_K_M.gguf"
                )],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                supports_intent_tags: true,
                adaptive_think: true,
                multi_task: true,
                local_only: true,
                handles_routing_natively: true,
                languages: vec!["zh".into(), "en".into()],
            },
        });

        entries.push(ModelDescriptor {
            id: "sayit-polish-4b-q4".into(),
            display_name: "SayIt-Polish 4B（均衡）".into(),
            provider_id: "local_llm".into(),
            role: ModelRole::Llm,
            runtime: ModelRuntime::LocalLlmGguf,
            tier: "local-balanced".into(),
            description: "本地均衡听写润色与改写模型，具备更高语境理解力与多任务能力。".into(),
            artifact: Some(ModelArtifact {
                file_name: "SayIt-Polish-v2.2-4B-Q4_K_M.gguf".into(),
                size_bytes: 2_708_804_096,
                sha256: Some(
                    "7aff8fb0e89ffd8bfa3797d868bc2cda3e840f839e298cfadb98ed8d1a47292b".into(),
                ),
                urls: vec![format!(
                    "{MODELSCOPE_SAYIT_BASE}/SayIt-Polish-v2.2-4B-Q4_K_M.gguf"
                )],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                supports_intent_tags: true,
                adaptive_think: true,
                multi_task: true,
                local_only: true,
                handles_routing_natively: true,
                languages: vec!["zh".into(), "en".into()],
            },
        });

        entries.push(ModelDescriptor {
            id: "sayit-polish-9b-q4".into(),
            display_name: "SayIt-Polish 9B（旗舰）".into(),
            provider_id: "local_llm".into(),
            role: ModelRole::Llm,
            runtime: ModelRuntime::LocalLlmGguf,
            tier: "local-flagship".into(),
            description: "本地旗舰润色模型，适合长段复杂口述与高精度结构化整理。".into(),
            artifact: Some(ModelArtifact {
                file_name: "SayIt-Polish-v2.2-9B-Q4_K_M.gguf".into(),
                size_bytes: 5_681_010_688,
                sha256: Some(
                    "64b6c7372da687c4b7a465e95dcb11c4027ea774efd1a100daedbf80fc158346".into(),
                ),
                urls: vec![format!(
                    "{MODELSCOPE_SAYIT_BASE}/SayIt-Polish-v2.2-9B-Q4_K_M.gguf"
                )],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                supports_intent_tags: true,
                adaptive_think: true,
                multi_task: true,
                local_only: true,
                handles_routing_natively: true,
                languages: vec!["zh".into(), "en".into()],
            },
        });

        entries.push(ModelDescriptor {
            id: "apple-intelligence-ondevice".into(),
            display_name: "Apple Intelligence（系统原生）".into(),
            provider_id: "apple_intelligence".into(),
            role: ModelRole::Llm,
            runtime: ModelRuntime::AppleIntelligence,
            tier: "system-native".into(),
            description: "macOS 系统原生端侧基础模型，免下载零显存占位，自动跳过云端预路由。"
                .into(),
            artifact: None,
            capabilities: ModelCapabilities {
                supports_streaming: true,
                supports_intent_tags: false,
                adaptive_think: false,
                multi_task: true,
                local_only: true,
                handles_routing_natively: true,
                languages: vec!["zh".into(), "en".into()],
            },
        });

        // === Unified ASR Pool ===
        entries.push(ModelDescriptor {
            id: "sensevoice-small-q8".into(),
            display_name: "SenseVoice Small（中英日韩粤）".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-fast".into(),
            description: "极速离线 GGUF 语音识别，适合低延迟中文与中英混说听写。".into(),
            artifact: Some(ModelArtifact {
                file_name: "SenseVoiceSmall-Q8_0.gguf".into(),
                size_bytes: 252_684_608,
                sha256: None,
                urls: vec![
                    format!("{HF_HANDY_BASE}/SenseVoiceSmall-gguf/resolve/main/SenseVoiceSmall-Q8_0.gguf"),
                    format!("{BLOB_HANDY_MIRROR}/SenseVoiceSmall-gguf/resolve/main/SenseVoiceSmall-Q8_0.gguf"),
                ],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: false,
                local_only: true,
                languages: vec!["zh".into(), "en".into(), "ja".into(), "ko".into(), "yue".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "qwen3-asr-0.6b-q8".into(),
            display_name: "Qwen3-ASR 0.6B（高精度）".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-balanced".into(),
            description: "高精度多语种与专业术语语音识别（GGUF / Metal）。".into(),
            artifact: Some(ModelArtifact {
                file_name: "Qwen3-ASR-0.6B-Q8_0.gguf".into(),
                size_bytes: 850_423_456,
                sha256: None,
                urls: vec![
                    format!("{HF_HANDY_BASE}/Qwen3-ASR-0.6B-gguf/resolve/main/Qwen3-ASR-0.6B-Q8_0.gguf"),
                    format!("{BLOB_HANDY_MIRROR}/Qwen3-ASR-0.6B-gguf/resolve/main/Qwen3-ASR-0.6B-Q8_0.gguf"),
                ],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: false,
                local_only: true,
                languages: vec!["zh".into(), "en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "fun-asr-nano-2512-q8".into(),
            display_name: "Fun-ASR-Nano 2512".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-balanced".into(),
            description: "通义 Fun-ASR-Nano 中文与方言场景优化 GGUF 模型。".into(),
            artifact: Some(ModelArtifact {
                file_name: "Fun-ASR-Nano-2512-Q8_0.gguf".into(),
                size_bytes: 891_270_912,
                sha256: None,
                urls: vec![
                    format!("{HF_HANDY_BASE}/Fun-ASR-Nano-2512-gguf/resolve/main/Fun-ASR-Nano-2512-Q8_0.gguf"),
                    format!("{BLOB_HANDY_MIRROR}/Fun-ASR-Nano-2512-gguf/resolve/main/Fun-ASR-Nano-2512-Q8_0.gguf"),
                ],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: false,
                local_only: true,
                languages: vec!["zh".into(), "en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "moonshine-streaming-tiny-q8".into(),
            display_name: "Moonshine Streaming Tiny（实时流式）".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-streaming".into(),
            description: "超轻本地流式增量输出模型，原生输出 committed/tentative 增量。".into(),
            artifact: Some(ModelArtifact {
                file_name: "moonshine-streaming-tiny-Q8_0.gguf".into(),
                size_bytes: 50_462_816,
                sha256: None,
                urls: vec![],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                local_only: true,
                languages: vec!["en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "nemotron-streaming-0.6b-q8".into(),
            display_name: "Nemotron 3.5 Streaming 0.6B".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-streaming".into(),
            description: "本地流式语音模型，支持实时分段提交。".into(),
            artifact: Some(ModelArtifact {
                file_name: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf".into(),
                size_bytes: 751_094_240,
                sha256: None,
                urls: vec![],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                local_only: true,
                languages: vec!["en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "whisper-large-v3-turbo-q5".into(),
            display_name: "Whisper Large v3 Turbo（多语种）".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalAsrGguf,
            tier: "local-multilingual".into(),
            description: "99 语种离线 Whisper GGUF 模型。".into(),
            artifact: Some(ModelArtifact {
                file_name: "whisper-large-v3-turbo-Q5_0.gguf".into(),
                size_bytes: 574_000_000,
                sha256: None,
                urls: vec![],
                is_directory: false,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: false,
                local_only: true,
                languages: vec!["auto".into(), "zh".into(), "en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "stream-asr-v1".into(),
            display_name: "Stream-ASR v1（中文流式）".into(),
            provider_id: "local_asr".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::LocalStreamAsr,
            tier: "local-streaming".into(),
            description: "本地流式中文语音目录模型包，支持与旧版目录零拷贝共享发现。".into(),
            artifact: Some(ModelArtifact {
                file_name: "stream-asr-v1".into(),
                size_bytes: 183_000_000,
                sha256: None,
                urls: vec![],
                is_directory: true,
            }),
            capabilities: ModelCapabilities {
                supports_streaming: true,
                local_only: true,
                languages: vec!["zh".into(), "en".into()],
                ..Default::default()
            },
        });

        entries.push(ModelDescriptor {
            id: "apple-speech-live".into(),
            display_name: "Apple Speech（macOS 原生流式）".into(),
            provider_id: "apple_speech".into(),
            role: ModelRole::Asr,
            runtime: ModelRuntime::AppleSpeech,
            tier: "system-native".into(),
            description: "macOS 系统原生实时语音流（VotypeAppleSpeech），零模型体积。".into(),
            artifact: None,
            capabilities: ModelCapabilities {
                supports_streaming: true,
                local_only: true,
                languages: vec!["zh".into(), "en".into()],
                ..Default::default()
            },
        });

        Self { entries }
    }

    /// Registers a peer online LLM or online ASR model into the single unified pool.
    pub fn register_online_model(
        &mut self,
        id: String,
        display_name: String,
        provider_id: String,
        role: ModelRole,
        is_thinking_model: bool,
    ) {
        if self.entries.iter().any(|e| e.id == id) {
            return;
        }
        let runtime = match role {
            ModelRole::Llm => ModelRuntime::OnlineLlm,
            ModelRole::Asr => ModelRuntime::OnlineAsr,
        };
        self.entries.push(ModelDescriptor {
            id,
            display_name,
            provider_id,
            role,
            runtime,
            tier: "cloud".into(),
            description: "在线服务商模型（与本地模型平级调度）".into(),
            artifact: None,
            capabilities: ModelCapabilities {
                supports_streaming: true,
                supports_intent_tags: false,
                adaptive_think: is_thinking_model,
                multi_task: false,
                local_only: false,
                handles_routing_natively: false,
                languages: vec!["zh".into(), "en".into()],
            },
        });
    }

    /// Registers or updates a user-supplied custom local GGUF or online model.
    pub fn upsert_custom_model(&mut self, desc: ModelDescriptor) {
        if let Some(existing) = self.entries.iter_mut().find(|m| m.id == desc.id) {
            *existing = desc;
        } else {
            self.entries.push(desc);
        }
    }

    pub fn remove_model(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|m| m.id != id);
        self.entries.len() < before
    }

    /// Merges all user custom models from settings into the unified registry.
    pub fn merge_custom_models(&mut self, models: &[ModelDescriptor]) {
        for m in models {
            self.upsert_custom_model(m.clone());
        }
    }

    pub fn all(&self) -> &[ModelDescriptor] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&ModelDescriptor> {
        self.entries.iter().find(|m| m.id == id)
    }

    pub fn llm_models(&self) -> Vec<&ModelDescriptor> {
        self.entries
            .iter()
            .filter(|m| m.role == ModelRole::Llm)
            .collect()
    }

    pub fn asr_models(&self) -> Vec<&ModelDescriptor> {
        self.entries
            .iter()
            .filter(|m| m.role == ModelRole::Asr)
            .collect()
    }

    /// Resolves installation status against `com.votype.app/models` and zero-copy fallback
    /// `com.votype.app/models`.
    pub fn resolve_all(&self, paths: &AppPaths) -> Vec<ResolvedModelEntry> {
        self.entries
            .iter()
            .map(|desc| self.resolve_one(desc, paths))
            .collect()
    }

    pub fn resolve_by_id(&self, id: &str, paths: &AppPaths) -> Option<ResolvedModelEntry> {
        let desc = self.get(id)?;
        Some(self.resolve_one(desc, paths))
    }

    /// Returns the persistent SHA256 cache file path inside the Votype data directory.
    pub fn hash_cache_path(paths: &AppPaths) -> PathBuf {
        model_file_hashes_path(&paths.data_dir)
    }

    /// Verifies an installed local model artifact against its expected SHA256 using the
    /// persistent `(size_bytes, mtime_secs)` cache in `paths.data_dir/model-file-hashes.json`.
    ///
    /// On cache hits for files >= 1 MiB, verification completes with a single `stat` call
    /// instead of re-reading multi-GB model weights. Legacy-shared models in `com.votype.app`
    /// are verified read-only and their hashes are cached strictly inside `paths.data_dir`.
    pub async fn verify_installed_model(
        &self,
        id: &str,
        paths: &AppPaths,
    ) -> CoreResult<ModelVerificationOutcome> {
        let Some(entry) = self.resolve_by_id(id, paths) else {
            return Ok(ModelVerificationOutcome {
                model_id: id.to_string(),
                path: None,
                verified: false,
                cache_hit: false,
                actual_sha256: None,
                expected_sha256: None,
            });
        };

        let Some(artifact) = &entry.descriptor.artifact else {
            return Ok(ModelVerificationOutcome {
                model_id: entry.descriptor.id,
                path: entry.resolved_path,
                verified: entry.installed,
                cache_hit: false,
                actual_sha256: None,
                expected_sha256: None,
            });
        };

        let Some(file_path) = entry.resolved_path else {
            return Ok(ModelVerificationOutcome {
                model_id: entry.descriptor.id,
                path: None,
                verified: false,
                cache_hit: false,
                actual_sha256: None,
                expected_sha256: artifact.sha256.clone(),
            });
        };

        if artifact.is_directory {
            return Ok(ModelVerificationOutcome {
                model_id: entry.descriptor.id,
                path: Some(file_path),
                verified: entry.installed,
                cache_hit: false,
                actual_sha256: None,
                expected_sha256: artifact.sha256.clone(),
            });
        }

        let Some(expected) = artifact.sha256.as_deref() else {
            return Ok(ModelVerificationOutcome {
                model_id: entry.descriptor.id,
                path: Some(file_path),
                verified: true,
                cache_hit: false,
                actual_sha256: None,
                expected_sha256: None,
            });
        };

        let cache_path = Self::hash_cache_path(paths);
        if let Some(cached) = lookup_cached_sha256_at(&cache_path, &file_path)? {
            if cached.eq_ignore_ascii_case(expected) {
                return Ok(ModelVerificationOutcome {
                    model_id: entry.descriptor.id,
                    path: Some(file_path),
                    verified: true,
                    cache_hit: true,
                    actual_sha256: Some(cached),
                    expected_sha256: Some(expected.to_string()),
                });
            }
        }

        let actual = compute_file_sha256(&file_path).await?;
        let _ = record_sha256_at(&cache_path, &file_path, &actual);
        let verified = actual.eq_ignore_ascii_case(expected);
        Ok(ModelVerificationOutcome {
            model_id: entry.descriptor.id,
            path: Some(file_path),
            verified,
            cache_hit: false,
            actual_sha256: Some(actual),
            expected_sha256: Some(expected.to_string()),
        })
    }

    /// Verifies all currently installed local file models using the `(size_bytes, mtime_secs)` cache.
    pub async fn verify_all_installed(
        &self,
        paths: &AppPaths,
    ) -> CoreResult<Vec<ModelVerificationOutcome>> {
        let mut outcomes = Vec::new();
        for entry in self.resolve_all(paths) {
            if entry.installed && entry.descriptor.artifact.is_some() {
                outcomes.push(
                    self.verify_installed_model(&entry.descriptor.id, paths)
                        .await?,
                );
            }
        }
        Ok(outcomes)
    }

    fn resolve_one(&self, desc: &ModelDescriptor, paths: &AppPaths) -> ResolvedModelEntry {
        let skip_cloud_pre_router = desc.capabilities.should_skip_cloud_pre_router();
        match &desc.artifact {
            None => {
                let installed = matches!(
                    desc.runtime,
                    ModelRuntime::OnlineAsr | ModelRuntime::OnlineLlm
                ) || (cfg!(target_os = "macos")
                    && matches!(
                        desc.runtime,
                        ModelRuntime::AppleSpeech | ModelRuntime::AppleIntelligence
                    ));
                ResolvedModelEntry {
                    descriptor: desc.clone(),
                    installed,
                    resolved_path: None,
                    shared_from_legacy: false,
                    skip_cloud_pre_router,
                }
            }
            Some(art) => {
                if let Some(asset) = paths.resolve_shared_asset("models", &art.file_name) {
                    ResolvedModelEntry {
                        descriptor: desc.clone(),
                        installed: true,
                        resolved_path: Some(asset.path),
                        shared_from_legacy: asset.origin == AssetOrigin::LegacyShared,
                        skip_cloud_pre_router,
                    }
                } else if std::path::Path::new(&art.file_name).is_file()
                    || std::path::Path::new(&art.file_name).is_dir()
                {
                    // Direct absolute custom model path
                    ResolvedModelEntry {
                        descriptor: desc.clone(),
                        installed: true,
                        resolved_path: Some(PathBuf::from(&art.file_name)),
                        shared_from_legacy: false,
                        skip_cloud_pre_router,
                    }
                } else {
                    ResolvedModelEntry {
                        descriptor: desc.clone(),
                        installed: false,
                        resolved_path: None,
                        shared_from_legacy: false,
                        skip_cloud_pre_router,
                    }
                }
            }
        }
    }
}

/// Hardware-aware local model recommendation probing real physical RAM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareRecommendation {
    pub total_ram_gb: u64,
    pub recommended_llm_id: String,
    pub recommended_asr_id: String,
    pub summary: String,
}

pub fn probe_hardware_recommendation() -> HardwareRecommendation {
    let total_ram_gb = detect_system_ram_gb();
    let (recommended_llm_id, summary) = if total_ram_gb >= 32 {
        (
            "sayit-polish-9b-q4".into(),
            format!("检测到 {total_ram_gb} GB 统一内存：可流畅运行旗舰 9B 本地润色模型，或用 4B 兼顾极速响应。"),
        )
    } else if total_ram_gb >= 16 {
        (
            "sayit-polish-4b-q4".into(),
            format!(
                "检测到 {total_ram_gb} GB 统一内存：推荐使用均衡 4B 或极速 1.7B 本地润色模型。"
            ),
        )
    } else {
        (
            "sayit-polish-1.7b-q5".into(),
            format!("检测到 {total_ram_gb} GB 内存：推荐使用轻量极速 1.7B 本地模型，内存占用低且响应快。"),
        )
    };
    HardwareRecommendation {
        total_ram_gb,
        recommended_llm_id,
        recommended_asr_id: "qwen3-asr-0.6b-q8".into(),
        summary,
    }
}

fn detect_system_ram_gb() -> u64 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
        {
            if let Ok(bytes) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>() {
                return (bytes / (1024 * 1024 * 1024)).max(8);
            }
        }
        16
    }
    #[cfg(not(target_os = "macos"))]
    {
        16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn unified_llm_pool_includes_sayit_apple_and_online_as_peers_with_router_bypass() {
        let mut reg = ModelRegistry::builtin();
        reg.register_online_model(
            "openai::gpt-4.1-mini".into(),
            "GPT-4.1 Mini".into(),
            "openai".into(),
            ModelRole::Llm,
            false,
        );

        let llms = reg.llm_models();
        assert!(llms.iter().any(|m| m.id == "sayit-polish-1.7b-q5"));
        assert!(llms.iter().any(|m| m.id == "sayit-polish-4b-q4"));
        assert!(llms.iter().any(|m| m.id == "sayit-polish-9b-q4"));
        assert!(llms.iter().any(|m| m.id == "apple-intelligence-ondevice"));
        assert!(llms.iter().any(|m| m.id == "openai::gpt-4.1-mini"));

        // Local SayIt-Polish and Apple Intelligence skip redundant cloud pre-router
        assert!(reg
            .get("sayit-polish-1.7b-q5")
            .unwrap()
            .capabilities
            .should_skip_cloud_pre_router());
        assert!(reg
            .get("apple-intelligence-ondevice")
            .unwrap()
            .capabilities
            .should_skip_cloud_pre_router());
        assert!(!reg
            .get("openai::gpt-4.1-mini")
            .unwrap()
            .capabilities
            .should_skip_cloud_pre_router());
    }

    #[test]
    fn zero_copy_discovers_legacy_models() {
        let tmp = tempdir().unwrap();
        let next = tmp.path().join("next");
        let legacy = tmp.path().join("legacy");
        std::fs::create_dir_all(legacy.join("models")).unwrap();
        std::fs::write(
            legacy.join("models/SayIt-Polish-v2.2-1.7B-Q5_K_M.gguf"),
            b"fake-gguf",
        )
        .unwrap();

        let paths = AppPaths::new(next, Some(legacy));
        let reg = ModelRegistry::builtin();
        let entry = reg.resolve_by_id("sayit-polish-1.7b-q5", &paths).unwrap();
        assert!(entry.installed);
        assert!(entry.shared_from_legacy);
    }

    #[tokio::test]
    async fn verify_installed_model_uses_size_mtime_cache_without_writing_to_legacy_dir() {
        use crate::downloader::SHA256_CACHE_MIN_BYTES;

        let tmp = tempdir().unwrap();
        let next = tmp.path().join("next");
        let legacy = tmp.path().join("legacy");
        std::fs::create_dir_all(&next).unwrap();
        std::fs::create_dir_all(legacy.join("models")).unwrap();

        let model_file = legacy.join("models/custom-large.gguf");
        let payload = vec![0x5Au8; SHA256_CACHE_MIN_BYTES as usize + 128];
        std::fs::write(&model_file, &payload).unwrap();
        let expected_sha = compute_file_sha256(&model_file).await.unwrap();

        let mut reg = ModelRegistry::builtin();
        reg.upsert_custom_model(ModelDescriptor {
            id: "custom-large-test".into(),
            display_name: "Custom Large Test".into(),
            provider_id: "local_llm".into(),
            role: ModelRole::Llm,
            runtime: ModelRuntime::LocalLlmGguf,
            tier: "local-test".into(),
            description: "test model".into(),
            artifact: Some(ModelArtifact {
                file_name: "custom-large.gguf".into(),
                size_bytes: payload.len() as u64,
                sha256: Some(expected_sha.clone()),
                urls: vec![],
                is_directory: false,
            }),
            capabilities: ModelCapabilities::default(),
        });

        let paths = AppPaths::new(next.clone(), Some(legacy.clone()));

        // First verification hashes the file and persists cache in `next/model-file-hashes.json`
        let first = reg
            .verify_installed_model("custom-large-test", &paths)
            .await
            .unwrap();
        assert!(first.verified);
        assert!(!first.cache_hit);
        assert_eq!(first.actual_sha256.as_deref(), Some(expected_sha.as_str()));
        assert!(next.join("model-file-hashes.json").is_file());
        assert!(!legacy.join("model-file-hashes.json").exists());

        // Second verification hits the (size_bytes, mtime_secs) cache via fast stat
        let second = reg
            .verify_installed_model("custom-large-test", &paths)
            .await
            .unwrap();
        assert!(second.verified);
        assert!(second.cache_hit);
        assert_eq!(second.actual_sha256.as_deref(), Some(expected_sha.as_str()));
    }
}
