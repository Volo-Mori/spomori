use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::db::{extras_repo, playlists_repo, tracks_repo, Database};
use crate::domain::{BannedItem, BookmarkItem, PlaylistSummary, Track};
use crate::error::CoreError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncPayload {
    pub sp_dc: Option<String>,
    pub tracks: Vec<Track>,
    pub playlists: Vec<PlaylistSummary>,
    pub playlist_items: Vec<(String, Vec<String>)>,
    pub banned_items: Vec<BannedItem>,
    pub bookmarks: Vec<BookmarkItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncOffer {
    pub url: String,
    pub pin: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncImportReport {
    pub tracks_imported: u32,
    pub playlists_imported: u32,
    pub bans_imported: u32,
    pub bookmarks_imported: u32,
    pub auth_imported: bool,
}

/// Validates a one-time pairing PIN against expected PIN, expiry, and single-use flag.
pub fn validate_pin(
    provided: &str,
    expected: &str,
    created: Instant,
    ttl: Duration,
    consumed: &AtomicBool,
) -> Result<(), &'static str> {
    if created.elapsed() > ttl {
        return Err("expired");
    }
    if consumed.load(Ordering::Acquire) {
        return Err("already_used");
    }
    if provided.trim() != expected {
        return Err("invalid_pin");
    }
    if consumed
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("already_used");
    }
    Ok(())
}

/// Generates a 6-digit numeric pairing PIN using OS randomness.
pub fn generate_pin() -> String {
    let n = (uuid::Uuid::new_v4().as_u128() % 1_000_000) as u32;
    format!("{n:06}")
}

/// Discovers the best local LAN IPv4 address without contacting any external server.
pub fn local_lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.168.1.1:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

/// Snapshots the local SQLite library + optional Spotify `sp_dc` cookie for LAN transfer.
pub fn export_payload(db: &Database, sp_dc: Option<String>) -> Result<LanSyncPayload, CoreError> {
    let (tracks, playlists, playlist_items, banned_items, bookmarks) = db.read(|c| {
        let mut tracks = Vec::new();
        for uri in tracks_repo::get_liked_uris(c)? {
            if let Some(t) = tracks_repo::get_track(c, &uri)? {
                tracks.push(t);
            }
        }
        let playlists = playlists_repo::list_playlists(c)?;
        let mut playlist_items = Vec::with_capacity(playlists.len());
        for pl in &playlists {
            let uris = playlists_repo::get_playlist_track_uris(c, &pl.uri)?;
            playlist_items.push((pl.uri.clone(), uris));
        }
        let banned_items = extras_repo::list_banned_items(c)?;
        let bookmarks = extras_repo::list_bookmarks(c)?;
        Ok((tracks, playlists, playlist_items, banned_items, bookmarks))
    })?;

    Ok(LanSyncPayload {
        sp_dc,
        tracks,
        playlists,
        playlist_items,
        banned_items,
        bookmarks,
    })
}

/// Imports a received LAN sync payload into the local SQLite database.
pub fn import_payload(db: &Database, payload: LanSyncPayload) -> Result<LanSyncImportReport, CoreError> {
    let mut report = LanSyncImportReport {
        auth_imported: payload.sp_dc.as_deref().is_some_and(|s| !s.trim().is_empty()),
        ..Default::default()
    };

    db.write(|c| {
        if !payload.tracks.is_empty() {
            tracks_repo::upsert_tracks_batch(c, &payload.tracks, true)?;
            report.tracks_imported = payload.tracks.len() as u32;
        }
        for pl in &payload.playlists {
            playlists_repo::upsert_playlist(c, pl, None)?;
            report.playlists_imported += 1;
        }
        for (pl_uri, uris) in &payload.playlist_items {
            // Only insert items for tracks present in local DB to satisfy FK constraints
            let valid: Vec<String> = uris
                .iter()
                .filter(|u| tracks_repo::get_track(c, u).ok().flatten().is_some())
                .cloned()
                .collect();
            if !valid.is_empty() {
                playlists_repo::replace_playlist_items(c, pl_uri, &valid)?;
            }
        }
        for b in &payload.banned_items {
            extras_repo::ban_item(c, &b.kind, &b.item_key, &b.label)?;
            report.bans_imported += 1;
        }
        for bm in &payload.bookmarks {
            if tracks_repo::get_track(c, &bm.track_uri).ok().flatten().is_some() {
                let _ = extras_repo::add_bookmark(c, &bm.track_uri, bm.position_ms, &bm.note);
                report.bookmarks_imported += 1;
            }
        }
        Ok(())
    })?;
    Ok(report)
}

