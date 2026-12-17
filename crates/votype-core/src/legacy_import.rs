//! Read-only, idempotent importer from legacy `~/Library/Application Support/com.votype.app`
//! into `~/Library/Application Support/com.votype.app`.
//!
//! Safety invariants:
//! 1. Opens legacy `history.db` strictly with SQLite URI `file:<path>?mode=ro&immutable=1`
//!    so ZERO writes, ZERO WAL/SHM sidecar files, and ZERO mtime mutations ever happen to legacy data.
//! 2. Completely idempotent across repeated invocations (unique legacy keys + ON CONFLICT DO NOTHING/UPDATE).
//! 3. NEVER prints, logs, or includes raw API keys in reports or errors.
//! 4. Resolves legacy `models/`, `recordings/`, and `skills/` zero-copy without duplicating disk usage.

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::paths::{AppPaths, AssetOrigin};
use crate::settings::{
    ApiFormat, AppSettings, KeyEntry, PerAppRule, PromptSkill, ProviderConfig, TitleRule,
};
use chrono::Utc;
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAssetSummary {
    pub models_count: usize,
    pub models_total_bytes: u64,
    pub recordings_count: usize,
    pub skills_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyImportReport {
    pub source_dir: String,
    pub target_dir: String,
    pub history_inserted: usize,
    pub history_total_after: i64,
    pub hotwords_inserted: usize,
    pub hotwords_total_after: i64,
    pub corrections_inserted: usize,
    pub corrections_total_after: i64,
    pub daily_vocab_inserted: usize,
    pub daily_vocab_total_after: i64,
    pub learning_samples_inserted: usize,
    pub learning_rules_inserted: usize,
    pub preference_profiles_inserted: usize,
    pub user_profile_imported: bool,
    pub providers_imported: usize,
    pub api_key_providers_imported: usize,
    pub prompts_imported: usize,
    pub app_rules_imported: usize,
    pub shared_assets: SharedAssetSummary,
}

/// Opens a legacy SQLite database strictly in read-only immutable mode (`?mode=ro&immutable=1`).
pub fn open_legacy_sqlite_immutable(path: &Path) -> CoreResult<Connection> {
    if !path.is_file() {
        return Err(CoreError::NotFound(format!(
            "legacy sqlite not found: {}",
            path.display()
        )));
    }
    let encoded = percent_encode_sqlite_uri_path(&path.to_string_lossy());
    let uri = format!("file:{encoded}?mode=ro&immutable=1");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Ok(Connection::open_with_flags(uri, flags)?)
}

fn percent_encode_sqlite_uri_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for b in raw.bytes() {
        match b {
            b'?' => out.push_str("%3F"),
            b'#' => out.push_str("%23"),
            b'%' => out.push_str("%25"),
            b' ' => out.push_str("%20"),
            _ => out.push(b as char),
        }
    }
    out
}

