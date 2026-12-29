pub mod innertube_fast;
pub mod innertube_search;
pub mod rustypipe_client;
pub mod ytdlp_fallback;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Mutex;

use async_trait::async_trait;
use lru::LruCache;
use serde::{Deserialize, Serialize};

use crate::domain::{MatchCandidate, ResolvedStream, SearchResults};
use crate::error::CoreError;
use crate::ports::AudioResolver;

use innertube_fast::InnerTubeFastResolver;
use rustypipe_client::RustyPipeClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolverStatus {
    pub rustypipe_bypassed: bool,
    pub consecutive_failures: u32,
    pub last_failure: Option<String>,
}

/// Session-scoped circuit breaker for `rustypipe` player extraction.
/// After 2 consecutive failures (cipher / deobfuscation / extraction errors),
/// stays bypassed for the rest of the session and routes straight to `yt-dlp`
/// until the user manually clicks "Retry rustypipe" in Settings.
struct SessionCircuitBreaker {
    consecutive_failures: u32,
    bypassed_for_session: bool,
    last_failure: Option<String>,
}

impl SessionCircuitBreaker {
    fn new() -> Self {
        Self {
            consecutive_failures: 0,
            bypassed_for_session: false,
            last_failure: None,
        }
    }

    fn is_bypassed(&self) -> bool {
        self.bypassed_for_session
    }

    fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.bypassed_for_session = false;
        self.last_failure = None;
    }

    fn record_failure(&mut self, reason: String) {
        self.consecutive_failures += 1;
        self.last_failure = Some(reason);
        if self.consecutive_failures >= 2 {
            self.bypassed_for_session = true;
            tracing::warn!(
                "rustypipe bypassed for session after {} consecutive failures; routing straight to yt-dlp",
                self.consecutive_failures
            );
        }
    }

    fn reset(&mut self) {
        self.consecutive_failures = 0;
        self.bypassed_for_session = false;
        self.last_failure = None;
    }

    fn status(&self) -> ResolverStatus {
        ResolverStatus {
            rustypipe_bypassed: self.bypassed_for_session,
            consecutive_failures: self.consecutive_failures,
            last_failure: self.last_failure.clone(),
        }
    }
}

pub struct YtmAudioResolver {
    fast: InnerTubeFastResolver,
    rp: RustyPipeClient,
    url_cache: Mutex<LruCache<String, ResolvedStream>>,
    rp_breaker: Mutex<SessionCircuitBreaker>,
    ytdlp_path: Mutex<Option<String>>,
}

impl YtmAudioResolver {
    pub fn new(storage_dir: PathBuf, ytdlp_path: Option<String>) -> Self {
        Self {
            fast: InnerTubeFastResolver::new(),
            rp: RustyPipeClient::new(storage_dir),
            url_cache: Mutex::new(LruCache::new(NonZeroUsize::new(512).unwrap_or(NonZeroUsize::MIN))),
            rp_breaker: Mutex::new(SessionCircuitBreaker::new()),
            ytdlp_path: Mutex::new(ytdlp_path),
        }
    }

    pub fn set_ytdlp_path(&self, path: Option<String>) {
        if let Ok(mut g) = self.ytdlp_path.lock() {
            *g = path;
        }
    }

    pub fn resolver_status(&self) -> ResolverStatus {
        self.rp_breaker
            .lock()
            .map(|b| b.status())
            .unwrap_or(ResolverStatus {
                rustypipe_bypassed: false,
                consecutive_failures: 0,
                last_failure: None,
            })
    }

    pub fn reset_rustypipe_breaker(&self) -> ResolverStatus {
        self.fast.reset_cooldowns();
        let mut b = self.rp_breaker.lock().unwrap_or_else(|e| e.into_inner());
        b.reset();
        b.status()
    }

    pub fn invalidate_url(&self, video_id: &str) {
        if let Ok(mut c) = self.url_cache.lock() {
            c.pop(video_id);
        }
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
        self.resolve_fresh_excluding(video_id, prefer_opus, &[]).await
    }

