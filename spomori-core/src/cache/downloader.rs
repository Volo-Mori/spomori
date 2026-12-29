use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use std::time::Duration;

use reqwest::Client;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, Semaphore};

use crate::audio::http_source::HttpRangeMediaSource;
use crate::cache::UnifiedCacheManager;
use crate::db::{tracks_repo, Database};
use crate::domain::PlayerEvent;
use crate::error::CoreError;
use crate::lyrics::LyricsService;
use crate::matcher::SmartMatcher;
use crate::ports::AudioResolver;
use crate::ytm::YtmAudioResolver;

const MAX_PLAYLIST_CONSECUTIVE_FAILURES: u32 = 5;
const BATCH_PACING_MS: u64 = 300;

/// RAII guard that removes a track URI from the in-flight set on drop (even on error/cancel).
struct InFlightGuard {
    set: Arc<Mutex<HashSet<String>>>,
    uri: String,
}

impl InFlightGuard {
    fn try_acquire(set: &Arc<Mutex<HashSet<String>>>, uri: &str) -> Option<Self> {
        let mut g = set.lock().ok()?;
        if !g.insert(uri.to_string()) {
            return None;
        }
        Some(Self {
            set: set.clone(),
            uri: uri.to_string(),
        })
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = self.set.lock() {
            g.remove(&self.uri);
        }
    }
}