/// Executes a complete, idempotent, read-only import from `paths.legacy_data_dir` into `paths.data_dir`.
pub fn import_from_legacy(
    paths: &AppPaths,
    db: &Database,
    settings: &mut AppSettings,
) -> CoreResult<LegacyImportReport> {
    let legacy_dir = paths.legacy_data_dir.as_ref().ok_or_else(|| {
        CoreError::NotFound("legacy com.votype.app directory not configured or absent".into())
    })?;
    if !legacy_dir.is_dir() {
        return Err(CoreError::NotFound(format!(
            "legacy directory missing: {}",
            legacy_dir.display()
        )));
    }
    paths.ensure_next_dirs()?;

    let mut report = LegacyImportReport {
        source_dir: legacy_dir.display().to_string(),
        target_dir: paths.data_dir.display().to_string(),
        ..Default::default()
    };

    if let Some(history_db_path) = paths.legacy_history_db() {
        let legacy_conn = open_legacy_sqlite_immutable(&history_db_path)?;
        import_sqlite_tables(&legacy_conn, db, &mut report)?;
    }

    if let Some(settings_path) = paths.legacy_settings_store() {
        import_legacy_settings_json(&settings_path, settings, &mut report)?;
        settings.save_atomic(&paths.settings_path())?;
    }

    report.history_total_after = db.count_history()?;
    report.hotwords_total_after = db.count_hotwords()?;
    report.corrections_total_after = db.count_corrections()?;
    report.daily_vocab_total_after = db.count_daily_vocabulary()?;

    // Zero-copy shared asset discovery (`models/`, `recordings/`, `skills/`)
    let shared_models = paths.list_shared_assets("models");
    let shared_recordings = paths.list_shared_assets("recordings");
    let shared_skills = paths.list_shared_assets("skills");

    report.shared_assets = SharedAssetSummary {
        models_count: shared_models
            .iter()
            .filter(|a| a.origin == AssetOrigin::LegacyShared)
            .count(),
        models_total_bytes: shared_models
            .iter()
            .filter(|a| a.origin == AssetOrigin::LegacyShared)
            .map(|a| a.size_bytes)
            .sum(),
        recordings_count: shared_recordings
            .iter()
            .filter(|a| a.origin == AssetOrigin::LegacyShared)
            .count(),
        skills_count: shared_skills
            .iter()
            .filter(|a| a.origin == AssetOrigin::LegacyShared)
            .count(),
    };

    // Record audit entry (contains ONLY counts, never secrets)
    let now = Utc::now().timestamp();
    db.with_conn(|c| {
        c.execute(
            "INSERT INTO legacy_import_runs (
                source_path, imported_at, history_imported, hotwords_imported,
                corrections_imported, daily_vocab_imported, learning_imported, settings_imported
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                report.source_dir,
                now,
                report.history_inserted as i64,
                report.hotwords_inserted as i64,
                report.corrections_inserted as i64,
                report.daily_vocab_inserted as i64,
                (report.learning_samples_inserted
                    + report.learning_rules_inserted
                    + report.preference_profiles_inserted) as i64,
                (report.providers_imported + report.prompts_imported + report.app_rules_imported)
                    as i64,
            ],
        )?;
        Ok(())
    })?;

    Ok(report)
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![name],
        |_| Ok(()),
    )
    .is_ok()
}

