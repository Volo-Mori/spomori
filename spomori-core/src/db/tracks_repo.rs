use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::domain::{ArtistRef, SortDir, SortField, Track, TrackScope, TrackWindowPage, TrackWindowQuery};
use crate::error::CoreError;
use crate::matcher::normalize::normalize_text;

use super::now_ms;

fn track_from_row(row: &Row<'_>) -> rusqlite::Result<Track> {
    let artists_json: String = row.get(5)?;
    let artists: Vec<ArtistRef> = serde_json::from_str(&artists_json).unwrap_or_default();
    Ok(Track {
        uri: row.get(0)?,
        source: row.get(1)?,
        source_id: row.get(2)?,
        title: row.get(3)?,
        artists,
        artists_display: row.get(6)?,
        album_uri: row.get(7)?,
        album_name: row.get(8)?,
        track_number: row.get::<_, Option<i64>>(9)?.map(|v| v as u32),
        disc_number: row.get::<_, Option<i64>>(10)?.map(|v| v as u32),
        duration_ms: row.get::<_, i64>(11)?.max(0) as u64,
        isrc: row.get(12)?,
        explicit: row.get::<_, i64>(13)? != 0,
        artwork_url: row.get(14)?,
        accent_hex: row.get(15)?,
        loudness_lufs: row.get(16)?,
        replaygain_db: row.get(17)?,
        is_liked: row.get::<_, i64>(18)? != 0,
        is_pinned_audio: row.get::<_, i64>(19)? != 0,
        matched_video_id: row.get(20)?,
    })
}

const TRACK_SELECT_COLS: &str = "
    t.uri, t.source, t.source_id, t.title, t.title_norm, t.artists_json,
    t.artists_display, t.album_uri, t.album_name, t.track_number, t.disc_number,
    t.duration_ms, t.isrc, t.explicit, t.artwork_url, t.accent_hex,
    t.loudness_lufs, t.replaygain_db, t.is_liked,
    COALESCE(cb.is_pinned, 0),
    tm.ytm_video_id";

const TRACK_JOINS: &str = "
    LEFT JOIN cache_blobs cb ON cb.cache_key = ('audio:' || t.uri) AND cb.kind = 'audio'
    LEFT JOIN track_matches tm ON tm.track_uri = t.uri";

pub fn upsert_track(conn: &Connection, track: &Track) -> Result<(), CoreError> {
    let ts = now_ms();
    let title_norm = normalize_text(&track.title);
    let artists_display = if track.artists_display.is_empty() {
        track
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        track.artists_display.clone()
    };
    let artists_norm = normalize_text(&artists_display);
    let album_norm = normalize_text(&track.album_name);
    let artists_json = serde_json::to_string(&track.artists)?;

    conn.execute(
        "INSERT INTO tracks (
            uri, source, source_id, title, title_norm, artists_json, artists_display, artists_norm,
            album_uri, album_name, album_norm, track_number, disc_number, duration_ms, isrc,
            explicit, artwork_url, accent_hex, loudness_lufs, replaygain_db, is_liked, liked_at, updated_at
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13, ?14, ?15,
            ?16, ?17, ?18, ?19, ?20, ?21, CASE WHEN ?21 = 1 THEN ?22 ELSE NULL END, ?22
        )
        ON CONFLICT(uri) DO UPDATE SET
            title = excluded.title,
            title_norm = excluded.title_norm,
            artists_json = excluded.artists_json,
            artists_display = excluded.artists_display,
            artists_norm = excluded.artists_norm,
            album_uri = COALESCE(excluded.album_uri, tracks.album_uri),
            album_name = CASE WHEN excluded.album_name != '' THEN excluded.album_name ELSE tracks.album_name END,
            album_norm = CASE WHEN excluded.album_norm != '' THEN excluded.album_norm ELSE tracks.album_norm END,
            track_number = COALESCE(excluded.track_number, tracks.track_number),
            disc_number = COALESCE(excluded.disc_number, tracks.disc_number),
            duration_ms = CASE WHEN excluded.duration_ms > 0 THEN excluded.duration_ms ELSE tracks.duration_ms END,
            isrc = COALESCE(excluded.isrc, tracks.isrc),
            explicit = excluded.explicit,
            artwork_url = COALESCE(excluded.artwork_url, tracks.artwork_url),
            accent_hex = COALESCE(excluded.accent_hex, tracks.accent_hex),
            loudness_lufs = COALESCE(excluded.loudness_lufs, tracks.loudness_lufs),
            replaygain_db = COALESCE(excluded.replaygain_db, tracks.replaygain_db),
            updated_at = excluded.updated_at",
        params![
            track.uri,
            track.source,
            track.source_id,
            track.title,
            title_norm,
            artists_json,
            artists_display,
            artists_norm,
            track.album_uri,
            track.album_name,
            album_norm,
            track.track_number.map(|v| v as i64),
            track.disc_number.map(|v| v as i64),
            track.duration_ms as i64,
            track.isrc,
            i64::from(track.explicit),
            track.artwork_url,
            track.accent_hex,
            track.loudness_lufs,
            track.replaygain_db,
            i64::from(track.is_liked),
            ts,
        ],
    )?;
    Ok(())
}

