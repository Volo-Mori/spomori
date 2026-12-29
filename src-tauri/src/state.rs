use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use spomori_core::audio::spectrum::SpectrumAnalyzer;
use spomori_core::integrations::scrobble;
use spomori_core::ports::SecureStore;
use spomori_core::SpomoriRuntime;
use tauri::{AppHandle, Emitter};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::discord_rpc::{DiscordRpc, DiscordRpcState};
use crate::media_controls::SystemMediaControls;

pub struct AppState {
    pub runtime: Arc<SpomoriRuntime>,
    #[allow(dead_code)]
    pub media_controls: Arc<SystemMediaControls>,
    #[allow(dead_code)]
    pub discord_rpc: DiscordRpc,
    pub secure_store: Arc<dyn SecureStore>,
    pub spectrum_subs: Arc<Mutex<HashSet<String>>>,
}

impl AppState {
    pub fn set_spectrum_sub(&self, window_label: &str, active: bool) {
        let now_active = if let Ok(mut set) = self.spectrum_subs.lock() {
            if active {
                set.insert(window_label.to_string());
            } else {
                set.remove(window_label);
            }
            !set.is_empty()
        } else {
            false
        };
        self.runtime.engine.set_spectrum_active(now_active);
    }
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

pub fn spawn_spectrum_bridge(
    app: AppHandle,
    runtime: Arc<SpomoriRuntime>,
    subs: Arc<Mutex<HashSet<String>>>,
) {
    tauri::async_runtime::spawn(async move {
        let mut analyzer: Option<SpectrumAnalyzer> = None;
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(33)); // ~30 fps
        loop {
            interval.tick().await;
            let active = subs.lock().map(|s| !s.is_empty()).unwrap_or(false);
            if !active {
                runtime.engine.set_spectrum_active(false);
                // Zero-CPU idle sleep when no visible subscriber is attached
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                continue;
            }
            let Some(tap) = runtime.engine.spectrum_tap() else {
                continue;
            };
            tap.set_active(true);
            let az = analyzer.get_or_insert_with(|| SpectrumAnalyzer::new(tap.sample_rate));
            if let Some(bands) = az.analyze_tap(&tap) {
                let _ = app.emit("spomori://spectrum", bands.to_vec());
            }
        }
    });
}

