//! SQLite persistence for AI Daily / Weekly / Monthly Work Summary & Task Clusters.

use crate::db::Database;
use crate::error::CoreResult;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCluster {
    pub id: i64,
    pub period_kind: String, // "day" | "week" | "month"
    pub period_key: String,  // e.g. "2026-12-16", "2026-W51", "2026-12"
    pub title: String,
    pub summary: String,
    pub apps: Vec<String>,
    pub entry_ids: Vec<i64>,
    pub entry_count: i64,
    pub total_chars: i64,
    pub status: String, // "active" | "merged"
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryReport {
    pub id: i64,
    pub period_kind: String,
    pub period_key: String,
    pub headline: String,
    pub markdown_body: String,
    pub total_entries: i64,
    pub total_chars: i64,
    pub model_used: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummarySnapshot {
    pub period_kind: String,
    pub period_key: String,
    pub report: Option<SummaryReport>,
    pub clusters: Vec<TaskCluster>,
    pub total_entries: i64,
    pub total_chars: i64,
    pub app_distribution: Vec<(String, i64)>,
}

/// `(title, summary, apps, entry_ids, total_chars)` row tuple for task cluster persistence.
pub type TaskClusterRow = (String, String, Vec<String>, Vec<i64>, i64);

impl Database {
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_summary_report(
        &self,
        period_kind: &str,
        period_key: &str,
        headline: &str,
        markdown_body: &str,
        total_entries: i64,
        total_chars: i64,
        model_used: &str,
    ) -> CoreResult<SummaryReport> {
        let now = Utc::now().timestamp();
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO summary_reports (
                    period_kind, period_key, headline, markdown_body, total_entries, total_chars, model_used, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(period_kind, period_key) DO UPDATE SET
                    headline = excluded.headline,
                    markdown_body = excluded.markdown_body,
                    total_entries = excluded.total_entries,
                    total_chars = excluded.total_chars,
                    model_used = excluded.model_used,
                    updated_at = excluded.updated_at",
                params![
                    period_kind,
                    period_key,
                    headline,
                    markdown_body,
                    total_entries,
                    total_chars,
                    model_used,
                    now
                ],
            )?;
            let row = c.query_row(
                "SELECT id, period_kind, period_key, headline, markdown_body, total_entries, total_chars, model_used, updated_at
                 FROM summary_reports WHERE period_kind = ?1 AND period_key = ?2",
                params![period_kind, period_key],
                |r| {
                    Ok(SummaryReport {
                        id: r.get(0)?,
                        period_kind: r.get(1)?,
                        period_key: r.get(2)?,
                        headline: r.get(3)?,
                        markdown_body: r.get(4)?,
                        total_entries: r.get(5)?,
                        total_chars: r.get(6)?,
                        model_used: r.get(7)?,
                        updated_at: r.get(8)?,
                    })
                },
            )?;
            Ok(row)
        })
    }

    pub fn replace_task_clusters(
        &self,
        period_kind: &str,
        period_key: &str,
        clusters: &[TaskClusterRow],
    ) -> CoreResult<Vec<TaskCluster>> {
        let now = Utc::now().timestamp();
        self.with_conn_mut(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM task_clusters WHERE period_kind = ?1 AND period_key = ?2",
                params![period_kind, period_key],
            )?;
            for (title, summary, apps, entry_ids, total_chars) in clusters {
                let apps_json = serde_json::to_string(apps).unwrap_or_else(|_| "[]".into());
                let ids_json = serde_json::to_string(entry_ids).unwrap_or_else(|_| "[]".into());
                tx.execute(
                    "INSERT INTO task_clusters (
                        period_kind, period_key, title, summary, apps_json, entry_ids_json, entry_count, total_chars, status, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'active', ?9)",
                    params![
                        period_kind,
                        period_key,
                        title,
                        summary,
                        apps_json,
                        ids_json,
                        entry_ids.len() as i64,
                        *total_chars,
                        now
                    ],
                )?;
            }
            tx.commit()?;
            Ok(())
        })?;
        self.list_task_clusters(period_kind, period_key)
    }

    pub fn get_summary_report(
        &self,
        period_kind: &str,
        period_key: &str,
    ) -> CoreResult<Option<SummaryReport>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, period_kind, period_key, headline, markdown_body, total_entries, total_chars, model_used, updated_at
                 FROM summary_reports WHERE period_kind = ?1 AND period_key = ?2",
            )?;
            let mut rows = stmt.query(params![period_kind, period_key])?;
            if let Some(r) = rows.next()? {
                Ok(Some(SummaryReport {
                    id: r.get(0)?,
                    period_kind: r.get(1)?,
                    period_key: r.get(2)?,
                    headline: r.get(3)?,
                    markdown_body: r.get(4)?,
                    total_entries: r.get(5)?,
                    total_chars: r.get(6)?,
                    model_used: r.get(7)?,
                    updated_at: r.get(8)?,
                }))
            } else {
                Ok(None)
            }
        })
    }

    pub fn list_task_clusters(
        &self,
        period_kind: &str,
        period_key: &str,
    ) -> CoreResult<Vec<TaskCluster>> {
        self.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT id, period_kind, period_key, title, summary, apps_json, entry_ids_json, entry_count, total_chars, status, created_at
                 FROM task_clusters
                 WHERE period_kind = ?1 AND period_key = ?2 AND status = 'active'
                 ORDER BY entry_count DESC, id ASC",
            )?;
            let mut out = Vec::new();
            let iter = stmt.query_map(params![period_kind, period_key], |r| {
                let apps_json: String = r.get(5)?;
                let ids_json: String = r.get(6)?;
                Ok(TaskCluster {
                    id: r.get(0)?,
                    period_kind: r.get(1)?,
                    period_key: r.get(2)?,
                    title: r.get(3)?,
                    summary: r.get(4)?,
                    apps: serde_json::from_str(&apps_json).unwrap_or_default(),
                    entry_ids: serde_json::from_str(&ids_json).unwrap_or_default(),
                    entry_count: r.get(7)?,
                    total_chars: r.get(8)?,
                    status: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })?;
            for row in iter {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn delete_task_cluster(&self, cluster_id: i64) -> CoreResult<()> {
        self.with_conn(|c| {
            c.execute(
                "DELETE FROM task_clusters WHERE id = ?1",
                params![cluster_id],
            )?;
            Ok(())
        })
    }

    pub fn merge_task_clusters(
        &self,
        source_id: i64,
        target_id: i64,
        new_title: Option<&str>,
    ) -> CoreResult<()> {
        if source_id == target_id {
            return Ok(());
        }
        self.with_conn_mut(|c| {
            let tx = c.transaction()?;
            let load_one = |tx: &rusqlite::Transaction<'_>,
                            id: i64|
             -> rusqlite::Result<Option<TaskClusterRow>> {
                let mut stmt = tx.prepare(
                    "SELECT title, summary, apps_json, entry_ids_json, total_chars FROM task_clusters WHERE id = ?1",
                )?;
                let mut rows = stmt.query(params![id])?;
                if let Some(r) = rows.next()? {
                    let apps: Vec<String> = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
                    let ids: Vec<i64> = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
                    Ok(Some((r.get(0)?, r.get(1)?, apps, ids, r.get(4)?)))
                } else {
                    Ok(None)
                }
            };

            let Some((s_title, s_sum, s_apps, s_ids, s_chars)) = load_one(&tx, source_id)? else {
                return Ok(());
            };
            let Some((t_title, t_sum, mut t_apps, mut t_ids, t_chars)) = load_one(&tx, target_id)? else {
                return Ok(());
            };

            for a in s_apps {
                if !t_apps.contains(&a) {
                    t_apps.push(a);
                }
            }
            for id in s_ids {
                if !t_ids.contains(&id) {
                    t_ids.push(id);
                }
            }
            let merged_title = new_title
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| format!("{t_title} / {s_title}"));
            let merged_sum = if t_sum.is_empty() {
                s_sum
            } else if s_sum.is_empty() {
                t_sum
            } else {
                format!("{t_sum}\n{s_sum}")
            };

            tx.execute(
                "UPDATE task_clusters SET title = ?1, summary = ?2, apps_json = ?3, entry_ids_json = ?4, entry_count = ?5, total_chars = ?6 WHERE id = ?7",
                params![
                    merged_title,
                    merged_sum,
                    serde_json::to_string(&t_apps).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&t_ids).unwrap_or_else(|_| "[]".into()),
                    t_ids.len() as i64,
                    t_chars + s_chars,
                    target_id
                ],
            )?;
            tx.execute("DELETE FROM task_clusters WHERE id = ?1", params![source_id])?;
            tx.commit()?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_and_merges_summary_reports_and_task_clusters() {
        let db = Database::open_in_memory().unwrap();
        let rep = db
            .upsert_summary_report(
                "day",
                "2026-12-16",
                "架构迭代日",
                "- 完成二期能力",
                12,
                850,
                "sayit-polish-1.7b-q5",
            )
            .unwrap();
        assert_eq!(rep.headline, "架构迭代日");

        let clusters = db
            .replace_task_clusters(
                "day",
                "2026-12-16",
                &[
                    (
                        "前端交互精修".into(),
                        "优化弹窗与快捷键".into(),
                        vec!["Cursor".into()],
                        vec![1, 2],
                        120,
                    ),
                    (
                        "音频管道优化".into(),
                        "修复低增益门限".into(),
                        vec!["cmux".into()],
                        vec![3],
                        80,
                    ),
                ],
            )
            .unwrap();
        assert_eq!(clusters.len(), 2);

        db.merge_task_clusters(clusters[1].id, clusters[0].id, Some("Votype 核心迭代"))
            .unwrap();
        let after = db.list_task_clusters("day", "2026-12-16").unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].title, "Votype 核心迭代");
        assert_eq!(after[0].entry_count, 3);
    }
}