pub fn upsert_tracks_batch(conn: &mut Connection, tracks: &[Track], mark_liked: bool) -> Result<(), CoreError> {
    if tracks.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    let ts = now_ms();
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO tracks (
                uri, source, source_id, title, title_norm, artists_json, artists_display, artists_norm,
                album_uri, album_name, album_norm, track_number, disc_number, duration_ms, isrc,
                explicit, artwork_url, accent_hex, loudness_lufs, replaygain_db, is_liked, liked_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19, ?20, ?21, CASE WHEN ?21 = 1 THEN ?22 ELSE NULL END, ?22
            )
            ON CONFLICT(uri) DO UPDATE SET
                title = excluded.title,
                title_norm = excluded.title_norm,
                artists_json = excluded.artists_json,
                artists_display = excluded.artists_display,
                artists_norm = excluded.artists_norm,
                album_uri = COALESCE(excluded.album_uri, tracks.album_uri),
                album_name = CASE WHEN excluded.album_name != '' THEN excluded.album_name ELSE tracks.album_name END,
                album_norm = CASE WHEN excluded.album_norm != '' THEN excluded.album_norm ELSE tracks.album_norm END,
                track_number = COALESCE(excluded.track_number, tracks.track_number),
                disc_number = COALESCE(excluded.disc_number, tracks.disc_number),
                duration_ms = CASE WHEN excluded.duration_ms > 0 THEN excluded.duration_ms ELSE tracks.duration_ms END,
                isrc = COALESCE(excluded.isrc, tracks.isrc),
                explicit = excluded.explicit,
                artwork_url = COALESCE(excluded.artwork_url, tracks.artwork_url),
                accent_hex = COALESCE(excluded.accent_hex, tracks.accent_hex),
                is_liked = CASE WHEN ?23 = 1 THEN 1 ELSE tracks.is_liked END,
                liked_at = CASE WHEN ?23 = 1 AND tracks.liked_at IS NULL THEN ?22 ELSE tracks.liked_at END,
                updated_at = excluded.updated_at",
        )?;
        for track in tracks {
            let title_norm = normalize_text(&track.title);
            let artists_display = if track.artists_display.is_empty() {
                track
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            } else {
                track.artists_display.clone()
            };
            let artists_norm = normalize_text(&artists_display);
            let album_norm = normalize_text(&track.album_name);
            let artists_json = serde_json::to_string(&track.artists)?;
            let liked_flag = i64::from(track.is_liked || mark_liked);
            stmt.execute(params![
                track.uri,
                track.source,
                track.source_id,
                track.title,
                title_norm,
                artists_json,
                artists_display,
                artists_norm,
                track.album_uri,
                track.album_name,
                album_norm,
                track.track_number.map(|v| v as i64),
                track.disc_number.map(|v| v as i64),
                track.duration_ms as i64,
                track.isrc,
                i64::from(track.explicit),
                track.artwork_url,
                track.accent_hex,
                track.loudness_lufs,
                track.replaygain_db,
                liked_flag,
                ts,
                i64::from(mark_liked),
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn get_track(conn: &Connection, uri: &str) -> Result<Option<Track>, CoreError> {
    let sql = format!("SELECT {TRACK_SELECT_COLS} FROM tracks t {TRACK_JOINS} WHERE t.uri = ?1");
    Ok(conn.query_row(&sql, params![uri], track_from_row).optional()?)
}

pub fn get_tracks_by_uris(conn: &Connection, uris: &[String]) -> Result<Vec<Track>, CoreError> {
    if uris.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = (1..=uris.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("SELECT {TRACK_SELECT_COLS} FROM tracks t {TRACK_JOINS} WHERE t.uri IN ({placeholders})");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(uris.iter()), track_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn toggle_like(conn: &Connection, uri: &str) -> Result<bool, CoreError> {
    let current: Option<i64> = conn
        .query_row("SELECT is_liked FROM tracks WHERE uri = ?1", params![uri], |r| r.get(0))
        .optional()?;
    let Some(curr) = current else {
        return Err(CoreError::NotFound(format!("track not found: {uri}")));
    };
    let next = if curr == 0 { 1 } else { 0 };
    let liked_at: Option<i64> = if next == 1 { Some(now_ms()) } else { None };
    conn.execute(
        "UPDATE tracks SET is_liked = ?1, liked_at = ?2, updated_at = ?3 WHERE uri = ?4",
        params![next, liked_at, now_ms(), uri],
    )?;
    Ok(next == 1)
}

pub fn get_liked_uris(conn: &Connection) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare("SELECT uri FROM tracks WHERE is_liked = 1 ORDER BY liked_at DESC")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn update_track_accent(conn: &Connection, uri: &str, hex: &str) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE tracks SET accent_hex = ?1 WHERE uri = ?2",
        params![hex, uri],
    )?;
    Ok(())
}

pub fn query_window(conn: &Connection, q: &TrackWindowQuery) -> Result<TrackWindowPage, CoreError> {
    let limit = q.limit.clamp(1, 120);
    let dir = match q.sort_dir {
        SortDir::Asc => "ASC",
        SortDir::Desc => "DESC",
    };
    let filter_pat = q
        .filter
        .as_deref()
        .map(normalize_text)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let (from_sql, base_where, scope_param, order_col) = match &q.scope {
        TrackScope::Liked => (
            format!("FROM tracks t {TRACK_JOINS}"),
            "t.is_liked = 1".to_string(),
            None,
            match q.sort_by {
                SortField::Title => "t.title_norm",
                SortField::Artist => "t.artists_norm",
                SortField::Album => "t.album_norm",
                SortField::Duration => "t.duration_ms",
                SortField::AddedAt | SortField::Position => "COALESCE(t.liked_at, t.updated_at)",
                SortField::PlayCount => "(SELECT COUNT(*) FROM play_history phc WHERE phc.track_uri = t.uri)",
            },
        ),
        TrackScope::Playlist { uri } => (
            format!("FROM playlist_items pi JOIN tracks t ON t.uri = pi.track_uri {TRACK_JOINS}"),
            "pi.playlist_uri = ?1 AND NOT EXISTS (SELECT 1 FROM playlist_removed_tracks prt WHERE prt.playlist_uri = pi.playlist_uri AND prt.track_uri = pi.track_uri)".to_string(),
            Some(uri.clone()),
            match q.sort_by {
                SortField::Position => "pi.position",
                SortField::Title => "t.title_norm",
                SortField::Artist => "t.artists_norm",
                SortField::Album => "t.album_norm",
                SortField::Duration => "t.duration_ms",
                SortField::AddedAt => "pi.added_at",
                SortField::PlayCount => "(SELECT COUNT(*) FROM play_history phc WHERE phc.track_uri = t.uri)",
            },
        ),
        TrackScope::Album { uri } => (
            format!("FROM tracks t {TRACK_JOINS}"),
            "t.album_uri = ?1".to_string(),
            Some(uri.clone()),
            match q.sort_by {
                SortField::Position => "COALESCE(t.disc_number, 1), COALESCE(t.track_number, 0)",
                SortField::Title => "t.title_norm",
                SortField::Artist => "t.artists_norm",
                SortField::Album => "t.album_norm",
                SortField::Duration => "t.duration_ms",
                SortField::AddedAt => "t.updated_at",
                SortField::PlayCount => "(SELECT COUNT(*) FROM play_history phc WHERE phc.track_uri = t.uri)",
            },
        ),
        TrackScope::History => (
            format!("FROM play_history ph JOIN tracks t ON t.uri = ph.track_uri {TRACK_JOINS}"),
            "1 = 1".to_string(),
            None,
            match q.sort_by {
                SortField::Title => "t.title_norm",
                SortField::Artist => "t.artists_norm",
                SortField::Album => "t.album_norm",
                SortField::Duration => "t.duration_ms",
                SortField::Position | SortField::AddedAt => "ph.played_at",
                SortField::PlayCount => "(SELECT COUNT(*) FROM play_history phc WHERE phc.track_uri = t.uri)",
            },
        ),
        TrackScope::Downloads => (
            format!("FROM cache_blobs cbd JOIN tracks t ON cbd.cache_key = ('audio:' || t.uri) AND cbd.kind = 'audio' AND cbd.is_pinned = 1 {TRACK_JOINS}"),
            "1 = 1".to_string(),
            None,
            match q.sort_by {
                SortField::Title => "t.title_norm",
                SortField::Artist => "t.artists_norm",
                SortField::Album => "t.album_norm",
                SortField::Duration => "t.duration_ms",
                SortField::Position | SortField::AddedAt => "cbd.created_at",
                SortField::PlayCount => "(SELECT COUNT(*) FROM play_history phc WHERE phc.track_uri = t.uri)",
            },
        ),
    };

    let mut params_vec: Vec<rusqlite::types::Value> = Vec::new();
    let mut where_sql = base_where;
    if let Some(p) = scope_param {
        params_vec.push(p.into());
    }
    if let Some(pat) = filter_pat {
        let idx = params_vec.len() + 1;
        where_sql.push_str(&format!(
            " AND (t.title_norm LIKE ?{idx} OR t.artists_norm LIKE ?{idx} OR t.album_norm LIKE ?{idx})"
        ));
        params_vec.push(pat.into());
    }

    let count_sql = format!("SELECT COUNT(*) {from_sql} WHERE {where_sql}");
    let total_count: u32 = conn.query_row(
        &count_sql,
        rusqlite::params_from_iter(params_vec.iter().cloned()),
        |r| r.get::<_, i64>(0).map(|v| v as u32),
    )?;

    let lim_idx = params_vec.len() + 1;
    let off_idx = params_vec.len() + 2;
    let data_sql = format!(
        "SELECT {TRACK_SELECT_COLS} {from_sql} WHERE {where_sql} ORDER BY {order_col} {dir} LIMIT ?{lim_idx} OFFSET ?{off_idx}"
    );
    params_vec.push((limit as i64).into());
    params_vec.push((q.offset as i64).into());

    let mut stmt = conn.prepare(&data_sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), track_from_row)?;
    let mut items = Vec::new();
    for r in rows {
        items.push(r?);
    }

    Ok(TrackWindowPage {
        total_count,
        offset: q.offset,
        items,
    })
}

pub fn search_local_tracks(conn: &Connection, query: &str, limit: u32) -> Result<Vec<Track>, CoreError> {
    let norm = normalize_text(query);
    if norm.is_empty() {
        return Ok(Vec::new());
    }
    let pat = format!("%{norm}%");
    let sql = format!(
        "SELECT {TRACK_SELECT_COLS} FROM tracks t {TRACK_JOINS}
         WHERE t.title_norm LIKE ?1 OR t.artists_norm LIKE ?1 OR t.album_norm LIKE ?1
         ORDER BY t.is_liked DESC, t.updated_at DESC
         LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![pat, limit as i64], track_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_listening_history(
    conn: &Connection,
    limit: u32,
) -> Result<Vec<crate::domain::HistoryTrackItem>, CoreError> {
    let sql = format!(
        "SELECT {TRACK_SELECT_COLS}, ph.played_at
         FROM play_history ph
         JOIN tracks t ON t.uri = ph.track_uri {TRACK_JOINS}
         ORDER BY ph.played_at DESC, ph.id DESC
         LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit.clamp(1, 200) as i64], |r| {
        Ok(crate::domain::HistoryTrackItem {
            track: track_from_row(r)?,
            played_at: r.get(21)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
