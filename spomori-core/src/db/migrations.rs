use std::collections::HashMap;

use rusqlite::{params, Connection};

use crate::error::CoreError;

pub const SEED_HASHES_JSON: &str = include_str!("../../assets/pathfinder_hashes.json");

pub fn run(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS tracks (
            uri              TEXT PRIMARY KEY,
            source           TEXT NOT NULL,
            source_id        TEXT NOT NULL,
            title            TEXT NOT NULL,
            title_norm       TEXT NOT NULL,
            artists_json     TEXT NOT NULL,
            artists_display  TEXT NOT NULL,
            artists_norm     TEXT NOT NULL,
            album_uri        TEXT,
            album_name       TEXT NOT NULL DEFAULT '',
            album_norm       TEXT NOT NULL DEFAULT '',
            track_number     INTEGER,
            disc_number      INTEGER,
            duration_ms      INTEGER NOT NULL DEFAULT 0,
            isrc             TEXT,
            explicit         INTEGER NOT NULL DEFAULT 0,
            artwork_url      TEXT,
            accent_hex       TEXT,
            loudness_lufs    REAL,
            replaygain_db    REAL,
            is_liked         INTEGER NOT NULL DEFAULT 0,
            liked_at         INTEGER,
            updated_at       INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_tracks_isrc ON tracks(isrc) WHERE isrc IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_tracks_liked ON tracks(is_liked, liked_at DESC) WHERE is_liked = 1;
        CREATE INDEX IF NOT EXISTS idx_tracks_title_norm ON tracks(title_norm);
        CREATE INDEX IF NOT EXISTS idx_tracks_artists_norm ON tracks(artists_norm);
        CREATE INDEX IF NOT EXISTS idx_tracks_album_uri ON tracks(album_uri);

        CREATE TABLE IF NOT EXISTS playlists (
            uri              TEXT PRIMARY KEY,
            source           TEXT NOT NULL,
            name             TEXT NOT NULL,
            description      TEXT NOT NULL DEFAULT '',
            owner_name       TEXT NOT NULL DEFAULT '',
            artwork_url      TEXT,
            accent_hex       TEXT,
            track_count      INTEGER NOT NULL DEFAULT 0,
            is_pinned        INTEGER NOT NULL DEFAULT 0,
            snapshot_id      TEXT,
            created_at       INTEGER NOT NULL,
            updated_at       INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_playlists_updated ON playlists(is_pinned DESC, updated_at DESC);

        CREATE TABLE IF NOT EXISTS playlist_items (
            playlist_uri     TEXT NOT NULL REFERENCES playlists(uri) ON DELETE CASCADE,
            position         INTEGER NOT NULL,
            track_uri        TEXT NOT NULL REFERENCES tracks(uri) ON DELETE CASCADE,
            added_at         INTEGER NOT NULL,
            added_by         TEXT,
            PRIMARY KEY (playlist_uri, position)
        );
        CREATE INDEX IF NOT EXISTS idx_playlist_items_track ON playlist_items(track_uri);
        CREATE INDEX IF NOT EXISTS idx_playlist_items_added ON playlist_items(playlist_uri, added_at DESC);

        CREATE TABLE IF NOT EXISTS saved_albums (
            uri              TEXT PRIMARY KEY,
            name             TEXT NOT NULL,
            artists_display  TEXT NOT NULL,
            release_date     TEXT,
            total_tracks     INTEGER NOT NULL DEFAULT 0,
            artwork_url      TEXT,
            accent_hex       TEXT,
            saved_at         INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_saved_albums_saved ON saved_albums(saved_at DESC);

        CREATE TABLE IF NOT EXISTS followed_artists (
            uri              TEXT PRIMARY KEY,
            name             TEXT NOT NULL,
            artwork_url      TEXT,
            accent_hex       TEXT,
            followers        INTEGER,
            followed_at      INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_followed_artists_name ON followed_artists(name COLLATE NOCASE);

        CREATE TABLE IF NOT EXISTS track_matches (
            track_uri           TEXT PRIMARY KEY REFERENCES tracks(uri) ON DELETE CASCADE,
            ytm_video_id        TEXT NOT NULL,
            matched_title       TEXT NOT NULL,
            matched_artist      TEXT NOT NULL,
            matched_duration_ms INTEGER NOT NULL,
            is_atv              INTEGER NOT NULL DEFAULT 0,
            confidence          REAL NOT NULL,
            match_method        TEXT NOT NULL,
            is_manual_pin       INTEGER NOT NULL DEFAULT 0,
            verified_at         INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_track_matches_video ON track_matches(ytm_video_id);

        CREATE TABLE IF NOT EXISTS cache_blobs (
            cache_key        TEXT PRIMARY KEY,
            kind             TEXT NOT NULL,
            mime_type        TEXT NOT NULL,
            byte_size        INTEGER NOT NULL,
            is_pinned        INTEGER NOT NULL DEFAULT 0,
            data             BLOB,
            file_path        TEXT,
            created_at       INTEGER NOT NULL,
            last_accessed_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_cache_blobs_lru ON cache_blobs(is_pinned, kind, last_accessed_at ASC);

        CREATE TABLE IF NOT EXISTS pathfinder_hashes (
            operation_name   TEXT PRIMARY KEY,
            sha256_hash      TEXT NOT NULL,
            source           TEXT NOT NULL DEFAULT 'seed',
            updated_at       INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS lyrics_cache (
            track_uri        TEXT PRIMARY KEY REFERENCES tracks(uri) ON DELETE CASCADE,
            lrclib_id        INTEGER,
            synced_lrc       TEXT,
            plain_lyrics     TEXT,
            instrumental     INTEGER NOT NULL DEFAULT 0,
            fetched_at       INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS play_history (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            track_uri        TEXT NOT NULL REFERENCES tracks(uri) ON DELETE CASCADE,
            context_uri      TEXT,
            played_at        INTEGER NOT NULL,
            listened_ms      INTEGER NOT NULL DEFAULT 0,
            completed        INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_play_history_time ON play_history(played_at DESC);
        CREATE INDEX IF NOT EXISTS idx_play_history_track ON play_history(track_uri, played_at DESC);

        CREATE TABLE IF NOT EXISTS queue_state (
            slot                INTEGER PRIMARY KEY,
            context_uri         TEXT,
            current_index       INTEGER NOT NULL DEFAULT 0,
            position_ms         INTEGER NOT NULL DEFAULT 0,
            shuffle             INTEGER NOT NULL DEFAULT 0,
            repeat_mode         TEXT NOT NULL DEFAULT 'off',
            entries_json        TEXT NOT NULL,
            original_order_json TEXT NOT NULL,
            updated_at          INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS settings (
            key              TEXT PRIMARY KEY,
            value_json       TEXT NOT NULL,
            updated_at       INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sponsorblock_segments (
            video_id         TEXT PRIMARY KEY,
            segments_json    TEXT NOT NULL,
            fetched_at       INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS banned_items (
            kind             TEXT NOT NULL,
            item_key         TEXT NOT NULL,
            label            TEXT NOT NULL DEFAULT '',
            created_at       INTEGER NOT NULL,
            PRIMARY KEY (kind, item_key)
        );

        CREATE TABLE IF NOT EXISTS bookmarks (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            track_uri        TEXT NOT NULL REFERENCES tracks(uri) ON DELETE CASCADE,
            position_ms      INTEGER NOT NULL,
            note             TEXT NOT NULL DEFAULT '',
            created_at       INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_bookmarks_track ON bookmarks(track_uri);
        CREATE INDEX IF NOT EXISTS idx_bookmarks_created ON bookmarks(created_at DESC);

        CREATE TABLE IF NOT EXISTS playlist_removed_tracks (
            playlist_uri     TEXT NOT NULL,
            track_uri        TEXT NOT NULL,
            removed_at       INTEGER NOT NULL,
            PRIMARY KEY (playlist_uri, track_uri)
        );

        CREATE TABLE IF NOT EXISTS hidden_tracks (
            track_uri        TEXT PRIMARY KEY,
            title            TEXT NOT NULL DEFAULT '',
            artist           TEXT NOT NULL DEFAULT '',
            artwork_url      TEXT,
            hidden_at        INTEGER NOT NULL
        );",
    )?;

    seed_pathfinder_hashes(conn)?;
    Ok(())
}

fn seed_pathfinder_hashes(conn: &Connection) -> Result<(), CoreError> {
    let map: HashMap<String, String> = serde_json::from_str(SEED_HASHES_JSON)?;
    let ts = super::now_ms();
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO pathfinder_hashes (operation_name, sha256_hash, source, updated_at)
         VALUES (?1, ?2, 'seed', ?3)",
    )?;
    for (op, hash) in map {
        stmt.execute(params![op, hash, ts])?;
    }
    Ok(())
}
