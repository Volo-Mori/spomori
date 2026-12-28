pub mod rustypipe_client;
pub mod ytdlp_fallback;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use lru::LruCache;

use crate::domain::{MatchCandidate, ResolvedStream, SearchResults};
use crate::error::CoreError;
use crate::ports::AudioResolver;

use rustypipe_client::RustyPipeClient;

struct CircuitBreaker {
    consecutive_failures: u32,
    opened_until: Option<Instant>,
}

impl CircuitBreaker {
    fn new() -> Self {
        Self {
            consecutive_failures: 0,
            opened_until: None,
        }
    }

    fn is_open(&self) -> bool {
        self.opened_until
            .map(|until| Instant::now() < until)
            .unwrap_or(false)
    }

    fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.opened_until = None;
    }

    fn record_failure(&mut self) {
        self.consecutive_failures += 1;
        if self.consecutive_failures >= 3 {
            self.opened_until = Some(Instant::now() + Duration::from_secs(120));
            self.consecutive_failures = 0;
        }
    }
}

pub struct YtmAudioResolver {
    rp: RustyPipeClient,
    url_cache: Mutex<LruCache<String, ResolvedStream>>,
    rp_breaker: Mutex<CircuitBreaker>,
    ytdlp_path: Mutex<Option<String>>,
}

impl YtmAudioResolver {
    pub fn new(storage_dir: PathBuf, ytdlp_path: Option<String>) -> Self {
        Self {
            rp: RustyPipeClient::new(storage_dir),
            url_cache: Mutex::new(LruCache::new(NonZeroUsize::new(256).unwrap())),
            rp_breaker: Mutex::new(CircuitBreaker::new()),
            ytdlp_path: Mutex::new(ytdlp_path),
        }
    }

    pub fn set_ytdlp_path(&self, path: Option<String>) {
        *self.ytdlp_path.lock().unwrap() = path;
    }

    pub fn invalidate_url(&self, video_id: &str) {
        self.url_cache.lock().unwrap().pop(video_id);
    }

    pub async fn search_catalog(&self, query: &str, limit: u32) -> Result<SearchResults, CoreError> {
        self.rp.search_catalog(query, limit).await
    }

    pub async fn fetch_radio_tracks(
        &self,
        video_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::domain::Track>, CoreError> {
        self.rp.fetch_radio_tracks(video_id, limit).await
    }

    pub async fn resolve_fresh(
        &self,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, CoreError> {
        self.invalidate_url(video_id);
        let rp_open = self.rp_breaker.lock().unwrap().is_open();
        if !rp_open {
            match self.rp.resolve_stream(video_id, prefer_opus).await {
                Ok(stream) => {
                    self.rp_breaker.lock().unwrap().record_success();
                    self.url_cache
                        .lock()
                        .unwrap()
                        .put(video_id.to_string(), stream.clone());
                    return Ok(stream);
                }
                Err(e) => {
                    tracing::warn!("rustypipe resolve failed for {video_id}: {e}");
                    self.rp_breaker.lock().unwrap().record_failure();
                }
            }
        }

        // Desktop yt-dlp fallback
        let custom_path = self.ytdlp_path.lock().unwrap().clone();
        let stream =
            ytdlp_fallback::resolve_via_ytdlp(video_id, prefer_opus, custom_path.as_deref())
                .await?;
        self.url_cache
            .lock()
            .unwrap()
            .put(video_id.to_string(), stream.clone());
        Ok(stream)
    }
}

#[async_trait]
impl AudioResolver for YtmAudioResolver {
    async fn search_candidates(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, CoreError> {
        self.rp.search_tracks_candidates(query, limit).await
    }

    async fn resolve_stream(
        &self,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, CoreError> {
        let now = chrono::Utc::now().timestamp_millis();
        {
            let mut cache = self.url_cache.lock().unwrap();
            if let Some(hit) = cache.get(video_id) {
                if hit.expires_at_unix_ms > now + 60_000 {
                    return Ok(hit.clone());
                }
            }
        }
        self.resolve_fresh(video_id, prefer_opus).await
    }
}
