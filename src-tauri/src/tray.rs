use crate::language_detection::LanguageStatus;
use crate::managers::model::{canonical_language_code, ModelInfo, ModelManager};
use crate::settings;
use log::{error, info};
use std::sync::{Arc, Mutex};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Emitter, Manager, Theme};

pub struct ManagedTrayIconState(pub Mutex<TrayIconState>);

pub fn version_label() -> String {
    let version = env!("CARGO_PKG_VERSION");
    if cfg!(debug_assertions) {
        format!("Votype v{} (Dev)", version)
    } else {
        format!("Votype v{}", version)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrayIconState {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppTheme {
    Dark,
    Light,
    Colored, // Pink/colored theme for Linux
}

/// Gets the current app theme, with Linux defaulting to Colored theme
pub fn get_current_theme(app: &AppHandle) -> AppTheme {
    if cfg!(target_os = "linux") {
        // On Linux, always use the colored theme
        AppTheme::Colored
    } else {
        // On other platforms, map system theme to our app theme
        if let Some(main_window) = app.get_webview_window("main") {
            match main_window.theme().unwrap_or(Theme::Dark) {
                Theme::Light => AppTheme::Light,
                Theme::Dark => AppTheme::Dark,
                _ => AppTheme::Dark, // Default fallback
            }
        } else {
            AppTheme::Dark
        }
    }
}

/// Gets the appropriate icon path for the given theme and state.
///
/// `warning` overlays a badge on the idle icon while keyboard shortcuts are
/// blocked (macOS Secure Input); recording/transcribing states keep their
/// normal icons so in-flight activity stays recognizable.
pub fn get_icon_path(theme: AppTheme, state: TrayIconState, warning: bool) -> &'static str {
    if warning && state == TrayIconState::Idle {
        return match theme {
            AppTheme::Dark => "resources/tray_idle_warning.png",
            AppTheme::Light => "resources/tray_idle_warning_dark.png",
            // Linux never sets the warning flag (Secure Input is macOS-only),
            // but fall back to the normal icon just in case.
            AppTheme::Colored => "resources/votype.png",
        };
    }
    match (theme, state) {
        // Dark theme uses light icons
        (AppTheme::Dark, TrayIconState::Idle) => "resources/tray_idle.png",
        (AppTheme::Dark, TrayIconState::Recording) => "resources/tray_recording.png",
        (AppTheme::Dark, TrayIconState::Transcribing) => "resources/tray_transcribing.png",
        // Light theme uses dark icons
        (AppTheme::Light, TrayIconState::Idle) => "resources/tray_idle_dark.png",
        (AppTheme::Light, TrayIconState::Recording) => "resources/tray_recording_dark.png",
        (AppTheme::Light, TrayIconState::Transcribing) => "resources/tray_transcribing_dark.png",
        // Colored theme uses pink icons (for Linux)
        (AppTheme::Colored, TrayIconState::Idle) => "resources/votype.png",
        (AppTheme::Colored, TrayIconState::Recording) => "resources/recording.png",
        (AppTheme::Colored, TrayIconState::Transcribing) => "resources/transcribing.png",
    }
}

pub fn change_tray_icon(app: &AppHandle, icon: TrayIconState) {
    if let Ok(mut state) = app.state::<ManagedTrayIconState>().0.lock() {
        *state = icon.clone();
    }

    let tray = app.state::<TrayIcon>();
    let theme = get_current_theme(app);

    let warning = crate::secure_input::tray_warning_active(app)
        || crate::notices::tray_headline(app).is_some();
    let icon_path = get_icon_path(theme, icon.clone(), warning);

    let _ = tray.set_icon(Some(
        Image::from_path(
            app.path()
                .resolve(icon_path, tauri::path::BaseDirectory::Resource)
                .expect("failed to resolve"),
        )
        .expect("failed to set icon"),
    ));

    // Update menu based on state
    update_tray_menu(app, &icon);
}

/// Re-apply the icon and menu for the current managed state. Used when the
/// Secure Input warning toggles without any recording-state change.
pub fn refresh_tray_icon(app: &AppHandle) {
    if app.try_state::<TrayIcon>().is_none() {
        return; // tray not built yet
    }
    let state = app
        .state::<ManagedTrayIconState>()
        .0
        .lock()
        .map(|s| s.clone())
        .unwrap_or(TrayIconState::Idle);
    change_tray_icon(app, state);
}

fn notice_tray_title(lang_code: &str, code: crate::notices::NoticeCode) -> &'static str {
    use crate::notices::NoticeCode;
    let is_zh = lang_code
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .eq_ignore_ascii_case("zh");
    if is_zh {
        match code {
            NoticeCode::TranscriptionFailed => "转录失败",
            NoticeCode::PasteFailed => "粘贴失败",
            NoticeCode::NoMicrophone => "未找到麦克风",
            NoticeCode::MicrophoneSilent => "麦克风没有声音",
            NoticeCode::MicPermissionDenied => "麦克风权限被拒绝",
            NoticeCode::RecordingFailed => "录音失败",
            NoticeCode::ModelLoadFailed => "模型加载失败",
            NoticeCode::NoModelSelected => "未选择模型",
            NoticeCode::PostProcessFailed => "后处理失败（已使用原文）",
            NoticeCode::FileTranscriptionFailed => "文件转录失败",
            NoticeCode::FilePostProcessFailed => "文件后处理失败（已使用原文）",
        }
    } else {
        match code {
            NoticeCode::TranscriptionFailed => "Transcription failed",
            NoticeCode::PasteFailed => "Paste failed",
            NoticeCode::NoMicrophone => "No microphone found",
            NoticeCode::MicrophoneSilent => "Microphone is silent",
            NoticeCode::MicPermissionDenied => "Microphone permission denied",
            NoticeCode::RecordingFailed => "Recording failed",
            NoticeCode::ModelLoadFailed => "Model failed to load",
            NoticeCode::NoModelSelected => "No model selected",
            NoticeCode::PostProcessFailed => "Post-processing failed",
            NoticeCode::FileTranscriptionFailed => "File transcription failed",
            NoticeCode::FilePostProcessFailed => "File post-processing failed",
        }
    }
}

#[derive(Clone, Copy)]
enum TrayTextKey {
    Settings,
    CheckForUpdates,
    Quit,
    Cancel,
    SecureInputWarning,
    Language,
    MoreLanguages,
    AutoDetect,
    PasteLastDictation,
}

fn tray_text(lang_code: &str, key: TrayTextKey) -> &'static str {
    let lang = lang_code
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .to_lowercase();

    match (lang.as_str(), key) {
        // Chinese (Simplified)
        ("zh", TrayTextKey::Settings) => "设置...",
        ("zh", TrayTextKey::CheckForUpdates) => "检查更新...",
        ("zh", TrayTextKey::Quit) => "退出",
        ("zh", TrayTextKey::Cancel) => "取消",
        ("zh", TrayTextKey::SecureInputWarning) => "部分快捷键被 macOS 阻止",
        ("zh", TrayTextKey::Language) => "识别语言",
        ("zh", TrayTextKey::MoreLanguages) => "更多语言",
        ("zh", TrayTextKey::AutoDetect) => "自动检测",
        ("zh", TrayTextKey::PasteLastDictation) => "粘贴最近听写",

        // Japanese
        ("ja", TrayTextKey::Settings) => "設定...",
        ("ja", TrayTextKey::CheckForUpdates) => "アップデートを確認...",
        ("ja", TrayTextKey::Quit) => "終了",
        ("ja", TrayTextKey::Cancel) => "キャンセル",
        ("ja", TrayTextKey::Language) => "認識言語",
        ("ja", TrayTextKey::MoreLanguages) => "その他の言語",
        ("ja", TrayTextKey::AutoDetect) => "自動検出",

        // German
        ("de", TrayTextKey::Settings) => "Einstellungen...",
        ("de", TrayTextKey::CheckForUpdates) => "Nach Updates suchen...",
        ("de", TrayTextKey::Quit) => "Beenden",
        ("de", TrayTextKey::Cancel) => "Abbrechen",
        ("de", TrayTextKey::Language) => "Sprache",
        ("de", TrayTextKey::MoreLanguages) => "Weitere Sprachen",
        ("de", TrayTextKey::AutoDetect) => "Automatisch erkennen",

        // French
        ("fr", TrayTextKey::Settings) => "Paramètres...",
        ("fr", TrayTextKey::CheckForUpdates) => "Rechercher des mises à jour...",
        ("fr", TrayTextKey::Quit) => "Quitter",
        ("fr", TrayTextKey::Cancel) => "Annuler",
        ("fr", TrayTextKey::Language) => "Langue",
        ("fr", TrayTextKey::MoreLanguages) => "Plus de langues",
        ("fr", TrayTextKey::AutoDetect) => "Détection automatique",

        // Spanish
        ("es", TrayTextKey::Settings) => "Configuración...",
        ("es", TrayTextKey::CheckForUpdates) => "Buscar actualizaciones...",
        ("es", TrayTextKey::Quit) => "Salir",
        ("es", TrayTextKey::Cancel) => "Cancelar",
        ("es", TrayTextKey::Language) => "Idioma",
        ("es", TrayTextKey::MoreLanguages) => "Más idiomas",
        ("es", TrayTextKey::AutoDetect) => "Detección automática",

        // Vietnamese
        ("vi", TrayTextKey::Settings) => "Cài đặt...",
        ("vi", TrayTextKey::CheckForUpdates) => "Kiểm tra cập nhật...",
        ("vi", TrayTextKey::Quit) => "Thoát",
        ("vi", TrayTextKey::Cancel) => "Hủy",
        ("vi", TrayTextKey::Language) => "Ngôn ngữ",
        ("vi", TrayTextKey::MoreLanguages) => "Thêm ngôn ngữ",
        ("vi", TrayTextKey::AutoDetect) => "Tự động nhận diện",

        // English fallback
        (_, TrayTextKey::Settings) => "Settings...",
        (_, TrayTextKey::CheckForUpdates) => "Check for Updates...",
        (_, TrayTextKey::Quit) => "Quit",
        (_, TrayTextKey::Cancel) => "Cancel",
        (_, TrayTextKey::SecureInputWarning) => "Some shortcuts blocked by macOS",
        (_, TrayTextKey::Language) => "Language",
        (_, TrayTextKey::MoreLanguages) => "More Languages",
        (_, TrayTextKey::AutoDetect) => "Auto Detect",
        (_, TrayTextKey::PasteLastDictation) => "Paste Last Dictation",
    }
}

