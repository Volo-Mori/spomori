pub mod cache_repo;
pub mod extras_repo;
pub mod matches_repo;
pub mod migrations;
pub mod playlists_repo;
pub mod state_repo;
pub mod tracks_repo;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

use crate::error::CoreError;

/// WAL-mode SQLite wrapper with a dedicated mutex-guarded writer connection
/// and an independent reader connection so UI pagination never stalls on writes.
#[derive(Clone)]
pub struct Database {
    writer: Arc<Mutex<Connection>>,
    reader: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let writer = Connection::open(path)?;
        apply_pragmas(&writer)?;
        migrations::run(&writer)?;

        let reader = Connection::open(path)?;
        apply_pragmas(&reader)?;

        Ok(Self {
            writer: Arc::new(Mutex::new(writer)),
            reader: Arc::new(Mutex::new(reader)),
        })
    }

    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        apply_pragmas(&conn)?;
        migrations::run(&conn)?;
        let shared = Arc::new(Mutex::new(conn));
        Ok(Self {
            writer: shared.clone(),
            reader: shared,
        })
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T, CoreError>) -> Result<T, CoreError> {
        let conn = self
            .reader
            .lock()
            .map_err(|_| CoreError::Database("reader mutex poisoned".into()))?;
        f(&conn)
    }

    pub fn write<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, CoreError>) -> Result<T, CoreError> {
        let mut conn = self
            .writer
            .lock()
            .map_err(|_| CoreError::Database("writer mutex poisoned".into()))?;
        f(&mut conn)
    }
}

fn apply_pragmas(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -16000;
         PRAGMA mmap_size = 67108864;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn now_sec() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ArtistRef, PlaylistSummary, SortDir, SortField, Track, TrackScope, TrackWindowQuery};
    use std::time::Instant;

    fn make_track(i: usize) -> Track {
        Track {
            uri: format!("spotify:track:{i}"),
            source: "spotify".into(),
            source_id: format!("{i}"),
            title: format!("Track {i}"),
            artists: vec![ArtistRef {
                uri: format!("spotify:artist:{}", i % 20),
                name: format!("Artist {}", i % 20),
            }],
            artists_display: format!("Artist {}", i % 20),
            album_uri: Some(format!("spotify:album:{}", i % 50)),
            album_name: format!("Album {}", i % 50),
            track_number: Some((i % 12) as u32 + 1),
            disc_number: Some(1),
            duration_ms: 210_000,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: true,
            is_pinned_audio: false,
            matched_video_id: None,
        }
    }

    #[test]
    fn sqlite_pragmas_are_turbo_configured() {
        let dir = std::env::temp_dir().join(format!("spomori_pragma_{}", uuid::Uuid::new_v4().simple()));
        let db_path = dir.join("test.db");
        let db = Database::open(&db_path).unwrap();
        db.read(|conn| {
            let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            let sync: i64 = conn.query_row("PRAGMA synchronous", [], |r| r.get(0))?;
            let temp_store: i64 = conn.query_row("PRAGMA temp_store", [], |r| r.get(0))?;
            let cache_size: i64 = conn.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
            let mmap_size: i64 = conn.query_row("PRAGMA mmap_size", [], |r| r.get(0))?;
            let busy_timeout: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
            assert_eq!(journal.to_lowercase(), "wal");
            assert_eq!(sync, 1); // NORMAL
            assert_eq!(temp_store, 2); // MEMORY
            assert_eq!(cache_size, -16000);
            assert_eq!(mmap_size, 67108864);
            assert_eq!(busy_timeout, 5000);
            Ok(())
        })
        .unwrap();
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn schema_migrations_are_idempotent() {
        let db = Database::open_in_memory().unwrap();
        db.write(|conn| {
            migrations::run(conn)?;
            migrations::run(conn)?;
            Ok(())
        })
        .unwrap();
        let count: i64 = db
            .read(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM pathfinder_hashes", [], |r| r.get(0))?))
            .unwrap();
        assert!(count > 0);
    }

    #[test]
    fn concurrent_wal_read_write_stress() {
        let dir = std::env::temp_dir().join(format!("spomori_wal_{}", uuid::Uuid::new_v4().simple()));
        let db_path = dir.join("stress.db");
        let db = Database::open(&db_path).unwrap();

        let w_db = db.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..80 {
                let t = make_track(i);
                w_db.write(|c| tracks_repo::upsert_track(c, &t)).unwrap();
            }
        });

        let r_db = db.clone();
        let reader = std::thread::spawn(move || {
            for _ in 0..120 {
                let _ = r_db
                    .read(tracks_repo::get_liked_uris)
                    .unwrap();
            }
        });

        writer.join().unwrap();
        reader.join().unwrap();

        let liked = db.read(tracks_repo::get_liked_uris).unwrap();
        assert_eq!(liked.len(), 80);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_hot_query_timings_liked_playlist_wrapped() {
        let db = Database::open_in_memory().unwrap();
        let tracks: Vec<Track> = (0..1000).map(make_track).collect();
        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
        db.write(|c| {
            tracks_repo::upsert_tracks_batch(c, &tracks, true)?;
            playlists_repo::upsert_playlist(
                c,
                &PlaylistSummary {
                    uri: "local:playlist:bench".into(),
                    source: "local".into(),
                    name: "Bench".into(),
                    description: String::new(),
                    owner_name: "Ashwin".into(),
                    artwork_url: None,
                    accent_hex: None,
                    track_count: 0,
                    is_pinned: false,
                },
                None,
            )?;
            playlists_repo::replace_playlist_items(c, "local:playlist:bench", &uris)?;
            for i in 0..500 {
                state_repo::record_play(c, &uris[i % 100], None, 180_000, true)?;
            }
            Ok(())
        })
        .unwrap();

        let t0 = Instant::now();
        let liked = db
            .read(|c| {
                tracks_repo::query_window(
                    c,
                    &TrackWindowQuery {
                        scope: TrackScope::Liked,
                        offset: 0,
                        limit: 50,
                        sort_by: SortField::AddedAt,
                        sort_dir: SortDir::Desc,
                        filter: None,
                    },
                )
            })
            .unwrap();
        let liked_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let pl = db
            .read(|c| {
                tracks_repo::query_window(
                    c,
                    &TrackWindowQuery {
                        scope: TrackScope::Playlist {
                            uri: "local:playlist:bench".into(),
                        },
                        offset: 200,
                        limit: 50,
                        sort_by: SortField::Position,
                        sort_dir: SortDir::Asc,
                        filter: None,
                    },
                )
            })
            .unwrap();
        let pl_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = Instant::now();
        let wrapped = db.read(|c| extras_repo::get_wrapped_stats(c, "all")).unwrap();
        let wrapped_ms = t2.elapsed().as_secs_f64() * 1000.0;

        println!(
            "[BENCH] SQLite (1000 tracks, 500 plays): Liked={liked_ms:.2}ms, PlaylistWindow={pl_ms:.2}ms, Wrapped={wrapped_ms:.2}ms"
        );
        assert_eq!(liked.total_count, 1000);
        assert_eq!(pl.items.len(), 50);
        assert_eq!(wrapped.total_plays, 500);
    }
}
