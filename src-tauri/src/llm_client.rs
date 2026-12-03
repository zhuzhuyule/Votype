use crate::settings::{PostProcessApiFormat, PostProcessProvider};
use log::{debug, info, warn};
use reqwest::header::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::error::Error as _;

pub(crate) const ANTHROPIC_DEFAULT_MAX_TOKENS: u32 = 4096;

/// Formats a `reqwest::Error` with its root cause chain and timeout/connect classification,
/// avoiding the opaque top-level `"error sending request for url (...)"` message alone.
pub(crate) fn format_reqwest_error(err: &reqwest::Error) -> String {
    let kind = if err.is_timeout() {
        Some("timeout")
    } else if err.is_connect() {
        Some("connection failed")
    } else {
        None
    };

    let mut causes = Vec::new();
    let mut source = err.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !text.is_empty()
            && causes
                .last()
                .map(|last: &String| last != &text)
                .unwrap_or(true)
        {
            causes.push(text);
        }
        source = s.source();
    }

    match (kind, causes.is_empty()) {
        (Some(k), false) => format!("{} ({}): {}", err, k, causes.join(": ")),
        (Some(k), true) => format!("{} ({})", err, k),
        (None, false) => format!("{}: {}", err, causes.join(": ")),
        (None, true) => err.to_string(),
    }
}

/// Returns the completion/messages endpoint URL for the provider's configured API format.
pub(crate) fn completion_endpoint_url(provider: &PostProcessProvider) -> String {
    let base_url = provider.base_url.trim_end_matches('/');
    match provider.api_format {
        PostProcessApiFormat::Anthropic => format!("{}/messages", base_url),
        PostProcessApiFormat::OpenAi => format!("{}/chat/completions", base_url),
        PostProcessApiFormat::Acp => base_url.to_string(),
    }
}

/// Inserts format-required static headers (such as `anthropic-version`).
pub(crate) fn apply_api_format_headers(headers: &mut HeaderMap, api_format: PostProcessApiFormat) {
    if api_format == PostProcessApiFormat::Anthropic {
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    }
}

/// Attaches the provider API key using the header required by `api_format`.
pub(crate) fn apply_auth_header(
    req: reqwest::RequestBuilder,
    api_format: PostProcessApiFormat,
    api_key: &str,
) -> reqwest::RequestBuilder {
    if api_format == PostProcessApiFormat::Anthropic {
        req.header("x-api-key", api_key)
    } else {
        req.bearer_auth(api_key)
    }
}

/// Converts OpenAI-style `{role, content}` messages into an Anthropic Messages API body.
pub(crate) fn build_anthropic_messages_body(
    model: &str,
    messages_json: &[serde_json::Value],
) -> serde_json::Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut non_system: Vec<serde_json::Value> = Vec::new();

    for msg in messages_json {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("");
        let content_str = msg
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .trim();
        if role == "system" || role == "developer" {
            if !content_str.is_empty() {
                system_parts.push(content_str.to_string());
            }
        } else {
            non_system.push(msg.clone());
        }
    }

    if non_system.is_empty() && !system_parts.is_empty() {
        non_system.push(serde_json::json!({
            "role": "user",
            "content": system_parts.join("\n\n"),
        }));
        system_parts.clear();
    }

    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": ANTHROPIC_DEFAULT_MAX_TOKENS,
        "messages": non_system,
    });
    if !system_parts.is_empty() {
        if let Some(obj) = body.as_object_mut() {
            obj.insert(
                "system".to_string(),
                serde_json::Value::String(system_parts.join("\n\n")),
            );
        }
    }
    body
}