pub const TRAY_LANGUAGE_PREFIX: &str = "tray_lang:";

const PRIMARY_TRAY_LANGUAGES: &[(&str, &str)] = &[
    ("zh-Hans", "简体中文"),
    ("zh-Hant", "繁體中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
];

const EXTRA_TRAY_LANGUAGES: &[(&str, &str)] = &[
    ("ar", "العربية"),
    ("bg", "Български"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("el", "Ελληνικά"),
    ("fi", "Suomi"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hr", "Hrvatski"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ms", "Bahasa Melayu"),
    ("nl", "Nederlands"),
    ("no", "Norsk"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sk", "Slovenčina"),
    ("sv", "Svenska"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
];

struct TrayLanguageMenuPlan {
    active_code: String,
    auto_enabled: bool,
    main: Vec<(String, String)>,
    others: Vec<(String, String)>,
}

fn tray_language_label(code: &str) -> String {
    PRIMARY_TRAY_LANGUAGES
        .iter()
        .chain(EXTRA_TRAY_LANGUAGES.iter())
        .find(|(c, _)| *c == code)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| code.to_string())
}

fn resolve_tray_code(raw: &str) -> Vec<&'static str> {
    if raw == "zh-Hans" {
        return vec!["zh-Hans"];
    }
    if raw == "zh-Hant" {
        return vec!["zh-Hant"];
    }
    let canon = canonical_language_code(raw);
    if canon.eq_ignore_ascii_case("zh") {
        return vec!["zh-Hans", "zh-Hant"];
    }
    PRIMARY_TRAY_LANGUAGES
        .iter()
        .chain(EXTRA_TRAY_LANGUAGES.iter())
        .filter(|(c, _)| canonical_language_code(c).eq_ignore_ascii_case(canon))
        .map(|(c, _)| *c)
        .collect()
}

fn model_supports_tray_code(model: Option<&ModelInfo>, code: &str) -> bool {
    let Some(model) = model else {
        return true;
    };
    if model.supported_languages.is_empty() {
        return true;
    }
    let canon = canonical_language_code(code);
    model
        .supported_languages
        .iter()
        .any(|s| canonical_language_code(s).eq_ignore_ascii_case(canon))
}

fn plan_tray_language_menu(
    settings: &settings::AppSettings,
    model: Option<&ModelInfo>,
    detector_ready: bool,
) -> TrayLanguageMenuPlan {
    let model = if settings.online_asr_enabled {
        None
    } else {
        model
    };

    let (status_code, auto_enabled) =
        match crate::language_detection::status_for(settings, model, detector_ready) {
            LanguageStatus::Auto => ("auto".to_string(), true),
            LanguageStatus::Selected { language } => (language, true),
            LanguageStatus::DetectorMissing { fallback }
            | LanguageStatus::AutoUnavailable {
                language: fallback, ..
            } => (fallback, false),
        };

    let active_code = if status_code == "auto" {
        "auto".to_string()
    } else if matches!(settings.selected_language.as_str(), "zh-Hans" | "zh-Hant")
        && canonical_language_code(&status_code).eq_ignore_ascii_case("zh")
    {
        settings.selected_language.clone()
    } else {
        resolve_tray_code(&status_code)
            .into_iter()
            .next()
            .map(String::from)
            .unwrap_or(status_code)
    };

    let mut main_codes: Vec<String> = Vec::new();
    let push_if_supported = |code: &str, out: &mut Vec<String>| {
        if model_supports_tray_code(model, code) && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    };

    // Lead with the user's configured spoken languages, followed by primary languages
    // and the currently active language if outside the primary set.
    for spoken in &settings.spoken_languages {
        for mapped in resolve_tray_code(spoken) {
            push_if_supported(mapped, &mut main_codes);
        }
    }
    for (code, _) in PRIMARY_TRAY_LANGUAGES {
        push_if_supported(code, &mut main_codes);
    }
    if active_code != "auto" {
        push_if_supported(&active_code, &mut main_codes);
    }

    let mut others_codes: Vec<String> = Vec::new();
    for (code, _) in EXTRA_TRAY_LANGUAGES {
        if model_supports_tray_code(model, code) && !main_codes.iter().any(|c| c == code) {
            others_codes.push((*code).to_string());
        }
    }
    if let Some(m) = model {
        for raw in &m.supported_languages {
            let mapped = resolve_tray_code(raw);
            if mapped.is_empty() {
                if !main_codes.iter().any(|c| c == raw) && !others_codes.iter().any(|c| c == raw) {
                    others_codes.push(raw.clone());
                }
            } else {
                for code in mapped {
                    if !main_codes.iter().any(|c| c == code)
                        && !others_codes.iter().any(|c| c == code)
                    {
                        others_codes.push(code.to_string());
                    }
                }
            }
        }
    }

    TrayLanguageMenuPlan {
        active_code,
        auto_enabled,
        main: main_codes
            .into_iter()
            .map(|c| {
                let label = tray_language_label(&c);
                (c, label)
            })
            .collect(),
        others: others_codes
            .into_iter()
            .map(|c| {
                let label = tray_language_label(&c);
                (c, label)
            })
            .collect(),
    }
}

fn build_language_submenu(
    app: &AppHandle,
    settings: &settings::AppSettings,
) -> tauri::Result<Submenu<tauri::Wry>> {
    let app_language = &settings.app_language;
    let (model, detector_ready) = if let Some(mm) = app.try_state::<Arc<ModelManager>>() {
        (
            mm.get_model_info(&settings.selected_model),
            mm.language_detector_path().is_some(),
        )
    } else {
        (None, false)
    };
    let plan = plan_tray_language_menu(settings, model.as_ref(), detector_ready);

    let active_label = if plan.active_code == "auto" {
        tray_text(app_language, TrayTextKey::AutoDetect).to_string()
    } else {
        tray_language_label(&plan.active_code)
    };
    let submenu = Submenu::with_id(
        app,
        "language_submenu",
        format!(
            "{} ({})",
            tray_text(app_language, TrayTextKey::Language),
            active_label
        ),
        true,
    )?;

    let auto_item = CheckMenuItem::with_id(
        app,
        format!("{TRAY_LANGUAGE_PREFIX}auto"),
        tray_text(app_language, TrayTextKey::AutoDetect),
        plan.auto_enabled,
        plan.active_code == "auto",
        None::<&str>,
    )?;
    submenu.append(&auto_item)?;

    if !plan.main.is_empty() {
        submenu.append(&PredefinedMenuItem::separator(app)?)?;
        for (code, label) in &plan.main {
            let item = CheckMenuItem::with_id(
                app,
                format!("{TRAY_LANGUAGE_PREFIX}{code}"),
                label,
                true,
                plan.active_code == *code,
                None::<&str>,
            )?;
            submenu.append(&item)?;
        }
    }

    if !plan.others.is_empty() {
        submenu.append(&PredefinedMenuItem::separator(app)?)?;
        let more_submenu = Submenu::with_id(
            app,
            "language_more_submenu",
            tray_text(app_language, TrayTextKey::MoreLanguages),
            true,
        )?;
        for (code, label) in &plan.others {
            let item = CheckMenuItem::with_id(
                app,
                format!("{TRAY_LANGUAGE_PREFIX}{code}"),
                label,
                true,
                plan.active_code == *code,
                None::<&str>,
            )?;
            more_submenu.append(&item)?;
        }
        submenu.append(&more_submenu)?;
    }

    Ok(submenu)
}

/// Applies a language selection from the tray menu and notifies the frontend.
pub fn select_language_from_tray(app: &AppHandle, code: &str) {
    let mut current = settings::get_settings(app);
    if current.selected_language == code {
        return;
    }
    current.selected_language = code.to_string();
    settings::write_settings(app, current);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "selected_language",
            "value": code
        }),
    );
    refresh_tray_icon(app);
}

