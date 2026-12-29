use rusqlite::{params, Connection, OptionalExtension};

use crate::domain::CacheStats;
use crate::error::CoreError;

use super::now_ms;

#[derive(Debug, Clone)]
pub struct CacheBlobRow {
    pub cache_key: String,
    pub kind: String,
    pub mime_type: String,
    pub byte_size: u64,
    pub is_pinned: bool,
    pub data: Option<Vec<u8>>,
    pub file_path: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn put_blob(
    conn: &Connection,
    cache_key: &str,
    kind: &str,
    mime_type: &str,
    byte_size: u64,
    is_pinned: bool,
    inline_data: Option<&[u8]>,
    file_path: Option<&str>,
) -> Result<(), CoreError> {
    let ts = now_ms();
    conn.execute(
        "INSERT INTO cache_blobs (
            cache_key, kind, mime_type, byte_size, is_pinned, data, file_path, created_at, last_accessed_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
        ON CONFLICT(cache_key) DO UPDATE SET
            mime_type = excluded.mime_type,
            byte_size = excluded.byte_size,
            is_pinned = MAX(cache_blobs.is_pinned, excluded.is_pinned),
            data = excluded.data,
            file_path = excluded.file_path,
            last_accessed_at = excluded.last_accessed_at",
        params![
            cache_key,
            kind,
            mime_type,
            byte_size as i64,
            i64::from(is_pinned),
            inline_data,
            file_path,
            ts,
        ],
    )?;
    Ok(())
}

pub fn get_blob(conn: &Connection, cache_key: &str) -> Result<Option<CacheBlobRow>, CoreError> {
    let row = conn
        .query_row(
            "SELECT cache_key, kind, mime_type, byte_size, is_pinned, data, file_path
             FROM cache_blobs WHERE cache_key = ?1",
            params![cache_key],
            |r| {
                Ok(CacheBlobRow {
                    cache_key: r.get(0)?,
                    kind: r.get(1)?,
                    mime_type: r.get(2)?,
                    byte_size: r.get::<_, i64>(3)?.max(0) as u64,
                    is_pinned: r.get::<_, i64>(4)? != 0,
                    data: r.get(5)?,
                    file_path: r.get(6)?,
                })
            },
        )
        .optional()?;
    if row.is_some() {
        let _ = conn.execute(
            "UPDATE cache_blobs SET last_accessed_at = ?1 WHERE cache_key = ?2",
            params![now_ms(), cache_key],
        );
    }
    Ok(row)
}

pub fn set_pin(conn: &Connection, cache_key: &str, pinned: bool) -> Result<bool, CoreError> {
    let changed = conn.execute(
        "UPDATE cache_blobs SET is_pinned = ?1, last_accessed_at = ?2 WHERE cache_key = ?3",
        params![i64::from(pinned), now_ms(), cache_key],
    )?;
    Ok(changed > 0 && pinned)
}

pub fn delete_blob(conn: &Connection, cache_key: &str) -> Result<Option<String>, CoreError> {
    let path: Option<String> = conn
        .query_row(
            "SELECT file_path FROM cache_blobs WHERE cache_key = ?1",
            params![cache_key],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    conn.execute("DELETE FROM cache_blobs WHERE cache_key = ?1", params![cache_key])?;
    Ok(path)
}

pub fn stats(conn: &Connection, budget_bytes: u64) -> Result<CacheStats, CoreError> {
    let (ephemeral, pinned, artwork, pinned_count, cached_count) = conn.query_row(
        "SELECT
            COALESCE(SUM(CASE WHEN kind = 'audio' AND is_pinned = 0 THEN byte_size ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN kind = 'audio' AND is_pinned = 1 THEN byte_size ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN kind = 'artwork' THEN byte_size ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN kind = 'audio' AND is_pinned = 1 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN kind = 'audio' THEN 1 ELSE 0 END), 0)
         FROM cache_blobs",
        [],
        |r| {
            Ok((
                r.get::<_, i64>(0)?.max(0) as u64,
                r.get::<_, i64>(1)?.max(0) as u64,
                r.get::<_, i64>(2)?.max(0) as u64,
                r.get::<_, i64>(3)?.max(0) as u32,
                r.get::<_, i64>(4)?.max(0) as u32,
            ))
        },
    )?;
    Ok(CacheStats {
        audio_ephemeral_bytes: ephemeral,
        audio_pinned_bytes: pinned,
        artwork_bytes: artwork,
        total_bytes: ephemeral + pinned + artwork,
        budget_bytes,
        pinned_track_count: pinned_count,
        cached_track_count: cached_count,
    })
}

/// Evicts oldest unpinned entries until total bytes <= budget_bytes.
/// Returns list of spilled file_paths to unlink from disk.
pub fn evict_lru(conn: &Connection, budget_bytes: u64) -> Result<Vec<String>, CoreError> {
    // 0 means Unlimited cache budget — never evict
    if budget_bytes == 0 {
        return Ok(Vec::new());
    }
    let current_total: u64 = conn.query_row(
        "SELECT COALESCE(SUM(byte_size), 0) FROM cache_blobs",
        [],
        |r| r.get::<_, i64>(0).map(|v| v.max(0) as u64),
    )?;
    if current_total <= budget_bytes {
        return Ok(Vec::new());
    }

    let mut need_to_free = current_total - budget_bytes;
    let mut stmt = conn.prepare(
        "SELECT cache_key, byte_size, file_path FROM cache_blobs
         WHERE is_pinned = 0 ORDER BY last_accessed_at ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?.max(0) as u64,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut to_delete = Vec::new();
    let mut paths_to_unlink = Vec::new();
    for r in rows {
        if need_to_free == 0 {
            break;
        }
        let (key, size, fp) = r?;
        to_delete.push(key);
        if let Some(p) = fp {
            paths_to_unlink.push(p);
        }
        need_to_free = need_to_free.saturating_sub(size);
    }
    drop(stmt);

    for k in to_delete {
        conn.execute("DELETE FROM cache_blobs WHERE cache_key = ?1", params![k])?;
    }
    Ok(paths_to_unlink)
}

pub fn clear_ephemeral(conn: &Connection) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT file_path FROM cache_blobs WHERE is_pinned = 0 AND file_path IS NOT NULL",
    )?;
    let paths: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);
    conn.execute("DELETE FROM cache_blobs WHERE is_pinned = 0", [])?;
    Ok(paths)
}
