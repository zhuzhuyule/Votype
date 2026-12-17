//! LAN Mobile Remote Voice Recording Server.
//! Serves a clean mobile-native Cupertino light web mic page on `0.0.0.0:<port>` so a phone
//! on the same Wi-Fi can record 16 kHz mono WAV audio and insert recognized/polished text
//! directly into the Mac's currently active cursor.

use crate::pipeline;
use crate::state::DesktopAppState;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use serde_json::json;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRecordStatus {
    pub running: bool,
    pub lan_url: Option<String>,
    pub port: u16,
    pub error: Option<String>,
}

struct RunningRemote {
    port: u16,
    lan_url: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
pub struct RemoteRecordController {
    inner: Mutex<Option<RunningRemote>>,
    last_error: Mutex<Option<String>>,
}

impl RemoteRecordController {
    pub fn status(&self, configured_port: u16) -> RemoteRecordStatus {
        let running = self.inner.lock().ok();
        if let Some(ref guard) = running {
            if let Some(ref r) = **guard {
                return RemoteRecordStatus {
                    running: true,
                    lan_url: Some(r.lan_url.clone()),
                    port: r.port,
                    error: None,
                };
            }
        }
        let err = self.last_error.lock().ok().and_then(|g| g.clone());
        RemoteRecordStatus {
            running: false,
            lan_url: None,
            port: configured_port,
            error: err,
        }
    }

    pub fn sync(&self, app: AppHandle, enabled: bool, port: u16) -> RemoteRecordStatus {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return RemoteRecordStatus {
                    running: false,
                    lan_url: None,
                    port,
                    error: Some("remote record lock poisoned".into()),
                }
            }
        };

        if !enabled {
            if let Some(mut r) = guard.take() {
                if let Some(tx) = r.shutdown_tx.take() {
                    let _ = tx.send(());
                }
            }
            if let Ok(mut e) = self.last_error.lock() {
                *e = None;
            }
            return RemoteRecordStatus {
                running: false,
                lan_url: None,
                port,
                error: None,
            };
        }

        if let Some(ref r) = *guard {
            if r.port == port {
                return RemoteRecordStatus {
                    running: true,
                    lan_url: Some(r.lan_url.clone()),
                    port: r.port,
                    error: None,
                };
            }
        }

        if let Some(mut old) = guard.take() {
            if let Some(tx) = old.shutdown_tx.take() {
                let _ = tx.send(());
            }
        }

        let ip = detect_lan_ipv4().unwrap_or_else(|| "127.0.0.1".into());
        let lan_url = format!("http://{ip}:{port}");
        let addr: SocketAddr = format!("0.0.0.0:{port}")
            .parse()
            .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 33179)));

        let (tx, rx) = oneshot::channel::<()>();
        let router = Router::new()
            .route("/", get(mobile_recorder_page))
            .route("/api/upload", post(handle_mobile_upload))
            .with_state(app);

        let bind_check = std::net::TcpListener::bind(addr);
        match bind_check {
            Ok(std_listener) => {
                let _ = std_listener.set_nonblocking(true);
                tauri::async_runtime::spawn(async move {
                    if let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) {
                        let _ = axum::serve(listener, router)
                            .with_graceful_shutdown(async move {
                                let _ = rx.await;
                            })
                            .await;
                    }
                });
                *guard = Some(RunningRemote {
                    port,
                    lan_url: lan_url.clone(),
                    shutdown_tx: Some(tx),
                });
                if let Ok(mut e) = self.last_error.lock() {
                    *e = None;
                }
                RemoteRecordStatus {
                    running: true,
                    lan_url: Some(lan_url),
                    port,
                    error: None,
                }
            }
            Err(err) => {
                let msg = format!("远程录音端口 {port} 绑定失败: {err}");
                if let Ok(mut e) = self.last_error.lock() {
                    *e = Some(msg.clone());
                }
                RemoteRecordStatus {
                    running: false,
                    lan_url: None,
                    port,
                    error: Some(msg),
                }
            }
        }
    }
}

fn detect_lan_ipv4() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

async fn mobile_recorder_page() -> Html<&'static str> {
    Html(MOBILE_RECORDER_HTML)
}

async fn handle_mobile_upload(State(app): State<AppHandle>, body: Bytes) -> impl IntoResponse {
    if body.len() < 44 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "音频数据为空或过短" })),
        );
    }
    let state = app.state::<DesktopAppState>();
    let ts = chrono::Utc::now().timestamp();
    let wav_name = format!("remote-{ts}.wav");
    let wav_path = state.paths.recordings_dir().join(&wav_name);
    if let Err(err) = std::fs::write(&wav_path, &body) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("保存远程音频失败: {err}") })),
        );
    }

    match pipeline::transcribe_and_insert_external_wav(
        &app,
        &wav_path,
        &wav_name,
        "RemoteMic",
        true,
    )
    .await
    {
        Ok((raw_text, final_text, pasted)) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "rawText": raw_text,
                "finalText": final_text,
                "pasted": pasted
            })),
        ),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

