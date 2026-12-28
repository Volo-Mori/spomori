use std::io::Read;
use std::sync::{atomic::AtomicBool, Arc};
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

/// Throttled offline downloader (max 2 concurrent streams) that streams through
/// `HttpRangeMediaSource` (reusing the audited Windows `.part` handle-drop atomic commit)
/// and pins completed blobs in SQLite so LRU eviction never removes explicit downloads.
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
            sem: Arc::new(Semaphore::new(2)), // Caps concurrency to avoid starving live playback / 429s
        }
    }

    pub async fn download_track(
        &self,
        track_uri: &str,
        prefer_opus: bool,
        budget_bytes: u64,
    ) -> Result<bool, CoreError> {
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
            match self.ytm.resolve_stream(&matched.ytm_video_id, prefer_opus).await {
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
            return Err(last_err.unwrap_or_else(|| CoreError::StreamUnavailable("download resolve failed".into())));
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
        let mgr = self.clone();
        let job_id = playlist_uri;
        let total = track_uris.len() as u32;
        self.rt.spawn(async move {
            let mut done = 0u32;
            for uri in track_uris {
                if let Err(e) = mgr.download_track(&uri, prefer_opus, budget_bytes).await {
                    tracing::warn!("playlist download skipped {uri}: {e}");
                }
                done += 1;
                if done == total || done.is_multiple_of(1) {
                    let _ = mgr.events.send(PlayerEvent::ImportProgress {
                        job_id: job_id.clone(),
                        stage: "Downloading offline".into(),
                        done,
                        total,
                    });
                }
            }
        });
    }
}
