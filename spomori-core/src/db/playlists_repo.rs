use rusqlite::{params, Connection, OptionalExtension};

use crate::domain::{FollowedArtist, PlaylistSummary, SavedAlbum};
use crate::error::CoreError;

use super::now_ms;

pub fn upsert_playlist(conn: &Connection, p: &PlaylistSummary, snapshot_id: Option<&str>) -> Result<(), CoreError> {
    let ts = now_ms();
    conn.execute(
        "INSERT INTO playlists (
            uri, source, name, description, owner_name, artwork_url, accent_hex,
            track_count, is_pinned, snapshot_id, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)
        ON CONFLICT(uri) DO UPDATE SET
            name = excluded.name,
            description = excluded.description,
            owner_name = CASE WHEN excluded.owner_name != '' THEN excluded.owner_name ELSE playlists.owner_name END,
            artwork_url = COALESCE(excluded.artwork_url, playlists.artwork_url),
            accent_hex = COALESCE(excluded.accent_hex, playlists.accent_hex),
            track_count = excluded.track_count,
            snapshot_id = COALESCE(excluded.snapshot_id, playlists.snapshot_id),
            updated_at = excluded.updated_at",
        params![
            p.uri,
            p.source,
            p.name,
            p.description,
            p.owner_name,
            p.artwork_url,
            p.accent_hex,
            p.track_count as i64,
            i64::from(p.is_pinned),
            snapshot_id,
            ts,
        ],
    )?;
    Ok(())
}

pub fn replace_playlist_items(
    conn: &mut Connection,
    playlist_uri: &str,
    track_uris: &[String],
) -> Result<(), CoreError> {
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM playlist_items WHERE playlist_uri = ?1",
        params![playlist_uri],
    )?;
    let ts = now_ms();
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO playlist_items (playlist_uri, position, track_uri, added_at)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (idx, t_uri) in track_uris.iter().enumerate() {
            stmt.execute(params![playlist_uri, idx as i64, t_uri, ts])?;
        }
    }
    tx.execute(
        "UPDATE playlists SET track_count = ?1, updated_at = ?2 WHERE uri = ?3",
        params![track_uris.len() as i64, ts, playlist_uri],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn append_playlist_items(
    conn: &mut Connection,
    playlist_uri: &str,
    track_uris: &[String],
) -> Result<u32, CoreError> {
    if track_uris.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction()?;
    let start_pos: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_items WHERE playlist_uri = ?1",
        params![playlist_uri],
        |r| r.get(0),
    )?;
    let ts = now_ms();
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO playlist_items (playlist_uri, position, track_uri, added_at)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (offset, t_uri) in track_uris.iter().enumerate() {
            stmt.execute(params![playlist_uri, start_pos + offset as i64, t_uri, ts])?;
        }
    }
    let new_count = start_pos + track_uris.len() as i64;
    tx.execute(
        "UPDATE playlists SET track_count = ?1, updated_at = ?2 WHERE uri = ?3",
        params![new_count, ts, playlist_uri],
    )?;
    tx.commit()?;
    Ok(track_uris.len() as u32)
}

pub fn remove_playlist_item(
    conn: &mut Connection,
    playlist_uri: &str,
    position: u32,
) -> Result<(), CoreError> {
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM playlist_items WHERE playlist_uri = ?1 AND position = ?2",
        params![playlist_uri, position as i64],
    )?;
    // Compact positions cleanly so viewport slicing stays dense 0..N
    tx.execute(
        "UPDATE playlist_items SET position = position - 1 WHERE playlist_uri = ?1 AND position > ?2",
        params![playlist_uri, position as i64],
    )?;
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM playlist_items WHERE playlist_uri = ?1",
        params![playlist_uri],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE playlists SET track_count = ?1, updated_at = ?2 WHERE uri = ?3",
        params![count, now_ms(), playlist_uri],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn list_playlists(conn: &Connection) -> Result<Vec<PlaylistSummary>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT uri, source, name, description, owner_name, artwork_url, accent_hex, track_count, is_pinned
         FROM playlists
         ORDER BY is_pinned DESC, updated_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(PlaylistSummary {
            uri: r.get(0)?,
            source: r.get(1)?,
            name: r.get(2)?,
            description: r.get(3)?,
            owner_name: r.get(4)?,
            artwork_url: r.get(5)?,
            accent_hex: r.get(6)?,
            track_count: r.get::<_, i64>(7)?.max(0) as u32,
            is_pinned: r.get::<_, i64>(8)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_playlist_summary(conn: &Connection, uri: &str) -> Result<Option<PlaylistSummary>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT uri, source, name, description, owner_name, artwork_url, accent_hex, track_count, is_pinned
             FROM playlists WHERE uri = ?1",
            params![uri],
            |r| {
                Ok(PlaylistSummary {
                    uri: r.get(0)?,
                    source: r.get(1)?,
                    name: r.get(2)?,
                    description: r.get(3)?,
                    owner_name: r.get(4)?,
                    artwork_url: r.get(5)?,
                    accent_hex: r.get(6)?,
                    track_count: r.get::<_, i64>(7)?.max(0) as u32,
                    is_pinned: r.get::<_, i64>(8)? != 0,
                })
            },
        )
        .optional()?)
}

