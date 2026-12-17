//! Press-to-warm parallel preheat DAG orchestrator.
//! When the user presses the dictation trigger, four independent preheat branches run
//! concurrently via `tokio::join!`:
//!   1. Audio preroll drain (250 ms circular pre-buffer)
//!   2. Screen context & Vision OCR hotword extraction
//!   3. Local LLM KV-cache prefix pre-warming (`warm_prefix`)
//!   4. ASR session warm / stream initialization

use crate::screen_vocab::{extract_screen_hotwords, ScreenVocabInput, ScreenVocabResult};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreheatTelemetry {
    pub total_ms: u64,
    pub audio_preroll_ms: u64,
    pub audio_preroll_samples: usize,
    pub screen_context_ms: u64,
    pub llm_warm_prefix_ms: u64,
    pub llm_prefix_hit: bool,
    pub asr_ready_ms: u64,
    pub skipped_cloud_pre_router: bool,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PreheatOutcome {
    pub preroll_samples: Vec<f32>,
    pub screen_hotwords: ScreenVocabResult,
    pub asr_session_ready: bool,
    pub llm_warm_ok: bool,
    pub telemetry: PreheatTelemetry,
}

/// Runs the press-to-warm DAG branches in parallel and collects per-stage timing telemetry.
pub async fn run_press_to_warm_dag<FAudio, FScreen, FLlm, FAsr>(
    cancel: Arc<AtomicBool>,
    skipped_cloud_pre_router: bool,
    audio_task: FAudio,
    screen_task: FScreen,
    llm_warm_task: FLlm,
    asr_ready_task: FAsr,
) -> PreheatOutcome
where
    FAudio: Future<Output = Vec<f32>>,
    FScreen: Future<Output = Option<ScreenVocabInput>>,
    FLlm: Future<Output = (bool, bool)>,
    FAsr: Future<Output = bool>,
{
    let started = Instant::now();

    let audio_fut = async {
        let t = Instant::now();
        let samples = audio_task.await;
        (samples, t.elapsed().as_millis() as u64)
    };
    let screen_fut = async {
        let t = Instant::now();
        let vocab = screen_task
            .await
            .map(|inp| extract_screen_hotwords(&inp))
            .unwrap_or_default();
        (vocab, t.elapsed().as_millis() as u64)
    };
    let llm_fut = async {
        let t = Instant::now();
        let (ok, hit) = llm_warm_task.await;
        (ok, hit, t.elapsed().as_millis() as u64)
    };
    let asr_fut = async {
        let t = Instant::now();
        let ready = asr_ready_task.await;
        (ready, t.elapsed().as_millis() as u64)
    };

    let (
        (preroll_samples, audio_preroll_ms),
        (screen_hotwords, screen_context_ms),
        (llm_warm_ok, llm_prefix_hit, llm_warm_prefix_ms),
        (asr_session_ready, asr_ready_ms),
    ) = tokio::join!(audio_fut, screen_fut, llm_fut, asr_fut);

    let telemetry = PreheatTelemetry {
        total_ms: started.elapsed().as_millis() as u64,
        audio_preroll_ms,
        audio_preroll_samples: preroll_samples.len(),
        screen_context_ms,
        llm_warm_prefix_ms,
        llm_prefix_hit,
        asr_ready_ms,
        skipped_cloud_pre_router,
        cancelled: cancel.load(Ordering::SeqCst),
    };

    PreheatOutcome {
        preroll_samples,
        screen_hotwords,
        asr_session_ready,
        llm_warm_ok,
        telemetry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn parallel_dag_runs_all_branches_concurrently() {
        let cancel = Arc::new(AtomicBool::new(false));
        let out = run_press_to_warm_dag(
            cancel,
            true,
            async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                vec![0.1f32; 4000]
            },
            async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                Some(ScreenVocabInput {
                    app_name: Some("Cursor".into()),
                    window_title: Some("Votype - Cursor".into()),
                    selection_text: None,
                    screen_body_text: "Kubernetes GraphQL 【架构评审】".into(),
                })
            },
            async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                (true, true)
            },
            async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                true
            },
        )
        .await;

        assert_eq!(out.preroll_samples.len(), 4000);
        assert!(out.asr_session_ready);
        assert!(out.llm_warm_ok);
        assert!(out.telemetry.llm_prefix_hit);
        assert!(out.telemetry.skipped_cloud_pre_router);
        assert!(!out.screen_hotwords.is_empty());
        // Concurrent execution of 4x 25ms tasks should stay well below 90ms
        assert!(out.telemetry.total_ms < 90);
    }
}
