use crate::gateway::LocalGatewayController;
use crate::gestures_mac::GestureRuntimeConfig;
use crate::hotkey::ShortcutStatus;
use crate::lifecycle::MainWindowLifecycle;
use crate::pipeline::DictationController;
use crate::popup_rewrite::PopupEditPayload;
use crate::remote_record::RemoteRecordController;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRecovery {
    pub id: u64,
    pub origin_pid: i32,
    pub origin_app: String,
    pub current_front_app: Option<String>,
    pub reason: String,
    pub text: String,
    pub raw_text: String,
    pub history_id: Option<i64>,
    pub created_at: i64,
}
use tauri::menu::CheckMenuItem;
use votype_core::db::Database;
use votype_core::paths::AppPaths;
use votype_core::registry::ModelRegistry;
use votype_core::rewrite::ReviewSession;
use votype_core::settings::AppSettings;

pub struct TrayMenuControls {
    pub polish: CheckMenuItem<tauri::Wry>,
    pub qt_off: CheckMenuItem<tauri::Wry>,
    pub qt_en: CheckMenuItem<tauri::Wry>,
    pub qt_ja: CheckMenuItem<tauri::Wry>,
    pub qt_ko: CheckMenuItem<tauri::Wry>,
    pub qt_zh: CheckMenuItem<tauri::Wry>,
}

pub struct DesktopAppState {
    pub paths: AppPaths,
    pub db: Database,
    pub settings: RwLock<AppSettings>,
    pub registry: RwLock<ModelRegistry>,
    pub lifecycle: Arc<MainWindowLifecycle>,
    pub review_session: Mutex<Option<ReviewSession>>,
    pub popup_edit: Mutex<Option<PopupEditPayload>>,
    pub pending_recovery: Mutex<Option<PendingRecovery>>,
    /// One-shot "force local models for the next dictation only" toggle (never mutates settings).
    pub force_local_once: AtomicBool,
    /// Latched for the duration of the active dictation session once `force_local_once` is consumed.
    pub active_session_force_local: AtomicBool,
    pub last_assistant_answer: Mutex<Option<(i32, String)>>,
    /// Most recently focused external regular desktop app `(pid, name)` for 1-click quick insert.
    pub last_external_app: Mutex<Option<(i32, String)>>,
    pub shortcut_status: RwLock<ShortcutStatus>,
    pub gesture_config: Arc<RwLock<GestureRuntimeConfig>>,
    pub tray_controls: Mutex<Option<TrayMenuControls>>,
    pub gateway: LocalGatewayController,
    pub remote_record: RemoteRecordController,
    pub dictation: DictationController,
}

impl DesktopAppState {
    pub fn init(paths: AppPaths, headless_overlay: bool) -> anyhow::Result<Self> {
        paths.ensure_next_dirs()?;
        let _ = paths.adopt_prerelease_next_if_needed();
        let db = Database::open(&paths.db_path())?;
        let settings = AppSettings::load_or_default(&paths.settings_path())?;
        let lifecycle = Arc::new(MainWindowLifecycle::new(settings.close_destroys_webview));
        let mut registry = ModelRegistry::builtin();
        registry.merge_custom_models(&settings.custom_models);
        register_provider_models(&mut registry, &settings);

        let initial_shortcut = ShortcutStatus {
            dictate_shortcut: settings.dictate_shortcut.clone(),
            rewrite_shortcut: settings.rewrite_shortcut.clone(),
            popup_edit_shortcut: settings.popup_edit_shortcut.clone(),
            assistant_shortcut: settings.assistant_shortcut.clone(),
            paste_last_shortcut: settings.paste_last_shortcut.clone(),
            open_workbench_shortcut: settings.open_workbench_shortcut.clone(),
            activation_mode: settings.activation_mode.clone(),
            ..Default::default()
        };

        let gesture_config = Arc::new(RwLock::new(GestureRuntimeConfig {
            mouse_shake_enabled: settings.mouse_shake_orb_enabled,
            mouse_shake_sensitivity: settings.mouse_shake_sensitivity,
            ibeam_rapid_click_enabled: settings.ibeam_rapid_click_enabled,
            ibeam_rapid_click_count: settings.ibeam_rapid_click_count,
            native_shortcuts: Default::default(),
            recording_shortcut: false,
        }));

        let idle_timeout = settings.sidecar_idle_timeout_secs.max(30);

        let dictation = DictationController::new_with_idle_timeout(headless_overlay, idle_timeout);
        dictation.sync_capsule_appearance(
            &settings.capsule_effect,
            &settings.capsule_theme,
            &settings.capsule_anchor,
        );

        Ok(Self {
            paths,
            db,
            settings: RwLock::new(settings),
            registry: RwLock::new(registry),
            lifecycle,
            review_session: Mutex::new(None),
            popup_edit: Mutex::new(None),
            pending_recovery: Mutex::new(None),
            force_local_once: AtomicBool::new(false),
            active_session_force_local: AtomicBool::new(false),
            last_assistant_answer: Mutex::new(None),
            last_external_app: Mutex::new(None),
            shortcut_status: RwLock::new(initial_shortcut),
            gesture_config,
            tray_controls: Mutex::new(None),
            gateway: LocalGatewayController::default(),
            remote_record: RemoteRecordController::default(),
            dictation,
        })
    }

