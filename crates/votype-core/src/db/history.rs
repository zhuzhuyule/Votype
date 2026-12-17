use crate::db::Database;
use crate::error::CoreResult;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub legacy_id: Option<i64>,
    pub file_name: String,
    pub timestamp: i64,
    pub saved: bool,
    pub title: String,
    pub transcription_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt_id: Option<String>,
    pub post_process_model: Option<String>,
    pub asr_model: Option<String>,
    pub language: Option<String>,
    pub duration_ms: Option<i64>,
    pub transcription_ms: Option<i64>,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct NewHistoryEntry {
    pub file_name: String,
    pub timestamp: i64,
    pub title: String,
    pub transcription_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt_id: Option<String>,
    pub post_process_model: Option<String>,
    pub asr_model: Option<String>,
    pub language: Option<String>,
    pub duration_ms: Option<i64>,
    pub transcription_ms: Option<i64>,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
}

impl Database {
    pub fn insert_history(&self, entry: &NewHistoryEntry) -> CoreResult<i64> {
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO transcription_history (
                    file_name, timestamp, title, transcription_text, post_processed_text,
                    post_process_prompt_id, post_process_model, asr_model, language,
                    duration_ms, transcription_ms, app_name, window_title
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    entry.file_name,
                    entry.timestamp,
                    entry.title,
                    entry.transcription_text,
                    entry.post_processed_text,
                    entry.post_process_prompt_id,
                    entry.post_process_model,
                    entry.asr_model,
                    entry.language,
                    entry.duration_ms,
                    entry.transcription_ms,
                    entry.app_name,
                    entry.window_title,
                ],
            )?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn list_recent_history(
        &self,
        limit: usize,
        query: Option<&str>,
    ) -> CoreResult<Vec<HistoryEntry>> {
        self.list_recent_history_filtered(limit, query, None, None)
    }

    pub fn list_recent_history_filtered(
        &self,
        limit: usize,
        query: Option<&str>,
        start_ts: Option<i64>,
        end_ts: Option<i64>,
    ) -> CoreResult<Vec<HistoryEntry>> {
        self.with_conn(|c| {
            let mut out = Vec::new();
            let trimmed_q = query.map(|s| s.trim()).filter(|s| !s.is_empty());
            let mut conditions = vec!["deleted = 0".to_string()];
            let mut sql_params: Vec<rusqlite::types::Value> = Vec::new();

            if let Some(q) = trimmed_q {
                let idx = sql_params.len() + 1;
                conditions.push(format!(
                    "(transcription_text LIKE ?{idx} OR IFNULL(post_processed_text, '') LIKE ?{idx} OR IFNULL(app_name, '') LIKE ?{idx})"
                ));
                sql_params.push(rusqlite::types::Value::Text(format!("%{q}%")));
            }
            if let Some(st) = start_ts {
                let idx = sql_params.len() + 1;
                conditions.push(format!("timestamp >= ?{idx}"));
                sql_params.push(rusqlite::types::Value::Integer(st));
            }
            if let Some(et) = end_ts {
                let idx = sql_params.len() + 1;
                conditions.push(format!("timestamp <= ?{idx}"));
                sql_params.push(rusqlite::types::Value::Integer(et));
            }

            let limit_idx = sql_params.len() + 1;
            sql_params.push(rusqlite::types::Value::Integer(limit.clamp(1, 500) as i64));

            let sql = format!(
                "SELECT id, legacy_id, file_name, timestamp, saved, title, transcription_text,
                        post_processed_text, post_process_prompt_id, post_process_model,
                        asr_model, language, duration_ms, transcription_ms, app_name, window_title, status
                 FROM transcription_history
                 WHERE {}
                 ORDER BY timestamp DESC LIMIT ?{limit_idx}",
                conditions.join(" AND ")
            );
            let mut stmt = c.prepare(&sql)?;
            let map_row = |r: &rusqlite::Row<'_>| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    legacy_id: r.get(1)?,
                    file_name: r.get(2)?,
                    timestamp: r.get(3)?,
                    saved: r.get::<_, i64>(4)? != 0,
                    title: r.get(5)?,
                    transcription_text: r.get(6)?,
                    post_processed_text: r.get(7)?,
                    post_process_prompt_id: r.get(8)?,
                    post_process_model: r.get(9)?,
                    asr_model: r.get(10)?,
                    language: r.get(11)?,
                    duration_ms: r.get(12)?,
                    transcription_ms: r.get(13)?,
                    app_name: r.get(14)?,
                    window_title: r.get(15)?,
                    status: r.get(16)?,
                })
            };