const MOBILE_RECORDER_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no" />
  <link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='100 100 824 824'%3E%3Cdefs%3E%3ClinearGradient id='g' x1='120' y1='100' x2='904' y2='924' gradientUnits='userSpaceOnUse'%3E%3Cstop offset='0%25' stop-color='%234F46E5'/%3E%3Cstop offset='52%25' stop-color='%236541EA'/%3E%3Cstop offset='100%25' stop-color='%237C3AED'/%3E%3C/linearGradient%3E%3C/defs%3E%3Crect x='100' y='100' width='824' height='824' rx='186' fill='url(%23g)'/%3E%3Ccircle cx='512' cy='512' r='278' fill='none' stroke='%23fff' stroke-width='64'/%3E%3Crect x='357' y='408' width='66' height='208' rx='33' fill='%23fff'/%3E%3Crect x='479' y='330' width='66' height='364' rx='33' fill='%23fff'/%3E%3Crect x='601' y='450' width='66' height='124' rx='33' fill='%23fff'/%3E%3C/svg%3E" />
  <title>Votype · 手机远程语音录入</title>
  <style>
    body { margin: 0; font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif; background: #f5f5f7; color: #0f172a; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px; box-sizing: border-box; }
    .card { width: 100%; max-width: 400px; background: #fff; border-radius: 20px; padding: 24px; box-shadow: 0 10px 30px rgba(15,23,42,0.08); text-align: center; }
    h1 { margin: 0 0 6px; font-size: 18px; }
    p { margin: 0 0 22px; font-size: 13px; color: #64748b; }
    button { width: 120px; height: 120px; border-radius: 999px; border: none; background: #2563eb; color: #fff; font-size: 15px; font-weight: 600; box-shadow: 0 8px 24px rgba(37,99,235,0.32); cursor: pointer; transition: transform .15s, background .15s; }
    button.rec { background: #e11d48; box-shadow: 0 8px 24px rgba(225,29,72,0.35); transform: scale(1.04); }
    .res { margin-top: 20px; text-align: left; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 12px; padding: 12px; font-size: 13.5px; min-height: 54px; color: #334155; white-space: pre-wrap; }
  </style>
</head>
<body>
  <div class="card">
    <svg width="42" height="42" viewBox="100 100 824 824" fill="none" style="margin:0 auto 10px;display:block" aria-hidden="true">
      <defs>
        <linearGradient id="vt-m" x1="120" y1="100" x2="904" y2="924" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#4F46E5"/>
          <stop offset="52%" stop-color="#6541EA"/>
          <stop offset="100%" stop-color="#7C3AED"/>
        </linearGradient>
      </defs>
      <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#vt-m)"/>
      <circle cx="512" cy="512" r="278" stroke="#ffffff" stroke-width="64"/>
      <rect x="357" y="408" width="66" height="208" rx="33" fill="#ffffff"/>
      <rect x="479" y="330" width="66" height="364" rx="33" fill="#ffffff"/>
      <rect x="601" y="450" width="66" height="124" rx="33" fill="#ffffff"/>
    </svg>
    <h1>Votype 手机无线麦</h1>
    <p id="status">点击下方按钮开始说话，松开/再点即实时转写并插入 Mac 光标处</p>
    <button id="btn">开始说话</button>
    <div class="res" id="out">等待录音…</div>
  </div>
  <script>
    let ctx, stream, proc, chunks = [], recording = false;
    const btn = document.getElementById('btn');
    const st = document.getElementById('status');
    const out = document.getElementById('out');

    function encodeWav16k(samples, srcRate) {
      const ratio = srcRate / 16000;
      const len = Math.floor(samples.length / ratio);
      const buf = new ArrayBuffer(44 + len * 2);
      const v = new DataView(buf);
      const w = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
      w(0,'RIFF'); v.setUint32(4, 36 + len * 2, true); w(8,'WAVE'); w(12,'fmt ');
      v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
      v.setUint32(24, 16000, true); v.setUint32(28, 32000, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
      w(36,'data'); v.setUint32(40, len * 2, true);
      for (let i = 0; i < len; i++) {
        const s = Math.max(-1, Math.min(1, samples[Math.floor(i * ratio)] || 0));
        v.setInt16(44 + i * 2, s < 0 ? s * 32768 : s * 32767, true);
      }
      return new Blob([buf], { type: 'audio/wav' });
    }

    btn.onclick = async () => {
      if (!recording) {
        try {
          stream = await navigator.mediaDevices.getUserMedia({ audio: true });
          ctx = new (window.AudioContext || window.webkitAudioContext)();
          const src = ctx.createMediaStreamSource(stream);
          proc = ctx.createScriptProcessor(4096, 1, 1);
          chunks = [];
          proc.onaudioprocess = (e) => chunks.push(new Float32Array(e.inputBuffer.getChannelData(0)));
          src.connect(proc); proc.connect(ctx.destination);
          recording = true; btn.classList.add('rec'); btn.textContent = '停止并发送';
          st.textContent = '正在录音…';
        } catch (e) { out.textContent = '麦克风授权失败：' + e; }
      } else {
        recording = false; btn.classList.remove('rec'); btn.textContent = '识别中…'; btn.disabled = true;
        proc.disconnect(); stream.getTracks().forEach(t => t.stop());
        const total = chunks.reduce((a, b) => a + b.length, 0);
        const flat = new Float32Array(total);
        let off = 0; for (const c of chunks) { flat.set(c, off); off += c.length; }
        const wav = encodeWav16k(flat, ctx.sampleRate);
        ctx.close();
        try {
          const r = await fetch('/api/upload', { method: 'POST', body: wav });
          const j = await r.json();
          out.textContent = j.ok ? (j.finalText + (j.pasted ? '\n\n✓ 已直接插入 Mac 光标处' : '\n\n✓ 已复制到 Mac 剪贴板')) : ('失败：' + j.error);
        } catch (e) { out.textContent = '上传失败：' + e; }
        btn.disabled = false; btn.textContent = '开始说话'; st.textContent = '可继续下一次语音录入';
      }
    };
  </script>
</body>
</html>"##;
