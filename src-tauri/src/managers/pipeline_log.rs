#![allow(dead_code)]

use log::error;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_PENDING_STAGE_TIMINGS: usize = 64;

/// End-to-end recording/ASR stage durations attached to a `pipeline_decisions` row.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PipelineStageTimings {
    pub capture_ms: Option<u64>,
    pub persist_ms: Option<u64>,
    pub asr_ms: Option<u64>,
    pub pre_roll_ms: Option<u64>,
}

/// Accumulator for pipeline step data, written at the end of unified_post_process
/// or directly from the transcription action when post-processing is skipped/failed.
#[derive(Debug, Default, Clone)]
pub struct PipelineDecisionRecord {
    pub history_id: Option<i64>,
    pub input_length: u32,

    // Step 1
    pub history_hit: bool,
    pub history_elapsed_ms: Option<u64>,

    // Step 2
    pub intent_action: Option<String>,
    pub intent_needs_hotword: Option<bool>,
    pub intent_language: Option<String>,
    pub intent_model_id: Option<String>,
    pub intent_provider_id: Option<String>,
    pub intent_elapsed_ms: Option<u64>,
    pub intent_overridden: bool,
    pub intent_override_reason: Option<String>,

    // Step 3
    pub model_selection: Option<String>,
    pub selected_model_id: Option<String>,
    pub selected_provider_id: Option<String>,
    pub is_multi_model: bool,

    // Step 4
    pub result_type: String,
    pub total_elapsed_ms: u64,
    pub error_type: Option<String>,
    pub error_detail: Option<String>,

    // Context
    pub app_name: Option<String>,
    pub smart_routing_enabled: bool,
    pub bypass_reason: Option<String>,
    pub has_cursor_context: bool,

    // End-to-end stage timings (nullable for backward compatibility)
    pub capture_ms: Option<u64>,
    pub persist_ms: Option<u64>,
    pub asr_ms: Option<u64>,
    pub pre_roll_ms: Option<u64>,
}

pub struct PipelineLogManager {
    db_path: PathBuf,
    pending_stage_timings: Mutex<HashMap<i64, PipelineStageTimings>>,
}

impl PipelineLogManager {
    pub fn new(db_path: PathBuf) -> Self {
        Self {
            db_path,
            pending_stage_timings: Mutex::new(HashMap::new()),
        }
    }

    fn get_connection(&self) -> Result<Connection, rusqlite::Error> {
        let conn = Connection::open(&self.db_path)?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        Ok(conn)
    }

    /// Register capture/persist/ASR/pre-roll stage timings for `history_id`.
    /// If the corresponding `pipeline_decisions` row has not been inserted yet,
    /// the timings are merged automatically when `log_decision` runs. If a row
    /// already exists for `history_id`, its nullable stage columns are backfilled.
    pub fn record_stage_timings(&self, history_id: i64, timings: PipelineStageTimings) {
        if let Ok(mut map) = self.pending_stage_timings.lock() {
            if map.len() >= MAX_PENDING_STAGE_TIMINGS {
                if let Some(&oldest_key) = map.keys().min() {
                    map.remove(&oldest_key);
                }
            }
            map.insert(history_id, timings);
        }

        if let Err(e) = self.backfill_stage_timings_inner(history_id, timings) {
            error!(
                "[PipelineLog] Failed to backfill stage timings for history_id={}: {}",
                history_id, e
            );
        }
    }

    fn backfill_stage_timings_inner(
        &self,
        history_id: i64,
        t: PipelineStageTimings,
    ) -> Result<(), rusqlite::Error> {
        let conn = self.get_connection()?;
        let updated = conn.execute(
            "UPDATE pipeline_decisions
             SET capture_ms = COALESCE(?1, capture_ms),
                 persist_ms = COALESCE(?2, persist_ms),
                 asr_ms = COALESCE(?3, asr_ms),
                 pre_roll_ms = COALESCE(?4, pre_roll_ms)
             WHERE id = (
                 SELECT id FROM pipeline_decisions
                 WHERE history_id = ?5
                 ORDER BY id DESC
                 LIMIT 1
             )",
            params![
                t.capture_ms,
                t.persist_ms,
                t.asr_ms,
                t.pre_roll_ms,
                history_id
            ],
        )?;
        if updated > 0 {
            if let Ok(mut map) = self.pending_stage_timings.lock() {
                map.remove(&history_id);
            }
        }
        Ok(())
    }