/// Starts a temporary 60-second single-use HTTP server serving `payload` at `/sync?pin=XXXXXX`.
pub fn start_one_shot_lan_server(payload: LanSyncPayload) -> Result<LanSyncOffer, CoreError> {
    let listener = TcpListener::bind("0.0.0.0:0")
        .map_err(|e| CoreError::Internal(format!("LAN sync bind failed: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| CoreError::Internal(format!("LAN sync addr failed: {e}")))?
        .port();
    let _ = listener.set_nonblocking(true);

    let pin = generate_pin();
    let pin_bg = pin.clone();
    let json = serde_json::to_vec(&payload)?;
    let ttl = Duration::from_secs(60);
    let created = Instant::now();
    let consumed = Arc::new(AtomicBool::new(false));
    let url = format!("http://{}:{port}", local_lan_ip());

    std::thread::Builder::new()
        .name("spomori-lan-sync".into())
        .spawn(move || {
            while created.elapsed() < ttl && !consumed.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        handle_client(stream, &pin_bg, created, ttl, &consumed, &json);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => break,
                }
            }
        })
        .ok();

    Ok(LanSyncOffer {
        url,
        pin,
        expires_in_secs: 60,
    })
}

fn handle_client(
    mut stream: TcpStream,
    expected_pin: &str,
    created: Instant,
    ttl: Duration,
    consumed: &AtomicBool,
    payload_json: &[u8],
) {
    let mut buf = [0u8; 1024];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");
    let provided = path
        .split('?')
        .nth(1)
        .and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix("pin="))
        })
        .unwrap_or("");

    match validate_pin(provided, expected_pin, created, ttl, consumed) {
        Ok(()) => {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_json.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(payload_json);
            let _ = stream.flush();
        }
        Err("invalid_pin") => {
            let body = b"{\"error\":\"invalid_pin\"}";
            let hdr = format!(
                "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(body);
        }
        Err(_) => {
            let body = b"{\"error\":\"expired_or_used\"}";
            let hdr = format!(
                "HTTP/1.1 410 Gone\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(body);
        }
    }
}

/// Fetches a payload from a desktop Spomori LAN sync server using `base_url` and 6-digit `pin`.
pub async fn fetch_from_desktop(
    http: &reqwest::Client,
    base_url: &str,
    pin: &str,
) -> Result<LanSyncPayload, CoreError> {
    let base = base_url.trim().trim_end_matches('/');
    let url = format!("{base}/sync?pin={}", urlencoding::encode(pin.trim()));
    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(CoreError::InvalidInput(format!(
            "LAN sync rejected (HTTP {})",
            resp.status()
        )));
    }
    Ok(resp.json::<LanSyncPayload>().await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ArtistRef;

    #[test]
    fn pin_validation_enforces_match_single_use_and_expiry() {
        let consumed = AtomicBool::new(false);
        let now = Instant::now();
        let ttl = Duration::from_secs(60);

        assert_eq!(validate_pin("000000", "123456", now, ttl, &consumed), Err("invalid_pin"));
        assert!(validate_pin("123456", "123456", now, ttl, &consumed).is_ok());
        assert_eq!(validate_pin("123456", "123456", now, ttl, &consumed), Err("already_used"));

        let consumed2 = AtomicBool::new(false);
        let expired = Instant::now() - Duration::from_secs(61);
        assert_eq!(validate_pin("123456", "123456", expired, ttl, &consumed2), Err("expired"));
    }

    #[test]
    fn payload_round_trips_between_two_databases() {
        let src = Database::open_in_memory().unwrap();
        let dst = Database::open_in_memory().unwrap();

        let track = Track {
            uri: "spotify:track:lan1".into(),
            source: "spotify".into(),
            source_id: "lan1".into(),
            title: "Starlight".into(),
            artists: vec![ArtistRef {
                uri: "spotify:artist:m1".into(),
                name: "Muse".into(),
            }],
            artists_display: "Muse".into(),
            album_uri: None,
            album_name: "Black Holes".into(),
            track_number: Some(1),
            disc_number: Some(1),
            duration_ms: 240_000,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: true,
            is_pinned_audio: false,
            matched_video_id: None,
        };
        src.write(|c| {
            tracks_repo::upsert_track(c, &track)?;
            extras_repo::ban_item(c, "artist", "spammer", "Spammer")?;
            extras_repo::add_bookmark(c, &track.uri, 33_000, "Chorus")?;
            Ok(())
        })
        .unwrap();

        let payload = export_payload(&src, Some("test-sp-dc".into())).unwrap();
        let report = import_payload(&dst, payload).unwrap();
        assert_eq!(report.tracks_imported, 1);
        assert_eq!(report.bans_imported, 1);
        assert_eq!(report.bookmarks_imported, 1);
        assert!(report.auth_imported);
        assert_eq!(dst.read(extras_repo::list_bookmarks).unwrap().len(), 1);
        assert_eq!(dst.read(extras_repo::list_banned_items).unwrap().len(), 1);
    }
}