pub fn delete_playlist(conn: &Connection, uri: &str) -> Result<(), CoreError> {
    conn.execute("DELETE FROM playlists WHERE uri = ?1", params![uri])?;
    Ok(())
}

pub fn rename_playlist(conn: &Connection, uri: &str, new_name: &str) -> Result<(), CoreError> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput("Playlist name cannot be empty".into()));
    }
    conn.execute(
        "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE uri = ?3",
        params![trimmed, now_ms(), uri],
    )?;
    Ok(())
}

pub fn get_playlist_track_uris(conn: &Connection, uri: &str) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT pi.track_uri FROM playlist_items pi
         WHERE pi.playlist_uri = ?1
           AND NOT EXISTS (
             SELECT 1 FROM playlist_removed_tracks prt
             WHERE prt.playlist_uri = pi.playlist_uri AND prt.track_uri = pi.track_uri
           )
         ORDER BY pi.position ASC",
    )?;
    let rows = stmt.query_map(params![uri], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Removes a track from ANY playlist:
/// - `liked` / `spotify:liked`: unlikes the track
/// - local playlist: deletes row from `playlist_items` and compacts positions
/// - synced Spotify playlist: writes a local override into `playlist_removed_tracks`
///   so removals survive Spotify re-syncs and can be undone or restored anytime.
///
/// Returns the original 0-based index for instant Undo.
pub fn remove_track_from_playlist(
    conn: &mut Connection,
    playlist_uri: &str,
    track_uri: &str,
) -> Result<Option<usize>, CoreError> {
    if playlist_uri == "liked" || playlist_uri == "spotify:liked" {
        let was_liked: Option<i64> = conn
            .query_row("SELECT is_liked FROM tracks WHERE uri = ?1", params![track_uri], |r| r.get(0))
            .optional()?;
        if was_liked.is_some() {
            conn.execute(
                "UPDATE tracks SET is_liked = 0, liked_at = NULL, updated_at = ?1 WHERE uri = ?2",
                params![now_ms(), track_uri],
            )?;
            return Ok(Some(0));
        }
        return Ok(None);
    }

    let source: Option<String> = conn
        .query_row("SELECT source FROM playlists WHERE uri = ?1", params![playlist_uri], |r| r.get(0))
        .optional()?;
    let pos: Option<i64> = conn
        .query_row(
            "SELECT position FROM playlist_items WHERE playlist_uri = ?1 AND track_uri = ?2 ORDER BY position ASC LIMIT 1",
            params![playlist_uri, track_uri],
            |r| r.get(0),
        )
        .optional()?;

    match source.as_deref() {
        Some("local") => {
            if let Some(p) = pos {
                remove_playlist_item(conn, playlist_uri, p as u32)?;
                Ok(Some(p as usize))
            } else {
                Ok(None)
            }
        }
        Some(_) => {
            conn.execute(
                "INSERT INTO playlist_removed_tracks (playlist_uri, track_uri, removed_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(playlist_uri, track_uri) DO UPDATE SET removed_at = excluded.removed_at",
                params![playlist_uri, track_uri, now_ms()],
            )?;
            Ok(pos.map(|p| p as usize))
        }
        None => Ok(None),
    }
}

pub fn restore_track_to_playlist(
    conn: &mut Connection,
    playlist_uri: &str,
    track_uri: &str,
    index: Option<usize>,
) -> Result<(), CoreError> {
    if playlist_uri == "liked" || playlist_uri == "spotify:liked" {
        conn.execute(
            "UPDATE tracks SET is_liked = 1, liked_at = ?1, updated_at = ?1 WHERE uri = ?2",
            params![now_ms(), track_uri],
        )?;
        return Ok(());
    }

    let source: Option<String> = conn
        .query_row("SELECT source FROM playlists WHERE uri = ?1", params![playlist_uri], |r| r.get(0))
        .optional()?;
    match source.as_deref() {
        Some("local") => {
            let tx = conn.transaction()?;
            let count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM playlist_items WHERE playlist_uri = ?1",
                params![playlist_uri],
                |r| r.get(0),
            )?;
            let target = index.map(|i| i as i64).unwrap_or(count).clamp(0, count);
            tx.execute(
                "UPDATE playlist_items SET position = position + 1
                 WHERE playlist_uri = ?1 AND position >= ?2",
                params![playlist_uri, target],
            )?;
            let ts = now_ms();
            tx.execute(
                "INSERT INTO playlist_items (playlist_uri, position, track_uri, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![playlist_uri, target, track_uri, ts],
            )?;
            tx.execute(
                "UPDATE playlists SET track_count = ?1, updated_at = ?2 WHERE uri = ?3",
                params![count + 1, ts, playlist_uri],
            )?;
            tx.commit()?;
        }
        Some(_) => {
            conn.execute(
                "DELETE FROM playlist_removed_tracks WHERE playlist_uri = ?1 AND track_uri = ?2",
                params![playlist_uri, track_uri],
            )?;
        }
        None => {}
    }
    Ok(())
}

