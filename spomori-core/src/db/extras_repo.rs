use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Local, Timelike};
use rusqlite::{params, Connection, OptionalExtension};

use crate::audio::sponsorblock::SkipSegment;
use crate::domain::{
    BackupImportReport, BannedItem, BookmarkItem, DedupeReport, DspStudioConfig, EqConfig,
    FollowedArtist, HiddenTrackItem, PlaylistSummary, Track, WrappedStats, WrappedTopArtist,
    WrappedTopTrack,
};
use crate::error::CoreError;
use crate::matcher::normalize::normalize_text;

use super::now_ms;

// --- SponsorBlock Cache ---

pub fn get_sponsorblock_segments(
    conn: &Connection,
    video_id: &str,
) -> Result<Option<Vec<SkipSegment>>, CoreError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT segments_json FROM sponsorblock_segments WHERE video_id = ?1",
            params![video_id],
            |r| r.get(0),
        )
        .optional()?;
    match raw {
        Some(json) => Ok(Some(serde_json::from_str(&json).unwrap_or_default())),
        None => Ok(None),
    }
}

pub fn put_sponsorblock_segments(
    conn: &Connection,
    video_id: &str,
    segments: &[SkipSegment],
) -> Result<(), CoreError> {
    let json = serde_json::to_string(segments)?;
    conn.execute(
        "INSERT INTO sponsorblock_segments (video_id, segments_json, fetched_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(video_id) DO UPDATE SET
            segments_json = excluded.segments_json,
            fetched_at = excluded.fetched_at",
        params![video_id, json, now_ms()],
    )?;
    Ok(())
}

// --- Universal Trashbin (Global Auto-Skip) ---

pub fn ban_item(conn: &Connection, kind: &str, item_key: &str, label: &str) -> Result<(), CoreError> {
    let norm_kind = if kind == "artist" { "artist" } else { "track" };
    let key = if norm_kind == "artist" {
        normalize_text(item_key)
    } else {
        item_key.trim().to_string()
    };
    if key.is_empty() {
        return Err(CoreError::InvalidInput("empty ban key".into()));
    }
    conn.execute(
        "INSERT INTO banned_items (kind, item_key, label, created_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(kind, item_key) DO UPDATE SET label = excluded.label",
        params![norm_kind, key, label.trim(), now_ms()],
    )?;
    Ok(())
}

pub fn unban_item(conn: &Connection, kind: &str, item_key: &str) -> Result<(), CoreError> {
    let norm_kind = if kind == "artist" { "artist" } else { "track" };
    let key = if norm_kind == "artist" {
        normalize_text(item_key)
    } else {
        item_key.trim().to_string()
    };
    conn.execute(
        "DELETE FROM banned_items WHERE kind = ?1 AND item_key = ?2",
        params![norm_kind, key],
    )?;
    Ok(())
}