pub fn spawn_event_bridge(
    app: AppHandle,
    runtime: Arc<SpomoriRuntime>,
    discord_rpc: DiscordRpc,
    secure_store: Arc<dyn SecureStore>,
) {
    let mut rx = runtime.events.subscribe();
    tauri::async_runtime::spawn(async move {
        let mut scrobbled_uri: Option<String> = None;
        let mut last_track_uri: Option<String> = None;
        let mut last_duration_ms: u64 = 0;
        let mut last_artist = String::new();
        let mut last_title = String::new();
        let mut last_album = String::new();
        let mut last_art: Option<String> = None;
        let mut last_playing = false;

        loop {
            match rx.recv().await {
                Ok(ev) => match ev {
                    spomori_core::domain::PlayerEvent::Tick {
                        position_ms,
                        duration_ms,
                        buffered_ms,
                        is_playing,
                        playback_gen,
                        track_uri,
                    } => {
                        let _ = app.emit(
                            "spomori://player-tick",
                            serde_json::json!({
                                "positionMs": position_ms,
                                "durationMs": duration_ms,
                                "bufferedMs": buffered_ms,
                                "isPlaying": is_playing,
                                "playbackGen": playback_gen,
                                "trackUri": track_uri
                            }),
                        );
                        // Scrobble once per track when >= min(duration/2, 4 min) and duration >= 30s
                        let dur = if duration_ms > 0 { duration_ms } else { last_duration_ms };
                        let threshold = (dur / 2).min(240_000);
                        if is_playing
                            && dur >= 30_000
                            && position_ms >= threshold
                            && last_track_uri.is_some()
                            && scrobbled_uri != last_track_uri
                        {
                            scrobbled_uri = last_track_uri.clone();
                            if let Ok(settings) = runtime.get_settings() {
                                let http = runtime.http.clone();
                                let store = secure_store.clone();
                                let artist = last_artist.clone();
                                let title = last_title.clone();
                                let album = last_album.clone();
                                if settings.listenbrainz_enabled || settings.lastfm_enabled {
                                    tauri::async_runtime::spawn(async move {
                                        let now_unix = spomori_core::db::now_sec();
                                        if settings.listenbrainz_enabled
                                            && let Ok(Some(tok)) = store.get_secret("listenbrainz_token") {
                                                let _ = scrobble::scrobble_listenbrainz(
                                                    &http, &tok, &artist, &title, &album, now_unix,
                                                )
                                                .await;
                                            }
                                        if settings.lastfm_enabled
                                            && let (Ok(Some(k)), Ok(Some(s)), Ok(Some(sk))) = (
                                                store.get_secret("lastfm_api_key"),
                                                store.get_secret("lastfm_api_secret"),
                                                store.get_secret("lastfm_session_key"),
                                            ) {
                                                let _ = scrobble::scrobble_lastfm(
                                                    &http, &k, &s, &sk, &artist, &title, now_unix,
                                                )
                                                .await;
                                            }
                                    });
                                }
                            }
                        }
                    }
                    spomori_core::domain::PlayerEvent::StateChanged { snapshot } => {
                        let is_playing = snapshot.status == spomori_core::domain::PlaybackStatus::Playing;
                        if let Some(t) = &snapshot.current_track {
                            if last_track_uri.as_deref() != Some(t.uri.as_str()) {
                                last_track_uri = Some(t.uri.clone());
                                scrobbled_uri = None;
                            }
                            last_title = t.title.clone();
                            last_artist = t.artists_display.clone();
                            last_album = t.album_name.clone();
                            last_art = t.artwork_url.clone();
                            last_duration_ms = snapshot.duration_ms.max(t.duration_ms);
                        }
                        if is_playing != last_playing || snapshot.current_track.is_some() {
                            last_playing = is_playing;
                            let rpc_enabled = runtime
                                .get_settings()
                                .map(|s| s.discord_rpc_enabled)
                                .unwrap_or(false);
                            discord_rpc.update(DiscordRpcState {
                                enabled: rpc_enabled,
                                playing: is_playing,
                                title: last_title.clone(),
                                artist: last_artist.clone(),
                                artwork_url: last_art.clone(),
                                position_ms: snapshot.position_ms,
                                duration_ms: last_duration_ms,
                            });
                        }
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
                    spomori_core::domain::PlayerEvent::PlaylistDownloadProgress {
                        playlist_uri,
                        current_track_uri,
                        completed,
                        total,
                        failed,
                        active,
                    } => {
                        let _ = app.emit(
                            "spomori://playlist-download-progress",
                            serde_json::json!({
                                "playlistUri": playlist_uri,
                                "currentTrackUri": current_track_uri,
                                "completed": completed,
                                "total": total,
                                "failed": failed,
                                "active": active
                            }),
                        );
                    }
                    spomori_core::domain::PlayerEvent::TrackDownloadState {
                        track_uri,
                        state,
                    } => {
                        let _ = app.emit(
                            "spomori://track-download-state",
                            serde_json::json!({
                                "trackUri": track_uri,
                                "state": state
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
#[cfg(any(target_os = "android", target_os = "ios"))]
pub async fn open_ephemeral_spotify_login(
    _app: AppHandle,
    _runtime: Arc<SpomoriRuntime>,
) -> Result<spomori_core::domain::AuthStatus, IpcError> {
    Err(IpcError {
        code: "mobile_unsupported".into(),
        message: "Use Settings -> Pair with Desktop (LAN Sync) or paste sp_dc on Android.".into(),
    })
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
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
        if captured_tok.is_none()
            && let Ok(title) = wv.title()
                && let Some(b64) = title.strip_prefix("SPOMORI_TOK:")
                    && let Ok(decoded) = base64_decode_simple(b64)
                        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&decoded)
                            && let (Some(tok), Some(exp)) = (
                                v.get("accessToken").and_then(|x| x.as_str()),
                                v.get("expiresAt").and_then(|x| x.as_i64()),
                            ) {
                                let cid = v
                                    .get("clientId")
                                    .and_then(|x| x.as_str())
                                    .map(str::to_string);
                                captured_tok = Some((tok.to_string(), cid, exp));
                            }
        let open_url: tauri::Url = "https://open.spotify.com/".parse().unwrap();
        if let Ok(cookies) = wv.cookies_for_url(open_url)
            && let Some(dc) = cookies.iter().find(|c| c.name() == "sp_dc") {
                let val = dc.value().to_string();
                if val.len() >= 16 {
                    captured = Some(val);
                    // Wait briefly for /api/token response capture if not yet seen
                    if captured_tok.is_none() {
                        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                        if let Ok(title) = wv.title()
                            && let Some(b64) = title.strip_prefix("SPOMORI_TOK:")
                                && let Ok(decoded) = base64_decode_simple(b64)
                                    && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&decoded)
                                        && let (Some(tok), Some(exp)) = (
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
                    break;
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

#[cfg(not(any(target_os = "android", target_os = "ios")))]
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
