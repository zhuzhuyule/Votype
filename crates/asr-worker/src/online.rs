//! Online OpenAI / DashScope-compatible multipart HTTP ASR client inside `votype-asr`.

use anyhow::{bail, Result};
use reqwest::multipart::{Form, Part};
use std::path::Path;
use std::time::Duration;
use votype_core::protocol::TranscriptDelta;

pub async fn transcribe_online(
    endpoint_url: &str,
    api_key: &str,
    model_id: &str,
    audio_path: &Path,
    language: Option<&str>,
) -> Result<TranscriptDelta> {
    let bytes = tokio::fs::read(audio_path).await?;
    let file_name = audio_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audio.wav")
        .to_string();

    let mut form = Form::new()
        .text("model", model_id.to_string())
        .part("file", Part::bytes(bytes).file_name(file_name));
    if let Some(lang) = language.filter(|l| !l.is_empty() && *l != "auto") {
        form = form.text("language", lang.to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent("Votype-Next-ASR/0.1")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()?;

    let resp = client
        .post(endpoint_url)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await?;

    if !resp.status().is_success() {
        bail!("online ASR failed with HTTP {}", resp.status().as_u16());
    }

    let body: serde_json::Value = resp.json().await?;
    let text = body["text"].as_str().unwrap_or("").trim().to_string();
    Ok(TranscriptDelta {
        committed: text,
        tentative: String::new(),
        is_final: true,
        revision: 1,
        language: language.map(String::from),
    })
}
