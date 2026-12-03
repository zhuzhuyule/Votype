use chrono::Utc;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use crate::settings::{
    self, PostProcessProvider, APPLE_INTELLIGENCE_DEFAULT_MODEL_ID, APPLE_INTELLIGENCE_PROVIDER_ID,
};

fn provider_avatar_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to get app data directory: {}", e))?
        .join("provider_avatars");
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create avatar cache directory: {}", e))?;
    Ok(dir)
}

fn provider_avatar_prefix(provider_id: &str) -> String {
    let sanitized: String = provider_id
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c,
            _ => '_',
        })
        .collect();
    format!("{}_avatar_", sanitized)
}

fn provider_avatar_override_prefix(provider_id: &str) -> String {
    let sanitized: String = provider_id
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c,
            _ => '_',
        })
        .collect();
    format!("{}_override_", sanitized)
}

fn cleanup_provider_avatar_files_with_prefix(dir: &Path, prefix: &str) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("Failed to read avatar cache directory: {}", e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read avatar cache entry: {}", e))?;
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if file_name.starts_with(&prefix) {
            fs::remove_file(entry.path())
                .map_err(|e| format!("Failed to remove cached avatar: {}", e))?;
        }
    }
    Ok(())
}

fn cleanup_provider_avatar_files(dir: &Path, provider_id: &str) -> Result<(), String> {
    cleanup_provider_avatar_files_with_prefix(dir, &provider_avatar_prefix(provider_id))?;
    cleanup_provider_avatar_files_with_prefix(dir, &provider_avatar_override_prefix(provider_id))?;
    Ok(())
}

fn cleanup_provider_fetched_avatar_files(dir: &Path, provider_id: &str) -> Result<(), String> {
    cleanup_provider_avatar_files_with_prefix(dir, &provider_avatar_prefix(provider_id))
}

fn avatar_extension_from_content_type(content_type: &str) -> &'static str {
    let normalized = content_type.trim().to_ascii_lowercase();
    if normalized.contains("svg") {
        "svg"
    } else if normalized.contains("png") {
        "png"
    } else if normalized.contains("jpeg") || normalized.contains("jpg") {
        "jpg"
    } else if normalized.contains("webp") {
        "webp"
    } else {
        "ico"
    }
}

fn avatar_extension_from_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    match ext.as_str() {
        "svg" => "svg",
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "ico" => "ico",
        _ => "png",
    }
}

fn avatar_file_path(dir: &Path, provider_id: &str, origin: &str, ext: &str) -> PathBuf {
    let stem = avatar_file_stem(provider_id, origin);
    dir.join(format!("{}.{}", stem, ext))
}

fn avatar_override_file_path(dir: &Path, provider_id: &str, ext: &str) -> PathBuf {
    dir.join(format!(
        "{}manual.{}",
        provider_avatar_override_prefix(provider_id),
        ext
    ))
}

fn avatar_file_stem(provider_id: &str, origin: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(origin.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    format!("{}{}", provider_avatar_prefix(provider_id), &hash[..16])
}

fn override_avatar_path(dir: &Path, provider_id: &str) -> Option<PathBuf> {
    let prefix = provider_avatar_override_prefix(provider_id);
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if file_name.starts_with(&prefix) {
            return Some(entry.path());
        }
    }
    None
}

fn known_provider_avatar_origin(provider_id: &str) -> Option<&'static str> {
    match provider_id {
        "openai" => Some("https://openai.com"),
        "openrouter" => Some("https://openrouter.ai"),
        "anthropic" => Some("https://www.anthropic.com"),
        "apple_intelligence" => Some("https://www.apple.com"),
        "iflow" => Some("https://iflow.cn"),
        "gitee" => Some("https://gitee.com"),
        "zai" => Some("https://z.ai"),
        _ => None,
    }
}

