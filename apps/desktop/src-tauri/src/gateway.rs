//! Live OpenAI-compatible local HTTP gateway controller.
//! Starts/stops/rebinds `votype_core::api::build_openai_router` cleanly whenever
//! `settings.openai_api` changes in the desktop workbench.

use serde::Serialize;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use votype_core::api::{build_openai_router, OpenAiApiState};
use votype_core::registry::ModelRegistry;
use votype_core::settings::OpenAiApiSettings;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayStatus {
    pub running: bool,
    pub bind_url: Option<String>,
    pub error: Option<String>,
}

struct ActiveGateway {
    shutdown_tx: oneshot::Sender<()>,
}

#[derive(Default)]
pub struct LocalGatewayController {
    active: Mutex<Option<ActiveGateway>>,
    status: Mutex<GatewayStatus>,
}

impl LocalGatewayController {
    pub fn current_status(&self) -> GatewayStatus {
        self.status.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Synchronizes the running HTTP listener with `cfg`. Safe to call repeatedly.
    pub fn sync(&self, cfg: &OpenAiApiSettings, registry: ModelRegistry) -> GatewayStatus {
        // Shut down any existing instance first so port/host/key changes apply cleanly.
        if let Ok(mut guard) = self.active.lock() {
            if let Some(prev) = guard.take() {
                let _ = prev.shutdown_tx.send(());
            }
        }

        if !cfg.enabled {
            let st = GatewayStatus {
                running: false,
                bind_url: None,
                error: None,
            };
            if let Ok(mut g) = self.status.lock() {
                *g = st.clone();
            }
            return st;
        }

        if cfg.access_key.trim().is_empty() {
            let st = GatewayStatus {
                running: false,
                bind_url: None,
                error: Some("启用本地网关前请先设置访问密钥（Access Key）".into()),
            };
            if let Ok(mut g) = self.status.lock() {
                *g = st.clone();
            }
            return st;
        }

        let host = if cfg.allow_lan {
            "0.0.0.0".to_string()
        } else if cfg.host.trim().is_empty() {
            "127.0.0.1".to_string()
        } else {
            cfg.host.trim().to_string()
        };
        let addr = format!("{host}:{}", cfg.port);
        let base_path = if cfg.base_path.trim().is_empty() {
            "/v1".to_string()
        } else {
            cfg.base_path.trim().to_string()
        };
        let display_host = if host == "0.0.0.0" {
            "127.0.0.1"
        } else {
            host.as_str()
        };
        let bind_url = format!("http://{display_host}:{}{}", cfg.port, base_path);

        let api_state = OpenAiApiState::new(Arc::new(registry), &cfg.access_key, true);
        let router = build_openai_router(api_state, &base_path);
        let (tx, rx) = oneshot::channel::<()>();

        let std_listener = match std::net::TcpListener::bind(&addr) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                l
            }
            Err(err) => {
                let st = GatewayStatus {
                    running: false,
                    bind_url: None,
                    error: Some(format!("端口绑定失败 ({addr}): {err}")),
                };
                if let Ok(mut g) = self.status.lock() {
                    *g = st.clone();
                }
                return st;
            }
        };

        tauri::async_runtime::spawn(async move {
            let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else {
                return;
            };
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });

        let st = GatewayStatus {
            running: true,
            bind_url: Some(bind_url),
            error: None,
        };
        if let Ok(mut g) = self.active.lock() {
            *g = Some(ActiveGateway { shutdown_tx: tx });
        }
        if let Ok(mut g) = self.status.lock() {
            *g = st.clone();
        }
        st
    }
}