            let rows = stmt.query_map(rusqlite::params_from_iter(sql_params.iter()), map_row)?;
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn count_history(&self) -> CoreResult<i64> {
        self.with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM transcription_history WHERE deleted = 0",
                [],
                |r| r.get(0),
            )?)
        })
    }

    /// Returns up to `limit` recent non-empty utterances from the same `app_name`
    /// within the past `within_secs` seconds (ordered chronologically oldest -> newest)
    /// for cross-sentence continuity & terminology consistency.
    pub fn list_recent_same_app_texts(
        &self,
        app_name: &str,
        within_secs: i64,
        limit: usize,
    ) -> CoreResult<Vec<String>> {
        let trimmed_app = app_name.trim();
        if trimmed_app.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let cutoff = chrono::Utc::now().timestamp() - within_secs.max(60);
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT COALESCE(NULLIF(TRIM(post_processed_text), ''), transcription_text)
                 FROM transcription_history
                 WHERE deleted = 0
                   AND LOWER(TRIM(COALESCE(app_name, ''))) = LOWER(?1)
                   AND timestamp >= ?2
                 ORDER BY timestamp DESC
                 LIMIT ?3",
            )?;
            let mut rows = Vec::new();
            let iter = stmt.query_map(params![trimmed_app, cutoff, limit as i64], |r| {
                r.get::<_, String>(0)
            })?;
            for row in iter {
                let text = row?;
                let t = text.trim();
                if !t.is_empty() {
                    rows.push(t.to_string());
                }
            }
            rows.reverse();
            Ok(rows)
        })
    }

    pub fn get_history_by_id(&self, id: i64) -> CoreResult<Option<HistoryEntry>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, legacy_id, file_name, timestamp, saved, title, transcription_text,
                        post_processed_text, post_process_prompt_id, post_process_model,
                        asr_model, language, duration_ms, transcription_ms, app_name, window_title, status
                 FROM transcription_history WHERE id = ?1 AND deleted = 0",
            )?;
            let mut rows = stmt.query(params![id])?;
            if let Some(r) = rows.next()? {
                Ok(Some(HistoryEntry {
                    id: r.get(0)?,
                    legacy_id: r.get(1)?,
                    file_name: r.get(2)?,
                    timestamp: r.get(3)?,
                    saved: r.get::<_, i64>(4)? != 0,
                    title: r.get(5)?,
                    transcription_text: r.get(6)?,
                    post_processed_text: r.get(7)?,
                    post_process_prompt_id: r.get(8)?,
                    post_process_model: r.get(9)?,
                    asr_model: r.get(10)?,
                    language: r.get(11)?,
                    duration_ms: r.get(12)?,
                    transcription_ms: r.get(13)?,
                    app_name: r.get(14)?,
                    window_title: r.get(15)?,
                    status: r.get(16)?,
                }))
            } else {
                Ok(None)
            }
        })
    }

    pub fn update_history_text(
        &self,
        id: i64,
        new_text: &str,
        model_id: Option<&str>,
    ) -> CoreResult<Option<HistoryEntry>> {
        let title: String = new_text.trim().chars().take(18).collect();
        self.with_conn(|c| {
            if let Some(m) = model_id {
                c.execute(
                    "UPDATE transcription_history SET post_processed_text = ?1, post_process_model = ?2, title = ?3 WHERE id = ?4",
                    params![new_text, m, title, id],
                )?;
            } else {
                c.execute(
                    "UPDATE transcription_history SET post_processed_text = ?1, title = ?2 WHERE id = ?3",
                    params![new_text, title, id],
                )?;
            }
            Ok(())
        })?;
        self.get_history_by_id(id)
    }

    pub fn update_history_retranscribed(
        &self,
        id: i64,
        transcription_text: &str,
        post_processed_text: Option<&str>,
        asr_model: &str,
        post_process_model: Option<&str>,
        transcription_ms: i64,
    ) -> CoreResult<Option<HistoryEntry>> {
        let effective = post_processed_text
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| transcription_text.trim());
        let title: String = effective.chars().take(18).collect();
        self.with_conn(|c| {
            c.execute(
                "UPDATE transcription_history
                 SET transcription_text = ?1,
                     post_processed_text = ?2,
                     asr_model = ?3,
                     post_process_model = ?4,
                     transcription_ms = ?5,
                     title = ?6
                 WHERE id = ?7",
                params![
                    transcription_text.trim(),
                    post_processed_text.map(str::trim),
                    asr_model,
                    post_process_model,
                    transcription_ms,
                    title,
                    id,
                ],
            )?;
            Ok(())
        })?;
        self.get_history_by_id(id)
    }

    pub fn toggle_history_saved(&self, id: i64) -> CoreResult<bool> {
        self.with_conn(|c| {
            let cur: i64 = c.query_row(
                "SELECT saved FROM transcription_history WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            let next = if cur == 0 { 1 } else { 0 };
            c.execute(
                "UPDATE transcription_history SET saved = ?1 WHERE id = ?2",
                params![next, id],
            )?;
            Ok(next != 0)
        })
    }

    pub fn delete_history_entry(&self, id: i64) -> CoreResult<()> {
        self.with_conn(|c| {
            c.execute(
                "UPDATE transcription_history SET deleted = 1 WHERE id = ?1",
                params![id],
            )?;
            Ok(())
        })
    }

    pub fn list_history_in_range(
        &self,
        start_ts: i64,
        end_ts: i64,
        limit: usize,
    ) -> CoreResult<Vec<HistoryEntry>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, legacy_id, file_name, timestamp, saved, title, transcription_text,
                        post_processed_text, post_process_prompt_id, post_process_model,
                        asr_model, language, duration_ms, transcription_ms, app_name, window_title, status
                 FROM transcription_history
                 WHERE deleted = 0 AND timestamp >= ?1 AND timestamp < ?2
                 ORDER BY timestamp DESC LIMIT ?3",
            )?;
            let mut out = Vec::new();
            let iter = stmt.query_map(params![start_ts, end_ts, limit as i64], |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    legacy_id: r.get(1)?,
                    file_name: r.get(2)?,
                    timestamp: r.get(3)?,
                    saved: r.get::<_, i64>(4)? != 0,
                    title: r.get(5)?,
                    transcription_text: r.get(6)?,
                    post_processed_text: r.get(7)?,
                    post_process_prompt_id: r.get(8)?,
                    post_process_model: r.get(9)?,
                    asr_model: r.get(10)?,
                    language: r.get(11)?,
                    duration_ms: r.get(12)?,
                    transcription_ms: r.get(13)?,
                    app_name: r.get(14)?,
                    window_title: r.get(15)?,
                    status: r.get(16)?,
                })
            })?;
            for row in iter {
                out.push(row?);
            }
            Ok(out)
        })
    }

    /// Prunes old unsaved history rows beyond `history_limit` and returns file names
    /// of recordings older than `retention_days` in the NEW data directory for safe cleanup.
    pub fn prune_history_and_collect_expired_recordings(
        &self,
        history_limit: usize,
        retention_days: u32,
        now_ts: i64,
    ) -> CoreResult<(usize, Vec<String>)> {
        let mut pruned_rows = 0usize;
        if history_limit > 0 {
            pruned_rows = self.with_conn(|c| {
                let n = c.execute(
                    "UPDATE transcription_history SET deleted = 1
                     WHERE deleted = 0 AND saved = 0 AND id NOT IN (
                        SELECT id FROM transcription_history WHERE deleted = 0 ORDER BY timestamp DESC LIMIT ?1
                     )",
                    params![history_limit as i64],
                )?;
                Ok(n)
            })?;
        }

        let mut expired_files = Vec::new();
        if retention_days > 0 {
            let cutoff = now_ts - (retention_days as i64) * 86_400;
            expired_files = self.with_conn(|c| {
                let mut stmt = c.prepare(
                    "SELECT file_name FROM transcription_history
                     WHERE saved = 0 AND file_name != '' AND timestamp < ?1 AND legacy_id IS NULL",
                )?;
                let mut files = Vec::new();
                for row in stmt.query_map(params![cutoff], |r| r.get::<_, String>(0))? {
                    files.push(row?);
                }
                Ok(files)
            })?;
        }

        Ok((pruned_rows, expired_files))
    }

    /// Computes daily (or weekly when `days == 0` spans > 90 days) bar series, 24-hour distribution,
    /// top apps, and estimated typing time saved (local timezone). Passing `days == 0` queries ALL time.
    pub fn query_usage_analytics(&self, days: u32) -> CoreResult<UsageAnalytics> {
        use chrono::{Duration, Local, NaiveDate, TimeZone};
        use std::collections::HashMap;

        let all_time = days == 0;
        let today = Local::now().date_naive();
        let fixed_span = if all_time { 0 } else { days.clamp(7, 90) };
        let start_ts_filter = if all_time {
            None
        } else {
            let start_date = today - Duration::days((fixed_span as i64) - 1);
            let start_dt = Local
                .from_local_datetime(&start_date.and_hms_opt(0, 0, 0).unwrap())
                .single()
                .unwrap_or_else(Local::now);
            Some(start_dt.timestamp())
        };

        let rows = self.with_conn(|c| {
            let mut out = Vec::new();
            if let Some(start_ts) = start_ts_filter {
                let mut stmt = c.prepare(
                    "SELECT timestamp,
                            COALESCE(NULLIF(TRIM(post_processed_text), ''), transcription_text) AS effective_text,
                            COALESCE(duration_ms, 0),
                            COALESCE(NULLIF(TRIM(app_name), ''), '其他应用')
                     FROM transcription_history
                     WHERE deleted = 0 AND timestamp >= ?1
                     ORDER BY timestamp ASC",
                )?;
                let iter = stmt.query_map(params![start_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                for row in iter {
                    out.push(row?);
                }
            } else {
                let mut stmt = c.prepare(
                    "SELECT timestamp,
                            COALESCE(NULLIF(TRIM(post_processed_text), ''), transcription_text) AS effective_text,
                            COALESCE(duration_ms, 0),
                            COALESCE(NULLIF(TRIM(app_name), ''), '其他应用')
                     FROM transcription_history
                     WHERE deleted = 0
                     ORDER BY timestamp ASC",
                )?;
                let iter = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                for row in iter {
                    out.push(row?);
                }
            }
            Ok(out)
        })?;

        let mut by_day: HashMap<NaiveDate, (u64, u64, u64)> = HashMap::new();
        let mut by_hour = [0u64; 24];
        let mut by_app: HashMap<String, (u64, u64)> = HashMap::new();
        let mut total_entries = 0u64;
        let mut total_chars = 0u64;
        let mut total_duration_ms = 0u64;
        let mut earliest_date: Option<NaiveDate> = None;

        for (ts, text, dur_ms, app) in rows {
            let local_dt = Local
                .timestamp_opt(ts, 0)
                .single()
                .unwrap_or_else(Local::now);
            let local_date = local_dt.date_naive();
            earliest_date = Some(match earliest_date {
                Some(prev) => prev.min(local_date),
                None => local_date,
            });
            let hour = local_dt
                .format("%H")
                .to_string()
                .parse::<usize>()
                .unwrap_or(0);
            let chars = text.chars().count() as u64;
            let dur = dur_ms.max(0) as u64;

            let e = by_day.entry(local_date).or_insert((0, 0, 0));
            e.0 += 1;
            e.1 += chars;
            e.2 += dur;

            if hour < 24 {
                by_hour[hour] += 1;
            }
            let a = by_app.entry(app).or_insert((0, 0));
            a.0 += 1;
            a.1 += chars;

            total_entries += 1;
            total_chars += chars;
            total_duration_ms += dur;
        }

        let active_days = by_day
            .values()
            .filter(|(entries, _, _)| *entries > 0)
            .count() as u32;
        let start_date = if all_time {
            earliest_date.unwrap_or(today).min(today)
        } else {
            today - Duration::days((fixed_span as i64) - 1)
        };
        let total_span_days = ((today - start_date).num_days().max(0) + 1) as u32;

        let mut daily = Vec::new();
        if all_time && total_span_days > 90 {
            // Bucket long all-time histories into crisp 7-day ranges (`YYYY-MM-DD~YYYY-MM-DD`)
            let mut cursor = start_date;
            while cursor <= today {
                let bucket_end = (cursor + Duration::days(6)).min(today);
                let mut entries = 0u64;
                let mut chars = 0u64;
                let mut duration_ms = 0u64;
                let mut d = cursor;
                while d <= bucket_end {
                    if let Some((e, c, dur)) = by_day.get(&d).copied() {
                        entries += e;
                        chars += c;
                        duration_ms += dur;
                    }
                    d += Duration::days(1);
                }
                let label = if cursor == bucket_end {
                    cursor.format("%Y-%m-%d").to_string()
                } else {
                    format!(
                        "{}~{}",
                        cursor.format("%Y-%m-%d"),
                        bucket_end.format("%Y-%m-%d")
                    )
                };
                daily.push(DailyUsagePoint {
                    date: label,
                    entries,
                    chars,
                    duration_ms,
                });
                cursor = bucket_end + Duration::days(1);
            }
        } else {
            let span = if all_time {
                total_span_days.max(7)
            } else {
                fixed_span
            };
            let series_start = if all_time && total_span_days < 7 {
                today - Duration::days(6)
            } else {
                start_date
            };
            daily.reserve(span as usize);
            for i in 0..span {
                let d = series_start + Duration::days(i as i64);
                let key = d.format("%Y-%m-%d").to_string();
                let (entries, chars, duration_ms) = by_day.get(&d).copied().unwrap_or((0, 0, 0));
                daily.push(DailyUsagePoint {
                    date: key,
                    entries,
                    chars,
                    duration_ms,
                });
            }
        }

        let mut top_apps: Vec<AppUsageItem> = by_app
            .into_iter()
            .map(|(app_name, (entries, chars))| AppUsageItem {
                app_name,
                entries,
                chars,
            })
            .collect();
        top_apps.sort_by(|a, b| {
            b.entries
                .cmp(&a.entries)
                .then_with(|| b.chars.cmp(&a.chars))
        });
        top_apps.truncate(8);

        // Equivalent manual typing time at ~45 CJK chars/min (1333ms per char)
        let typing_equiv_ms = total_chars.saturating_mul(60_000) / 45;
        let estimated_typing_saved_ms = typing_equiv_ms.saturating_sub(total_duration_ms);

        Ok(UsageAnalytics {
            days: if all_time { 0 } else { fixed_span },
            total_entries,
            total_chars,
            total_duration_ms,
            active_days,
            estimated_typing_saved_ms,
            daily,
            hourly: by_hour.to_vec(),
            top_apps,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyUsagePoint {
    pub date: String,
    pub entries: u64,
    pub chars: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUsageItem {
    pub app_name: String,
    pub entries: u64,
    pub chars: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageAnalytics {
    pub days: u32,
    pub total_entries: u64,
    pub total_chars: u64,
    pub total_duration_ms: u64,
    pub active_days: u32,
    pub estimated_typing_saved_ms: u64,
    pub daily: Vec<DailyUsagePoint>,
    pub hourly: Vec<u64>,
    pub top_apps: Vec<AppUsageItem>,
}
