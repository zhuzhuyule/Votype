use crate::db::Database;
use crate::error::CoreResult;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningRule {
    pub id: i64,
    pub app_scope: String,
    pub wrong_form: String,
    pub right_form: String,
    pub category: String,
    pub confidence: f64,
    pub positive_count: i64,
    pub negative_count: i64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceProfile {
    pub id: i64,
    pub app_scope: String,
    pub summary_text: String,
    pub status: String,
    pub sample_count: i64,
    pub positive_count: i64,
    pub negative_count: i64,
}

impl Database {
    pub fn list_learning_rules(&self, app_scope: Option<&str>) -> CoreResult<Vec<LearningRule>> {
        self.with_conn(|c| {
            let mut out = Vec::new();
            if let Some(scope) = app_scope {
                let mut stmt = c.prepare(
                    "SELECT id, app_scope, wrong_form, right_form, category, confidence, positive_count, negative_count, status
                     FROM learning_rules WHERE app_scope = ?1 AND status = 'active' ORDER BY confidence DESC, positive_count DESC",
                )?;
                for r in stmt.query_map(params![scope], map_rule)? {
                    out.push(r?);
                }
            } else {
                let mut stmt = c.prepare(
                    "SELECT id, app_scope, wrong_form, right_form, category, confidence, positive_count, negative_count, status
                     FROM learning_rules ORDER BY status ASC, confidence DESC",
                )?;
                for r in stmt.query_map([], map_rule)? {
                    out.push(r?);
                }
            }
            Ok(out)
        })
    }

    pub fn list_preference_profiles(&self) -> CoreResult<Vec<PreferenceProfile>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, app_scope, summary_text, status, sample_count, positive_count, negative_count
                 FROM preference_profiles ORDER BY updated_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(PreferenceProfile {
                    id: r.get(0)?,
                    app_scope: r.get(1)?,
                    summary_text: r.get(2)?,
                    status: r.get(3)?,
                    sample_count: r.get(4)?,
                    positive_count: r.get(5)?,
                    negative_count: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn count_learning_samples(&self) -> CoreResult<i64> {
        self.with_conn(|c| {
            Ok(c.query_row("SELECT COUNT(*) FROM learning_samples", [], |r| r.get(0))?)
        })
    }
}

fn map_rule(r: &rusqlite::Row<'_>) -> rusqlite::Result<LearningRule> {
    Ok(LearningRule {
        id: r.get(0)?,
        app_scope: r.get(1)?,
        wrong_form: r.get(2)?,
        right_form: r.get(3)?,
        category: r.get(4)?,
        confidence: r.get(5)?,
        positive_count: r.get(6)?,
        negative_count: r.get(7)?,
        status: r.get(8)?,
    })
}
