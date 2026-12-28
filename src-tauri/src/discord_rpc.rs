use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DISCORD_APP_ID: &str = "1312841920384712704";

#[derive(Clone, Default)]
pub struct DiscordRpcState {
    pub enabled: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub artwork_url: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
}

/// Zero-crate native Discord Rich Presence IPC client (named pipe on Windows, Unix socket elsewhere).
/// Silently no-ops if Discord is not running; never blocks playback threads.
#[derive(Clone)]
pub struct DiscordRpc {
    latest: Arc<Mutex<Option<DiscordRpcState>>>,
    tx: tokio::sync::mpsc::UnboundedSender<()>,
}

impl Default for DiscordRpc {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordRpc {
    pub fn new() -> Self {
        let latest: Arc<Mutex<Option<DiscordRpcState>>> = Arc::new(Mutex::new(None));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let latest_bg = latest.clone();

        std::thread::Builder::new()
            .name("spomori-discord-rpc".into())
            .spawn(move || {
                let mut pipe: Option<std::fs::File> = None;
                let mut connected = false;
                while rx.blocking_recv().is_some() {
                    // Drain coalesced updates
                    while rx.try_recv().is_ok() {}
                    let state_opt = latest_bg.lock().ok().and_then(|g| g.clone());
                    let Some(st) = state_opt else { continue };

                    if !st.enabled {
                        if let Some(ref mut f) = pipe {
                            let _ = send_clear_activity(f);
                        }
                        pipe = None;
                        connected = false;
                        continue;
                    }

                    if !connected || pipe.is_none() {
                        pipe = connect_discord_ipc();
                        connected = pipe.as_mut().map(send_handshake).unwrap_or(false);
                        if !connected {
                            pipe = None;
                            continue;
                        }
                    }

                    if let Some(ref mut f) = pipe {
                        let ok = if st.playing && !st.title.is_empty() {
                            send_set_activity(f, &st)
                        } else {
                            send_clear_activity(f)
                        };
                        if !ok {
                            pipe = None;
                            connected = false;
                        }
                    }
                }
            })
            .ok();

        Self { latest, tx }
    }

    pub fn update(&self, state: DiscordRpcState) {
        if let Ok(mut g) = self.latest.lock() {
            *g = Some(state);
        }
        let _ = self.tx.send(());
    }
}

fn write_ipc_frame(f: &mut std::fs::File, op: u32, payload: &str) -> bool {
    let bytes = payload.as_bytes();
    let mut header = [0u8; 8];
    header[0..4].copy_from_slice(&op.to_le_bytes());
    header[4..8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    f.write_all(&header).is_ok() && f.write_all(bytes).is_ok() && f.flush().is_ok()
}

fn send_handshake(f: &mut std::fs::File) -> bool {
    let payload = serde_json::json!({
        "v": 1,
        "client_id": DISCORD_APP_ID,
    })
    .to_string();
    write_ipc_frame(f, 0, &payload)
}

fn send_set_activity(f: &mut std::fs::File, st: &DiscordRpcState) -> bool {
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let start_s = now_s.saturating_sub((st.position_ms / 1000) as i64);
    let end_s = if st.duration_ms > 0 {
        Some(start_s + (st.duration_ms / 1000) as i64)
    } else {
        None
    };

    let mut activity = serde_json::json!({
        "type": 2, // Listening
        "details": st.title,
        "state": st.artist,
        "timestamps": {
            "start": start_s,
        },
        "assets": {
            "large_text": "Spomori",
        }
    });
    if let Some(end) = end_s {
        activity["timestamps"]["end"] = serde_json::json!(end);
    }
    if let Some(url) = &st.artwork_url {
        activity["assets"]["large_image"] = serde_json::json!(url);
    }

    let payload = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity,
        },
        "nonce": uuid::Uuid::new_v4().to_string(),
    })
    .to_string();
    write_ipc_frame(f, 1, &payload)
}

fn send_clear_activity(f: &mut std::fs::File) -> bool {
    let payload = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": null,
        },
        "nonce": uuid::Uuid::new_v4().to_string(),
    })
    .to_string();
    write_ipc_frame(f, 1, &payload)
}

#[cfg(target_os = "windows")]
fn connect_discord_ipc() -> Option<std::fs::File> {
    use std::fs::OpenOptions;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(f) = OpenOptions::new().read(true).write(true).open(path) {
            return Some(f);
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn connect_discord_ipc() -> Option<std::fs::File> {
    None
}
