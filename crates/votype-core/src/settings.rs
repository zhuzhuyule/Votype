use crate::error::CoreResult;
use crate::registry::ModelDescriptor;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkbenchMode {
    #[default]
    Simple,
    Pro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiFormat {
    #[default]
    OpenAi,
    Anthropic,
    Acp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub id: String,
    pub label: String,
    pub base_url: String,
    #[serde(default)]
    pub api_format: ApiFormat,
    #[serde(default)]
    pub models_endpoint: Option<String>,
    #[serde(default = "default_true")]
    pub supports_structured_output: bool,
    #[serde(default)]
    pub custom_headers: HashMap<String, String>,
}

/// API key entry whose Debug implementation NEVER leaks secret material.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEntry {
    pub key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub label: Option<String>,
}

impl fmt::Debug for KeyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyEntry")
            .field(
                "key",
                &if self.key.is_empty() {
                    "<empty>"
                } else {
                    "<REDACTED>"
                },
            )
            .field("enabled", &self.enabled)
            .field("label", &self.label)
            .finish()
    }
}

/// Redacted key ring keyed by provider ID.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretKeyRing(pub HashMap<String, Vec<KeyEntry>>);

impl SecretKeyRing {
    pub fn active_key(&self, provider_id: &str) -> Option<&str> {
        self.0
            .get(provider_id)?
            .iter()
            .find(|e| e.enabled && !e.key.trim().is_empty())
            .map(|e| e.key.as_str())
    }

    pub fn non_empty_count(&self) -> usize {
        self.0
            .values()
            .flatten()
            .filter(|e| !e.key.trim().is_empty())
            .count()
    }
}

impl fmt::Debug for SecretKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretKeyRing")
            .field("providers", &self.0.len())
            .field("configured_keys", &self.non_empty_count())
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSkill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_output_mode")]
    pub output_mode: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleRule {
    pub id: String,
    pub pattern: String,
    #[serde(default = "default_match_type")]
    pub match_type: String,
    #[serde(default = "default_review_policy")]
    pub review_policy: String,
    #[serde(default)]
    pub prompt_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerAppRule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(default = "default_review_policy")]
    pub review_policy: String,
    #[serde(default)]
    pub prompt_id: Option<String>,
    #[serde(default)]
    pub translate_to_english: bool,
    #[serde(default)]
    pub disable_selection_clipboard_fallback: bool,
    #[serde(default)]
    pub title_rules: Vec<TitleRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAiApiSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_api_host")]
    pub host: String,
    #[serde(default = "default_api_port")]
    pub port: u16,
    #[serde(default = "default_api_base")]
    pub base_path: String,
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default)]
    pub access_key: String,
}

