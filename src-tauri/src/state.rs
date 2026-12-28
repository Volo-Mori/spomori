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

    let wv = WebviewWindowBuilder::new(&app, "spotify-auth", WebviewUrl::External(login_url))
        .title("Sign in to Spotify — Spomori")
        .inner_size(480.0, 720.0)
        .center()
        .data_directory(tmp_dir.clone())
        .build()
        .map_err(|e| IpcError {
            code: "auth_window".into(),
            message: format!("failed to open login window: {e}"),
        })?;

    let mut captured: Option<String> = None;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);

    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(750)).await;
        if app.get_webview_window("spotify-auth").is_none() {
            break;
        }
        let open_url: tauri::Url = "https://open.spotify.com/".parse().unwrap();
        if let Ok(cookies) = wv.cookies_for_url(open_url) {
            if let Some(dc) = cookies.iter().find(|c| c.name() == "sp_dc") {
                let val = dc.value().to_string();
                if val.len() >= 16 {
                    captured = Some(val);
                    break;
                }
            }
        }
    }

    // Destroy child WebView immediately & wipe temp profile so 0 extra RAM lingers
    let _ = wv.destroy();
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let Some(sp_dc) = captured else {
        return Err(IpcError {
            code: "auth_cancelled".into(),
            message: "Spotify sign-in was closed or timed out before capturing sp_dc.".into(),
        });
    };

    let status = runtime.spotify.auth.set_sp_dc(&sp_dc).await?;
    let full_status = runtime.auth_status().await;
    let _ = app.emit("spomori://auth-state", &full_status);
    let _ = status;
    Ok(full_status)
}
