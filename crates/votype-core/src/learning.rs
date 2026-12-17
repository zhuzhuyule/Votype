//! Post-insert correction learning & per-app `PreferenceProfile` synthesis.
//! - Redacts sensitive text prior to persistence.
//! - Rejects broad rewrites (> 3 diff ops or > 48 chars per side).
//! - Synthesizes `draft` profiles only (never auto-activates without explicit confirmation).
//! - Negative feedback automatically disables rules (>= 2) or rejects profiles (>= 3).

use crate::db::Database;
use crate::error::CoreResult;
use crate::redact::redact_sensitive_text;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use std::collections::HashSet;

pub const SUMMARY_MIN_SAMPLES: i64 = 10;
pub const SUMMARY_MIN_ENTRIES: i64 = 5;
pub const MAX_PROMPT_RULES: usize = 20;
pub const RULE_TRAILING_PERIOD_WRONG: &str = "__TRAILING_PERIOD__";
pub const RULE_TRAILING_PERIOD_OMIT: &str = "__OMIT__";
pub const PUNCTUATION_LEARN_THRESHOLD: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffReplacement {
    pub wrong: String,
    pub right: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedOutcome {
    pub sample_id: i64,
    pub learned_words: Vec<DiffReplacement>,
    pub learned_omit_trailing_period: bool,
}

pub fn app_scope_key(app_name: &str) -> String {
    let trimmed = app_name.trim();
    if trimmed.is_empty() {
        "global".into()
    } else {
        format!("app:{trimmed}")
    }
}

/// Extracts tight word/phrase replacements between raw inserted text and user-edited text.
/// Returns `None` if identical or if the change is a broad rewrite rather than a correction.
pub fn extract_correction_ops(raw: &str, edited: &str) -> Option<Vec<DiffReplacement>> {
    let raw_t = raw.trim();
    let edit_t = edited.trim();
    if raw_t.is_empty() || edit_t.is_empty() || raw_t == edit_t {
        return None;
    }

    let diff = TextDiff::from_words(raw_t, edit_t);
    let mut ops = Vec::new();
    let mut pending_del = String::new();
    let mut pending_ins = String::new();

    let flush = |del: &mut String, ins: &mut String, out: &mut Vec<DiffReplacement>| {
        let w = del.trim();
        let r = ins.trim();
        if !w.is_empty() && !r.is_empty() && w != r {
            out.push(DiffReplacement {
                wrong: w.to_string(),
                right: r.to_string(),
            });
        }
        del.clear();
        ins.clear();
    };

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Delete => pending_del.push_str(change.value()),
            ChangeTag::Insert => pending_ins.push_str(change.value()),
            ChangeTag::Equal => flush(&mut pending_del, &mut pending_ins, &mut ops),
        }
    }
    flush(&mut pending_del, &mut pending_ins, &mut ops);

    if ops.is_empty() || ops.len() > 3 {
        return None;
    }
    if ops
        .iter()
        .any(|o| o.wrong.chars().count() > 48 || o.right.chars().count() > 48)
    {
        return None;
    }
    Some(ops)
}

/// Detects whether the user intentionally removed a trailing period (`。` or single `.`)
/// from the inserted utterance (common in IM / terminal / AI chat apps).
pub fn detect_trailing_period_omission(raw: &str, edited: &str) -> bool {
    let raw_t = raw.trim();
    let edit_t = edited.trim();
    if raw_t.chars().count() < 3 || edit_t.is_empty() || raw_t == edit_t {
        return false;
    }
    let stripped = if let Some(s) = raw_t.strip_suffix('。') {
        s
    } else if raw_t.ends_with('.') && !raw_t.ends_with("..") {
        &raw_t[..raw_t.len() - 1]
    } else {
        return false;
    };
    if edit_t.ends_with('。') || edit_t.ends_with('.') {
        return false;
    }
    let stripped_t = stripped.trim();
    if stripped_t == edit_t {
        return true;
    }
    // Also accept when user edited 1-2 words AND deleted the trailing period
    extract_correction_ops(stripped_t, edit_t).is_some()
}