impl Default for OpenAiApiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: default_api_host(),
            port: default_api_port(),
            base_path: default_api_base(),
            allow_lan: false,
            access_key: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    /// Simple (default out-of-the-box) vs Pro (full workbench) one-click switch.
    #[serde(default)]
    pub workbench_mode: WorkbenchMode,
    /// Light mode strictly default per product aesthetic baseline.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Workbench accent skin (`"cobalt"` default cool-white liquid glass | `"teal"` paper-sage).
    #[serde(default = "default_accent_skin")]
    pub accent_skin: String,
    /// Native floating dictation capsule visual effect preset:
    /// `"aurora_ribbon" | "stardust" | "bead_chain" | "acoustic_grid" | "column_refresh" | "fluid_dual"`.
    #[serde(default = "default_capsule_effect")]
    pub capsule_effect: String,
    /// Floating capsule glass surface theme (`"light"` default frosted glass | `"dark"` obsidian neon).
    #[serde(default = "default_capsule_theme")]
    pub capsule_theme: String,
    /// Floating capsule anchor placement (`"cursor"` | `"bottom_center"` | `"notch"`).
    #[serde(default = "default_capsule_anchor")]
    pub capsule_anchor: String,
    /// System media behavior while recording (`"off"` | `"duck"` | `"mute"`).
    #[serde(default = "default_media_audio_policy")]
    pub media_audio_policy: String,
    /// Quick voice translation target language (`"off"` | `"en"` | `"ja"` | `"ko"` | `"zh"`).
    #[serde(default = "default_quick_translate_lang")]
    pub quick_translate_target_lang: String,
    #[serde(default = "default_true")]
    pub close_destroys_webview: bool,
    /// Last user-adjusted main window logical size (clamped & persisted across close/restart).
    #[serde(default)]
    pub main_window_width: Option<f64>,
    #[serde(default)]
    pub main_window_height: Option<f64>,

    /// Unified model selection (no dual-track local LLM toggle!).
    #[serde(default = "default_asr_model")]
    pub active_asr_model_id: String,
    #[serde(default = "default_llm_model")]
    pub active_llm_model_id: String,
    #[serde(default = "default_true")]
    pub polish_enabled: bool,
    #[serde(default)]
    pub multi_model_compare_ids: Vec<String>,

    /// Shortcuts & gestures
    #[serde(default = "default_activation_mode")]
    pub activation_mode: String,
    #[serde(default = "default_dictate_shortcut")]
    pub dictate_shortcut: String,
    #[serde(default = "default_rewrite_shortcut")]
    pub rewrite_shortcut: String,
    #[serde(default = "default_assistant_shortcut")]
    pub assistant_shortcut: String,
    #[serde(default = "default_popup_edit_shortcut")]
    pub popup_edit_shortcut: String,
    #[serde(default = "default_paste_last_shortcut")]
    pub paste_last_shortcut: String,
    #[serde(default = "default_open_workbench_shortcut")]
    pub open_workbench_shortcut: String,
    #[serde(default = "default_true")]
    pub mouse_shake_orb_enabled: bool,
    #[serde(default = "default_sensitivity")]
    pub mouse_shake_sensitivity: f32,
    #[serde(default = "default_true")]
    pub ibeam_rapid_click_enabled: bool,
    #[serde(default = "default_rapid_clicks")]
    pub ibeam_rapid_click_count: u8,

    /// Audio capture ergonomics (preroll, mic device / sound feedback / silence stop,
    /// media mute, AirPods/clamshell, long-form chunking, sound theme/retention, auto-enhance)
    #[serde(default)]
    pub preferred_mic_device: Option<String>,
    #[serde(default)]
    pub clamshell_mic_device: Option<String>,
    #[serde(default)]
    pub airpods_mode_enabled: bool,
    #[serde(default)]
    pub mute_media_while_recording: bool,
    #[serde(default = "default_true")]
    pub long_form_chunking_enabled: bool,
    #[serde(default = "default_true")]
    pub audio_auto_enhance_enabled: bool,
    #[serde(default = "default_true")]
    pub preroll_enabled: bool,
    #[serde(default = "default_true")]
    pub sound_feedback_enabled: bool,
    #[serde(default = "default_sound_theme")]
    pub sound_theme: String,
    #[serde(default = "default_sound_volume")]
    pub sound_volume: f32,
    #[serde(default = "default_retention_days")]
    pub recording_retention_days: u32,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default)]
    pub auto_stop_silence_ms: u32,

    /// Delivery, startup, timing, language, routing & UI
    #[serde(default = "default_paste_method")]
    pub paste_method: String,
    #[serde(default)]
    pub insert_blacklist_apps: Vec<String>,
    #[serde(default = "default_clipboard_restore_policy")]
    pub clipboard_restore_policy: String,
    #[serde(default = "default_hold_threshold_ms")]
    pub hold_threshold_ms: u32,
    #[serde(default)]
    pub autostart_enabled: bool,
    #[serde(default)]
    pub start_hidden: bool,
    #[serde(default = "default_sidecar_idle_timeout")]
    pub sidecar_idle_timeout_secs: u64,
    #[serde(default)]
    pub remote_record_enabled: bool,
    #[serde(default = "default_remote_record_port")]
    pub remote_record_port: u16,
    #[serde(default)]
    pub length_routing_enabled: bool,
    #[serde(default = "default_length_routing_threshold")]
    pub length_routing_threshold_chars: usize,
    #[serde(default)]
    pub long_text_llm_model_id: Option<String>,
    #[serde(default = "default_asr_language")]
    pub asr_language: String,
    #[serde(default = "default_preferred_languages")]
    pub preferred_languages: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_detect_language: bool,
    #[serde(default)]
    pub single_hotkey_multi_intent_enabled: bool,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    /// Virtual keyboard layout override (`"auto"` | `"mac_ansi"` | `"mac_iso"` | `"mac_jis"` | `"win_ansi"` | `"win_iso"`).
    #[serde(default = "default_keyboard_layout_override")]
    pub keyboard_layout_override: String,
    #[serde(default)]
    pub custom_models: Vec<ModelDescriptor>,

    /// Privacy, screen context, learning & rewrite
    #[serde(default = "default_true")]
    pub privacy_redaction_enabled: bool,
    #[serde(default = "default_true")]
    pub screen_vocab_enabled: bool,
    #[serde(default = "default_true")]
    pub vision_ocr_fallback_enabled: bool,
    #[serde(default = "default_true")]
    pub learning_profiles_enabled: bool,
    #[serde(default = "default_true")]
    pub global_selection_rewrite_enabled: bool,
    #[serde(default)]
    pub auto_rewrite_on_selection: bool,

    /// Providers, keys, prompts, per-app rules, and local OpenAI API
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub api_keys: SecretKeyRing,
    #[serde(default)]
    pub prompts: Vec<PromptSkill>,
    #[serde(default)]
    pub active_prompt_id: Option<String>,
    #[serde(default)]
    pub per_app_rules: Vec<PerAppRule>,
    #[serde(default)]
    pub openai_api: OpenAiApiSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            workbench_mode: WorkbenchMode::Simple,
            theme: default_theme(),
            accent_skin: default_accent_skin(),
            capsule_effect: default_capsule_effect(),
            capsule_theme: default_capsule_theme(),
            capsule_anchor: default_capsule_anchor(),
            media_audio_policy: default_media_audio_policy(),
            quick_translate_target_lang: default_quick_translate_lang(),
            close_destroys_webview: true,
            main_window_width: None,
            main_window_height: None,
            active_asr_model_id: default_asr_model(),
            active_llm_model_id: default_llm_model(),
            polish_enabled: true,
            multi_model_compare_ids: Vec::new(),
            activation_mode: default_activation_mode(),
            dictate_shortcut: default_dictate_shortcut(),
            rewrite_shortcut: default_rewrite_shortcut(),
            assistant_shortcut: default_assistant_shortcut(),
            popup_edit_shortcut: default_popup_edit_shortcut(),
            paste_last_shortcut: default_paste_last_shortcut(),
            open_workbench_shortcut: default_open_workbench_shortcut(),
            mouse_shake_orb_enabled: true,
            mouse_shake_sensitivity: 1.0,
            ibeam_rapid_click_enabled: true,
            ibeam_rapid_click_count: 3,
            preferred_mic_device: None,
            clamshell_mic_device: None,
            airpods_mode_enabled: false,
            mute_media_while_recording: false,
            long_form_chunking_enabled: true,
            audio_auto_enhance_enabled: true,
            preroll_enabled: true,
            sound_feedback_enabled: true,
            sound_theme: default_sound_theme(),
            sound_volume: default_sound_volume(),
            recording_retention_days: default_retention_days(),
            history_limit: default_history_limit(),
            auto_stop_silence_ms: 0,
            paste_method: default_paste_method(),
            insert_blacklist_apps: Vec::new(),
            clipboard_restore_policy: default_clipboard_restore_policy(),
            hold_threshold_ms: default_hold_threshold_ms(),
            autostart_enabled: false,
            start_hidden: false,
            sidecar_idle_timeout_secs: default_sidecar_idle_timeout(),
            remote_record_enabled: false,
            remote_record_port: default_remote_record_port(),
            length_routing_enabled: false,
            length_routing_threshold_chars: default_length_routing_threshold(),
            long_text_llm_model_id: None,
            asr_language: default_asr_language(),
            preferred_languages: default_preferred_languages(),
            auto_detect_language: true,
            single_hotkey_multi_intent_enabled: false,
            ui_language: default_ui_language(),
            keyboard_layout_override: default_keyboard_layout_override(),
            custom_models: Vec::new(),
            privacy_redaction_enabled: true,
            screen_vocab_enabled: true,
            vision_ocr_fallback_enabled: true,
            learning_profiles_enabled: true,
            global_selection_rewrite_enabled: true,
            auto_rewrite_on_selection: false,
            providers: Vec::new(),
            api_keys: SecretKeyRing::default(),
            prompts: vec![PromptSkill {
                id: "default_polish".into(),
                name: "智能润色（忠实去口癖）".into(),
                description: "清除口语停顿与重复，补全标点，保持原意不发散。".into(),
                prompt:
                    "请忠实整理以下语音听写内容：去除口头禅和重复词，补全准确标点，保持原意不扩写。"
                        .into(),
                output_mode: "polish".into(),
                enabled: true,
                model_id: None,
            }],
            active_prompt_id: Some("default_polish".into()),
            per_app_rules: Vec::new(),
            openai_api: OpenAiApiSettings::default(),
        }
    }
}