/// Extracts `(text, thinking, total_tokens)` from an Anthropic Messages response,
/// rejecting responses truncated by `stop_reason == "max_tokens"`.
pub(crate) fn extract_anthropic_response_fields(
    json_resp: &serde_json::Value,
) -> Result<(String, Option<String>, Option<i64>), String> {
    if json_resp.get("stop_reason").and_then(|v| v.as_str()) == Some("max_tokens") {
        return Err("Anthropic response truncated at max_tokens".to_string());
    }

    let mut text = String::new();
    let mut thinking = String::new();
    if let Some(blocks) = json_resp.get("content").and_then(|c| c.as_array()) {
        for block in blocks {
            match block.get("type").and_then(|t| t.as_str()) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        text.push_str(t);
                    }
                }
                Some("thinking") => {
                    if let Some(t) = block.get("thinking").and_then(|v| v.as_str()) {
                        thinking.push_str(t);
                    }
                }
                _ => {}
            }
        }
    }

    let total_tokens = json_resp.get("usage").and_then(|u| {
        let input = u.get("input_tokens").and_then(|v| v.as_i64()).unwrap_or(0);
        let output = u.get("output_tokens").and_then(|v| v.as_i64()).unwrap_or(0);
        let sum = input + output;
        (sum > 0).then_some(sum)
    });

    let thinking_opt = (!thinking.is_empty()).then_some(thinking);
    Ok((text, thinking_opt, total_tokens))
}

/// Fetch available models from an OpenAI-compatible API
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct FetchedModel {
    /// The canonical model identifier used in API calls (e.g. "gpt-4o").
    pub id: String,
    /// Human-readable label provided by the provider, if any (e.g.
    /// Anthropic exposes `display_name`, some vendors use `name`). Falls
    /// back to `id` when the provider doesn't supply one — upstream code
    /// can always prefer `display_name` and still get a sensible value.
    pub display_name: String,
}

