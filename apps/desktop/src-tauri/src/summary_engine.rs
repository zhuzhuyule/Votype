//! AI Daily / Weekly / Monthly Work Summary & Task Clustering Engine.
//! Groups dictation history within the requested period by app & topic, uses the active
//! unified LLM to synthesize concise executive summaries (with deterministic zero-failure
//! fallback), and stores reports & editable clusters in SQLite WAL.

use crate::pipeline;
use crate::state::DesktopAppState;
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use std::collections::BTreeMap;
use votype_core::db::history::HistoryEntry;
use votype_core::db::summary::SummarySnapshot;

/// Resolves `(start_ts, end_ts, canonical_period_key)` for `"day" | "week" | "month"`.
pub fn resolve_period_bounds(period_kind: &str, period_key: Option<&str>) -> (i64, i64, String) {
    let today = Local::now().date_naive();
    match period_kind {
        "week" => {
            let anchor = period_key
                .and_then(|k| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok())
                .unwrap_or(today);
            let days_from_mon = anchor.weekday().num_days_from_monday() as i64;
            let start_date = anchor - Duration::days(days_from_mon);
            let end_date = start_date + Duration::days(7);
            let key = format!(
                "{}~{}",
                start_date.format("%Y-%m-%d"),
                (end_date - Duration::days(1)).format("%m-%d")
            );
            (date_start_ts(start_date), date_start_ts(end_date), key)
        }
        "month" => {
            let anchor = period_key
                .and_then(|k| {
                    NaiveDate::parse_from_str(&format!("{k}-01"), "%Y-%m-%d")
                        .ok()
                        .or_else(|| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok())
                })
                .unwrap_or(today);
            let start_date =
                NaiveDate::from_ymd_opt(anchor.year(), anchor.month(), 1).unwrap_or(today);
            let (ny, nm) = if start_date.month() == 12 {
                (start_date.year() + 1, 1)
            } else {
                (start_date.year(), start_date.month() + 1)
            };
            let end_date =
                NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or(start_date + Duration::days(31));
            let key = format!("{:04}-{:02}", start_date.year(), start_date.month());
            (date_start_ts(start_date), date_start_ts(end_date), key)
        }
        _ => {
            let date = period_key
                .and_then(|k| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok())
                .unwrap_or(today);
            let key = date.format("%Y-%m-%d").to_string();
            (
                date_start_ts(date),
                date_start_ts(date + Duration::days(1)),
                key,
            )
        }
    }
}

fn date_start_ts(date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).unwrap();
    Local
        .from_local_datetime(&naive)
        .single()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| naive.and_utc().timestamp())
}

pub fn load_summary_snapshot(
    state: &DesktopAppState,
    period_kind: &str,
    period_key: Option<&str>,
) -> Result<SummarySnapshot, String> {
    let kind = normalize_kind(period_kind);
    let (start_ts, end_ts, key) = resolve_period_bounds(kind, period_key);
    let entries = state
        .db
        .list_history_in_range(start_ts, end_ts, 600)
        .map_err(|e| e.to_string())?;
    let (total_entries, total_chars, app_distribution) = compute_stats(&entries);
    let report = state
        .db
        .get_summary_report(kind, &key)
        .map_err(|e| e.to_string())?;
    let clusters = state
        .db
        .list_task_clusters(kind, &key)
        .map_err(|e| e.to_string())?;

    Ok(SummarySnapshot {
        period_kind: kind.into(),
        period_key: key,
        report,
        clusters,
        total_entries,
        total_chars,
        app_distribution,
    })
}

