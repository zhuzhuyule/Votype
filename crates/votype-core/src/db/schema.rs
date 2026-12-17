use crate::error::CoreResult;
use rusqlite::Connection;

pub const SCHEMA_VERSION: i32 = 1;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS transcription_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    legacy_id INTEGER UNIQUE,
    file_name TEXT NOT NULL DEFAULT '',
    timestamp INTEGER NOT NULL,
    saved INTEGER NOT NULL DEFAULT 0,
    title TEXT NOT NULL DEFAULT '',
    transcription_text TEXT NOT NULL,
    post_processed_text TEXT,
    post_process_prompt_id TEXT,
    post_process_model TEXT,
    asr_model TEXT,
    language TEXT,
    duration_ms INTEGER,
    transcription_ms INTEGER,
    app_name TEXT,
    window_title TEXT,
    status TEXT NOT NULL DEFAULT 'completed',
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_th_timestamp ON transcription_history(timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_th_app_name ON transcription_history(app_name);

CREATE TABLE IF NOT EXISTS hotwords (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    target TEXT NOT NULL UNIQUE,
    originals_json TEXT NOT NULL DEFAULT '[]',
    category TEXT NOT NULL DEFAULT 'term',
    confidence REAL NOT NULL DEFAULT 0.5,
    use_count INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    source TEXT NOT NULL DEFAULT 'manual',
    force_replace INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hw_status_use ON hotwords(status, use_count DESC);

CREATE TABLE IF NOT EXISTS vocabulary_corrections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    original_text TEXT NOT NULL,
    corrected_text TEXT NOT NULL,
    correction_count INTEGER NOT NULL DEFAULT 1,
    is_global INTEGER NOT NULL DEFAULT 1,
    target_apps TEXT,
    first_seen_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    UNIQUE(original_text, corrected_text)
);

CREATE TABLE IF NOT EXISTS daily_vocabulary (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    date TEXT NOT NULL,
    word TEXT NOT NULL,
    context_type TEXT,
    frequency INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'ai_extracted',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE(date, word)
);
CREATE INDEX IF NOT EXISTS idx_dv_date ON daily_vocabulary(date DESC);

CREATE TABLE IF NOT EXISTS user_profile (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    communication_style TEXT,
    tone_preference TEXT,
    style_prompt TEXT,
    app_usage_stats TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS learning_samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    legacy_id INTEGER UNIQUE,
    history_id INTEGER,
    app_name TEXT NOT NULL DEFAULT '',
    raw_text TEXT NOT NULL,
    edited_text TEXT NOT NULL,
    diff_ops_json TEXT NOT NULL DEFAULT '[]',
    sample_kind TEXT NOT NULL DEFAULT 'post_insert',
    processed INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ls_app_created ON learning_samples(app_name, created_at DESC);

CREATE TABLE IF NOT EXISTS learning_rules (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    app_scope TEXT NOT NULL DEFAULT 'global',
    wrong_form TEXT NOT NULL,
    right_form TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'correction',
    confidence REAL NOT NULL DEFAULT 0.6,
    positive_count INTEGER NOT NULL DEFAULT 0,
    negative_count INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE(app_scope, wrong_form, right_form)
);
CREATE INDEX IF NOT EXISTS idx_lr_scope_status ON learning_rules(app_scope, status);

CREATE TABLE IF NOT EXISTS preference_profiles (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    app_scope TEXT NOT NULL UNIQUE,
    summary_text TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    sample_count INTEGER NOT NULL DEFAULT 0,
    positive_count INTEGER NOT NULL DEFAULT 0,
    negative_count INTEGER NOT NULL DEFAULT 0,
    last_summarized_at INTEGER,
    confirmed_at INTEGER,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS legacy_import_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_path TEXT NOT NULL,
    imported_at INTEGER NOT NULL,
    history_imported INTEGER NOT NULL,
    hotwords_imported INTEGER NOT NULL,
    corrections_imported INTEGER NOT NULL,
    daily_vocab_imported INTEGER NOT NULL,
    learning_imported INTEGER NOT NULL,
    settings_imported INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS task_clusters (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    period_kind TEXT NOT NULL,
    period_key TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    apps_json TEXT NOT NULL DEFAULT '[]',
    entry_ids_json TEXT NOT NULL DEFAULT '[]',
    entry_count INTEGER NOT NULL DEFAULT 0,
    total_chars INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tc_period ON task_clusters(period_kind, period_key);

CREATE TABLE IF NOT EXISTS summary_reports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    period_kind TEXT NOT NULL,
    period_key TEXT NOT NULL,
    headline TEXT NOT NULL DEFAULT '',
    markdown_body TEXT NOT NULL DEFAULT '',
    total_entries INTEGER NOT NULL DEFAULT 0,
    total_chars INTEGER NOT NULL DEFAULT 0,
    model_used TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    UNIQUE(period_kind, period_key)
);
"#;

pub fn apply_migrations(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(SCHEMA_SQL)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}
