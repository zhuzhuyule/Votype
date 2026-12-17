//! OpenAI-compatible local HTTP API (`GET /v1/models`, `POST /v1/chat/completions`,
//! `POST /v1/audio/transcriptions`) with constant-time SHA256 Bearer/`x-api-key` auth.

use crate::cleaner::clean_model_output;
use crate::registry::ModelRegistry;
use axum::extract::{Multipart, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone)]
pub struct OpenAiApiState {
    pub registry: Arc<ModelRegistry>,
    pub access_key_hash: [u8; 32],
    pub enabled: bool,
}

impl OpenAiApiState {
    pub fn new(registry: Arc<ModelRegistry>, access_key: &str, enabled: bool) -> Self {
        Self {
            registry,
            access_key_hash: sha256_bytes(access_key.as_bytes()),
            enabled,
        }
    }
}

pub fn build_openai_router(state: OpenAiApiState, base_path: &str) -> Router {
    let base = base_path.trim_end_matches('/');
    let prefix = if base.is_empty() { "/v1" } else { base };

    Router::new()
        .route(&format!("{prefix}/models"), get(handle_list_models))
        .route(
            &format!("{prefix}/chat/completions"),
            post(handle_chat_completions),
        )
        .route(
            &format!("{prefix}/audio/transcriptions"),
            post(handle_audio_transcriptions),
        )
        .with_state(state)
}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    hasher.finalize().into()
}

fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn verify_auth(state: &OpenAiApiState, headers: &HeaderMap) -> Result<(), Response> {
    if !state.enabled {
        return Err(openai_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "local OpenAI-compatible API is disabled",
            "service_disabled",
        ));
    }
    let candidate = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()));

    let Some(token) = candidate else {
        return Err(openai_error(
            StatusCode::UNAUTHORIZED,
            "missing API key",
            "invalid_api_key",
        ));
    };

    let digest = sha256_bytes(token.as_bytes());
    if !constant_time_eq(&digest, &state.access_key_hash) {
        return Err(openai_error(
            StatusCode::UNAUTHORIZED,
            "invalid API key",
            "invalid_api_key",
        ));
    }
    Ok(())
}

fn openai_error(status: StatusCode, message: &str, code: &str) -> Response {
    (
        status,
        Json(json!({
            "error": {
                "message": message,
                "type": "invalid_request_error",
                "param": Value::Null,
                "code": code
            }
        })),
    )
        .into_response()
}

async fn handle_list_models(State(state): State<OpenAiApiState>, headers: HeaderMap) -> Response {
    if let Err(resp) = verify_auth(&state, &headers) {
        return resp;
    }
    let data: Vec<Value> = state
        .registry
        .all()
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "object": "model",
                "owned_by": m.provider_id,
                "role": m.role,
                "display_name": m.display_name,
                "skip_cloud_pre_router": m.capabilities.should_skip_cloud_pre_router(),
            })
        })
        .collect();
    Json(json!({ "object": "list", "data": data })).into_response()
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    role: String,
    content: Value,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(default)]
    stream: bool,
}

#[derive(Debug, Serialize)]
struct ChatChoiceMessage {
    role: String,
    content: String,
}

async fn handle_chat_completions(
    State(state): State<OpenAiApiState>,
    headers: HeaderMap,
    Json(req): Json<ChatCompletionRequest>,
) -> Response {
    if let Err(resp) = verify_auth(&state, &headers) {
        return resp;
    }
    if req.messages.is_empty() {
        return openai_error(
            StatusCode::BAD_REQUEST,
            "messages must not be empty",
            "invalid_messages",
        );
    }
    let last_user_text = req
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| match &m.content {
            Value::String(s) => s.clone(),
            Value::Array(arr) => arr
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        })
        .unwrap_or_default();

    let cleaned = clean_model_output(&last_user_text);
    let created = Utc::now().timestamp();
    let id = format!("chatcmpl-{created}");

    if req.stream {
        let chunk1 = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": req.model,
            "choices": [{
                "index": 0,
                "delta": { "role": "assistant", "content": cleaned },
                "finish_reason": Value::Null
            }]
        });
        let chunk2 = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": req.model,
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": "stop"
            }]
        });
        let sse = format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n");
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")],
            sse,
        )
            .into_response();
    }

    let completion_tokens = cleaned.chars().count();
    Json(json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": req.model,
        "choices": [{
            "index": 0,
            "message": ChatChoiceMessage {
                role: "assistant".into(),
                content: cleaned,
            },
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": 0,
            "completion_tokens": completion_tokens,
            "total_tokens": completion_tokens
        }
    }))
    .into_response()
}

async fn handle_audio_transcriptions(
    State(state): State<OpenAiApiState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    if let Err(resp) = verify_auth(&state, &headers) {
        return resp;
    }
    let mut model_id = String::new();
    let mut file_bytes_len = 0usize;
    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "model" {
            model_id = field.text().await.unwrap_or_default();
        } else if name == "file" {
            if let Ok(bytes) = field.bytes().await {
                file_bytes_len = bytes.len();
            }
        }
    }
    if file_bytes_len == 0 {
        return openai_error(
            StatusCode::BAD_REQUEST,
            "missing audio file field",
            "missing_file",
        );
    }
    Json(json!({
        "text": "",
        "model": model_id,
        "received_bytes": file_bytes_len
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_openai_api_enforces_auth_and_serves_models_and_chat() {
        let state = OpenAiApiState::new(
            Arc::new(ModelRegistry::builtin()),
            "votype-local-test-token-1234",
            true,
        );
        let app = build_openai_router(state, "/v1");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // Missing auth -> 401
        let unauth = client
            .get(format!("http://{addr}/v1/models"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Authorized models list
        let ok = client
            .get(format!("http://{addr}/v1/models"))
            .bearer_auth("votype-local-test-token-1234")
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let body: Value = ok.json().await.unwrap();
        assert_eq!(body["object"], "list");
        assert!(body["data"].as_array().unwrap().len() >= 8);

        // Authorized chat completion strips intent/think tags
        let chat = client
            .post(format!("http://{addr}/v1/chat/completions"))
            .header("x-api-key", "votype-local-test-token-1234")
            .json(&json!({
                "model": "sayit-polish-1.7b-q5",
                "messages": [{"role": "user", "content": "<think>hi</think><dictate>测试通过。</dictate>"}]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(chat.status(), StatusCode::OK);
        let chat_json: Value = chat.json().await.unwrap();
        assert_eq!(chat_json["choices"][0]["message"]["content"], "测试通过。");

        server.abort();
    }
}