pub async fn generate_summary_for_period(
    state: &DesktopAppState,
    period_kind: &str,
    period_key: Option<&str>,
) -> Result<SummarySnapshot, String> {
    let kind = normalize_kind(period_kind);
    let (start_ts, end_ts, key) = resolve_period_bounds(kind, period_key);
    let entries = state
        .db
        .list_history_in_range(start_ts, end_ts, 400)
        .map_err(|e| e.to_string())?;

    let (total_entries, total_chars, app_distribution) = compute_stats(&entries);

    if entries.is_empty() {
        let report = state
            .db
            .upsert_summary_report(
                kind,
                &key,
                "该周期暂无听写记录",
                "本时间段内尚未采集到语音听写记录，开始听写后可随时一键生成任务聚类与复盘报告。",
                0,
                0,
                "none",
            )
            .map_err(|e| e.to_string())?;
        let clusters = state
            .db
            .replace_task_clusters(kind, &key, &[])
            .map_err(|e| e.to_string())?;
        return Ok(SummarySnapshot {
            period_kind: kind.into(),
            period_key: key,
            report: Some(report),
            clusters,
            total_entries: 0,
            total_chars: 0,
            app_distribution: Vec::new(),
        });
    }

    // 1. Group entries into thematic clusters by foreground app + coherent sessions
    let mut by_app: BTreeMap<String, Vec<&HistoryEntry>> = BTreeMap::new();
    for e in &entries {
        let app_label = e
            .app_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("通用输入")
            .to_string();
        by_app.entry(app_label).or_default().push(e);
    }

    let mut cluster_rows: Vec<votype_core::db::summary::TaskClusterRow> = Vec::new();
    let mut prompt_digest = String::new();
    for (app_name, group) in &by_app {
        let ids: Vec<i64> = group.iter().map(|e| e.id).collect();
        let chars: i64 = group
            .iter()
            .map(|e| entry_text(e).chars().count() as i64)
            .sum();
        let samples: Vec<String> = group
            .iter()
            .take(5)
            .map(|e| entry_text(e).chars().take(64).collect::<String>())
            .collect();
        let summary_snippet = samples.join("；");
        let cluster_title = format!("{app_name} · {} 条主题记录", group.len());
        cluster_rows.push((
            cluster_title,
            summary_snippet.clone(),
            vec![app_name.clone()],
            ids,
            chars,
        ));
        prompt_digest.push_str(&format!(
            "- [{app_name}]({}条): {}\n",
            group.len(),
            summary_snippet
        ));
    }

    let model_id = state
        .settings
        .read()
        .map(|s| s.active_llm_model_id.clone())
        .unwrap_or_else(|_| "sayit-polish-1.7b-q5".into());

    let period_cn = match kind {
        "week" => "本周",
        "month" => "本月",
        _ => "今日",
    };

    let sys = "你是简洁干练的中文工作复盘助手。根据用户语音听写记录按主题提炼工作总结，用 3~5 条清晰要点列出核心进展与关注事项，不要空话套话，不要使用代码块。";
    let user_msg = format!(
        "请总结{period_cn}（{key}）共 {total_entries} 条、{total_chars} 字的语音听写活动：\n{}",
        prompt_digest.chars().take(1800).collect::<String>()
    );

    let (markdown_body, used_model) =
        match pipeline::run_selected_llm_polish(state, sys, &user_msg).await {
            Ok(text) if text.trim().chars().count() >= 12 => (text.trim().to_string(), model_id),
            _ => {
                // Deterministic clean fallback summary if local/online LLM is unavailable
                let mut fallback = format!("### {period_cn}工作概览（{key}）\n");
                for (title, snippet, _, _, _) in cluster_rows.iter().take(6) {
                    fallback.push_str(&format!("- **{title}**：{snippet}\n"));
                }
                (fallback, "deterministic-local".into())
            }
        };

    let top_app = app_distribution
        .first()
        .map(|(a, _)| a.as_str())
        .unwrap_or("综合");
    let headline = format!("{period_cn}听写 {total_entries} 条 · 聚焦 {top_app}");

    let report = state
        .db
        .upsert_summary_report(
            kind,
            &key,
            &headline,
            &markdown_body,
            total_entries,
            total_chars,
            &used_model,
        )
        .map_err(|e| e.to_string())?;
    let clusters = state
        .db
        .replace_task_clusters(kind, &key, &cluster_rows)
        .map_err(|e| e.to_string())?;

    Ok(SummarySnapshot {
        period_kind: kind.into(),
        period_key: key,
        report: Some(report),
        clusters,
        total_entries,
        total_chars,
        app_distribution,
    })
}

fn normalize_kind(kind: &str) -> &'static str {
    match kind {
        "week" => "week",
        "month" => "month",
        _ => "day",
    }
}

fn entry_text(e: &HistoryEntry) -> &str {
    e.post_processed_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(e.transcription_text.as_str())
}

fn compute_stats(entries: &[HistoryEntry]) -> (i64, i64, Vec<(String, i64)>) {
    let total_entries = entries.len() as i64;
    let mut total_chars = 0i64;
    let mut app_counts: BTreeMap<String, i64> = BTreeMap::new();
    for e in entries {
        total_chars += entry_text(e).chars().count() as i64;
        let app = e
            .app_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("其他")
            .to_string();
        *app_counts.entry(app).or_insert(0) += 1;
    }
    let mut dist: Vec<(String, i64)> = app_counts.into_iter().collect();
    dist.sort_by_key(|a| std::cmp::Reverse(a.1));
    (total_entries, total_chars, dist)
}