pub fn update_tray_menu(app: &AppHandle, state: &TrayIconState) {
    let settings = settings::get_settings(app); // Added this line

    if let Ok(mut managed_state) = app.state::<ManagedTrayIconState>().0.lock() {
        *managed_state = state.clone();
    }

    // Platform-specific accelerators
    #[cfg(target_os = "macos")]
    let (settings_accelerator, quit_accelerator) = (Some("Cmd+,"), Some("Cmd+Q"));
    #[cfg(not(target_os = "macos"))]
    let (settings_accelerator, quit_accelerator) = (Some("Ctrl+,"), Some("Ctrl+Q"));

    // Create common menu items
    let version_label = format!("Votype v{}", env!("CARGO_PKG_VERSION"));
    let version_i = MenuItem::with_id(app, "version", &version_label, false, None::<&str>)
        .expect("failed to create version item");
    let settings_label = tray_text(&settings.app_language, TrayTextKey::Settings);
    let settings_i = MenuItem::with_id(app, "settings", settings_label, true, settings_accelerator)
        .expect("failed to create settings item");
    let check_updates_i = MenuItem::with_id(
        app,
        "check_updates",
        tray_text(&settings.app_language, TrayTextKey::CheckForUpdates),
        settings.update_checks_enabled,
        None::<&str>,
    )
    .expect("failed to create check updates item");
    let quit_i = MenuItem::with_id(
        app,
        "quit",
        tray_text(&settings.app_language, TrayTextKey::Quit),
        true,
        quit_accelerator,
    )
    .expect("failed to create quit item");
    let separator = || PredefinedMenuItem::separator(app).expect("failed to create separator");

    let menu = match state {
        TrayIconState::Recording | TrayIconState::Transcribing => {
            let cancel_i = MenuItem::with_id(
                app,
                "cancel",
                tray_text(&settings.app_language, TrayTextKey::Cancel),
                true,
                None::<&str>,
            )
            .expect("failed to create cancel item");
            Menu::with_items(
                app,
                &[
                    &version_i,
                    &separator(),
                    &cancel_i,
                    &separator(),
                    &settings_i,
                    &check_updates_i,
                    &separator(),
                    &quit_i,
                ],
            )
            .expect("failed to create menu")
        }
        TrayIconState::Idle => {
            let paste_last_i = MenuItem::with_id(
                app,
                "paste_last_dictation",
                tray_text(&settings.app_language, TrayTextKey::PasteLastDictation),
                true,
                None::<&str>,
            )
            .expect("failed to create paste_last_dictation item");
            let menu = Menu::with_items(
                app,
                &[
                    &version_i,
                    &separator(),
                    &paste_last_i,
                    &settings_i,
                    &check_updates_i,
                    &separator(),
                    &quit_i,
                ],
            )
            .expect("failed to create menu");
            if let Ok(lang_submenu) = build_language_submenu(app, &settings) {
                let _ = menu.insert(&lang_submenu, 3);
                let _ = menu.insert(&separator(), 4);
            }
            menu
        }
    };

    // Secure Input / active background notice entries: clicking opens the
    // settings window where the banner / footer panel explains the situation.
    let mut tooltip = version_label;
    let mut insert_idx = 2usize;
    if let Some(headline_notice) = crate::notices::tray_headline(app) {
        let label = notice_tray_title(&settings.app_language, headline_notice.code);
        let prefix = match headline_notice.level {
            crate::notices::NoticeLevel::Error => "⚠ ",
            crate::notices::NoticeLevel::Warning => "● ",
        };
        let text = format!("{prefix}{label}");
        let notice_i = MenuItem::with_id(app, "notice_headline", &text, true, None::<&str>)
            .expect("failed to create notice headline item");
        let _ = menu.insert(&notice_i, insert_idx);
        insert_idx += 1;
        let _ = menu.insert(&separator(), insert_idx);
        insert_idx += 1;
        tooltip = format!("{} — {}", tooltip, label);
    }
    if crate::secure_input::tray_warning_active(app) {
        let warning_i = MenuItem::with_id(
            app,
            "secure_input_warning",
            tray_text(&settings.app_language, TrayTextKey::SecureInputWarning),
            true,
            None::<&str>,
        )
        .expect("failed to create secure input warning item");
        let _ = menu.insert(&warning_i, insert_idx);
        let _ = menu.insert(&separator(), insert_idx + 1);
        tooltip = format!("{} — {}", tooltip, warning_i.text().unwrap_or_default());
    }

    let tray = app.state::<TrayIcon>();
    let _ = tray.set_menu(Some(menu));
    let _ = tray.set_icon_as_template(true);
    let _ = tray.set_tooltip(Some(tooltip));
}

