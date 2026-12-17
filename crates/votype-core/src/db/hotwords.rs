use crate::db::Database;
use crate::error::CoreResult;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotwordRecord {
    pub id: i64,
    pub target: String,
    pub originals: Vec<String>,
    pub category: String,
    pub confidence: f64,
    pub use_count: i64,
    pub status: String,
    pub source: String,
    pub force_replace: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyVocabRecord {
    pub id: i64,
    pub date: String,
    pub word: String,
    pub context_type: Option<String>,
    pub frequency: i64,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabCorrectionRecord {
    pub id: i64,
    pub original_text: String,
    pub corrected_text: String,
    pub correction_count: i64,
    pub is_global: bool,
    pub target_apps: Vec<String>,
}

impl Database {
    pub fn upsert_hotword(
        &self,
        target: &str,
        originals: &[String],
        category: &str,
        force_replace: bool,
        now_ts: i64,
    ) -> CoreResult<()> {
        let originals_json = serde_json::to_string(originals)?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO hotwords (target, originals_json, category, force_replace, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(target) DO UPDATE SET
                   originals_json = excluded.originals_json,
                   category = excluded.category,
                   force_replace = excluded.force_replace",
                params![
                    target,
                    originals_json,
                    category,
                    force_replace as i64,
                    now_ts
                ],
            )?;
            Ok(())
        })?;
        self.bump_vocab_version();
        Ok(())
    }

    pub fn list_hotwords(&self, limit: usize) -> CoreResult<Vec<HotwordRecord>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, target, originals_json, category, confidence, use_count, status, source, force_replace, created_at
                 FROM hotwords ORDER BY use_count DESC, id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], |r| {
                let raw_orig: String = r.get(2)?;
                let originals = serde_json::from_str(&raw_orig).unwrap_or_default();
                Ok(HotwordRecord {
                    id: r.get(0)?,
                    target: r.get(1)?,
                    originals,
                    category: r.get(3)?,
                    confidence: r.get(4)?,
                    use_count: r.get(5)?,
                    status: r.get(6)?,
                    source: r.get(7)?,
                    force_replace: r.get::<_, i64>(8)? != 0,
                    created_at: r.get(9)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn count_hotwords(&self) -> CoreResult<i64> {
        self.with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM hotwords", [], |r| r.get(0))?))
    }

    pub fn list_vocabulary_corrections(
        &self,
        limit: usize,
    ) -> CoreResult<Vec<VocabCorrectionRecord>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, original_text, corrected_text, correction_count, is_global, target_apps
                 FROM vocabulary_corrections ORDER BY correction_count DESC, id ASC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], |r| {
                let apps_raw: Option<String> = r.get(5)?;
                let target_apps = apps_raw
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
                    .unwrap_or_default();
                Ok(VocabCorrectionRecord {
                    id: r.get(0)?,
                    original_text: r.get(1)?,
                    corrected_text: r.get(2)?,
                    correction_count: r.get(3)?,
                    is_global: r.get::<_, i64>(4)? != 0,
                    target_apps,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn count_corrections(&self) -> CoreResult<i64> {
        self.with_conn(|c| {
            Ok(
                c.query_row("SELECT COUNT(*) FROM vocabulary_corrections", [], |r| {
                    r.get(0)
                })?,
            )
        })
    }

    pub fn list_daily_vocabulary(&self, limit: usize) -> CoreResult<Vec<DailyVocabRecord>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, date, word, context_type, frequency, source
                 FROM daily_vocabulary ORDER BY date DESC, frequency DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], |r| {
                Ok(DailyVocabRecord {
                    id: r.get(0)?,
                    date: r.get(1)?,
                    word: r.get(2)?,
                    context_type: r.get(3)?,
                    frequency: r.get(4)?,
                    source: r.get(5)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn count_daily_vocabulary(&self) -> CoreResult<i64> {
        self.with_conn(|c| {
            Ok(c.query_row("SELECT COUNT(*) FROM daily_vocabulary", [], |r| r.get(0))?)
        })
    }
}
