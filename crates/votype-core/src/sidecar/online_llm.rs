//! Online OpenAI / Anthropic-compatible LLM polish & provider connection tester.
//! NEVER logs or exposes raw API keys in errors, debug output, or telemetry.

use crate::cleaner::clean_model_output;
use crate::error::{CoreError, CoreResult};
use crate::settings::{ApiFormat, ProviderConfig};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineLlmResult {
    pub text: String,
    pub latency_ms: u64,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderTestOutcome {
    pub ok: bool,
    pub status_code: u16,
    pub latency_ms: u64,
    pub message: String,
    pub discovered_models: Vec<String>,
}

fn build_http_client() -> CoreResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("Votype-Next/0.1")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(CoreError::from)
}

/// Sends a real polish / rewrite / assistant request to an OpenAI or Anthropic compatible provider.
pub async fn run_online_llm(
    provider: &ProviderConfig,
    api_key: &str,
    model_name: &str,
    system_prompt: &str,
    user_content: &str,
) -> CoreResult<OnlineLlmResult> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(CoreError::InvalidArgument(format!(
            "服务商 {} 尚未配置 API 密钥",
            provider.label
        )));
    }
    let client = build_http_client()?;
    let base = provider.base_url.trim_end_matches('/');
    let started = Instant::now();

    let (url, body) = match provider.api_format {
        ApiFormat::Anthropic => (
            format!("{base}/messages"),
            json!({
                "model": model_name,
                "max_tokens": 1024,
                "system": system_prompt,
                "messages": [{ "role": "user", "content": user_content }]
            }),
        ),
        ApiFormat::OpenAi | ApiFormat::Acp => (
            format!("{base}/chat/completions"),
            json!({
                "model": model_name,
                "temperature": 0.2,
                "messages": [
                    { "role": "system", "content": system_prompt },
                    { "role": "user", "content": user_content }
                ]
            }),
        ),
    };

    let mut req = client.post(&url).json(&body);
    match provider.api_format {
        ApiFormat::Anthropic => {
            req = req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01");
        }
        ApiFormat::OpenAi | ApiFormat::Acp => {
            req = req.bearer_auth(key);
        }
    }
    for (k, v) in &provider.custom_headers {
        req = req.header(k, v);
    }

    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Sidecar(format!(
            "在线模型请求失败（HTTP {}）",
            status.as_u16()
        )));
    }

    let payload: Value = resp.json().await?;
    let raw_text = extract_response_text(&payload, provider.api_format)
        .ok_or_else(|| CoreError::Sidecar("在线模型未返回有效文本内容".into()))?;

    Ok(OnlineLlmResult {
        text: clean_model_output(&raw_text),
        latency_ms: started.elapsed().as_millis() as u64,
        model: model_name.to_string(),
    })
}

/// Tests provider connectivity (and discovers available models if `/models` is supported).
pub async fn test_provider_connection(
    provider: &ProviderConfig,
    api_key: &str,
) -> CoreResult<ProviderTestOutcome> {
    let key = api_key.trim();
    if key.is_empty() {
        return Ok(ProviderTestOutcome {
            ok: false,
            status_code: 0,
            latency_ms: 0,
            message: "请先录入有效的 API Key".into(),
            discovered_models: Vec::new(),
        });
    }
    let client = build_http_client()?;
    let base = provider.base_url.trim_end_matches('/');
    let endpoint = provider
        .models_endpoint
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("/models");
    let url = if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint.to_string()
    } else {
        format!("{base}/{}", endpoint.trim_start_matches('/'))
    };

    let started = Instant::now();
    let mut req = client.get(&url);
    match provider.api_format {
        ApiFormat::Anthropic => {
            req = req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01");
        }
        ApiFormat::OpenAi | ApiFormat::Acp => {
            req = req.bearer_auth(key);
        }
    }
    for (k, v) in &provider.custom_headers {
        req = req.header(k, v);
    }

    match req.send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            let latency_ms = started.elapsed().as_millis() as u64;
            if !resp.status().is_success() {
                return Ok(ProviderTestOutcome {
                    ok: false,
                    status_code: code,
                    latency_ms,
                    message: format!("鉴权或接口返回 HTTP {code}"),
                    discovered_models: Vec::new(),
                });
            }
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            let models: Vec<String> = body
                .get("data")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from))
                        .take(30)
                        .collect()
                })
                .unwrap_or_default();
            Ok(ProviderTestOutcome {
                ok: true,
                status_code: code,
                latency_ms,
                message: format!("连通成功（发现 {} 个模型）", models.len()),
                discovered_models: models,
            })
        }
        Err(err) => Ok(ProviderTestOutcome {
            ok: false,
            status_code: 0,
            latency_ms: started.elapsed().as_millis() as u64,
            message: format!("网络请求失败: {err}"),
            discovered_models: Vec::new(),
        }),
    }
}

fn extract_response_text(payload: &Value, format: ApiFormat) -> Option<String> {
    match format {
        ApiFormat::Anthropic => payload
            .get("content")
            .and_then(Value::as_array)
            .and_then(|arr| {
                let joined: String = arr
                    .iter()
                    .filter_map(|item| item.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("");
                (!joined.trim().is_empty()).then_some(joined)
            }),
        ApiFormat::OpenAi | ApiFormat::Acp => payload
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .map(String::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_openai_and_anthropic_payloads() {
        let oa = json!({
            "choices": [{ "message": { "content": "<think>plan</think>你好世界。" } }]
        });
        assert_eq!(
            clean_model_output(&extract_response_text(&oa, ApiFormat::OpenAi).unwrap()),
            "你好世界。"
        );

        let ant = json!({
            "content": [{ "type": "text", "text": "优化完成。" }]
        });
        assert_eq!(
            extract_response_text(&ant, ApiFormat::Anthropic).unwrap(),
            "优化完成。"
        );
    }
}