    /// Resolves a fresh stream URL while strictly excluding previously failed backends
    /// (e.g. rotating off `ANDROID_VR` when googlevideo throttles at 1 MiB with HTTP 403).
    pub async fn resolve_fresh_excluding(
        &self,
        video_id: &str,
        prefer_opus: bool,
        excluded_backends: &[String],
    ) -> Result<ResolvedStream, CoreError> {
        self.invalidate_url(video_id);

        // 1. Pure-Rust InnerTube fast-path (~150-350 ms, zero subprocess spawn, Android M3 ready)
        if let Ok(stream) = self
            .fast
            .resolve_direct_excluding(video_id, prefer_opus, excluded_backends)
            .await
        {
            if let Ok(mut c) = self.url_cache.lock() {
                c.put(video_id.to_string(), stream.clone());
            }
            return Ok(stream);
        }

        // 2. RustyPipe extractor fallback (with session circuit breaker)
        let rp_bypassed = self
            .rp_breaker
            .lock()
            .map(|b| b.is_bypassed())
            .unwrap_or(false);
        if !rp_bypassed {
            match self.rp.resolve_stream(video_id, prefer_opus).await {
                Ok(stream) => {
                    if let Ok(mut b) = self.rp_breaker.lock() {
                        b.record_success();
                    }
                    if let Ok(mut c) = self.url_cache.lock() {
                        c.put(video_id.to_string(), stream.clone());
                    }
                    return Ok(stream);
                }
                Err(e) => {
                    let msg = e.to_string();
                    tracing::warn!("rustypipe resolve failed for {video_id}: {msg}");
                    if let Ok(mut b) = self.rp_breaker.lock() {
                        b.record_failure(msg);
                    }
                }
            }
        }

        // 3. Desktop yt-dlp fallback (gated off on Android/iOS so mobile runs 100% pure Rust)
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let custom_path = self.ytdlp_path.lock().ok().and_then(|g| g.clone());
            let stream =
                ytdlp_fallback::resolve_via_ytdlp(video_id, prefer_opus, custom_path.as_deref())
                    .await?;
            if let Ok(mut c) = self.url_cache.lock() {
                c.put(video_id.to_string(), stream.clone());
            }
            Ok(stream)
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            Err(CoreError::StreamUnavailable(
                "all pure-Rust stream resolvers failed on mobile".into(),
            ))
        }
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
        if let Ok(mut cache) = self.url_cache.lock()
            && let Some(hit) = cache.get(video_id) {
                // 5-minute safety margin before YouTube expire= timestamp
                if hit.expires_at_unix_ms > now + 300_000 {
                    return Ok(hit.clone());
                }
            }
        self.resolve_fresh(video_id, prefer_opus).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_breaker_trips_after_two_failures_and_resets_manually() {
        let mut b = SessionCircuitBreaker::new();
        assert!(!b.is_bypassed());
        b.record_failure("deobfuscation cipher error 1".into());
        assert!(!b.is_bypassed());
        assert_eq!(b.status().consecutive_failures, 1);

        b.record_failure("deobfuscation cipher error 2".into());
        assert!(b.is_bypassed());
        assert_eq!(b.status().consecutive_failures, 2);
        assert!(b.status().last_failure.is_some());

        // Stays bypassed until manual reset
        assert!(b.is_bypassed());
        b.reset();
        assert!(!b.is_bypassed());
        assert_eq!(b.status().consecutive_failures, 0);
        assert!(b.status().last_failure.is_none());
    }

    #[test]
    fn session_breaker_record_success_clears_failure_and_bypass() {
        let mut b = SessionCircuitBreaker::new();
        b.record_failure("err1".into());
        assert_eq!(b.status().consecutive_failures, 1);
        b.record_success();
        assert_eq!(b.status().consecutive_failures, 0);
        assert!(!b.is_bypassed());
        assert!(b.status().last_failure.is_none());

        b.record_failure("err2".into());
        b.record_failure("err3".into());
        assert!(b.is_bypassed());
        b.record_success();
        assert!(!b.is_bypassed());
        assert_eq!(b.status().consecutive_failures, 0);
    }

    #[test]
    fn url_cache_invalidation_removes_entry() {
        let dir = tempfile::tempdir().unwrap();
        let resolver = YtmAudioResolver::new(dir.path().to_path_buf(), None);
        let stream = ResolvedStream {
            video_id: "vid123".into(),
            url: "https://example.invalid/audio".into(),
            mime_type: "audio/webm".into(),
            content_length: Some(1234),
            bitrate_kbps: 128,
            itag: Some(251),
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "VISIONOS",
        };
        resolver
            .url_cache
            .lock()
            .unwrap()
            .put("vid123".into(), stream);
        assert!(resolver.url_cache.lock().unwrap().peek("vid123").is_some());
        resolver.invalidate_url("vid123");
        assert!(resolver.url_cache.lock().unwrap().peek("vid123").is_none());
    }
}
