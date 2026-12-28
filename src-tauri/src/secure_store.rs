use spomori_core::error::CoreError;
use spomori_core::ports::SecureStore;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop {
    use super::*;
    use keyring::Entry;

    const SERVICE_NAME: &str = "app.spomori.desktop";

    pub struct PlatformSecureStore;

    impl PlatformSecureStore {
        pub fn new(_data_dir: &std::path::Path) -> Self {
            Self
        }
    }

    impl SecureStore for PlatformSecureStore {
        fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
            let entry = Entry::new(SERVICE_NAME, key)
                .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
            match entry.get_password() {
                Ok(pw) => Ok(Some(pw)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(CoreError::Internal(format!("keyring get: {e}"))),
            }
        }

        fn set_secret(&self, key: &str, value: &str) -> Result<(), CoreError> {
            let entry = Entry::new(SERVICE_NAME, key)
                .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
            entry
                .set_password(value)
                .map_err(|e| CoreError::Internal(format!("keyring set: {e}")))
        }

        fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
            let entry = Entry::new(SERVICE_NAME, key)
                .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(CoreError::Internal(format!("keyring delete: {e}"))),
            }
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile {
    use super::*;
    use rusqlite::{params, Connection, OptionalExtension};
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// App-private SQLite secret store inside Tauri's `app_data_dir()` for Android/iOS
    /// (desktop `keyring` crate is unavailable on mobile).
    pub struct PlatformSecureStore {
        db_path: PathBuf,
        lock: Mutex<()>,
    }

    impl PlatformSecureStore {
        pub fn new(data_dir: &std::path::Path) -> Self {
            let _ = std::fs::create_dir_all(data_dir);
            let db_path = data_dir.join("spomori_secrets.db");
            let s = Self {
                db_path,
                lock: Mutex::new(()),
            };
            let _ = s.open();
            s
        }

        fn open(&self) -> Result<Connection, CoreError> {
            let conn = Connection::open(&self.db_path)?;
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS secrets (
                     k TEXT PRIMARY KEY,
                     v TEXT NOT NULL
                 );",
            )?;
            Ok(conn)
        }
    }

    impl SecureStore for PlatformSecureStore {
        fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
            let _g = self.lock.lock().unwrap();
            let conn = self.open()?;
            Ok(conn
                .query_row("SELECT v FROM secrets WHERE k = ?1", params![key], |r| {
                    r.get(0)
                })
                .optional()?)
        }

        fn set_secret(&self, key: &str, value: &str) -> Result<(), CoreError> {
            let _g = self.lock.lock().unwrap();
            let conn = self.open()?;
            conn.execute(
                "INSERT INTO secrets (k, v) VALUES (?1, ?2)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![key, value],
            )?;
            Ok(())
        }

        fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
            let _g = self.lock.lock().unwrap();
            let conn = self.open()?;
            conn.execute("DELETE FROM secrets WHERE k = ?1", params![key])?;
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use desktop::PlatformSecureStore;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile::PlatformSecureStore;
