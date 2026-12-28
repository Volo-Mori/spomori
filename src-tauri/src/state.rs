use std::sync::Arc;

use spomori_core::SpomoriRuntime;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::media_controls::SystemMediaControls;

pub struct AppState {
    pub runtime: Arc<SpomoriRuntime>,
    #[allow(dead_code)]
    pub media_controls: Arc<SystemMediaControls>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub code: String,
    pub message: String,
}

impl From<spomori_core::error::CoreError> for IpcError {
    fn from(e: spomori_core::error::CoreError) -> Self {
        Self {
            code: format!("{:?}", e.code()).to_lowercase(),
            message: e.to_string(),
        }
    }
}

pub fn spawn_event_bridge(app: AppHandle, runtime: Arc<SpomoriRuntime>) {
    let mut rx = runtime.events.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => match ev {
                    spomori_core::domain::PlayerEvent::Tick {
                        position_ms,
                        duration_ms,
                        buffered_ms,
                        is_playing,
                    } => {
                        let _ = app.emit(
                            "spomori://player-tick",
                            serde_json::json!({
                                "positionMs": position_ms,
                                "durationMs": duration_ms,
                                "bufferedMs": buffered_ms,
                                "isPlaying": is_playing
                            }),
                        );
                    }
                    spomori_core::domain::PlayerEvent::StateChanged { snapshot } => {
                        let _ = app.emit("spomori://player-state", &*snapshot);
                    }
                    spomori_core::domain::PlayerEvent::QueueChanged {
                        entries,
                        current_index,
                    } => {
                        let _ = app.emit(
                            "spomori://queue-updated",
                            serde_json::json!({
                                "entries": entries,
                                "currentIndex": current_index
                            }),
                        );
                    }
                    spomori_core::domain::PlayerEvent::ImportProgress {
                        job_id,
                        stage,
                        done,
                        total,
                    } => {
                        let _ = app.emit(
                            "spomori://import-progress",
                            serde_json::json!({
                                "jobId": job_id,
                                "stage": stage,
                                "done": done,
                                "total": total
                            }),
                        );
                    }
                    spomori_core::domain::PlayerEvent::Warning { code, message } => {
                        let _ = app.emit(
                            "spomori://toast",
                            serde_json::json!({
                                "level": "warn",
                                "code": code,
                                "message": message
                            }),
                        );
                    }
                    spomori_core::domain::PlayerEvent::MatchResolved { .. } => {}
                },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

/// Spawns an isolated ephemeral child WebView to log into Spotify, captures `sp_dc` cookie,
/// stores it securely in OS keyring, and destroys the WebView immediately to reclaim RAM.
pub async fn open_ephemeral_spotify_login(
    app: AppHandle,
    runtime: Arc<SpomoriRuntime>,
) -> Result<spomori_core::domain::AuthStatus, IpcError> {
    if let Some(existing) = app.get_webview_window("spotify-auth") {
        let _ = existing.destroy();
    }

    let tmp_dir = std::env::temp_dir().join(format!("spomori-auth-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let _ = std::fs::create_dir_all(&tmp_dir);

    let login_url: tauri::Url =
        "https://accounts.spotify.com/en/login?continue=https%3A%2F%2Fopen.spotify.com%2F"
            .parse()
            .expect("valid spotify login url");

    let capture_js = r#"
        (function() {
          if (window.__spomoriHooked) return;
          window.__spomoriHooked = true;
          const origFetch = window.fetch.bind(window);
          window.fetch = async (...args) => {
            const resp = await origFetch(...args);
            try {
              const url = String(args[0]?.url || args[0] || "");
              if (url.includes("/api/token") && resp.ok) {
                const j = await resp.clone().json();
                if (j && j.accessToken && j.isAnonymous === false) {
                  window.__spomoriToken = {
                    accessToken: j.accessToken,
                    clientId: j.clientId || null,
                    expiresAt: j.accessTokenExpirationTimestampMs || 0,
                    isAnonymous: false
                  };
                  document.title = "SPOMORI_TOK:" + btoa(JSON.stringify(window.__spomoriToken));
                }
              }
            } catch (_) {}
            return resp;
          };
        })();
    "#;

    let wv = WebviewWindowBuilder::new(&app, "spotify-auth", WebviewUrl::External(login_url))
        .title("Sign in to Spotify — Spomori")
        .inner_size(480.0, 720.0)
        .center()
        .data_directory(tmp_dir.clone())
        .initialization_script(capture_js)
        .build()
        .map_err(|e| IpcError {
            code: "auth_window".into(),
            message: format!("failed to open login window: {e}"),
        })?;

    let mut captured: Option<String> = None;
    let mut captured_tok: Option<(String, Option<String>, i64)> = None;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);

    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(750)).await;
        if app.get_webview_window("spotify-auth").is_none() {
            break;
        }
        // Check if init script captured a live /api/token payload
        if captured_tok.is_none() {
            if let Ok(title) = wv.title() {
                if let Some(b64) = title.strip_prefix("SPOMORI_TOK:") {
                    if let Ok(decoded) = base64_decode_simple(b64) {
                        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&decoded) {
                            if let (Some(tok), Some(exp)) = (
                                v.get("accessToken").and_then(|x| x.as_str()),
                                v.get("expiresAt").and_then(|x| x.as_i64()),
                            ) {
                                let cid = v
                                    .get("clientId")
                                    .and_then(|x| x.as_str())
                                    .map(str::to_string);
                                captured_tok = Some((tok.to_string(), cid, exp));
                            }
                        }
                    }
                }
            }
        }
        let open_url: tauri::Url = "https://open.spotify.com/".parse().unwrap();
        if let Ok(cookies) = wv.cookies_for_url(open_url) {
            if let Some(dc) = cookies.iter().find(|c| c.name() == "sp_dc") {
                let val = dc.value().to_string();
                if val.len() >= 16 {
                    captured = Some(val);
                    // Wait briefly for /api/token response capture if not yet seen
                    if captured_tok.is_none() {
                        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                        if let Ok(title) = wv.title() {
                            if let Some(b64) = title.strip_prefix("SPOMORI_TOK:") {
                                if let Ok(decoded) = base64_decode_simple(b64) {
                                    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&decoded) {
                                        if let (Some(tok), Some(exp)) = (
                                            v.get("accessToken").and_then(|x| x.as_str()),
                                            v.get("expiresAt").and_then(|x| x.as_i64()),
                                        ) {
                                            let cid = v
                                                .get("clientId")
                                                .and_then(|x| x.as_str())
                                                .map(str::to_string);
                                            captured_tok = Some((tok.to_string(), cid, exp));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
            }
        }
    }

    // Destroy child WebView immediately & wipe temp profile so 0 extra RAM lingers
    let _ = wv.destroy();
    let _ = std::fs::remove_dir_all(&tmp_dir);

    if let Some((tok, cid, exp)) = captured_tok {
        runtime
            .spotify
            .auth
            .seed_captured_access_token(tok, cid, exp, false)
            .await;
    }

    let Some(sp_dc) = captured else {
        return Err(IpcError {
            code: "auth_cancelled".into(),
            message: "Spotify sign-in was closed or timed out before capturing sp_dc.".into(),
        });
    };

    let _status = runtime.spotify.auth.set_sp_dc(&sp_dc).await?;
    let full_status = runtime.auth_status().await;
    let _ = app.emit("spomori://auth-state", &full_status);
    Ok(full_status)
}

fn base64_decode_simple(input: &str) -> Result<Vec<u8>, ()> {
    let lut = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b == b'=' {
            break;
        }
        let val = lut(b).ok_or(())?;
        acc = (acc << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}