fn import_sqlite_tables(
    legacy: &Connection,
    target: &Database,
    report: &mut LegacyImportReport,
) -> CoreResult<()> {
    target.with_conn_mut(|dst| {
        let tx = dst.transaction()?;

        // 1. transcription_history
        if table_exists(legacy, "transcription_history") {
            let mut src = legacy.prepare(
                "SELECT id, file_name, timestamp, saved, title, transcription_text,
                        post_processed_text, post_process_prompt_id, post_process_model,
                        asr_model, language, duration_ms, transcription_ms, app_name,
                        window_title, COALESCE(status, 'completed'), COALESCE(deleted, 0)
                 FROM transcription_history",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO transcription_history (
                    legacy_id, file_name, timestamp, saved, title, transcription_text,
                    post_processed_text, post_process_prompt_id, post_process_model,
                    asr_model, language, duration_ms, transcription_ms, app_name,
                    window_title, status, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, i64>(2).unwrap_or(0),
                    r.get::<_, i64>(3).unwrap_or(0),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, Option<String>>(6).unwrap_or(None),
                    r.get::<_, Option<String>>(7).unwrap_or(None),
                    r.get::<_, Option<String>>(8).unwrap_or(None),
                    r.get::<_, Option<String>>(9).unwrap_or(None),
                    r.get::<_, Option<String>>(10).unwrap_or(None),
                    r.get::<_, Option<i64>>(11).unwrap_or(None),
                    r.get::<_, Option<i64>>(12).unwrap_or(None),
                    r.get::<_, Option<String>>(13).unwrap_or(None),
                    r.get::<_, Option<String>>(14).unwrap_or(None),
                    r.get::<_, String>(15).unwrap_or_else(|_| "completed".into()),
                    r.get::<_, i64>(16).unwrap_or(0),
                ])?;
                report.history_inserted += changed;
            }
        }

        // 2. hotwords
        if table_exists(legacy, "hotwords") {
            let mut src = legacy.prepare(
                "SELECT target, originals, category, confidence, use_count, status, source, force_replace, created_at
                 FROM hotwords",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO hotwords (
                    target, originals_json, category, confidence, use_count, status, source, force_replace, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1).unwrap_or_else(|_| "[]".into()),
                    r.get::<_, String>(2).unwrap_or_else(|_| "term".into()),
                    r.get::<_, f64>(3).unwrap_or(0.5),
                    r.get::<_, i64>(4).unwrap_or(0),
                    r.get::<_, String>(5).unwrap_or_else(|_| "active".into()),
                    r.get::<_, String>(6).unwrap_or_else(|_| "manual".into()),
                    r.get::<_, i64>(7).unwrap_or(0),
                    r.get::<_, i64>(8).unwrap_or(0),
                ])?;
                report.hotwords_inserted += changed;
            }
        }

        // 3. vocabulary_corrections
        if table_exists(legacy, "vocabulary_corrections") {
            let mut src = legacy.prepare(
                "SELECT original_text, corrected_text, COALESCE(correction_count, 1),
                        COALESCE(is_global, 1), target_apps, first_seen_at, last_seen_at
                 FROM vocabulary_corrections",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO vocabulary_corrections (
                    original_text, corrected_text, correction_count, is_global, target_apps, first_seen_at, last_seen_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2).unwrap_or(1),
                    r.get::<_, i64>(3).unwrap_or(1),
                    r.get::<_, Option<String>>(4).unwrap_or(None),
                    r.get::<_, i64>(5).unwrap_or(0),
                    r.get::<_, i64>(6).unwrap_or(0),
                ])?;
                report.corrections_inserted += changed;
            }
        }

        // 4. daily_vocabulary
        if table_exists(legacy, "daily_vocabulary") {
            let mut src = legacy.prepare(
                "SELECT date, word, context_type, COALESCE(frequency, 1), COALESCE(source, 'ai_extracted'), created_at, updated_at
                 FROM daily_vocabulary",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO daily_vocabulary (
                    date, word, context_type, frequency, source, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2).unwrap_or(None),
                    r.get::<_, i64>(3).unwrap_or(1),
                    r.get::<_, String>(4).unwrap_or_else(|_| "ai_extracted".into()),
                    r.get::<_, i64>(5).unwrap_or(0),
                    r.get::<_, i64>(6).unwrap_or(0),
                ])?;
                report.daily_vocab_inserted += changed;
            }
        }

        // 5. user_profile (single row id = 1)
        if table_exists(legacy, "user_profile") {
            let mut src = legacy.prepare(
                "SELECT communication_style, tone_preference, style_prompt, app_usage_stats, updated_at
                 FROM user_profile WHERE id = 1",
            )?;
            let mut rows = src.query([])?;
            if let Some(r) = rows.next()? {
                tx.execute(
                    "INSERT INTO user_profile (id, communication_style, tone_preference, style_prompt, app_usage_stats, updated_at)
                     VALUES (1, ?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                       communication_style = excluded.communication_style,
                       tone_preference = excluded.tone_preference,
                       style_prompt = excluded.style_prompt,
                       app_usage_stats = excluded.app_usage_stats,
                       updated_at = excluded.updated_at",
                    params![
                        r.get::<_, Option<String>>(0).unwrap_or(None),
                        r.get::<_, Option<String>>(1).unwrap_or(None),
                        r.get::<_, Option<String>>(2).unwrap_or(None),
                        r.get::<_, Option<String>>(3).unwrap_or(None),
                        r.get::<_, i64>(4).unwrap_or(0),
                    ],
                )?;
                report.user_profile_imported = true;
            }
        }

        // 6. learning_samples / learning_rules / preference_profiles
        if table_exists(legacy, "learning_samples") {
            let mut src = legacy.prepare(
                "SELECT id, history_id, app_name, raw_text, edited_text, diff_ops_json, sample_kind, processed, created_at
                 FROM learning_samples",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO learning_samples (
                    legacy_id, history_id, app_name, raw_text, edited_text, diff_ops_json, sample_kind, processed, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1).unwrap_or(None),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_else(|_| "[]".into()),
                    r.get::<_, String>(6).unwrap_or_else(|_| "post_insert".into()),
                    r.get::<_, i64>(7).unwrap_or(0),
                    r.get::<_, i64>(8).unwrap_or(0),
                ])?;
                report.learning_samples_inserted += changed;
            }
        }

        if table_exists(legacy, "learning_rules") {
            let mut src = legacy.prepare(
                "SELECT app_scope, wrong_form, right_form, category, confidence, positive_count, negative_count, status, created_at, updated_at
                 FROM learning_rules",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO learning_rules (
                    app_scope, wrong_form, right_form, category, confidence, positive_count, negative_count, status, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3).unwrap_or_else(|_| "correction".into()),
                    r.get::<_, f64>(4).unwrap_or(0.6),
                    r.get::<_, i64>(5).unwrap_or(0),
                    r.get::<_, i64>(6).unwrap_or(0),
                    r.get::<_, String>(7).unwrap_or_else(|_| "active".into()),
                    r.get::<_, i64>(8).unwrap_or(0),
                    r.get::<_, i64>(9).unwrap_or(0),
                ])?;
                report.learning_rules_inserted += changed;
            }
        }

        if table_exists(legacy, "preference_profiles") {
            let mut src = legacy.prepare(
                "SELECT app_scope, summary_text, status, sample_count, positive_count, negative_count, last_summarized_at, confirmed_at, updated_at
                 FROM preference_profiles",
            )?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO preference_profiles (
                    app_scope, summary_text, status, sample_count, positive_count, negative_count, last_summarized_at, confirmed_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            let mut rows = src.query([])?;
            while let Some(r) = rows.next()? {
                let changed = ins.execute(params![
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2).unwrap_or_else(|_| "draft".into()),
                    r.get::<_, i64>(3).unwrap_or(0),
                    r.get::<_, i64>(4).unwrap_or(0),
                    r.get::<_, i64>(5).unwrap_or(0),
                    r.get::<_, Option<i64>>(6).unwrap_or(None),
                    r.get::<_, Option<i64>>(7).unwrap_or(None),
                    r.get::<_, i64>(8).unwrap_or(0),
                ])?;
                report.preference_profiles_inserted += changed;
            }
        }

        tx.commit()?;
        Ok(())
    })
}