    pub fn remember_external_app(&self, pid: i32, app_name: String) {
        let self_pid = std::process::id() as i32;
        let trimmed = app_name.trim();
        if pid <= 0 || pid == self_pid || trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.last_external_app.lock() {
            *guard = Some((pid, trimmed.to_string()));
        }
    }

    pub fn is_session_forcing_local(&self) -> bool {
        self.active_session_force_local.load(Ordering::SeqCst)
            || self.force_local_once.load(Ordering::SeqCst)
    }

    /// Synchronizes tray CheckMenuItem checkmarks with current settings.
    pub fn sync_tray_menu_state(&self, settings: &AppSettings) {
        if let Ok(guard) = self.tray_controls.lock() {
            if let Some(ref c) = *guard {
                let _ = c.polish.set_checked(settings.polish_enabled);
                let lang = settings
                    .quick_translate_target_lang
                    .trim()
                    .to_ascii_lowercase();
                let _ = c.qt_off.set_checked(lang.is_empty() || lang == "off");
                let _ = c.qt_en.set_checked(lang == "en");
                let _ = c.qt_ja.set_checked(lang == "ja");
                let _ = c.qt_ko.set_checked(lang == "ko");
                let _ = c.qt_zh.set_checked(lang == "zh");
            }
        }
    }

    /// Atomically mutates settings, persists to disk, optionally refreshes the unified model
    /// registry, and returns a redacted snapshot for UI consumption.
    pub fn mutate_settings(
        &self,
        refresh_registry: bool,
        mutate: impl FnOnce(&mut AppSettings),
    ) -> Result<AppSettings, String> {
        let mut guard = self.settings.write().map_err(|e| e.to_string())?;
        mutate(&mut guard);
        guard
            .save_atomic(&self.paths.settings_path())
            .map_err(|e| e.to_string())?;
        let redacted = guard.redacted_for_ui();
        drop(guard);
        if refresh_registry {
            self.refresh_registry();
        }
        Ok(redacted)
    }

    /// Rebuilds the unified model registry whenever providers, custom models, or API keys change.
    pub fn refresh_registry(&self) {
        if let (Ok(settings), Ok(mut reg)) = (self.settings.read(), self.registry.write()) {
            let mut next = ModelRegistry::builtin();
            next.merge_custom_models(&settings.custom_models);
            register_provider_models(&mut next, &settings);
            *reg = next;
        }
    }
}

pub fn register_provider_models(registry: &mut ModelRegistry, settings: &AppSettings) {
    for prov in &settings.providers {
        if prov.id == "local_llm" || prov.id == "apple_intelligence" {
            continue;
        }
        registry.register_online_model(
            format!("{}::default", prov.id),
            format!("{}（在线模型）", prov.label),
            prov.id.clone(),
            votype_core::registry::ModelRole::Llm,
            false,
        );
        if prov.api_format == votype_core::settings::ApiFormat::OpenAi {
            registry.register_online_model(
                format!("{}::whisper-1", prov.id),
                format!("{}（在线语音 ASR）", prov.label),
                prov.id.clone(),
                votype_core::registry::ModelRole::Asr,
                false,
            );
        }
    }
}
