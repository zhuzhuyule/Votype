//! Length & intent smart model router.
//! Keeps short utterances on ultra-fast local 1.7B models while routing long paragraphs
//! or complex tasks automatically to a configured balanced/cloud LLM when enabled.

use crate::intent::UtteranceIntent;
use crate::registry::ModelRegistry;
use crate::settings::AppSettings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingDecision {
    pub model_id: String,
    pub reason: String,
}

/// Selects the optimal LLM model ID for the current utterance based on length routing
/// settings and detected intent.
pub fn resolve_routed_llm_model(
    settings: &AppSettings,
    registry: &ModelRegistry,
    utterance: &str,
    intent: UtteranceIntent,
) -> RoutingDecision {
    let default_id = settings.active_llm_model_id.clone();

    if !settings.length_routing_enabled {
        return RoutingDecision {
            model_id: default_id,
            reason: "default".into(),
        };
    }

    let char_count = utterance.chars().filter(|c| !c.is_whitespace()).count();
    let threshold = settings.length_routing_threshold_chars.max(20);
    let needs_stronger =
        char_count > threshold || matches!(intent, UtteranceIntent::Ask | UtteranceIntent::Define);

    if needs_stronger {
        if let Some(ref target) = settings.long_text_llm_model_id {
            if !target.trim().is_empty() && registry.get(target).is_some() {
                return RoutingDecision {
                    model_id: target.clone(),
                    reason: if char_count > threshold {
                        format!("length>{threshold}")
                    } else {
                        format!("intent:{intent:?}")
                    },
                };
            }
        }
    }

    RoutingDecision {
        model_id: default_id,
        reason: "short_fast".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_short_text_to_fast_and_long_text_to_strong_model() {
        let mut settings = AppSettings::default();
        settings.active_llm_model_id = "sayit-polish-1.7b-q5".into();
        settings.length_routing_enabled = true;
        settings.length_routing_threshold_chars = 30;
        settings.long_text_llm_model_id = Some("sayit-polish-4b-q4".into());

        let reg = ModelRegistry::builtin();
        let short_dec = resolve_routed_llm_model(
            &settings,
            &reg,
            "今天下午三点开会",
            UtteranceIntent::Dictate,
        );
        assert_eq!(short_dec.model_id, "sayit-polish-1.7b-q5");

        let long_text = "今天下午三点我们在三号会议室一起评审一下新一代语音转写和本地大模型推测解码延迟优化方案以及跨平台打包细节";
        let long_dec =
            resolve_routed_llm_model(&settings, &reg, long_text, UtteranceIntent::Dictate);
        assert_eq!(long_dec.model_id, "sayit-polish-4b-q4");
    }
}