/// Records a sanitized post-insert / review correction sample and updates learned word &
/// punctuation rules. Returns rich details so the UI can show a subtle "learned" feedback cue.
pub fn record_correction_sample_detailed(
    db: &Database,
    history_id: Option<i64>,
    app_name: &str,
    raw_text: &str,
    edited_text: &str,
    sample_kind: &str,
) -> CoreResult<Option<LearnedOutcome>> {
    let safe_raw = redact_sensitive_text(raw_text);
    let safe_edited = redact_sensitive_text(edited_text);
    let omit_period = detect_trailing_period_omission(&safe_raw, &safe_edited);
    let ops = extract_correction_ops(&safe_raw, &safe_edited).unwrap_or_default();

    if ops.is_empty() && !omit_period {
        return Ok(None);
    }

    let ops_json = serde_json::to_string(&ops)?;
    let now = Utc::now().timestamp();
    let scope = app_scope_key(app_name);

    let res = db.with_conn(|c| {
        c.execute(
            "INSERT INTO learning_samples (history_id, app_name, raw_text, edited_text, diff_ops_json, sample_kind, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![history_id, app_name.trim(), safe_raw, safe_edited, ops_json, sample_kind, now],
        )?;
        let sample_id = c.last_insert_rowid();

        for op in &ops {
            c.execute(
                "INSERT INTO learning_rules (app_scope, wrong_form, right_form, category, confidence, positive_count, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'correction', 0.65, 1, 'active', ?4, ?4)
                 ON CONFLICT(app_scope, wrong_form, right_form) DO UPDATE SET
                   positive_count = learning_rules.positive_count + 1,
                   confidence = MIN(0.99, learning_rules.confidence + 0.08),
                   updated_at = excluded.updated_at",
                params![scope, op.wrong, op.right, now],
            )?;
        }

        if omit_period {
            c.execute(
                "INSERT INTO learning_rules (app_scope, wrong_form, right_form, category, confidence, positive_count, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'punctuation', 0.65, 1, 'active', ?4, ?4)
                 ON CONFLICT(app_scope, wrong_form, right_form) DO UPDATE SET
                   positive_count = learning_rules.positive_count + 1,
                   confidence = MIN(0.99, learning_rules.confidence + 0.12),
                   updated_at = excluded.updated_at",
                params![scope, RULE_TRAILING_PERIOD_WRONG, RULE_TRAILING_PERIOD_OMIT, now],
            )?;
        }

        Ok(Some(LearnedOutcome {
            sample_id,
            learned_words: ops,
            learned_omit_trailing_period: omit_period,
        }))
    })?;
    db.bump_vocab_version();
    Ok(res)
}

/// Records a sanitized post-insert / review correction sample and updates learned rules.
pub fn record_correction_sample(
    db: &Database,
    history_id: Option<i64>,
    app_name: &str,
    raw_text: &str,
    edited_text: &str,
    sample_kind: &str,
) -> CoreResult<Option<i64>> {
    Ok(record_correction_sample_detailed(
        db,
        history_id,
        app_name,
        raw_text,
        edited_text,
        sample_kind,
    )?
    .map(|o| o.sample_id))
}

/// Returns true once the user has repeatedly removed trailing periods (>= 2 times) in this app.
pub fn should_omit_trailing_period(db: &Database, app_name: &str) -> bool {
    let scope = app_scope_key(app_name);
    for sc in [scope.as_str(), "global"] {
        let matched = db
            .with_conn(|c| {
                let mut stmt = c.prepare(
                    "SELECT positive_count FROM learning_rules
                     WHERE app_scope = ?1
                       AND category = 'punctuation'
                       AND wrong_form = ?2
                       AND right_form = ?3
                       AND status = 'active'
                     LIMIT 1",
                )?;
                let mut rows = stmt.query(params![
                    sc,
                    RULE_TRAILING_PERIOD_WRONG,
                    RULE_TRAILING_PERIOD_OMIT
                ])?;
                if let Some(row) = rows.next()? {
                    let count: i64 = row.get(0)?;
                    Ok(count >= PUNCTUATION_LEARN_THRESHOLD)
                } else {
                    Ok(false)
                }
            })
            .unwrap_or(false);
        if matched {
            return true;
        }
    }
    false
}

/// Applies learned per-app punctuation preferences (currently trailing-period omission)
/// deterministically after LLM polishing without altering internal punctuation or ellipses.
pub fn apply_learned_punctuation(db: &Database, app_name: &str, text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || !should_omit_trailing_period(db, app_name) {
        return trimmed.to_string();
    }
    if let Some(stripped) = trimmed.strip_suffix('。') {
        return stripped.trim_end().to_string();
    }
    if trimmed.ends_with('.') && !trimmed.ends_with("..") {
        let without = &trimmed[..trimmed.len() - 1];
        if without
            .chars()
            .last()
            .is_some_and(|c| !c.is_ascii_digit() && c != '.')
        {
            return without.trim_end().to_string();
        }
    }
    trimmed.to_string()
}