fn root_origin_candidate(parsed: &reqwest::Url) -> Option<String> {
    let host = parsed.host_str()?;
    let segments: Vec<&str> = host.split('.').collect();
    if segments.len() <= 2 {
        return None;
    }

    let root_host = segments[segments.len() - 2..].join(".");
    if root_host == host {
        return None;
    }

    Some(format!("{}://{}", parsed.scheme(), root_host))
}

fn avatar_origin_candidates(provider_id: &str, parsed: &reqwest::Url) -> Vec<String> {
    let mut candidates = Vec::new();
    let base_origin = parsed.origin().ascii_serialization();
    if !base_origin.is_empty() {
        candidates.push(base_origin);
    }

    if let Some(root_origin) = root_origin_candidate(parsed) {
        if !candidates.iter().any(|existing| existing == &root_origin) {
            candidates.push(root_origin);
        }
    }

    if let Some(known_origin) = known_provider_avatar_origin(provider_id) {
        let known = known_origin.to_string();
        if !candidates.iter().any(|existing| existing == &known) {
            candidates.insert(0, known);
        }
    }

    candidates
}

fn clear_provider_avatar_override_setting(
    settings: &mut settings::AppSettings,
    provider_id: &str,
) -> bool {
    settings
        .post_process_provider_avatar_overrides
        .remove(provider_id)
        .is_some()
}

fn set_provider_avatar_override_setting(
    settings: &mut settings::AppSettings,
    provider_id: &str,
    value: String,
) {
    settings
        .post_process_provider_avatar_overrides
        .insert(provider_id.to_string(), value);
}

async fn download_avatar_to_path(
    target_path: &Path,
    url: &str,
    default_content_type: &str,
) -> Result<(), String> {
    let client = crate::http_client::build_http_client(
        None,
        std::time::Duration::from_secs(10),
        reqwest::header::HeaderMap::new(),
    )?;

    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "Votype/0.6")
        .send()
        .await
        .map_err(|e| format!("Failed to fetch provider avatar: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Failed to fetch provider avatar: HTTP {}",
            response.status()
        ));
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or(default_content_type);
    let ext = avatar_extension_from_content_type(content_type);
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read provider avatar response: {}", e))?;

    if bytes.is_empty() {
        return Err("Downloaded provider avatar is empty".to_string());
    }

    let actual_target = target_path.with_extension(ext);
    fs::write(&actual_target, &bytes)
        .map_err(|e| format!("Failed to write provider avatar cache: {}", e))?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_provider_avatar_path(
    app: AppHandle,
    provider_id: String,
) -> Result<Option<String>, String> {
    let settings = settings::get_settings(&app);
    let provider = settings
        .post_process_providers
        .iter()
        .find(|p| p.id == provider_id)
        .ok_or("Provider not found")?;

    let dir = provider_avatar_dir(&app)?;
    if let Some(override_path) = override_avatar_path(&dir, &provider_id) {
        return Ok(Some(override_path.to_string_lossy().to_string()));
    }

    let trimmed = provider.base_url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("apple-intelligence://")
        || trimmed.starts_with("acp://")
        || provider.api_format == settings::PostProcessApiFormat::Acp
    {
        return Ok(None);
    }

    let parsed =
        reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid provider base URL: {}", e))?;
    let origins = avatar_origin_candidates(&provider_id, &parsed);
    if origins.is_empty() {
        return Ok(None);
    }

    for origin in &origins {
        let expected_stem = avatar_file_stem(&provider_id, origin);
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                let file_name = file_name.to_string_lossy();
                if file_name.starts_with(&expected_stem) {
                    return Ok(Some(entry.path().to_string_lossy().to_string()));
                }
            }
        }
    }

    cleanup_provider_fetched_avatar_files(&dir, &provider_id)?;

    let client = crate::http_client::build_http_client(
        None,
        std::time::Duration::from_secs(8),
        reqwest::header::HeaderMap::new(),
    )?;

    for origin in origins {
        let favicon_url = format!("{}/favicon.ico", origin.trim_end_matches('/'));
        let response = match client
            .get(&favicon_url)
            .header(reqwest::header::USER_AGENT, "Votype/0.6")
            .send()
            .await
        {
            Ok(response) => response,
            Err(_) => continue,
        };

        if !response.status().is_success() {
            continue;
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("image/x-icon");
        let ext = avatar_extension_from_content_type(content_type);
        let bytes = match response.bytes().await {
            Ok(bytes) if !bytes.is_empty() => bytes,
            _ => continue,
        };

        let file_path = avatar_file_path(&dir, &provider_id, &origin, ext);
        fs::write(&file_path, &bytes)
            .map_err(|e| format!("Failed to write provider avatar cache: {}", e))?;

        return Ok(Some(file_path.to_string_lossy().to_string()));
    }

    Ok(None)
}