pub async fn fetch_models(
    provider: &PostProcessProvider,
    api_key: String,
    proxy_url: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    if provider.api_format == PostProcessApiFormat::Acp {
        return crate::acp_core::fetch_models(provider).await;
    }

    let base_url = provider.base_url.trim_end_matches('/');
    let endpoint = provider.models_endpoint.as_deref().unwrap_or("/models");
    let url = if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint.to_string()
    } else if endpoint.starts_with('/') {
        format!("{}{}", base_url, endpoint)
    } else {
        format!("{}/{}", base_url, endpoint)
    };

    debug!("[FetchModels] {} (provider={})", url, provider.id);

    // Headers that must be on this request specifically (not shared across
    // providers). anthropic-version is required for Anthropic, ignored otherwise.
    let mut headers = HeaderMap::new();
    apply_api_format_headers(&mut headers, provider.api_format);

    let client = crate::http_client::get_shared_client(proxy_url)?;

    let mut req = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(30))
        .headers(headers);
    if !api_key.is_empty() {
        req = apply_auth_header(req, provider.api_format, &api_key);
    }

    let response = req.send().await.map_err(|e| {
        let detail = format_reqwest_error(&e);
        warn!("[FetchModels] Request failed: {}", detail);
        format!("Failed to fetch models: {}", detail)
    })?;

    let status = response.status();

    if !status.is_success() {
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        warn!("[FetchModels] Error ({}): {}", status, error_text);
        return Err(format!(
            "Model list request failed ({}): {}",
            status, error_text
        ));
    }

    let body_text = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response body: {}", e))?;

    let parsed: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("Failed to parse response JSON: {}", e))?;

    let mut models: Vec<FetchedModel> = Vec::new();

    // Provider response shapes we care about:
    //   OpenAI-compat:  { "data": [ { "id": "gpt-4o", "owned_by": ... } ] }
    //   Anthropic:      { "data": [ { "id": "claude-opus", "display_name": ... } ] }
    //   Bare list:      [ "gpt-4o", "claude-opus" ]
    //   Bare rich list: [ { "id": "...", "name"/"display_name": "..." } ]
    let pick_display = |entry: &serde_json::Value, id: &str| -> String {
        for key in ["display_name", "name", "title", "label"] {
            if let Some(v) = entry.get(key).and_then(|v| v.as_str()) {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
        id.to_string()
    };

    if let Some(data) = parsed.get("data").and_then(|d| d.as_array()) {
        for entry in data {
            if let Some(id) = entry.get("id").and_then(|i| i.as_str()) {
                models.push(FetchedModel {
                    id: id.to_string(),
                    display_name: pick_display(entry, id),
                });
            }
        }
    } else if let Some(array) = parsed.as_array() {
        for entry in array {
            if let Some(model) = entry.as_str() {
                models.push(FetchedModel {
                    id: model.to_string(),
                    display_name: model.to_string(),
                });
            } else if let Some(id) = entry.get("id").and_then(|i| i.as_str()) {
                models.push(FetchedModel {
                    id: id.to_string(),
                    display_name: pick_display(entry, id),
                });
            }
        }
    }

    info!("[FetchModels] Found {} models", models.len());

    Ok(models)
}

#[derive(Debug, Serialize)]
#[allow(dead_code)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
#[allow(dead_code)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChatChoice {
    message: ChatMessageResponse,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChatChoiceMessage {
    content: Option<String>,
    reasoning_content: Option<String>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ChatMessageResponse {
    content: Option<String>,
    reasoning_content: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Type)]
pub struct InferenceResult {
    pub content: Option<String>,
    pub reasoning_content: Option<String>,
    pub duration_ms: Option<i64>,
    pub total_tokens: Option<i64>,
}

#[allow(dead_code)]
pub async fn send_chat_completion(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    prompt: String,
    proxy_url: Option<&str>,
) -> Result<InferenceResult, String> {
    send_chat_completion_with_params(provider, api_key, model, prompt, None, None, proxy_url).await
}

pub async fn send_chat_completion_with_params(
    provider: &PostProcessProvider,
    api_key: String,
    model: &str,
    prompt: String,
    extra_params: Option<&std::collections::HashMap<String, serde_json::Value>>,
    extra_headers: Option<&std::collections::HashMap<String, String>>,
    proxy_url: Option<&str>,
) -> Result<InferenceResult, String> {
    let url = completion_endpoint_url(provider);

    info!("[TestInference] >>> {} model={}", url, model);

    // Headers that go on this request (not the shared client). Authorization is
    // applied via RequestBuilder below so the shared client can be reused.
    let mut headers = HeaderMap::new();
    apply_api_format_headers(&mut headers, provider.api_format);
    // Apply provider-level custom headers
    if let Some(custom) = &provider.custom_headers {
        for (k, v) in custom {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                headers.insert(name, val);
            }
        }
    }
    // Apply model-level extra headers
    if let Some(custom) = extra_headers {
        for (k, v) in custom {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                headers.insert(name, val);
            }
        }
    }

    // Detect thinking model from extra_params to set appropriate timeout
    let is_thinking = extra_params.map_or(false, |p| {
        p.contains_key("thinking")
            || p.contains_key("reasoning_effort")
            || p.get("chat_template_kwargs")
                .and_then(|v| v.get("enable_thinking"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            || p.get("enable_thinking")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
    });
    let timeout_secs = if is_thinking { 120 } else { 30 };

    if provider.api_format == PostProcessApiFormat::Acp {
        let acp_timeout = if is_thinking { 180 } else { 60 };
        let out = crate::acp_core::send_prompt(provider, model, &prompt, acp_timeout).await?;
        info!(
            "[TestInference:ACP] <<< model={} elapsed={:.1}s content_len={} reasoning_len={}",
            model,
            out.duration_ms as f64 / 1000.0,
            out.content.len(),
            out.reasoning.as_ref().map(|r| r.len()).unwrap_or(0)
        );
        return Ok(InferenceResult {
            content: Some(out.content.trim().to_string()),
            reasoning_content: out.reasoning,
            duration_ms: Some(out.duration_ms as i64),
            total_tokens: out.total_tokens,
        });
    }

    let client = crate::http_client::get_shared_client(proxy_url)?;

    let messages_json = vec![serde_json::json!({
        "role": "user",
        "content": prompt,
    })];
    let mut body = match provider.api_format {
        PostProcessApiFormat::Anthropic => build_anthropic_messages_body(model, &messages_json),
        PostProcessApiFormat::OpenAi | PostProcessApiFormat::Acp => serde_json::json!({
            "model": model,
            "messages": messages_json,
        }),
    };

    // Merge extra params if provided
    if let Some(extras) = extra_params {
        if let Some(obj) = body.as_object_mut() {
            for (k, v) in extras {
                obj.insert(k.clone(), v.clone());
            }
        }
    }

    info!(
        "[TestInference] Request body:\n{}",
        serde_json::to_string_pretty(&body).unwrap_or_else(|_| body.to_string())
    );

    let request_start = std::time::Instant::now();

    let mut req = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .headers(headers);
    if !api_key.is_empty() {
        req = apply_auth_header(req, provider.api_format, &api_key);
    }

    let response = req.json(&body).send().await.map_err(|e| {
        let detail = format_reqwest_error(&e);
        warn!("[TestInference] Request failed: {}", detail);
        format!("HTTP request failed: {}", detail)
    })?;

    let status = response.status();

    let body_text = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response body: {}", e))?;

    if !status.is_success() {
        warn!("[ChatCompletion] Error ({}): {}", status, body_text);
        return Err(format!(
            "API request failed with status {}: {}",
            status, body_text
        ));
    }

    // Parse response as raw JSON first to detect thinking fields
    let raw_response: serde_json::Value = serde_json::from_str(&body_text).map_err(|e| {
        warn!("[ChatCompletion] Failed to parse JSON: {}", e);
        format!("Failed to parse API response: {}", e)
    })?;

    // Parse response according to provider API format
    let (content, reasoning_content, total_tokens) = match provider.api_format {
        PostProcessApiFormat::Anthropic => {
            let (text, thinking, tokens) = extract_anthropic_response_fields(&raw_response)?;
            (Some(text), thinking, tokens)
        }
        PostProcessApiFormat::OpenAi | PostProcessApiFormat::Acp => {
            let first_choice = raw_response
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|a| a.first());
            if first_choice
                .and_then(|c| c.get("finish_reason"))
                .and_then(|v| v.as_str())
                == Some("length")
            {
                return Err("API response truncated at finish_reason=length".to_string());
            }
            let message = first_choice.and_then(|c| c.get("message"));
            let content = message
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let reasoning_content = message
                .and_then(|m| {
                    m.get("reasoning_content")
                        .or_else(|| m.get("reasoning"))
                        .or_else(|| m.get("thinking"))
                })
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let total_tokens = raw_response
                .get("usage")
                .and_then(|u| u.get("total_tokens"))
                .and_then(|v| v.as_i64());
            (content, reasoning_content, total_tokens)
        }
    };

    // Also detect <think> tags embedded in content
    let has_think_tags = content
        .as_ref()
        .map(|c| c.contains("<think>") || c.contains("</think>"))
        .unwrap_or(false);

    let has_thinking = reasoning_content.is_some() || has_think_tags;
    let elapsed = request_start.elapsed();

    let content_len = content.as_ref().map(|s| s.len()).unwrap_or(0);
    let reasoning_len = reasoning_content.as_ref().map(|s| s.len()).unwrap_or(0);
    info!(
        "[TestInference] <<< model={} elapsed={:.1}s content_len={} thinking={} reasoning_len={}",
        model,
        elapsed.as_secs_f64(),
        content_len,
        has_thinking,
        reasoning_len
    );
    info!(
        "[TestInference] Response body:\n{}",
        serde_json::to_string_pretty(&raw_response).unwrap_or_else(|_| body_text.clone())
    );

    // Strip <think>...</think> tags from content if present
    let content = content.map(|c| {
        let mut text = c;
        while let Some(start) = text.find("<think>") {
            if let Some(end) = text[start..].find("</think>") {
                text.replace_range(start..start + end + 8, "");
            } else {
                break;
            }
        }
        text.trim().to_string()
    });

    let result = InferenceResult {
        content,
        reasoning_content,
        duration_ms: Some(elapsed.as_millis() as i64),
        total_tokens,
    };

    Ok(result)
}
