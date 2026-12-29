use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

use crate::domain::{LyricsDoc, QueueEntry, RepeatMode};
use crate::error::CoreError;

use super::now_ms;

// --- Settings KV ---

pub fn get_setting<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>, CoreError> {
    let raw: Option<String> = conn
        .query_row("SELECT value_json FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .optional()?;
    match raw {
        Some(s) => Ok(Some(serde_json::from_str(&s)?)),
        None => Ok(None),
    }
}

pub fn set_setting<T: Serialize>(conn: &Connection, key: &str, value: &T) -> Result<(), CoreError> {
    let json = serde_json::to_string(value)?;
    conn.execute(
        "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, json, now_ms()],
    )?;
    Ok(())
}

// --- Pathfinder Persisted Query Hashes ---

pub fn get_pathfinder_hash(conn: &Connection, op_name: &str) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT sha256_hash FROM pathfinder_hashes WHERE operation_name = ?1",
            params![op_name],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn upsert_pathfinder_hashes(
    conn: &mut Connection,
    hashes: &HashMap<String, String>,
    source: &str,
) -> Result<usize, CoreError> {
    let tx = conn.transaction()?;
    let ts = now_ms();
    let count = hashes.len();
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO pathfinder_hashes (operation_name, sha256_hash, source, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(operation_name) DO UPDATE SET
                sha256_hash = excluded.sha256_hash,
                source = excluded.source,
                updated_at = excluded.updated_at",
        )?;
        for (op, hash) in hashes {
            stmt.execute(params![op, hash, source, ts])?;
        }
    }
    tx.commit()?;
    Ok(count)
}

pub fn count_pathfinder_hashes(conn: &Connection) -> Result<u32, CoreError> {
    Ok(conn.query_row("SELECT COUNT(*) FROM pathfinder_hashes", [], |r| {
        r.get::<_, i64>(0).map(|v| v.max(0) as u32)
    })?)
}

// --- Queue Snapshot ---

pub struct StoredQueueState {
    pub context_uri: Option<String>,
    pub current_index: usize,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
    pub entries: Vec<QueueEntry>,
    pub original_order: Vec<QueueEntry>,
}

pub fn save_queue_state(conn: &Connection, st: &StoredQueueState) -> Result<(), CoreError> {
    let entries_json = serde_json::to_string(&st.entries)?;
    let original_json = serde_json::to_string(&st.original_order)?;
    conn.execute(
        "INSERT INTO queue_state (
            slot, context_uri, current_index, position_ms, shuffle, repeat_mode,
            entries_json, original_order_json, updated_at
        ) VALUES (0, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT(slot) DO UPDATE SET
            context_uri = excluded.context_uri,
            current_index = excluded.current_index,
            position_ms = excluded.position_ms,
            shuffle = excluded.shuffle,
            repeat_mode = excluded.repeat_mode,
            entries_json = excluded.entries_json,
            original_order_json = excluded.original_order_json,
            updated_at = excluded.updated_at",
        params![
            st.context_uri,
            st.current_index as i64,
            st.position_ms as i64,
            i64::from(st.shuffle),
            st.repeat_mode.as_str(),
            entries_json,
            original_json,
            now_ms(),
        ],
    )?;
    Ok(())
}

pub fn load_queue_state(conn: &Connection) -> Result<Option<StoredQueueState>, CoreError> {
    let row = conn
        .query_row(
            "SELECT context_uri, current_index, position_ms, shuffle, repeat_mode,
                    entries_json, original_order_json
             FROM queue_state WHERE slot = 0",
            [],
            |r| {
                let entries_json: String = r.get(5)?;
                let original_json: String = r.get(6)?;
                let entries: Vec<QueueEntry> = serde_json::from_str(&entries_json).unwrap_or_default();
                let original_order: Vec<QueueEntry> =
                    serde_json::from_str(&original_json).unwrap_or_default();
                let repeat_str: String = r.get(4)?;
                Ok(StoredQueueState {
                    context_uri: r.get(0)?,
                    current_index: r.get::<_, i64>(1)?.max(0) as usize,
                    position_ms: r.get::<_, i64>(2)?.max(0) as u64,
                    shuffle: r.get::<_, i64>(3)? != 0,
                    repeat_mode: RepeatMode::from_db(&repeat_str),
                    entries,
                    original_order,
                })
            },
        )
        .optional()?;
    Ok(row)
}

// --- Play History ---

pub fn record_play(
    conn: &Connection,
    track_uri: &str,
    context_uri: Option<&str>,
    listened_ms: u64,
    completed: bool,
) -> Result<i64, CoreError> {
    conn.execute(
        "INSERT INTO play_history (track_uri, context_uri, played_at, listened_ms, completed)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            track_uri,
            context_uri,
            now_ms(),
            listened_ms as i64,
            i64::from(completed)
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_play_history(
    conn: &Connection,
    id: i64,
    listened_ms: u64,
    completed: bool,
) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE play_history
         SET listened_ms = MAX(listened_ms, ?1),
             completed = CASE WHEN completed = 1 THEN 1 ELSE ?2 END
         WHERE id = ?3",
        params![listened_ms as i64, i64::from(completed), id],
    )?;
    Ok(())
}

// --- Lyrics Cache ---

pub type CachedLyricsRow = (Option<String>, Option<String>, bool);

pub fn get_cached_lyrics(conn: &Connection, track_uri: &str) -> Result<Option<CachedLyricsRow>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT synced_lrc, plain_lyrics, instrumental FROM lyrics_cache WHERE track_uri = ?1",
            params![track_uri],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .optional()?)
}

pub fn put_cached_lyrics(
    conn: &Connection,
    doc: &LyricsDoc,
    raw_lrc: Option<&str>,
    lrclib_id: Option<i64>,
) -> Result<(), CoreError> {
    conn.execute(
        "INSERT INTO lyrics_cache (track_uri, lrclib_id, synced_lrc, plain_lyrics, instrumental, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(track_uri) DO UPDATE SET
            lrclib_id = excluded.lrclib_id,
            synced_lrc = excluded.synced_lrc,
            plain_lyrics = excluded.plain_lyrics,
            instrumental = excluded.instrumental,
            fetched_at = excluded.fetched_at",
        params![
            doc.track_uri,
            lrclib_id,
            raw_lrc,
            doc.plain_lyrics,
            i64::from(doc.instrumental),
            now_ms(),
        ],
    )?;
    Ok(())
}