/// Throttled offline downloader (1 concurrent stream with polite pacing) that streams through
/// `HttpRangeMediaSource` (reusing the VISIONOS-first InnerTube resolver, visitorData, matching UA,
/// bounded Range chunks, client rotation, and atomic Windows `.part` handle-drop commit) and pins
/// completed blobs in SQLite so LRU eviction never removes explicit downloads.
pub struct DownloadManager {
    db: Database,
    cache: UnifiedCacheManager,
    matcher: Arc<SmartMatcher>,
    ytm: Arc<YtmAudioResolver>,
    lyrics: Arc<LyricsService>,
    http: Client,
    rt: Handle,
    events: broadcast::Sender<PlayerEvent>,
    sem: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    playlist_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl DownloadManager {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: Database,
        cache: UnifiedCacheManager,
        matcher: Arc<SmartMatcher>,
        ytm: Arc<YtmAudioResolver>,
        lyrics: Arc<LyricsService>,
        http: Client,
        rt: Handle,
        events: broadcast::Sender<PlayerEvent>,
    ) -> Self {
        Self {
            db,
            cache,
            matcher,
            ytm,
            lyrics,
            http,
            rt,
            events,
            sem: Arc::new(Semaphore::new(1)), // Polite single stream avoids starving live playback
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            playlist_cancels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn cancel_playlist_download(&self, playlist_uri: &str) {
        if let Ok(map) = self.playlist_cancels.lock()
            && let Some(flag) = map.get(playlist_uri)
        {
            flag.store(true, Ordering::Release);
        }
    }

    pub async fn download_track(
        &self,
        track_uri: &str,
        prefer_opus: bool,
        budget_bytes: u64,
    ) -> Result<bool, CoreError> {
        // Deduplicate concurrent download requests for the same track URI
        let Some(_in_flight) = InFlightGuard::try_acquire(&self.in_flight, track_uri) else {
            return Ok(false);
        };

        let _permit = self
            .sem
            .acquire()
            .await
            .map_err(|e| CoreError::Cache(e.to_string()))?;

        // Fast path: already cached on disk -> just pin it and ensure lyrics are cached offline
        if self.cache.lookup_audio_file(track_uri)?.is_some() {
            if let Ok(Some(t)) = self.db.read(|c| tracks_repo::get_track(c, track_uri)) {
                let _ = self.lyrics.get_lyrics(&t).await;
            }
            return self.cache.set_track_pin(track_uri, true);
        }

        let track = self
            .db
            .read(|c| tracks_repo::get_track(c, track_uri))?
            .ok_or_else(|| CoreError::NotFound(track_uri.to_string()))?;

        let matched = self.matcher.resolve_or_match(&track).await?;
        let mut last_err = None;
        let mut resolved = None;
        for attempt in 0..3u64 {
            let res = if attempt == 0 {
                self.ytm.resolve_stream(&matched.ytm_video_id, prefer_opus).await
            } else {
                self.ytm
                    .resolve_fresh_excluding(&matched.ytm_video_id, prefer_opus, &[])
                    .await
            };
            match res {
                Ok(s) => {
                    resolved = Some(s);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
                }
            }
        }
        let Some(stream) = resolved else {
            return Err(last_err.unwrap_or_else(|| {
                CoreError::StreamUnavailable("download resolve failed".into())
            }));
        };

        let cache = self.cache.clone();
        let ytm = self.ytm.clone();
        let http = self.http.clone();
        let rt = self.rt.clone();
        let uri = track.uri.clone();
        let cancel = Arc::new(AtomicBool::new(false));

        let res = tokio::task::spawn_blocking(move || {
            let (mut src, _buf) = HttpRangeMediaSource::open_remote(
                uri.clone(),
                stream,
                prefer_opus,
                budget_bytes,
                true, // Pin atomically on completion!
                cache.clone(),
                ytm,
                http,
                rt,
                cancel,
            )
            .map_err(|e| CoreError::Cache(format!("download open failed: {e}")))?;

            let mut scratch = vec![0u8; 64 * 1024];
            loop {
                let n = src
                    .read(&mut scratch)
                    .map_err(|e| CoreError::Cache(format!("download read failed: {e}")))?;
                if n == 0 {
                    break;
                }
            }
            let _ = cache.set_track_pin(&uri, true);
            Ok::<_, CoreError>(true)
        })
        .await
        .map_err(|e| CoreError::Cache(e.to_string()))?;

        // Guaranteed offline lyrics: automatically fetch & pin .lrc in SQLite on download
        if res.is_ok() {
            let _ = self.lyrics.get_lyrics(&track).await;
        }
        res
    }

    pub fn spawn_playlist_download(
        self: &Arc<Self>,
        playlist_uri: String,
        track_uris: Vec<String>,
        prefer_opus: bool,
        budget_bytes: u64,
    ) {
        // Cancel any previous batch download for this same playlist cleanly
        self.cancel_playlist_download(&playlist_uri);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.playlist_cancels.lock() {
            map.insert(playlist_uri.clone(), cancel_flag.clone());
        }

        let mgr = self.clone();
        let job_id = playlist_uri;
        let total = track_uris.len() as u32;
        let _ = mgr.events.send(PlayerEvent::PlaylistDownloadProgress {
            playlist_uri: job_id.clone(),
            current_track_uri: track_uris.first().cloned(),
            completed: 0,
            total,
            failed: 0,
            active: total > 0,
        });

        self.rt.spawn(async move {
            let mut done = 0u32;
            let mut failed = 0u32;
            let mut consecutive_failures = 0u32;
            for uri in track_uris {
                if cancel_flag.load(Ordering::Acquire) {
                    tracing::info!("playlist download cancelled for {job_id}");
                    break;
                }
                let _ = mgr.events.send(PlayerEvent::TrackDownloadState {
                    track_uri: uri.clone(),
                    state: "downloading".into(),
                });
                let _ = mgr.events.send(PlayerEvent::PlaylistDownloadProgress {
                    playlist_uri: job_id.clone(),
                    current_track_uri: Some(uri.clone()),
                    completed: done,
                    total,
                    failed,
                    active: true,
                });

                match mgr.download_track(&uri, prefer_opus, budget_bytes).await {
                    Ok(_) => {
                        consecutive_failures = 0;
                        let _ = mgr.events.send(PlayerEvent::TrackDownloadState {
                            track_uri: uri.clone(),
                            state: "downloaded".into(),
                        });
                    }
                    Err(e) => {
                        consecutive_failures += 1;
                        failed += 1;
                        let _ = mgr.events.send(PlayerEvent::TrackDownloadState {
                            track_uri: uri.clone(),
                            state: "failed".into(),
                        });
                        tracing::warn!("playlist download skipped {uri}: {e}");
                        if consecutive_failures >= MAX_PLAYLIST_CONSECUTIVE_FAILURES {
                            tracing::warn!(
                                "stopping playlist download {job_id} after {consecutive_failures} consecutive failures"
                            );
                            break;
                        }
                    }
                }
                done += 1;
                let _ = mgr.events.send(PlayerEvent::PlaylistDownloadProgress {
                    playlist_uri: job_id.clone(),
                    current_track_uri: Some(uri),
                    completed: done,
                    total,
                    failed,
                    active: done < total,
                });
                if done < total {
                    tokio::time::sleep(Duration::from_millis(BATCH_PACING_MS)).await;
                }
            }
            if let Ok(mut map) = mgr.playlist_cancels.lock() {
                map.remove(&job_id);
            }
            let _ = mgr.events.send(PlayerEvent::PlaylistDownloadProgress {
                playlist_uri: job_id,
                current_track_uri: None,
                completed: done,
                total,
                failed,
                active: false,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_flight_guard_deduplicates_and_cleans_up_on_drop() {
        let set = Arc::new(Mutex::new(HashSet::new()));
        let g1 = InFlightGuard::try_acquire(&set, "spotify:track:abc");
        assert!(g1.is_some());
        // Second concurrent acquire for same URI must be deduplicated
        let g2 = InFlightGuard::try_acquire(&set, "spotify:track:abc");
        assert!(g2.is_none());
        // Different URI proceeds independently
        let g3 = InFlightGuard::try_acquire(&set, "spotify:track:xyz");
        assert!(g3.is_some());
        drop(g1);
        // After drop, URI can be acquired again
        let g4 = InFlightGuard::try_acquire(&set, "spotify:track:abc");
        assert!(g4.is_some());
    }

    #[test]
    fn batch_constants_are_polite() {
        const {
            assert!(MAX_PLAYLIST_CONSECUTIVE_FAILURES >= 3 && MAX_PLAYLIST_CONSECUTIVE_FAILURES <= 10);
            assert!(BATCH_PACING_MS >= 100);
        }
    }

    #[test]
    fn in_flight_guard_cleans_up_on_panic() {
        let set = Arc::new(Mutex::new(HashSet::new()));
        let set_clone = set.clone();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = InFlightGuard::try_acquire(&set_clone, "spotify:track:panic").unwrap();
            assert!(set_clone.lock().unwrap().contains("spotify:track:panic"));
            panic!("simulated panic");
        }));
        assert!(res.is_err());
        assert!(!set.lock().unwrap().contains("spotify:track:panic"));
        assert!(InFlightGuard::try_acquire(&set, "spotify:track:panic").is_some());
    }
}