pub fn count_removed_synced_tracks(conn: &Connection, playlist_uri: &str) -> Result<u32, CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM playlist_removed_tracks WHERE playlist_uri = ?1",
        params![playlist_uri],
        |r| r.get(0),
    )?;
    Ok(n.max(0) as u32)
}

pub fn restore_synced_playlist_removals(conn: &Connection, playlist_uri: &str) -> Result<u32, CoreError> {
    let n = conn.execute(
        "DELETE FROM playlist_removed_tracks WHERE playlist_uri = ?1",
        params![playlist_uri],
    )?;
    Ok(n as u32)
}

pub fn get_local_playlist_uris_for_track(conn: &Connection, track_uri: &str) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT pi.playlist_uri
         FROM playlist_items pi
         JOIN playlists p ON p.uri = pi.playlist_uri
         WHERE pi.track_uri = ?1 AND p.source = 'local'",
    )?;
    let rows = stmt.query_map(params![track_uri], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn upsert_saved_album(conn: &Connection, a: &SavedAlbum) -> Result<(), CoreError> {
    conn.execute(
        "INSERT INTO saved_albums (uri, name, artists_display, release_date, total_tracks, artwork_url, accent_hex, saved_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(uri) DO UPDATE SET
            name = excluded.name,
            artists_display = excluded.artists_display,
            release_date = COALESCE(excluded.release_date, saved_albums.release_date),
            total_tracks = excluded.total_tracks,
            artwork_url = COALESCE(excluded.artwork_url, saved_albums.artwork_url),
            accent_hex = COALESCE(excluded.accent_hex, saved_albums.accent_hex)",
        params![
            a.uri,
            a.name,
            a.artists_display,
            a.release_date,
            a.total_tracks as i64,
            a.artwork_url,
            a.accent_hex,
            a.saved_at,
        ],
    )?;
    Ok(())
}

pub fn list_saved_albums(conn: &Connection) -> Result<Vec<SavedAlbum>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT uri, name, artists_display, release_date, total_tracks, artwork_url, accent_hex, saved_at
         FROM saved_albums ORDER BY saved_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(SavedAlbum {
            uri: r.get(0)?,
            name: r.get(1)?,
            artists_display: r.get(2)?,
            release_date: r.get(3)?,
            total_tracks: r.get::<_, i64>(4)?.max(0) as u32,
            artwork_url: r.get(5)?,
            accent_hex: r.get(6)?,
            saved_at: r.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn upsert_followed_artist(conn: &Connection, a: &FollowedArtist) -> Result<(), CoreError> {
    conn.execute(
        "INSERT INTO followed_artists (uri, name, artwork_url, accent_hex, followers, followed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(uri) DO UPDATE SET
            name = excluded.name,
            artwork_url = COALESCE(excluded.artwork_url, followed_artists.artwork_url),
            accent_hex = COALESCE(excluded.accent_hex, followed_artists.accent_hex),
            followers = COALESCE(excluded.followers, followed_artists.followers)",
        params![
            a.uri,
            a.name,
            a.artwork_url,
            a.accent_hex,
            a.followers.map(|v| v as i64),
            a.followed_at,
        ],
    )?;
    Ok(())
}

pub fn list_followed_artists(conn: &Connection) -> Result<Vec<FollowedArtist>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT uri, name, artwork_url, accent_hex, followers, followed_at
         FROM followed_artists ORDER BY name COLLATE NOCASE ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(FollowedArtist {
            uri: r.get(0)?,
            name: r.get(1)?,
            artwork_url: r.get(2)?,
            accent_hex: r.get(3)?,
            followers: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u64),
            followed_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