impl AppSettings {
    pub fn load_or_default(path: &Path) -> CoreResult<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Atomic save using sibling temp file + rename.
    pub fn save_atomic(&self, path: &Path) -> CoreResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Returns a UI-safe summary copy with all raw API key values stripped.
    pub fn redacted_for_ui(&self) -> Self {
        let mut copy = self.clone();
        for entries in copy.api_keys.0.values_mut() {
            for e in entries.iter_mut() {
                if !e.key.is_empty() {
                    e.key = "***configured***".into();
                }
            }
        }
        if !copy.openai_api.access_key.is_empty() {
            copy.openai_api.access_key = "***configured***".into();
        }
        copy
    }
}

fn default_true() -> bool {
    true
}
fn default_theme() -> String {
    "light".into()
}
fn default_accent_skin() -> String {
    "cobalt".into()
}
fn default_asr_model() -> String {
    "sensevoice-small-q8".into()
}
fn default_llm_model() -> String {
    "sayit-polish-1.7b-q5".into()
}
fn default_activation_mode() -> String {
    "smart".into()
}
fn default_dictate_shortcut() -> String {
    "option+space".into()
}
fn default_rewrite_shortcut() -> String {
    "option+shift+space".into()
}
fn default_assistant_shortcut() -> String {
    "option+shift+a".into()
}
fn default_popup_edit_shortcut() -> String {
    "option+shift+e".into()
}
fn default_paste_last_shortcut() -> String {
    "control+shift+v".into()
}
fn default_open_workbench_shortcut() -> String {
    "option+command+v".into()
}
fn default_sensitivity() -> f32 {
    1.0
}
fn default_rapid_clicks() -> u8 {
    3
}
fn default_output_mode() -> String {
    "polish".into()
}
fn default_match_type() -> String {
    "text".into()
}
fn default_review_policy() -> String {
    "always".into()
}
fn default_api_host() -> String {
    "127.0.0.1".into()
}
fn default_api_port() -> u16 {
    33178
}
fn default_api_base() -> String {
    "/v1".into()
}
fn default_sound_theme() -> String {
    "crisp".into()
}
fn default_sound_volume() -> f32 {
    0.75
}
fn default_retention_days() -> u32 {
    30
}
fn default_history_limit() -> usize {
    25_000
}
fn default_paste_method() -> String {
    "clipboard".into()
}
fn default_clipboard_restore_policy() -> String {
    "restore".into()
}
fn default_hold_threshold_ms() -> u32 {
    300
}
fn default_sidecar_idle_timeout() -> u64 {
    300
}
fn default_remote_record_port() -> u16 {
    33179
}
fn default_length_routing_threshold() -> usize {
    80
}
fn default_asr_language() -> String {
    "auto".into()
}
fn default_preferred_languages() -> Vec<String> {
    vec!["zh".into(), "en".into()]
}
fn default_ui_language() -> String {
    "zh".into()
}
fn default_keyboard_layout_override() -> String {
    "auto".into()
}
fn default_capsule_effect() -> String {
    "aurora_ribbon".into()
}
fn default_capsule_theme() -> String {
    "light".into()
}
fn default_capsule_anchor() -> String {
    "cursor".into()
}
fn default_media_audio_policy() -> String {
    "off".into()
}
fn default_quick_translate_lang() -> String {
    "off".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_ui_redaction_never_expose_api_keys() {
        let mut s = AppSettings::default();
        s.api_keys.0.insert(
            "openai".into(),
            vec![KeyEntry {
                key: "sk-proj-NEVER_PRINT_THIS_SECRET_123456".into(),
                enabled: true,
                label: Some("main".into()),
            }],
        );
        s.openai_api.access_key = "votype-local-secret-token-value".into();

        let dbg = format!("{s:?}");
        assert!(!dbg.contains("NEVER_PRINT_THIS_SECRET"));

        let ui = s.redacted_for_ui();
        assert_eq!(ui.api_keys.active_key("openai"), Some("***configured***"));
        assert_eq!(ui.openai_api.access_key, "***configured***");
    }
}
