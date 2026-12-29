pub mod color;
pub mod downloader;

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::db::{cache_repo, Database};
use crate::domain::{CacheStats, StorageStats};
use crate::error::CoreError;

#[derive(Clone)]
pub struct UnifiedCacheManager {
    db: Database,
    cache_dir: PathBuf,
}

impl UnifiedCacheManager {
    pub fn new(db: Database, cache_dir: PathBuf) -> Result<Self, CoreError> {
        std::fs::create_dir_all(cache_dir.join("blobs"))?;
        Ok(Self { db, cache_dir })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn audio_key(track_uri: &str) -> String {
        format!("audio:{track_uri}")
    }

    pub fn audio_blob_path(&self, track_uri: &str, ext: &str) -> (String, PathBuf) {
        let mut hasher = Sha256::new();
        hasher.update(track_uri.as_bytes());
        let hex = hex::encode(hasher.finalize());
        let rel = format!("blobs/{}/{}.{}", &hex[0..2], hex, ext);
        let full = self.cache_dir.join(&rel);
        (rel, full)
    }

    pub fn lookup_audio_file(&self, track_uri: &str) -> Result<Option<(PathBuf, String)>, CoreError> {
        let key = Self::audio_key(track_uri);
        let row = self.db.read(|conn| cache_repo::get_blob(conn, &key))?;
        if let Some(b) = row
            && let Some(rel) = b.file_path {
                let full = self.cache_dir.join(&rel);
                if full.exists() {
                    return Ok(Some((full, b.mime_type)));
                }
            }
        Ok(None)
    }

    pub fn register_audio_file(
        &self,
        track_uri: &str,
        rel_path: &str,
        mime_type: &str,
        byte_size: u64,
        is_pinned: bool,
        budget_bytes: u64,
    ) -> Result<(), CoreError> {
        let key = Self::audio_key(track_uri);
        let evicted = self.db.write(|conn| {
            cache_repo::put_blob(conn, &key, "audio", mime_type, byte_size, is_pinned, None, Some(rel_path))?;
            cache_repo::evict_lru(conn, budget_bytes)
        })?;
        self.unlink_rel_paths(&evicted);
        Ok(())
    }

    pub fn set_track_pin(&self, track_uri: &str, pinned: bool) -> Result<bool, CoreError> {
        let key = Self::audio_key(track_uri);
        self.db.write(|conn| cache_repo::set_pin(conn, &key, pinned))
    }

    /// Deletes a corrupted cached audio blob from both SQLite and disk so playback self-heals.
    pub fn evict_audio_file(&self, track_uri: &str) -> Result<bool, CoreError> {
        let key = Self::audio_key(track_uri);
        let rel = self.db.write(|conn| cache_repo::delete_blob(conn, &key))?;
        if let Some(rel_path) = rel {
            let full = self.cache_dir.join(rel_path);
            let _ = std::fs::remove_file(full);
            return Ok(true);
        }
        Ok(false)
    }

    pub fn save_artwork(&self, url: &str, mime: &str, bytes: &[u8]) -> Result<Option<String>, CoreError> {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        let key = format!("art:{}", hex::encode(hasher.finalize()));
        let accent = color::extract_accent_hex(bytes);
        if bytes.len() <= 256 * 1024 {
            self.db.write(|conn| {
                cache_repo::put_blob(conn, &key, "artwork", mime, bytes.len() as u64, false, Some(bytes), None)
            })?;
        }
        Ok(accent)
    }

    pub fn materialize_artwork_path(&self, url: &str) -> Result<Option<PathBuf>, CoreError> {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        let digest = hex::encode(hasher.finalize());
        let key = format!("art:{digest}");
        let blob = self.db.read(|conn| cache_repo::get_blob(conn, &key))?;
        if let Some(b) = blob
            && let Some(data) = b.data {
                let ext = if b.mime_type.contains("png") { "png" } else { "jpg" };
                let out = self.cache_dir.join(format!("art_{}.{}", &digest[..16], ext));
                if !out.exists() {
                    std::fs::write(&out, &data)?;
                }
                return Ok(Some(out));
            }
        Ok(None)
    }

    pub fn stats(&self, budget_bytes: u64) -> Result<CacheStats, CoreError> {
        self.db.read(|conn| cache_repo::stats(conn, budget_bytes))
    }

    pub fn clear_ephemeral(&self, budget_bytes: u64) -> Result<CacheStats, CoreError> {
        let paths = self.db.write(|conn| cache_repo::clear_ephemeral(conn))?;
        self.unlink_rel_paths(&paths);
        self.stats(budget_bytes)
    }

    pub fn storage_stats(&self, max_cache_mb: u64) -> Result<StorageStats, CoreError> {
        let budget_bytes = if max_cache_mb == 0 {
            0
        } else {
            max_cache_mb.saturating_mul(1024 * 1024)
        };
        let cs = self.stats(budget_bytes)?;
        Ok(StorageStats {
            downloads_bytes: cs.audio_pinned_bytes,
            downloads_count: cs.pinned_track_count,
            temp_cache_bytes: cs.audio_ephemeral_bytes.saturating_add(cs.artwork_bytes),
            temp_cache_count: cs.cached_track_count.saturating_sub(cs.pinned_track_count),
            max_cache_mb,
        })
    }

    fn unlink_rel_paths(&self, rels: &[String]) {
        for rel in rels {
            let p = self.cache_dir.join(rel);
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_ephemeral_preserves_pinned_downloads() {
        let tmp = std::env::temp_dir().join(format!("spomori_cache_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let db = Database::open_in_memory().unwrap();
        let mgr = UnifiedCacheManager::new(db, tmp.clone()).unwrap();

        let (pin_rel, pin_full) = mgr.audio_blob_path("spotify:track:pin1", "webm");
        std::fs::create_dir_all(pin_full.parent().unwrap()).unwrap();
        std::fs::write(&pin_full, vec![1u8; 4096]).unwrap();
        mgr.register_audio_file("spotify:track:pin1", &pin_rel, "audio/webm", 4096, true, 0)
            .unwrap();

        let (tmp_rel, tmp_full) = mgr.audio_blob_path("spotify:track:tmp1", "webm");
        std::fs::create_dir_all(tmp_full.parent().unwrap()).unwrap();
        std::fs::write(&tmp_full, vec![2u8; 2048]).unwrap();
        mgr.register_audio_file("spotify:track:tmp1", &tmp_rel, "audio/webm", 2048, false, 0)
            .unwrap();

        let before = mgr.storage_stats(1024).unwrap();
        assert_eq!(before.downloads_count, 1);
        assert_eq!(before.downloads_bytes, 4096);
        assert_eq!(before.temp_cache_count, 1);
        assert_eq!(before.temp_cache_bytes, 2048);

        let _ = mgr.clear_ephemeral(0).unwrap();
        let after = mgr.storage_stats(1024).unwrap();
        assert_eq!(after.downloads_count, 1);
        assert_eq!(after.downloads_bytes, 4096);
        assert_eq!(after.temp_cache_count, 0);
        assert_eq!(after.temp_cache_bytes, 0);
        assert!(pin_full.exists(), "pinned download file must survive clear_temp_cache");
        assert!(!tmp_full.exists(), "unpinned temp cache file must be removed");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