#[tauri::command]
#[specta::specta]
pub fn set_provider_avatar_from_path(
    app: AppHandle,
    provider_id: String,
    source_path: String,
) -> Result<String, String> {
    let source = PathBuf::from(&source_path);
    if !source.exists() {
        return Err("Selected image file does not exist".to_string());
    }

    let dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&dir, &provider_id)?;
    let mut settings = settings::get_settings(&app);
    clear_provider_avatar_override_setting(&mut settings, &provider_id);
    settings::write_settings(&app, settings);

    let ext = avatar_extension_from_path(&source);
    let target_path = avatar_override_file_path(&dir, &provider_id, ext);

    fs::copy(&source, &target_path)
        .map_err(|e| format!("Failed to copy provider avatar: {}", e))?;

    Ok(target_path.to_string_lossy().to_string())
}

#[tauri::command]
#[specta::specta]
pub fn reset_provider_avatar(app: AppHandle, provider_id: String) -> Result<(), String> {
    let dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&dir, &provider_id)?;
    let mut settings = settings::get_settings(&app);
    clear_provider_avatar_override_setting(&mut settings, &provider_id);
    settings::write_settings(&app, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_provider_avatar_icon_key(
    app: AppHandle,
    provider_id: String,
    icon_key: String,
) -> Result<(), String> {
    let dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&dir, &provider_id)?;

    let mut settings = settings::get_settings(&app);
    set_provider_avatar_override_setting(
        &mut settings,
        &provider_id,
        format!("catalog:{}", icon_key),
    );
    settings::write_settings(&app, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_provider_avatar_from_url(
    app: AppHandle,
    provider_id: String,
    image_url: String,
) -> Result<String, String> {
    let parsed =
        reqwest::Url::parse(&image_url).map_err(|e| format!("Invalid image URL: {}", e))?;

    let dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&dir, &provider_id)?;

    let mut settings = settings::get_settings(&app);
    clear_provider_avatar_override_setting(&mut settings, &provider_id);
    settings::write_settings(&app, settings);

    let target_path = avatar_override_file_path(&dir, &provider_id, "png");
    download_avatar_to_path(&target_path, parsed.as_ref(), "image/png").await?;

    override_avatar_path(&dir, &provider_id)
        .map(|path| path.to_string_lossy().to_string())
        .ok_or("Failed to resolve saved provider avatar".to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn refresh_provider_avatar(
    app: AppHandle,
    provider_id: String,
) -> Result<Option<String>, String> {
    let dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&dir, &provider_id)?;
    let mut settings = settings::get_settings(&app);
    clear_provider_avatar_override_setting(&mut settings, &provider_id);
    settings::write_settings(&app, settings);
    get_provider_avatar_path(app, provider_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn fetch_post_process_models(
    app: AppHandle,
    provider_id: String,
) -> Result<Vec<crate::llm_client::FetchedModel>, String> {
    let settings = settings::get_settings(&app);
    let provider = settings
        .post_process_providers
        .iter()
        .find(|p| p.id == provider_id)
        .ok_or("Provider not found")?;
    if provider.id == APPLE_INTELLIGENCE_PROVIDER_ID {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            return Ok(vec![crate::llm_client::FetchedModel {
                id: APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_string(),
                display_name: APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_string(),
            }]);
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            return Err("Apple Intelligence is only available on Apple silicon Macs running macOS 15 or later.".to_string());
        }
    }

    if provider.api_format == settings::PostProcessApiFormat::Acp {
        return crate::acp_core::fetch_models(provider).await;
    }

    let max_attempts = settings
        .post_process_api_keys
        .get(&provider_id)
        .map(|keys| {
            keys.iter()
                .filter(|entry| entry.enabled && !entry.key.is_empty())
                .count()
                .clamp(1, 3)
        })
        .unwrap_or(1);

    let outcome = crate::provider_gateway::execute_with_failover(
        &app,
        &settings,
        crate::provider_gateway::ExecutionPlan {
            provider_id: provider_id.clone(),
            cached_model_id: "__fetch_models__".to_string(),
            remote_model_id: "__fetch_models__".to_string(),
            max_attempts,
        },
        {
            let provider = provider.clone();
            move |api_key| {
                let provider = provider.clone();
                let api_key = api_key.to_string();
                async move {
                    match super::fetch_models_manual(&provider, api_key).await {
                        Ok(models) => Ok(models),
                        Err(detail) => {
                            let status = detail
                                .strip_prefix("Model list request failed (")
                                .and_then(|rest| rest.split(')').next())
                                .and_then(|raw| raw.parse::<u16>().ok());
                            let error = match status {
                                Some(401 | 403) => crate::provider_gateway::AttemptError::Fatal {
                                    status,
                                    detail,
                                    kind: crate::provider_gateway::AttemptErrorKind::Http,
                                },
                                Some(429) | Some(500..=599) => {
                                    crate::provider_gateway::AttemptError::Retryable {
                                        status,
                                        detail,
                                        kind: crate::provider_gateway::AttemptErrorKind::Http,
                                    }
                                }
                                Some(_) => crate::provider_gateway::AttemptError::Fatal {
                                    status,
                                    detail,
                                    kind: crate::provider_gateway::AttemptErrorKind::Http,
                                },
                                None => crate::provider_gateway::AttemptError::Retryable {
                                    status: None,
                                    detail,
                                    kind: crate::provider_gateway::AttemptErrorKind::Network,
                                },
                            };
                            Err(error)
                        }
                    }
                }
            }
        },
    )
    .await;

    match outcome {
        crate::provider_gateway::ExecutionOutcome::Success(models) => Ok(models),
        crate::provider_gateway::ExecutionOutcome::Fatal { detail, .. } => Err(detail),
        crate::provider_gateway::ExecutionOutcome::Exhausted { last_error, .. } => {
            let detail = match last_error {
                crate::provider_gateway::AttemptError::Retryable { detail, .. }
                | crate::provider_gateway::AttemptError::Fatal { detail, .. } => detail,
            };
            Err(detail)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn add_custom_provider(
    app: AppHandle,
    id: Option<String>,
    label: String,
    base_url: String,
    models_endpoint: Option<String>,
    api_format: Option<settings::PostProcessApiFormat>,
) -> Result<PostProcessProvider, String> {
    let mut settings = settings::get_settings(&app);
    let resolved_id = match id {
        Some(custom_id) if !custom_id.trim().is_empty() => {
            let clean_id = custom_id.trim().to_string();
            if let Some(existing) = settings
                .post_process_providers
                .iter()
                .find(|p| p.id == clean_id)
            {
                return Ok(existing.clone());
            }
            clean_id
        }
        _ => format!("custom-{}", Utc::now().timestamp_millis()),
    };
    let known_meta = settings::known_provider_metadata(&resolved_id);
    let resolved_api_format = api_format
        .or_else(|| known_meta.and_then(|meta| meta.canonical_api_format))
        .unwrap_or_default();
    let supports_structured_output = known_meta
        .map(|meta| meta.supports_structured_output)
        .unwrap_or(false);
    let provider = PostProcessProvider {
        id: resolved_id.clone(),
        label: label.trim().to_string(),
        base_url: crate::utils::normalize_base_url(&base_url),
        builtin: false,
        deletable: true,
        allow_base_url_edit: true,
        models_endpoint,
        supports_structured_output,
        api_format: resolved_api_format,
        custom_headers: None,
        use_proxy: true,
    };
    settings.post_process_providers.push(provider.clone());
    if settings.post_process_provider_id.is_empty() {
        settings.post_process_provider_id = provider.id.clone();
    }
    if resolved_id == APPLE_INTELLIGENCE_PROVIDER_ID
        && settings
            .post_process_models
            .get(&resolved_id)
            .map(|m| m.is_empty())
            .unwrap_or(true)
    {
        settings
            .post_process_models
            .insert(resolved_id, APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_string());
    }
    settings::write_settings(&app, settings);
    Ok(provider)
}

#[tauri::command]
#[specta::specta]
pub fn update_custom_provider(
    app: AppHandle,
    provider_id: String,
    label: Option<String>,
    base_url: Option<String>,
    models_endpoint: Option<String>,
    api_format: Option<settings::PostProcessApiFormat>,
) -> Result<(), String> {
    let mut settings = settings::get_settings(&app);
    let provider = settings
        .post_process_providers
        .iter_mut()
        .find(|p| p.id == provider_id)
        .ok_or("Provider not found")?;
    if let Some(l) = label {
        provider.label = l;
    }
    if let Some(b) = base_url {
        provider.base_url = crate::utils::normalize_base_url(&b);
        let avatar_dir = provider_avatar_dir(&app)?;
        cleanup_provider_fetched_avatar_files(&avatar_dir, &provider_id)?;
    }
    if let Some(m) = models_endpoint {
        provider.models_endpoint = Some(m);
    }
    if let Some(fmt) = api_format {
        provider.api_format = fmt;
    }
    settings::write_settings(&app, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn remove_custom_provider(app: AppHandle, provider_id: String) -> Result<(), String> {
    let mut settings = settings::get_settings(&app);
    settings
        .post_process_providers
        .iter()
        .find(|p| p.id == provider_id)
        .ok_or("Provider not found")?;

    // Remove the provider
    settings
        .post_process_providers
        .retain(|p| p.id != provider_id);

    // If the active provider was deleted (or no longer exists), reset to the first remaining
    // provider or empty string when no providers remain.
    if settings.post_process_provider_id == provider_id
        || !settings
            .post_process_providers
            .iter()
            .any(|p| p.id == settings.post_process_provider_id)
    {
        settings.post_process_provider_id = settings
            .post_process_providers
            .first()
            .map(|p| p.id.clone())
            .unwrap_or_default();
    }

    // Clean up cached models that belong to the deleted provider
    settings
        .cached_models
        .retain(|m| m.provider_id != provider_id);

    // Clean up api keys and model selections for the deleted provider
    settings.post_process_api_keys.remove(&provider_id);
    settings.post_process_models.remove(&provider_id);
    settings
        .post_process_provider_avatar_overrides
        .remove(&provider_id);

    // Clean up stale model references left by removed cached models
    settings::cleanup_stale_model_references(&mut settings);

    settings::write_settings(&app, settings);

    let avatar_dir = provider_avatar_dir(&app)?;
    cleanup_provider_avatar_files(&avatar_dir, &provider_id)?;

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn reorder_post_process_providers(
    app: AppHandle,
    provider_ids: Vec<String>,
) -> Result<(), String> {
    let mut settings = settings::get_settings(&app);

    if provider_ids.len() != settings.post_process_providers.len() {
        return Err("Provider count mismatch".to_string());
    }

    let existing = std::mem::take(&mut settings.post_process_providers);
    let mut reordered = Vec::with_capacity(existing.len());

    for provider_id in &provider_ids {
        let provider = existing
            .iter()
            .find(|provider| &provider.id == provider_id)
            .cloned()
            .ok_or_else(|| format!("Provider not found: {}", provider_id))?;
        reordered.push(provider);
    }

    settings.post_process_providers = reordered;
    settings::write_settings(&app, settings);
    Ok(())
}