fn import_legacy_settings_json(
    settings_path: &Path,
    dst: &mut AppSettings,
    report: &mut LegacyImportReport,
) -> CoreResult<()> {
    let raw = std::fs::read_to_string(settings_path)?;
    let root: Value = serde_json::from_str(&raw)?;
    let s = root.get("settings").unwrap_or(&root);

    // 1. Providers (idempotent upsert by id)
    if let Some(providers) = s.get("post_process_providers").and_then(Value::as_array) {
        for p in providers {
            let Some(id) = p.get("id").and_then(Value::as_str) else {
                continue;
            };
            let label = p.get("label").and_then(Value::as_str).unwrap_or(id);
            let base_url = p.get("base_url").and_then(Value::as_str).unwrap_or("");
            let api_format = match p.get("api_format").and_then(Value::as_str) {
                Some("anthropic") => ApiFormat::Anthropic,
                Some("acp") => ApiFormat::Acp,
                _ => ApiFormat::OpenAi,
            };
            let custom_headers = p
                .get("custom_headers")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default();

            let cfg = ProviderConfig {
                id: id.to_string(),
                label: label.to_string(),
                base_url: base_url.to_string(),
                api_format,
                models_endpoint: p
                    .get("models_endpoint")
                    .and_then(Value::as_str)
                    .map(String::from),
                supports_structured_output: p
                    .get("supports_structured_output")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                custom_headers,
            };

            if let Some(existing) = dst.providers.iter_mut().find(|x| x.id == id) {
                *existing = cfg;
            } else {
                dst.providers.push(cfg);
                report.providers_imported += 1;
            }
        }
    }

    // 2. API keys (stored silently in SecretKeyRing; NEVER logged or copied to report text)
    if let Some(keys_obj) = s.get("post_process_api_keys").and_then(Value::as_object) {
        for (provider_id, val) in keys_obj {
            let entries: Vec<KeyEntry> = if let Some(single) = val.as_str() {
                if single.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![KeyEntry {
                        key: single.to_string(),
                        enabled: true,
                        label: None,
                    }]
                }
            } else if let Some(arr) = val.as_array() {
                arr.iter()
                    .filter_map(|item| {
                        let key = item.get("key")?.as_str()?.to_string();
                        if key.trim().is_empty() {
                            return None;
                        }
                        Some(KeyEntry {
                            key,
                            enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                            label: item.get("label").and_then(Value::as_str).map(String::from),
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };

            if !entries.is_empty() {
                let is_new = !dst.api_keys.0.contains_key(provider_id);
                dst.api_keys.0.insert(provider_id.clone(), entries);
                if is_new {
                    report.api_key_providers_imported += 1;
                }
            }
        }
    }

    // 3. Prompts / skills
    if let Some(prompts) = s.get("post_process_prompts").and_then(Value::as_array) {
        for item in prompts {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let skill = PromptSkill {
                id: id.to_string(),
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                description: item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                prompt: item
                    .get("prompt")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                output_mode: item
                    .get("output_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("polish")
                    .to_string(),
                enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                model_id: item
                    .get("model_id")
                    .and_then(Value::as_str)
                    .map(String::from),
            };
            if let Some(existing) = dst.prompts.iter_mut().find(|x| x.id == id) {
                *existing = skill;
            } else {
                dst.prompts.push(skill);
                report.prompts_imported += 1;
            }
        }
    }

    // 4. Per-app rules (`app_profiles` + `app_to_profile`)
    let mut profile_to_apps: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(map) = s.get("app_to_profile").and_then(Value::as_object) {
        for (app_name, prof_id) in map {
            if let Some(pid) = prof_id.as_str() {
                profile_to_apps
                    .entry(pid.to_string())
                    .or_default()
                    .push(app_name.clone());
            }
        }
    }
    for apps in profile_to_apps.values_mut() {
        apps.sort();
    }

    if let Some(profiles) = s.get("app_profiles").and_then(Value::as_array) {
        for prof in profiles {
            let Some(id) = prof.get("id").and_then(Value::as_str) else {
                continue;
            };
            let title_rules = prof
                .get("rules")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| {
                            Some(TitleRule {
                                id: r.get("id")?.as_str()?.to_string(),
                                pattern: r.get("pattern")?.as_str()?.to_string(),
                                match_type: r
                                    .get("match_type")
                                    .and_then(Value::as_str)
                                    .unwrap_or("text")
                                    .to_string(),
                                review_policy: r
                                    .get("policy")
                                    .and_then(Value::as_str)
                                    .unwrap_or("always")
                                    .to_string(),
                                prompt_id: r
                                    .get("prompt_id")
                                    .and_then(Value::as_str)
                                    .map(String::from),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            let rule = PerAppRule {
                id: id.to_string(),
                name: prof
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string(),
                apps: profile_to_apps.remove(id).unwrap_or_default(),
                review_policy: prof
                    .get("policy")
                    .and_then(Value::as_str)
                    .unwrap_or("always")
                    .to_string(),
                prompt_id: prof
                    .get("prompt_id")
                    .and_then(Value::as_str)
                    .map(String::from),
                translate_to_english: prof
                    .get("translate_to_english_on_insert")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                disable_selection_clipboard_fallback: prof
                    .get("disable_selection_clipboard_fallback")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                title_rules,
            };

            if let Some(existing) = dst.per_app_rules.iter_mut().find(|x| x.id == id) {
                *existing = rule;
            } else {
                dst.per_app_rules.push(rule);
                report.app_rules_imported += 1;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn immutable_read_only_import_is_idempotent_and_zero_copy() {
        let tmp = tempdir().unwrap();
        let legacy_dir = tmp.path().join("legacy");
        let next_dir = tmp.path().join("next");
        std::fs::create_dir_all(legacy_dir.join("models")).unwrap();
        std::fs::create_dir_all(legacy_dir.join("recordings")).unwrap();
        std::fs::create_dir_all(legacy_dir.join("skills")).unwrap();

        std::fs::write(
            legacy_dir.join("models/SenseVoiceSmall-Q8_0.gguf"),
            b"weights",
        )
        .unwrap();
        std::fs::write(legacy_dir.join("recordings/votype-1.flac"), b"audio").unwrap();
        std::fs::write(legacy_dir.join("skills/demo.md"), b"skill").unwrap();

        // Build synthetic legacy history.db
        let legacy_db = legacy_dir.join("history.db");
        {
            let c = Connection::open(&legacy_db).unwrap();
            c.execute_batch(
                "CREATE TABLE transcription_history (
                    id INTEGER PRIMARY KEY, file_name TEXT, timestamp INTEGER, saved INTEGER,
                    title TEXT, transcription_text TEXT, post_processed_text TEXT,
                    post_process_prompt_id TEXT, post_process_model TEXT, asr_model TEXT,
                    language TEXT, duration_ms INTEGER, transcription_ms INTEGER,
                    app_name TEXT, window_title TEXT, status TEXT, deleted INTEGER
                 );
                 INSERT INTO transcription_history VALUES
                   (1, 'votype-1.flac', 1700000000, 1, 'Demo', '原始听写', '润色文本', 'p1', 'm1', 'sv', 'zh', 1200, 150, 'Cursor', 'main.rs', 'completed', 0);
                 CREATE TABLE hotwords (
                    id INTEGER PRIMARY KEY, target TEXT UNIQUE, originals TEXT, category TEXT,
                    confidence REAL, use_count INTEGER, status TEXT, source TEXT, force_replace INTEGER, created_at INTEGER
                 );
                 INSERT INTO hotwords VALUES (1, 'Votype', '[\"vo type\"]', 'brand', 0.9, 5, 'active', 'manual', 0, 1700000000);
                 CREATE TABLE vocabulary_corrections (
                    id INTEGER PRIMARY KEY, original_text TEXT, corrected_text TEXT, correction_count INTEGER,
                    is_global INTEGER, target_apps TEXT, first_seen_at INTEGER, last_seen_at INTEGER
                 );
                 INSERT INTO vocabulary_corrections VALUES (1, 'get way', 'Gateway', 3, 1, NULL, 1700000000, 1700000001);
                 CREATE TABLE daily_vocabulary (
                    id INTEGER PRIMARY KEY, date TEXT, word TEXT, context_type TEXT,
                    frequency INTEGER, source TEXT, created_at INTEGER, updated_at INTEGER
                 );
                 INSERT INTO daily_vocabulary VALUES (1, '2026-12-15', 'Metal', 'work', 4, 'ai_extracted', 1700000000, 1700000001);",
            )
            .unwrap();
        }

        // Synthetic legacy settings_store.json (with test-only dummy key)
        let legacy_settings = legacy_dir.join("settings_store.json");
        std::fs::write(
            &legacy_settings,
            r#"{
              "settings": {
                "post_process_providers": [
                  {"id": "openai", "label": "OpenAI", "base_url": "https://api.openai.com/v1", "api_format": "open_ai"}
                ],
                "post_process_api_keys": {
                  "openai": [{"key": "sk-test-dummy-value-not-real-000000", "enabled": true}]
                },
                "post_process_prompts": [
                  {"id": "custom_p", "name": "精简", "prompt": "精简润色", "output_mode": "polish", "enabled": true}
                ],
                "app_profiles": [
                  {"id": "dev", "name": "开发工具", "policy": "never", "rules": []}
                ],
                "app_to_profile": {"Cursor": "dev"}
              }
            }"#,
        )
        .unwrap();

        let paths = AppPaths::new(next_dir.clone(), Some(legacy_dir));
        let db = Database::open(&paths.db_path()).unwrap();
        let mut settings = AppSettings::default();

        // Run #1
        let r1 = import_from_legacy(&paths, &db, &mut settings).unwrap();
        assert_eq!(r1.history_inserted, 1);
        assert_eq!(r1.hotwords_inserted, 1);
        assert_eq!(r1.corrections_inserted, 1);
        assert_eq!(r1.daily_vocab_inserted, 1);
        assert_eq!(r1.providers_imported, 1);
        assert_eq!(r1.api_key_providers_imported, 1);
        assert_eq!(r1.shared_assets.models_count, 1);
        assert_eq!(r1.shared_assets.recordings_count, 1);
        assert_eq!(r1.shared_assets.skills_count, 1);
        // Zero-copy check: model NOT copied into next_dir/models
        assert!(!next_dir.join("models/SenseVoiceSmall-Q8_0.gguf").exists());
        // Zero secret leak in serialized report
        let r1_json = serde_json::to_string(&r1).unwrap();
        assert!(!r1_json.contains("sk-test-dummy-value"));

        // Run #2 — must be strictly idempotent (0 duplicate rows)
        let r2 = import_from_legacy(&paths, &db, &mut settings).unwrap();
        assert_eq!(r2.history_inserted, 0);
        assert_eq!(r2.hotwords_inserted, 0);
        assert_eq!(r2.corrections_inserted, 0);
        assert_eq!(r2.daily_vocab_inserted, 0);
        assert_eq!(r2.providers_imported, 0);
        assert_eq!(r2.history_total_after, 1);
        assert_eq!(r2.hotwords_total_after, 1);
    }
}