pub fn list_banned_items(conn: &Connection) -> Result<Vec<BannedItem>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT kind, item_key, label, created_at
         FROM banned_items ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(BannedItem {
            kind: r.get(0)?,
            item_key: r.get(1)?,
            label: r.get(2)?,
            created_at: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn is_track_banned(conn: &Connection, track: &Track) -> Result<bool, CoreError> {
    let hit_hidden: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM hidden_tracks WHERE track_uri = ?1 LIMIT 1",
            params![track.uri],
            |r| r.get(0),
        )
        .optional()?;
    if hit_hidden.is_some() {
        return Ok(true);
    }
    let hit_track: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM banned_items WHERE kind = 'track' AND item_key = ?1 LIMIT 1",
            params![track.uri],
            |r| r.get(0),
        )
        .optional()?;
    if hit_track.is_some() {
        return Ok(true);
    }
    for artist in &track.artists {
        let key = normalize_text(&artist.name);
        if key.is_empty() {
            continue;
        }
        let hit: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM banned_items WHERE kind = 'artist' AND item_key = ?1 LIMIT 1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        if hit.is_some() {
            return Ok(true);
        }
    }
    let disp_key = normalize_text(&track.artists_display);
    if !disp_key.is_empty() {
        let hit: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM banned_items WHERE kind = 'artist' AND item_key = ?1 LIMIT 1",
                params![disp_key],
                |r| r.get(0),
            )
            .optional()?;
        if hit.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

// --- Hidden Tracks (Spotify-style Hide/Unhide with Metadata) ---

pub fn hide_track(
    conn: &Connection,
    track_uri: &str,
    title: &str,
    artist: &str,
    artwork_url: Option<&str>,
) -> Result<(), CoreError> {
    let uri = track_uri.trim();
    if uri.is_empty() {
        return Err(CoreError::InvalidInput("empty track uri".into()));
    }
    let ts = now_ms();
    conn.execute(
        "INSERT INTO hidden_tracks (track_uri, title, artist, artwork_url, hidden_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(track_uri) DO UPDATE SET
            title = CASE WHEN excluded.title != '' THEN excluded.title ELSE hidden_tracks.title END,
            artist = CASE WHEN excluded.artist != '' THEN excluded.artist ELSE hidden_tracks.artist END,
            artwork_url = COALESCE(excluded.artwork_url, hidden_tracks.artwork_url),
            hidden_at = excluded.hidden_at",
        params![uri, title.trim(), artist.trim(), artwork_url, ts],
    )?;
    let label = if artist.trim().is_empty() {
        title.trim().to_string()
    } else {
        format!("{} — {}", title.trim(), artist.trim())
    };
    ban_item(conn, "track", uri, &label)?;
    Ok(())
}

pub fn unhide_track(conn: &Connection, track_uri: &str) -> Result<(), CoreError> {
    let uri = track_uri.trim();
    conn.execute("DELETE FROM hidden_tracks WHERE track_uri = ?1", params![uri])?;
    unban_item(conn, "track", uri)?;
    Ok(())
}

pub fn unhide_all_tracks(conn: &mut Connection) -> Result<u32, CoreError> {
    let n1 = conn.execute("DELETE FROM hidden_tracks", [])?;
    let n2 = conn.execute("DELETE FROM banned_items WHERE kind = 'track'", [])?;
    Ok(n1.max(n2) as u32)
}

pub fn list_hidden_tracks(conn: &Connection) -> Result<Vec<HiddenTrackItem>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT h.track_uri,
                CASE WHEN h.title != '' THEN h.title ELSE COALESCE(t.title, h.track_uri) END,
                CASE WHEN h.artist != '' THEN h.artist ELSE COALESCE(t.artists_display, '') END,
                COALESCE(h.artwork_url, t.artwork_url),
                h.hidden_at
         FROM hidden_tracks h
         LEFT JOIN tracks t ON t.uri = h.track_uri
         UNION
         SELECT b.item_key,
                COALESCE(t.title, b.label),
                COALESCE(t.artists_display, ''),
                t.artwork_url,
                b.created_at
         FROM banned_items b
         LEFT JOIN tracks t ON t.uri = b.item_key
         WHERE b.kind = 'track'
           AND NOT EXISTS (SELECT 1 FROM hidden_tracks h2 WHERE h2.track_uri = b.item_key)
         ORDER BY 5 DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(HiddenTrackItem {
            track_uri: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            artwork_url: r.get(3)?,
            hidden_at: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

// --- Full Library Backup & Restore (JSON) ---

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupPlaylistEntry {
    summary: PlaylistSummary,
    track_uris: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BackupRemovalEntry {
    playlist_uri: String,
    track_uri: String,
    removed_at: i64,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BackupHistoryEntry {
    track_uri: String,
    context_uri: Option<String>,
    played_at: i64,
    listened_ms: u64,
    completed: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryBackupPayload {
    version: u32,
    exported_at: i64,
    local_playlists: Vec<BackupPlaylistEntry>,
    playlist_removals: Vec<BackupRemovalEntry>,
    hidden_tracks: Vec<HiddenTrackItem>,
    followed_artists: Vec<FollowedArtist>,
    tracks: Vec<Track>,
    eq_config: Option<EqConfig>,
    dsp_config: Option<DspStudioConfig>,
    play_history: Vec<BackupHistoryEntry>,
}

pub fn export_library_backup_json(conn: &Connection) -> Result<String, CoreError> {
    let all_playlists = super::playlists_repo::list_playlists(conn)?;
    let mut local_playlists = Vec::new();
    let mut track_uri_set = HashSet::new();
    for p in all_playlists.into_iter().filter(|p| p.source == "local") {
        let uris = super::playlists_repo::get_playlist_track_uris(conn, &p.uri)?;
        for u in &uris {
            track_uri_set.insert(u.clone());
        }
        local_playlists.push(BackupPlaylistEntry {
            summary: p,
            track_uris: uris,
        });
    }

    let mut rem_stmt = conn.prepare(
        "SELECT playlist_uri, track_uri, removed_at FROM playlist_removed_tracks",
    )?;
    let playlist_removals: Vec<BackupRemovalEntry> = rem_stmt
        .query_map([], |r| {
            Ok(BackupRemovalEntry {
                playlist_uri: r.get(0)?,
                track_uri: r.get(1)?,
                removed_at: r.get(2)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    drop(rem_stmt);

    let hidden_tracks = list_hidden_tracks(conn)?;
    let followed_artists = super::playlists_repo::list_followed_artists(conn)?;

    let mut hist_stmt = conn.prepare(
        "SELECT track_uri, context_uri, played_at, listened_ms, completed
         FROM play_history ORDER BY played_at DESC LIMIT 2000",
    )?;
    let play_history: Vec<BackupHistoryEntry> = hist_stmt
        .query_map([], |r| {
            let uri: String = r.get(0)?;
            track_uri_set.insert(uri.clone());
            Ok(BackupHistoryEntry {
                track_uri: uri,
                context_uri: r.get(1)?,
                played_at: r.get(2)?,
                listened_ms: r.get::<_, i64>(3)?.max(0) as u64,
                completed: r.get::<_, i64>(4)? != 0,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    drop(hist_stmt);

    let uri_vec: Vec<String> = track_uri_set.into_iter().collect();
    let tracks = super::tracks_repo::get_tracks_by_uris(conn, &uri_vec)?;
    let eq_config = super::state_repo::get_setting::<EqConfig>(conn, "eq_config")?;
    let dsp_config = super::state_repo::get_setting::<DspStudioConfig>(conn, "dsp_config")?;

    let payload = LibraryBackupPayload {
        version: 1,
        exported_at: now_ms(),
        local_playlists,
        playlist_removals,
        hidden_tracks,
        followed_artists,
        tracks,
        eq_config,
        dsp_config,
        play_history,
    };
    Ok(serde_json::to_string(&payload)?)
}

pub fn import_library_backup_json(
    conn: &mut Connection,
    json: &str,
) -> Result<BackupImportReport, CoreError> {
    let payload: LibraryBackupPayload = serde_json::from_str(json)
        .map_err(|e| CoreError::InvalidInput(format!("invalid backup JSON: {e}")))?;
    let mut report = BackupImportReport::default();

    if !payload.tracks.is_empty() {
        super::tracks_repo::upsert_tracks_batch(conn, &payload.tracks, false)?;
    }

    for entry in payload.local_playlists {
        super::playlists_repo::upsert_playlist(conn, &entry.summary, None)?;
        let valid_uris: Vec<String> = entry
            .track_uris
            .into_iter()
            .filter(|u| {
                conn.query_row("SELECT 1 FROM tracks WHERE uri = ?1", params![u], |r| r.get::<_, i64>(0))
                    .optional()
                    .ok()
                    .flatten()
                    .is_some()
            })
            .collect();
        super::playlists_repo::replace_playlist_items(conn, &entry.summary.uri, &valid_uris)?;
        report.playlists_restored += 1;
    }

    for rem in payload.playlist_removals {
        conn.execute(
            "INSERT INTO playlist_removed_tracks (playlist_uri, track_uri, removed_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(playlist_uri, track_uri) DO UPDATE SET removed_at = excluded.removed_at",
            params![rem.playlist_uri, rem.track_uri, rem.removed_at],
        )?;
        report.removals_restored += 1;
    }

    for h in payload.hidden_tracks {
        hide_track(conn, &h.track_uri, &h.title, &h.artist, h.artwork_url.as_deref())?;
        report.hidden_tracks_restored += 1;
    }

    for a in payload.followed_artists {
        super::playlists_repo::upsert_followed_artist(conn, &a)?;
        report.artists_restored += 1;
    }

    if let Some(eq) = payload.eq_config {
        super::state_repo::set_setting(conn, "eq_config", &eq)?;
    }
    if let Some(dsp) = payload.dsp_config {
        super::state_repo::set_setting(conn, "dsp_config", &dsp)?;
    }

    for h in payload.play_history {
        let track_exists: bool = conn
            .query_row("SELECT 1 FROM tracks WHERE uri = ?1", params![h.track_uri], |r| r.get::<_, i64>(0))
            .optional()?
            .is_some();
        if !track_exists {
            continue;
        }
        let dup: bool = conn
            .query_row(
                "SELECT 1 FROM play_history WHERE track_uri = ?1 AND played_at = ?2 LIMIT 1",
                params![h.track_uri, h.played_at],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some();
        if !dup {
            conn.execute(
                "INSERT INTO play_history (track_uri, context_uri, played_at, listened_ms, completed)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    h.track_uri,
                    h.context_uri,
                    h.played_at,
                    h.listened_ms as i64,
                    i64::from(h.completed)
                ],
            )?;
            report.history_restored += 1;
        }
    }

    Ok(report)
}

// --- Timestamp Bookmarks ---

pub fn add_bookmark(
    conn: &Connection,
    track_uri: &str,
    position_ms: u64,
    note: &str,
) -> Result<BookmarkItem, CoreError> {
    let ts = now_ms();
    conn.execute(
        "INSERT INTO bookmarks (track_uri, position_ms, note, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![track_uri, position_ms as i64, note.trim(), ts],
    )?;
    let id = conn.last_insert_rowid();
    let (title, artists_display, artwork_url): (String, String, Option<String>) = conn
        .query_row(
            "SELECT title, artists_display, artwork_url FROM tracks WHERE uri = ?1",
            params![track_uri],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap_or_else(|_| (track_uri.to_string(), String::new(), None));
    Ok(BookmarkItem {
        id,
        track_uri: track_uri.to_string(),
        track_title: title,
        artists_display,
        artwork_url,
        position_ms,
        note: note.trim().to_string(),
        created_at: ts,
    })
}

pub fn list_bookmarks(conn: &Connection) -> Result<Vec<BookmarkItem>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT b.id, b.track_uri, COALESCE(t.title, b.track_uri), COALESCE(t.artists_display, ''),
                t.artwork_url, b.position_ms, b.note, b.created_at
         FROM bookmarks b
         LEFT JOIN tracks t ON t.uri = b.track_uri
         ORDER BY b.created_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(BookmarkItem {
            id: r.get(0)?,
            track_uri: r.get(1)?,
            track_title: r.get(2)?,
            artists_display: r.get(3)?,
            artwork_url: r.get(4)?,
            position_ms: r.get::<_, i64>(5)?.max(0) as u64,
            note: r.get(6)?,
            created_at: r.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn delete_bookmark(conn: &Connection, id: i64) -> Result<(), CoreError> {
    conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])?;
    Ok(())
}

// --- 1-Click Playlist Deduplicator ---

pub fn dedupe_playlist(conn: &mut Connection, playlist_uri: &str) -> Result<DedupeReport, CoreError> {
    let tx = conn.transaction()?;
    let rows: Vec<(String, String, String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT pi.track_uri, COALESCE(t.title_norm, ''), COALESCE(t.artists_norm, ''), pi.added_at
             FROM playlist_items pi
             LEFT JOIN tracks t ON t.uri = pi.track_uri
             WHERE pi.playlist_uri = ?1
             ORDER BY pi.position ASC",
        )?;
        let iter = stmt.query_map(params![playlist_uri], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        let mut v = Vec::new();
        for item in iter {
            v.push(item?);
        }
        v
    };

    let original_len = rows.len() as u32;
    let mut seen_uri = HashSet::new();
    let mut seen_norm = HashSet::new();
    let mut keep: Vec<(String, i64)> = Vec::with_capacity(rows.len());

    for (uri, title_norm, artists_norm, added_at) in rows {
        let exact_dup = !seen_uri.insert(uri.clone());
        let base_title = strip_edition_suffix(&title_norm);
        let norm_key = if !base_title.is_empty() {
            Some(format!("{base_title}||{artists_norm}"))
        } else {
            None
        };
        let norm_dup = norm_key
            .as_ref()
            .is_some_and(|k| !seen_norm.insert(k.clone()));
        if !exact_dup && !norm_dup {
            keep.push((uri, added_at));
        }
    }

    let remaining = keep.len() as u32;
    let removed = original_len.saturating_sub(remaining);

    if removed > 0 {
        tx.execute(
            "DELETE FROM playlist_items WHERE playlist_uri = ?1",
            params![playlist_uri],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO playlist_items (playlist_uri, position, track_uri, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (idx, (uri, added_at)) in keep.iter().enumerate() {
                stmt.execute(params![playlist_uri, idx as i64, uri, added_at])?;
            }
        }
        tx.execute(
            "UPDATE playlists SET track_count = ?1, updated_at = ?2 WHERE uri = ?3",
            params![remaining as i64, now_ms(), playlist_uri],
        )?;
    }

    tx.commit()?;
    Ok(DedupeReport {
        removed_count: removed,
        remaining_count: remaining,
    })
}

fn strip_edition_suffix(title_norm: &str) -> &str {
    let mut s = title_norm.trim();
    for suffix in &[
        "remastered",
        "remaster",
        "deluxe edition",
        "radio edit",
        "explicit",
        "clean",
        "single version",
        "album version",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim_end();
        }
    }
    s
}

// --- Wrapped Anytime Analytics ---

pub fn get_wrapped_stats(conn: &Connection, range: &str) -> Result<WrappedStats, CoreError> {
    let now = now_ms();
    let (norm_range, since_ms): (&str, i64) = match range {
        "7d" => ("7d", now - 7 * 86_400_000),
        "30d" => ("30d", now - 30 * 86_400_000),
        _ => ("all", 0),
    };

    let mut stmt = conn.prepare(
        "SELECT h.track_uri, h.played_at, h.listened_ms, h.completed,
                COALESCE(t.title, h.track_uri), COALESCE(t.artists_display, 'Unknown Artist'), t.artwork_url
         FROM play_history h
         LEFT JOIN tracks t ON t.uri = h.track_uri
         WHERE h.played_at >= ?1
         ORDER BY h.played_at DESC",
    )?;

    let mut total_ms: u64 = 0;
    let mut total_plays: u32 = 0;
    let mut hourly = vec![0u32; 24];
    let mut active_days: HashSet<(i32, u32)> = HashSet::new();

    struct TrackAgg {
        title: String,
        artists_display: String,
        artwork_url: Option<String>,
        plays: u32,
        ms: u64,
        skips: u32,
    }
    let mut track_map: HashMap<String, TrackAgg> = HashMap::new();
    let mut artist_map: HashMap<String, (u32, u64)> = HashMap::new();

    let rows = stmt.query_map(params![since_ms], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?.max(0) as u64,
            r.get::<_, i64>(3)? != 0,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;

    for row in rows {
        let (uri, played_at, listened_ms, completed, title, artists_display, artwork_url) = row?;
        total_ms += listened_ms;
        total_plays += 1;

        if let Some(dt) = DateTime::from_timestamp_millis(played_at) {
            let local_dt = dt.with_timezone(&Local);
            let hr = local_dt.hour() as usize;
            if hr < 24 {
                hourly[hr] += 1;
            }
            active_days.insert((local_dt.year(), local_dt.ordinal()));
        }

        let is_skip = !completed && listened_ms < 30_000;
        let agg = track_map.entry(uri).or_insert_with(|| TrackAgg {
            title,
            artists_display: artists_display.clone(),
            artwork_url,
            plays: 0,
            ms: 0,
            skips: 0,
        });
        agg.plays += 1;
        agg.ms += listened_ms;
        if is_skip {
            agg.skips += 1;
        }

        let primary_artist = artists_display
            .split(',')
            .next()
            .unwrap_or(&artists_display)
            .trim()
            .to_string();
        if !primary_artist.is_empty() {
            let e = artist_map.entry(primary_artist).or_insert((0, 0));
            e.0 += 1;
            e.1 += listened_ms;
        }
    }

    // Current consecutive day streak ending today or yesterday
    let today = Local::now().date_naive();
    let mut streak = 0u32;
    let mut cursor = today;
    if !active_days.contains(&(cursor.year(), cursor.ordinal()))
        && let Some(yest) = cursor.pred_opt() {
            cursor = yest;
        }
    while active_days.contains(&(cursor.year(), cursor.ordinal())) {
        streak += 1;
        match cursor.pred_opt() {
            Some(prev) => cursor = prev,
            None => break,
        }
    }

    let mut top_tracks: Vec<WrappedTopTrack> = track_map
        .iter()
        .map(|(uri, a)| WrappedTopTrack {
            uri: uri.clone(),
            title: a.title.clone(),
            artists_display: a.artists_display.clone(),
            artwork_url: a.artwork_url.clone(),
            play_count: a.plays,
            listened_ms: a.ms,
        })
        .collect();
    top_tracks.sort_by(|a, b| b.listened_ms.cmp(&a.listened_ms).then_with(|| b.play_count.cmp(&a.play_count)));
    top_tracks.truncate(10);

    let mut most_skipped: Vec<WrappedTopTrack> = track_map
        .iter()
        .filter(|(_, a)| a.skips > 0)
        .map(|(uri, a)| WrappedTopTrack {
            uri: uri.clone(),
            title: a.title.clone(),
            artists_display: a.artists_display.clone(),
            artwork_url: a.artwork_url.clone(),
            play_count: a.skips,
            listened_ms: a.ms,
        })
        .collect();
    most_skipped.sort_by_key(|a| std::cmp::Reverse(a.play_count));
    most_skipped.truncate(10);

    let mut top_artists: Vec<WrappedTopArtist> = artist_map
        .into_iter()
        .map(|(name, (play_count, listened_ms))| WrappedTopArtist {
            name,
            play_count,
            listened_ms,
        })
        .collect();
    top_artists.sort_by(|a, b| b.listened_ms.cmp(&a.listened_ms).then_with(|| b.play_count.cmp(&a.play_count)));
    top_artists.truncate(10);

    Ok(WrappedStats {
        range: norm_range.to_string(),
        total_minutes: total_ms / 60_000,
        total_plays,
        current_streak_days: streak,
        hourly_plays: hourly,
        top_tracks,
        top_artists,
        most_skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{playlists_repo, state_repo, tracks_repo, Database};
    use crate::domain::{ArtistRef, PlaylistSummary};

    fn sample_track(uri: &str, title: &str, artist: &str) -> Track {
        Track {
            uri: uri.into(),
            source: "spotify".into(),
            source_id: uri.into(),
            title: title.into(),
            artists: vec![ArtistRef {
                uri: format!("spotify:artist:{artist}"),
                name: artist.into(),
            }],
            artists_display: artist.into(),
            album_uri: None,
            album_name: "Album".into(),
            track_number: Some(1),
            disc_number: Some(1),
            duration_ms: 200_000,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: false,
            is_pinned_audio: false,
            matched_video_id: None,
        }
    }

    #[test]
    fn trashbin_bans_track_and_artist_case_insensitively() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:1", "Hello", "Drake");
        let t2 = sample_track("spotify:track:2", "World", "Kanye West");
        db.write(|c| ban_item(c, "artist", "drake", "Drake")).unwrap();
        assert!(db.read(|c| is_track_banned(c, &t1)).unwrap());
        assert!(!db.read(|c| is_track_banned(c, &t2)).unwrap());
        db.write(|c| unban_item(c, "artist", "drake")).unwrap();
        assert!(!db.read(|c| is_track_banned(c, &t1)).unwrap());
    }

    #[test]
    fn dedupe_removes_exact_and_normalized_duplicates() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:1", "Midnight City", "M83");
        let t2 = sample_track("spotify:track:2", "Midnight City (Remastered)", "M83");
        let t3 = sample_track("spotify:track:3", "Intro", "The xx");
        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            tracks_repo::upsert_track(c, &t3)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:test".into(),
                    source: "local".into(),
                    name: "Test".into(),
                    description: String::new(),
                    owner_name: "Me".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 0,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(
                c,
                "local:playlist:test",
                &[
                    t1.uri.clone(),
                    t1.uri.clone(), // exact dup
                    t2.uri.clone(), // normalized dup
                    t3.uri.clone(),
                ],
            )
        })
        .unwrap();

        let report = db.write(|c| dedupe_playlist(c, "local:playlist:test")).unwrap();
        assert_eq!(report.removed_count, 2);
        assert_eq!(report.remaining_count, 2);
    }

    #[test]
    fn bookmarks_and_wrapped_stats_work() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:1", "Song A", "Artist A");
        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            let play_id = state_repo::record_play(c, &t1.uri, None, 0, false)?;
            state_repo::update_play_history(c, play_id, 180_000, true)?;
            state_repo::record_play(c, &t1.uri, None, 5_000, false)?;
            add_bookmark(c, &t1.uri, 42_500, "Best drop")
        })
        .unwrap();

        let bms = db.read(list_bookmarks).unwrap();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].position_ms, 42_500);
        assert_eq!(bms[0].note, "Best drop");

        let stats = db.read(|c| get_wrapped_stats(c, "7d")).unwrap();
        assert_eq!(stats.total_plays, 2);
        assert_eq!(stats.total_minutes, 3);
        assert_eq!(stats.top_tracks[0].title, "Song A");
        assert_eq!(stats.most_skipped.len(), 1);
        assert!(stats.current_streak_days >= 1);
    }

    #[test]
    fn playlist_crud_dedupe_unicode_emoji_cjk() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:u1", "Peace ✌️", "Artist 🎵");
        let t2 = sample_track("spotify:track:u2", "forget卡点舞", "中文歌手");
        let t3 = sample_track("spotify:track:u3", "death bed (coffee for your head)", "Powfu");
        let t4 = sample_track("spotify:track:u4", "death bed (coffee for your head) (Remastered)", "Powfu");

        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            tracks_repo::upsert_track(c, &t3)?;
            tracks_repo::upsert_track(c, &t4)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:uni".into(),
                    source: "local".into(),
                    name: "Peace ✌️ & 卡点舞".into(),
                    description: String::new(),
                    owner_name: "Ashwin".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 0,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::append_playlist_items(
                c,
                "local:playlist:uni",
                &[
                    t1.uri.clone(),
                    t2.uri.clone(),
                    t3.uri.clone(),
                    t1.uri.clone(),
                    t4.uri.clone(),
                ],
            )?;
            Ok(())
        })
        .unwrap();

        let sum = db.read(|c| playlists_repo::get_playlist_summary(c, "local:playlist:uni")).unwrap().unwrap();
        assert_eq!(sum.name, "Peace ✌️ & 卡点舞");
        assert_eq!(sum.track_count, 5);

        let report = db.write(|c| dedupe_playlist(c, "local:playlist:uni")).unwrap();
        assert_eq!(report.removed_count, 2);
        assert_eq!(report.remaining_count, 3);

        let uris = db.read(|c| playlists_repo::get_playlist_track_uris(c, "local:playlist:uni")).unwrap();
        assert_eq!(uris, vec![t1.uri, t2.uri, t3.uri]);
    }

    #[test]
    fn wrapped_analytics_accuracy_across_7d_30d_all() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:w1", "Recent", "A1");
        let t2 = sample_track("spotify:track:w2", "MonthOld", "A2");
        let t3 = sample_track("spotify:track:w3", "Ancient", "A3");
        let now = crate::db::now_ms();

        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            tracks_repo::upsert_track(c, &t3)?;
            c.execute(
                "INSERT INTO play_history (track_uri, played_at, listened_ms, completed) VALUES (?1, ?2, 120000, 1)",
                params![t1.uri, now - 2 * 86_400_000],
            )?;
            c.execute(
                "INSERT INTO play_history (track_uri, played_at, listened_ms, completed) VALUES (?1, ?2, 180000, 1)",
                params![t2.uri, now - 15 * 86_400_000],
            )?;
            c.execute(
                "INSERT INTO play_history (track_uri, played_at, listened_ms, completed) VALUES (?1, ?2, 240000, 1)",
                params![t3.uri, now - 60 * 86_400_000],
            )?;
            Ok(())
        })
        .unwrap();

        let s7 = db.read(|c| get_wrapped_stats(c, "7d")).unwrap();
        assert_eq!(s7.total_plays, 1);
        assert_eq!(s7.total_minutes, 2);

        let s30 = db.read(|c| get_wrapped_stats(c, "30d")).unwrap();
        assert_eq!(s30.total_plays, 2);
        assert_eq!(s30.total_minutes, 5);

        let sall = db.read(|c| get_wrapped_stats(c, "all")).unwrap();
        assert_eq!(sall.total_plays, 3);
        assert_eq!(sall.total_minutes, 9);
    }

    #[test]
    fn cache_cap_lru_eviction_protects_pinned_tracks() {
        use crate::db::cache_repo;

        let db = Database::open_in_memory().unwrap();
        db.write(|c| {
            cache_repo::put_blob(c, "audio:pinned", "audio", "audio/webm", 500, true, None, Some("/tmp/p.webm"))?;
            c.execute("UPDATE cache_blobs SET last_accessed_at = 100 WHERE cache_key = 'audio:pinned'", [])?;
            cache_repo::put_blob(c, "audio:old", "audio", "audio/webm", 400, false, None, Some("/tmp/old.webm"))?;
            c.execute("UPDATE cache_blobs SET last_accessed_at = 200 WHERE cache_key = 'audio:old'", [])?;
            cache_repo::put_blob(c, "audio:new", "audio", "audio/webm", 400, false, None, Some("/tmp/new.webm"))?;
            c.execute("UPDATE cache_blobs SET last_accessed_at = 300 WHERE cache_key = 'audio:new'", [])?;
            Ok(())
        })
        .unwrap();

        // Total is 1300 bytes; budget 900 bytes must evict oldest UNPINNED ("audio:old"), never "audio:pinned"
        let evicted = db.write(|c| cache_repo::evict_lru(c, 900)).unwrap();
        assert_eq!(evicted, vec!["/tmp/old.webm"]);

        assert!(db.read(|c| cache_repo::get_blob(c, "audio:pinned")).unwrap().is_some());
        assert!(db.read(|c| cache_repo::get_blob(c, "audio:old")).unwrap().is_none());
        assert!(db.read(|c| cache_repo::get_blob(c, "audio:new")).unwrap().is_some());
    }

    #[test]
    fn playlist_remove_compacts_positions_and_updates_count() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:p1", "One", "A");
        let t2 = sample_track("spotify:track:p2", "Two", "B");
        let t3 = sample_track("spotify:track:p3", "Three", "C");

        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            tracks_repo::upsert_track(c, &t3)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:rm".into(),
                    source: "local".into(),
                    name: "RM".into(),
                    description: String::new(),
                    owner_name: "Me".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 0,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(c, "local:playlist:rm", &[t1.uri.clone(), t2.uri.clone(), t3.uri.clone()])?;
            playlists_repo::remove_playlist_item(c, "local:playlist:rm", 1)?;
            Ok(())
        })
        .unwrap();

        let uris = db.read(|c| playlists_repo::get_playlist_track_uris(c, "local:playlist:rm")).unwrap();
        assert_eq!(uris, vec![t1.uri, t3.uri]);
        let sum = db.read(|c| playlists_repo::get_playlist_summary(c, "local:playlist:rm")).unwrap().unwrap();
        assert_eq!(sum.track_count, 2);
    }

    #[test]
    fn synced_playlist_removal_override_survives_resync_and_restores() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:s1", "One", "A");
        let t2 = sample_track("spotify:track:s2", "Two", "B");
        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "spotify:playlist:sync1".into(),
                    source: "spotify".into(),
                    name: "Synced".into(),
                    description: String::new(),
                    owner_name: "Soulreaper".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 2,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(c, "spotify:playlist:sync1", &[t1.uri.clone(), t2.uri.clone()])?;
            let idx = playlists_repo::remove_track_from_playlist(c, "spotify:playlist:sync1", &t1.uri)?;
            assert_eq!(idx, Some(0));
            Ok(())
        })
        .unwrap();

        // Simulate Spotify re-sync writing both tracks back to playlist_items
        db.write(|c| {
            playlists_repo::replace_playlist_items(c, "spotify:playlist:sync1", &[t1.uri.clone(), t2.uri.clone()])
        })
        .unwrap();

        let filtered = db.read(|c| playlists_repo::get_playlist_track_uris(c, "spotify:playlist:sync1")).unwrap();
        assert_eq!(filtered, vec![t2.uri.clone()]);
        assert_eq!(
            db.read(|c| playlists_repo::count_removed_synced_tracks(c, "spotify:playlist:sync1")).unwrap(),
            1
        );

        // Undo / restore brings removed track back at its exact position
        db.write(|c| playlists_repo::restore_track_to_playlist(c, "spotify:playlist:sync1", &t1.uri, Some(0))).unwrap();
        let restored = db.read(|c| playlists_repo::get_playlist_track_uris(c, "spotify:playlist:sync1")).unwrap();
        assert_eq!(restored, vec![t1.uri, t2.uri]);
    }

    #[test]
    fn hidden_tracks_and_library_backup_roundtrip() {
        let db1 = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:h1", "Hidden Song", "Artist H");
        let t2 = sample_track("spotify:track:k1", "Kept Song", "Artist K");
        db1.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:bk".into(),
                    source: "local".into(),
                    name: "Backup Mix".into(),
                    description: String::new(),
                    owner_name: "Ashwin".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 1,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(c, "local:playlist:bk", std::slice::from_ref(&t2.uri))?;
            hide_track(c, &t1.uri, &t1.title, &t1.artists_display, None)?;
            assert!(is_track_banned(c, &t1)?);
            assert!(!is_track_banned(c, &t2)?);
            Ok(())
        })
        .unwrap();

        let json = db1.read(export_library_backup_json).unwrap();
        let db2 = Database::open_in_memory().unwrap();
        let rep = db2.write(|c| import_library_backup_json(c, &json)).unwrap();
        assert_eq!(rep.playlists_restored, 1);
        assert_eq!(rep.hidden_tracks_restored, 1);
        assert_eq!(db2.read(list_hidden_tracks).unwrap().len(), 1);
        assert!(db2.read(|c| is_track_banned(c, &t1)).unwrap());

        let cleared = db2.write(unhide_all_tracks).unwrap();
        assert!(cleared >= 1);
        assert!(!db2.read(|c| is_track_banned(c, &t1)).unwrap());
    }

    #[test]
    fn cold_start_session_snapshot_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let saved = super::super::state_repo::StoredQueueState {
            context_uri: Some("spotify:playlist:peace".into()),
            current_index: 1,
            position_ms: 83_450,
            shuffle: false,
            repeat_mode: crate::domain::RepeatMode::All,
            entries: vec![
                crate::domain::QueueEntry { uid: "u1".into(), track_uri: "spotify:track:a".into(), is_user_queued: false },
                crate::domain::QueueEntry { uid: "u2".into(), track_uri: "spotify:track:b".into(), is_user_queued: false },
            ],
            original_order: Vec::new(),
        };
        db.write(|c| super::super::state_repo::save_queue_state(c, &saved)).unwrap();
        let loaded = db.read(super::super::state_repo::load_queue_state).unwrap().expect("snapshot");
        assert_eq!(loaded.context_uri.as_deref(), Some("spotify:playlist:peace"));
        assert_eq!(loaded.current_index, 1);
        assert_eq!(loaded.position_ms, 83_450);
        assert_eq!(loaded.entries.len(), 2);
    }

    #[test]
    fn local_playlist_remove_and_undo_restores_exact_index() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:u1", "First", "A");
        let t2 = sample_track("spotify:track:u2", "Second", "B");
        let t3 = sample_track("spotify:track:u3", "Third", "C");
        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            tracks_repo::upsert_track(c, &t3)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:undo".into(),
                    source: "local".into(),
                    name: "Undo Test".into(),
                    description: String::new(),
                    owner_name: "Me".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 3,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(c, "local:playlist:undo", &[t1.uri.clone(), t2.uri.clone(), t3.uri.clone()])?;
            let removed_idx = playlists_repo::remove_track_from_playlist(c, "local:playlist:undo", &t2.uri)?;
            assert_eq!(removed_idx, Some(1));
            assert_eq!(
                playlists_repo::get_playlist_track_uris(c, "local:playlist:undo")?,
                vec![t1.uri.clone(), t3.uri.clone()]
            );
            playlists_repo::restore_track_to_playlist(c, "local:playlist:undo", &t2.uri, removed_idx)?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            db.read(|c| playlists_repo::get_playlist_track_uris(c, "local:playlist:undo")).unwrap(),
            vec![t1.uri, t2.uri, t3.uri]
        );
    }

    #[test]
    fn listening_history_returns_newest_first_with_timestamps() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("spotify:track:ht1", "Earlier", "A");
        let t2 = sample_track("spotify:track:ht2", "Latest", "B");
        db.write(|c| {
            tracks_repo::upsert_track(c, &t1)?;
            tracks_repo::upsert_track(c, &t2)?;
            super::super::state_repo::record_play(c, &t1.uri, None, 60_000, false)?;
            super::super::state_repo::record_play(c, &t2.uri, None, 120_000, true)?;
            Ok(())
        })
        .unwrap();
        let rows = db.read(|c| tracks_repo::list_listening_history(c, 10)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].track.uri, t2.uri);
        assert!(rows[0].played_at >= rows[1].played_at);
    }
}