/// Synthesizes a `draft` PreferenceProfile once an app scope crosses the readiness gate.
/// Never auto-activates — user must explicitly call `confirm_preference_profile`.
pub fn synthesize_preference_profile_if_ready(
    db: &Database,
    app_name: &str,
) -> CoreResult<Option<String>> {
    let scope = app_scope_key(app_name);
    let app_trim = app_name.trim();
    let now = Utc::now().timestamp();

    db.with_conn(|c| {
        let sample_count: i64 = c.query_row(
            "SELECT COUNT(*) FROM learning_samples WHERE app_name = ?1",
            params![app_trim],
            |r| r.get(0),
        )?;
        let distinct_entries: i64 = c.query_row(
            "SELECT COUNT(DISTINCT COALESCE(history_id, -id)) FROM learning_samples WHERE app_name = ?1",
            params![app_trim],
            |r| r.get(0),
        )?;

        if sample_count < SUMMARY_MIN_SAMPLES || distinct_entries < SUMMARY_MIN_ENTRIES {
            return Ok(None);
        }

        let mut stmt = c.prepare(
            "SELECT wrong_form, right_form FROM learning_rules
             WHERE app_scope = ?1 AND status = 'active'
             ORDER BY positive_count DESC, confidence DESC LIMIT 8",
        )?;
        let pairs: Vec<(String, String)> = stmt
            .query_map(params![scope], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;

        let summary = if pairs.is_empty() {
            format!("基于 {sample_count} 次改写样本生成的应用偏好草稿（{scope}）。")
        } else {
            let formatted: Vec<String> = pairs
                .iter()
                .map(|(w, r)| format!("「{w}」→「{r}」"))
                .collect();
            format!("偏好纠错习惯（{scope}）：{}", formatted.join("、"))
        };

        c.execute(
            "INSERT INTO preference_profiles (app_scope, summary_text, status, sample_count, last_summarized_at, updated_at)
             VALUES (?1, ?2, 'draft', ?3, ?4, ?4)
             ON CONFLICT(app_scope) DO UPDATE SET
               summary_text = excluded.summary_text,
               sample_count = excluded.sample_count,
               last_summarized_at = excluded.last_summarized_at,
               updated_at = excluded.updated_at",
            params![scope, summary, sample_count, now],
        )?;
        Ok(Some(summary))
    })
}

pub fn confirm_preference_profile(db: &Database, app_scope: &str) -> CoreResult<()> {
    let now = Utc::now().timestamp();
    db.with_conn(|c| {
        c.execute(
            "UPDATE preference_profiles SET status = 'active', confirmed_at = ?2, updated_at = ?2
             WHERE app_scope = ?1",
            params![app_scope, now],
        )?;
        Ok(())
    })
}

pub fn record_rule_feedback(db: &Database, rule_id: i64, positive: bool) -> CoreResult<()> {
    let now = Utc::now().timestamp();
    db.with_conn(|c| {
        if positive {
            c.execute(
                "UPDATE learning_rules SET positive_count = positive_count + 1, confidence = MIN(0.99, confidence + 0.05), updated_at = ?2 WHERE id = ?1",
                params![rule_id, now],
            )?;
        } else {
            c.execute(
                "UPDATE learning_rules
                 SET negative_count = negative_count + 1,
                     status = CASE WHEN negative_count + 1 >= 2 THEN 'disabled' ELSE status END,
                     updated_at = ?2
                 WHERE id = ?1",
                params![rule_id, now],
            )?;
        }
        Ok(())
    })?;
    db.bump_vocab_version();
    Ok(())
}

pub fn record_profile_feedback(db: &Database, app_scope: &str, positive: bool) -> CoreResult<()> {
    let now = Utc::now().timestamp();
    db.with_conn(|c| {
        if positive {
            c.execute(
                "UPDATE preference_profiles SET positive_count = positive_count + 1, updated_at = ?2 WHERE app_scope = ?1",
                params![app_scope, now],
            )?;
        } else {
            c.execute(
                "UPDATE preference_profiles
                 SET negative_count = negative_count + 1,
                     status = CASE WHEN negative_count + 1 >= 3 THEN 'rejected' ELSE status END,
                     updated_at = ?2
                 WHERE app_scope = ?1",
                params![app_scope, now],
            )?;
        }
        Ok(())
    })
}

/// Builds prompt preference injection with `app:<name>` taking priority over `global`.
pub fn build_prompt_preference_context(db: &Database, app_name: &str) -> CoreResult<String> {
    let scope = app_scope_key(app_name);
    let mut lines = Vec::new();
    let mut seen_wrong = HashSet::new();

    // Active confirmed profile first (app-specific, then global)
    for sc in [&scope, "global"] {
        let profile: Option<String> = db.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT summary_text FROM preference_profiles WHERE app_scope = ?1 AND status = 'active'",
            )?;
            let mut rows = stmt.query(params![sc])?;
            if let Some(row) = rows.next()? {
                Ok(Some(row.get(0)?))
            } else {
                Ok(None)
            }
        })?;
        if let Some(text) = profile {
            lines.push(format!("[偏好画像 {sc}] {text}"));
        }
    }

    // Active learned rules (`app:<name>` overrides `global` for same wrong_form)
    let mut rules_added = 0usize;
    let mut punct_added = false;
    for sc in [&scope, "global"] {
        let rules = db.list_learning_rules(Some(sc))?;
        for rule in rules {
            if rules_added >= MAX_PROMPT_RULES {
                break;
            }
            if rule.category == "punctuation" && rule.wrong_form == RULE_TRAILING_PERIOD_WRONG {
                if !punct_added && rule.positive_count >= PUNCTUATION_LEARN_THRESHOLD {
                    lines.push("- 标点偏好：该应用习惯省略句尾句号，请勿在末尾添加句号。".into());
                    punct_added = true;
                }
                continue;
            }
            if seen_wrong.insert(rule.wrong_form.clone()) {
                lines.push(format!("- {} => {}", rule.wrong_form, rule.right_form));
                rules_added += 1;
            }
        }
    }

    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learning_lifecycle_redacts_synthesizes_draft_and_respects_feedback() {
        let db = Database::open_in_memory().unwrap();
        for i in 0..SUMMARY_MIN_SAMPLES {
            let id = record_correction_sample(
                &db,
                Some(i + 1),
                "Cursor",
                "请检查 get way 配置 sk-proj-SecretKey1234567890123456",
                "请检查 Gateway 配置 sk-proj-SecretKey1234567890123456",
                "post_insert",
            )
            .unwrap();
            assert!(id.is_some());
        }

        // Verify secret never persisted in DB
        let raw_in_db: String = db
            .with_conn(|c| {
                Ok(
                    c.query_row("SELECT raw_text FROM learning_samples LIMIT 1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert!(!raw_in_db.contains("SecretKey1234567890123456"));

        let draft = synthesize_preference_profile_if_ready(&db, "Cursor")
            .unwrap()
            .expect("should synthesize draft");
        assert!(draft.contains("app:Cursor"));

        // Draft is NOT injected until confirmed
        let ctx_before = build_prompt_preference_context(&db, "Cursor").unwrap();
        assert!(!ctx_before.contains("[偏好画像 app:Cursor]"));
        assert!(ctx_before.contains("get way => Gateway"));

        confirm_preference_profile(&db, "app:Cursor").unwrap();
        let ctx_after = build_prompt_preference_context(&db, "Cursor").unwrap();
        assert!(ctx_after.contains("[偏好画像 app:Cursor]"));

        // 2 negative feedbacks auto-disable the rule
        let rules = db.list_learning_rules(Some("app:Cursor")).unwrap();
        let rid = rules[0].id;
        record_rule_feedback(&db, rid, false).unwrap();
        record_rule_feedback(&db, rid, false).unwrap();
        assert!(db
            .list_learning_rules(Some("app:Cursor"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn learns_per_app_trailing_period_omission_after_two_edits() {
        let db = Database::open_in_memory().unwrap();
        assert!(!should_omit_trailing_period(&db, "WeChat"));

        let first = record_correction_sample_detailed(
            &db,
            Some(1),
            "WeChat",
            "晚上一起吃饭吧。",
            "晚上一起吃饭吧",
            "post_insert",
        )
        .unwrap()
        .expect("first period deletion should be recorded");
        assert!(first.learned_omit_trailing_period);
        assert!(!should_omit_trailing_period(&db, "WeChat"));

        let second = record_correction_sample_detailed(
            &db,
            Some(2),
            "WeChat",
            "等我十分钟就到。",
            "等我十分钟就到",
            "post_insert",
        )
        .unwrap()
        .expect("second period deletion should activate rule");
        assert!(second.learned_omit_trailing_period);
        assert!(should_omit_trailing_period(&db, "WeChat"));
        assert!(!should_omit_trailing_period(&db, "Obsidian"));

        assert_eq!(
            apply_learned_punctuation(&db, "WeChat", "好的，马上发你。"),
            "好的，马上发你"
        );
        assert_eq!(
            apply_learned_punctuation(&db, "WeChat", "好的..."),
            "好的..."
        );
        assert_eq!(
            apply_learned_punctuation(&db, "Obsidian", "好的，马上发你。"),
            "好的，马上发你。"
        );
        let ctx = build_prompt_preference_context(&db, "WeChat").unwrap();
        assert!(ctx.contains("省略句尾句号"));
    }
}
