use rusqlite::{params, Connection, OptionalExtension};

use crate::domain::TrackMatch;
use crate::error::CoreError;

use super::now_ms;

pub fn get_match(conn: &Connection, track_uri: &str) -> Result<Option<TrackMatch>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT track_uri, ytm_video_id, matched_title, matched_artist, matched_duration_ms,
                    is_atv, confidence, match_method, is_manual_pin, verified_at
             FROM track_matches WHERE track_uri = ?1",
            params![track_uri],
            |r| {
                Ok(TrackMatch {
                    track_uri: r.get(0)?,
                    ytm_video_id: r.get(1)?,
                    matched_title: r.get(2)?,
                    matched_artist: r.get(3)?,
                    matched_duration_ms: r.get::<_, i64>(4)?.max(0) as u64,
                    is_atv: r.get::<_, i64>(5)? != 0,
                    confidence: r.get(6)?,
                    match_method: r.get(7)?,
                    is_manual_pin: r.get::<_, i64>(8)? != 0,
                    verified_at: r.get(9)?,
                })
            },
        )
        .optional()?)
}

pub fn upsert_match(conn: &Connection, m: &TrackMatch) -> Result<(), CoreError> {
    let ts = if m.verified_at > 0 { m.verified_at } else { now_ms() };
    conn.execute(
        "INSERT INTO track_matches (
            track_uri, ytm_video_id, matched_title, matched_artist, matched_duration_ms,
            is_atv, confidence, match_method, is_manual_pin, verified_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
        ON CONFLICT(track_uri) DO UPDATE SET
            ytm_video_id = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.ytm_video_id ELSE excluded.ytm_video_id END,
            matched_title = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.matched_title ELSE excluded.matched_title END,
            matched_artist = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.matched_artist ELSE excluded.matched_artist END,
            matched_duration_ms = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.matched_duration_ms ELSE excluded.matched_duration_ms END,
            is_atv = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.is_atv ELSE excluded.is_atv END,
            confidence = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.confidence ELSE excluded.confidence END,
            match_method = CASE WHEN track_matches.is_manual_pin = 1 AND excluded.is_manual_pin = 0 THEN track_matches.match_method ELSE excluded.match_method END,
            is_manual_pin = CASE WHEN excluded.is_manual_pin = 1 THEN 1 ELSE track_matches.is_manual_pin END,
            verified_at = excluded.verified_at",
        params![
            m.track_uri,
            m.ytm_video_id,
            m.matched_title,
            m.matched_artist,
            m.matched_duration_ms as i64,
            i64::from(m.is_atv),
            m.confidence,
            m.match_method,
            i64::from(m.is_manual_pin),
            ts,
        ],
    )?;
    Ok(())
}

pub fn delete_match(conn: &Connection, track_uri: &str) -> Result<(), CoreError> {
    conn.execute("DELETE FROM track_matches WHERE track_uri = ?1", params![track_uri])?;
    Ok(())
}