    fn take_pending_stage_timings(&self, history_id: Option<i64>) -> Option<PipelineStageTimings> {
        let hid = history_id?;
        self.pending_stage_timings
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&hid))
    }

    pub fn log_decision(&self, record: &PipelineDecisionRecord) {
        if let Err(e) = self.log_decision_inner(record) {
            error!("[PipelineLog] Failed to log decision: {}", e);
        }
    }

    fn log_decision_inner(&self, r: &PipelineDecisionRecord) -> Result<(), rusqlite::Error> {
        let conn = self.get_connection()?;
        let now = chrono::Utc::now().to_rfc3339();
        let cached = self.take_pending_stage_timings(r.history_id);
        let capture_ms = r.capture_ms.or_else(|| cached.and_then(|c| c.capture_ms));
        let persist_ms = r.persist_ms.or_else(|| cached.and_then(|c| c.persist_ms));
        let asr_ms = r.asr_ms.or_else(|| cached.and_then(|c| c.asr_ms));
        let pre_roll_ms = r.pre_roll_ms.or_else(|| cached.and_then(|c| c.pre_roll_ms));

        conn.execute(
            "INSERT INTO pipeline_decisions (
                history_id, timestamp, input_length,
                history_hit, history_elapsed_ms,
                intent_action, intent_needs_hotword, intent_language,
                intent_model_id, intent_provider_id, intent_elapsed_ms,
                intent_overridden, intent_override_reason,
                model_selection, selected_model_id, selected_provider_id,
                is_multi_model,
                result_type, total_elapsed_ms, error_type, error_detail,
                app_name, smart_routing_enabled, bypass_reason,
                has_cursor_context,
                capture_ms, persist_ms, asr_ms, pre_roll_ms
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
                ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29
            )",
            params![
                r.history_id,
                now,
                r.input_length,
                r.history_hit,
                r.history_elapsed_ms,
                r.intent_action,
                r.intent_needs_hotword,
                r.intent_language,
                r.intent_model_id,
                r.intent_provider_id,
                r.intent_elapsed_ms,
                r.intent_overridden,
                r.intent_override_reason,
                r.model_selection,
                r.selected_model_id,
                r.selected_provider_id,
                r.is_multi_model,
                r.result_type,
                r.total_elapsed_ms,
                r.error_type,
                r.error_detail,
                r.app_name,
                r.smart_routing_enabled,
                r.bypass_reason,
                r.has_cursor_context,
                capture_ms,
                persist_ms,
                asr_ms,
                pre_roll_ms,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::history::run_migrations_for_test;

    fn setup_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("history.db");
        run_migrations_for_test(&db_path).unwrap();
        (dir, db_path)
    }

    #[test]
    fn logs_stage_timings_directly_and_allows_nullable_legacy_records() {
        let (_dir, db_path) = setup_db();
        let mgr = PipelineLogManager::new(db_path.clone());

        // Legacy-style record with all new stage timings omitted (None)
        let legacy = PipelineDecisionRecord {
            history_id: Some(1),
            input_length: 10,
            result_type: "PassThrough".to_string(),
            total_elapsed_ms: 42,
            ..Default::default()
        };
        mgr.log_decision(&legacy);

        // Full stage timings record
        let full = PipelineDecisionRecord {
            history_id: Some(2),
            input_length: 25,
            result_type: "PostProcessDisabled".to_string(),
            total_elapsed_ms: 1500,
            capture_ms: Some(1200),
            persist_ms: Some(18),
            asr_ms: Some(280),
            pre_roll_ms: Some(300),
            ..Default::default()
        };
        mgr.log_decision(&full);

        let conn = Connection::open(&db_path).unwrap();
        let row1: (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT capture_ms, persist_ms, asr_ms, pre_roll_ms FROM pipeline_decisions WHERE history_id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row1, (None, None, None, None));

        let row2: (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT capture_ms, persist_ms, asr_ms, pre_roll_ms FROM pipeline_decisions WHERE history_id = 2",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row2, (Some(1200), Some(18), Some(280), Some(300)));
    }

    #[test]
    fn merges_recorded_stage_timings_both_before_and_after_log_decision() {
        let (_dir, db_path) = setup_db();
        let mgr = PipelineLogManager::new(db_path.clone());

        // Case A: stage timings recorded before unified_post_process calls log_decision
        mgr.record_stage_timings(
            10,
            PipelineStageTimings {
                capture_ms: Some(900),
                persist_ms: Some(12),
                asr_ms: Some(310),
                pre_roll_ms: Some(300),
            },
        );
        mgr.log_decision(&PipelineDecisionRecord {
            history_id: Some(10),
            input_length: 15,
            result_type: "SingleModel".to_string(),
            total_elapsed_ms: 420,
            ..Default::default()
        });

        // Case B: log_decision happened first, then stage timings backfilled
        mgr.log_decision(&PipelineDecisionRecord {
            history_id: Some(11),
            input_length: 20,
            result_type: "SingleModel".to_string(),
            total_elapsed_ms: 510,
            ..Default::default()
        });
        mgr.record_stage_timings(
            11,
            PipelineStageTimings {
                capture_ms: Some(1500),
                persist_ms: Some(22),
                asr_ms: Some(400),
                pre_roll_ms: Some(0),
            },
        );

        let conn = Connection::open(&db_path).unwrap();
        let row10: (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT capture_ms, persist_ms, asr_ms, pre_roll_ms FROM pipeline_decisions WHERE history_id = 10",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row10, (Some(900), Some(12), Some(310), Some(300)));

        let row11: (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT capture_ms, persist_ms, asr_ms, pre_roll_ms FROM pipeline_decisions WHERE history_id = 11",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row11, (Some(1500), Some(22), Some(400), Some(0)));
    }
}
