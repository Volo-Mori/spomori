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