pub fn set_tray_visibility(app: &AppHandle, visible: bool) {
    let tray = app.state::<TrayIcon>();
    if let Err(e) = tray.set_visible(visible) {
        error!("Failed to set tray visibility: {}", e);
    } else {
        info!("Tray visibility set to: {}", visible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::model::EngineType;

    fn test_model(langs: &[&str], detects: bool) -> ModelInfo {
        ModelInfo {
            id: "test".to_string(),
            name: "Test".to_string(),
            description: String::new(),
            filename: "test.gguf".to_string(),
            url: None,
            size_mb: 0,
            is_downloaded: true,
            is_downloading: false,
            partial_size: 0,
            is_directory: false,
            engine_type: EngineType::TranscribeCpp,
            accuracy_score: 0.0,
            speed_score: 0.0,
            tags: None,
            is_default: false,
            sha256: None,
            supports_streaming: false,
            supported_languages: langs.iter().map(|s| (*s).to_string()).collect(),
            supports_language_detection: detects,
            supports_translation: false,
        }
    }

    fn test_settings(selected: &str, spoken: &[&str]) -> settings::AppSettings {
        let mut s = settings::get_default_settings();
        s.selected_language = selected.to_string();
        s.spoken_languages = spoken.iter().map(|c| (*c).to_string()).collect();
        s
    }

    #[test]
    fn language_menu_leads_with_spoken_languages() {
        let s = test_settings("auto", &["it", "en"]);
        let m = test_model(&["en", "fr", "it", "de"], true);
        let plan = plan_tray_language_menu(&s, Some(&m), true);
        assert_eq!(plan.active_code, "auto");
        assert!(plan.auto_enabled);
        let main_codes: Vec<&str> = plan.main.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(main_codes[0], "it");
        assert_eq!(main_codes[1], "en");
        assert!(main_codes.contains(&"fr"));
        assert!(main_codes.contains(&"de"));
    }

    #[test]
    fn language_menu_checks_fallback_and_disables_auto_when_detector_missing() {
        let s = test_settings("auto", &["fr", "en"]);
        let m = test_model(&["en", "fr", "de"], false);
        let plan = plan_tray_language_menu(&s, Some(&m), false);
        assert_eq!(plan.active_code, "fr");
        assert!(!plan.auto_enabled);
    }

    #[test]
    fn language_menu_preserves_chinese_script_selection() {
        let s = test_settings("zh-Hant", &["zh", "en"]);
        let m = test_model(&["zh", "en"], true);
        let plan = plan_tray_language_menu(&s, Some(&m), true);
        assert_eq!(plan.active_code, "zh-Hant");
        assert!(plan.auto_enabled);
    }
}
