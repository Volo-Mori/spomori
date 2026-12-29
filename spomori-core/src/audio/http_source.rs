use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use reqwest::header::RANGE;
use reqwest::Client;
use symphonia_core::io::MediaSource;
use tokio::runtime::Handle;

use crate::cache::UnifiedCacheManager;
use crate::domain::ResolvedStream;
use crate::ytm::YtmAudioResolver;

const CHUNK_SIZE: u64 = 64 * 1024; // 64 KiB instant-start sparse chunk unit
const STEADY_CHUNKS: usize = 4; // Fetch 256 KiB batches after chunk 0 (4x fewer CDN calls)
const RETRY_BACKOFF_MS: [u64; 3] = [250, 600, 1200];
pub const PREWARM_BYTES: u64 = 256 * 1024; // First 256 KiB pre-fetched for next queued track

/// Replaces or appends YouTube's native `&range=start-end` query parameter on `googlevideo.com` URLs.
pub(crate) fn append_range_query(url: &str, start: u64, end: u64) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, q),
        None => return format!("{url}?range={start}-{end}"),
    };
    let mut kept: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty() && !kv.starts_with("range="))
        .collect();
    let r = format!("range={start}-{end}");
    kept.push(&r);
    format!("{base}?{}", kept.join("&"))
}

/// Formats an explicitly bounded HTTP Range header (never open-ended `bytes=0-`).
pub(crate) fn bounded_range_header(start: u64, batch_bytes: u64, total_len: u64) -> String {
    let end = if total_len > 0 {
        (start + batch_bytes - 1).min(total_len.saturating_sub(1))
    } else {
        start + batch_bytes - 1
    };
    format!("bytes={start}-{end}")
}

fn is_googlevideo_url(url: &str) -> bool {
    url.contains("googlevideo.com")
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PrewarmMeta {
    pub video_id: String,
    pub itag: Option<u32>,
    pub content_length: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub bytes_len: u64,
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let total_str = header_val.split('/').nth(1)?.trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok().filter(|&n| n > 0)
}

fn prewarm_meta_matches(meta: &PrewarmMeta, initial: &ResolvedStream, actual_len: u64) -> bool {
    if meta.video_id != initial.video_id {
        return false;
    }
    if meta.itag != initial.itag {
        return false;
    }
    if meta.bytes_len != actual_len || actual_len == 0 || actual_len > PREWARM_BYTES {
        return false;
    }
    if let Some(expected_len) = initial.content_length.filter(|&n| n > 0)
        && meta.content_length != expected_len {
            return false;
        }
    true
}

/// Validates and atomically consumes a `.prewarm` + `.prewarm.meta` sidecar pair.
/// Always deletes both sidecars so stale/mismatched data can never linger or splice.
pub fn try_consume_prewarm(
    final_path: &std::path::Path,
    ext: &str,
    initial: &ResolvedStream,
) -> Option<Vec<u8>> {
    let prewarm_path = final_path.with_extension(format!("{ext}.prewarm"));
    let meta_path = final_path.with_extension(format!("{ext}.prewarm.meta"));
    let exists = prewarm_path.exists() || meta_path.exists();
    if !exists {
        return None;
    }

    let meta_raw = std::fs::read(&meta_path).ok();
    let pw_bytes = std::fs::read(&prewarm_path).ok();
    let _ = std::fs::remove_file(&prewarm_path);
    let _ = std::fs::remove_file(&meta_path);

    let (meta_raw, pw_bytes) = (meta_raw?, pw_bytes?);
    let meta: PrewarmMeta = serde_json::from_slice(&meta_raw).ok()?;
    if !prewarm_meta_matches(&meta, initial, pw_bytes.len() as u64) {
        tracing::debug!(
            "discarded mismatched .prewarm for video_id={} (sidecar={})",
            initial.video_id,
            meta.video_id
        );
        return None;
    }
    Some(pw_bytes)
}

struct SharedRangeState {
    file: Option<File>,
    chunks_done: Vec<bool>,
    stream_url: String,
    source_backend: String,
    excluded_backends: Vec<String>,
    content_length: u64,
    mime_type: String,
    promoted: bool,
    full_response_eof: bool,
}

/// Seekable HTTP Range-streaming MediaSource backed by a per-session unique sparse `.part` file.
/// - Drops the open file handle before `rename` (prevents Windows ERROR_SHARING_VIOLATION).
/// - Validates format & length parity on mid-stream 403/410 URL refresh.
/// - Handles HTTP 200 (only on chunk 0), 206 Partial Content, and 416 Range Not Satisfiable (EOF).
/// - Cleans up unpromoted `.part` files on Drop.
pub struct HttpRangeMediaSource {
    track_uri: String,
    video_id: String,
    prefer_opus: bool,
    budget_bytes: u64,
    pin_on_complete: bool,
    part_path: PathBuf,
    final_rel: String,
    final_path: PathBuf,
    cache: UnifiedCacheManager,
    resolver: Arc<YtmAudioResolver>,
    http: Client,
    rt: Handle,
    state: Arc<Mutex<SharedRangeState>>,
    cursor: u64,
    buffered_bytes: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    http_abort: Option<Arc<AtomicBool>>,
    seek_epoch: Arc<AtomicU64>,
    last_ahead_start: Option<usize>,
    used_prewarm: bool,
}

impl Drop for HttpRangeMediaSource {
    fn drop(&mut self) {
        let promoted = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.file.take(); // Ensure OS handle is closed before unlinking
            st.promoted
        };
        if !promoted {
            let _ = std::fs::remove_file(&self.part_path);
        }
    }
}

/// Pre-fetches the first 256 KiB of `initial.url` into a fingerprinted `.prewarm` + `.prewarm.meta`
/// sidecar pair. Requires strict HTTP 206 Partial Content and valid Content-Range total length.
pub async fn prewarm_first_bytes(
    track_uri: &str,
    initial: &ResolvedStream,
    cache: &UnifiedCacheManager,
    http: &Client,
) -> bool {
    if cache.lookup_audio_file(track_uri).ok().flatten().is_some() {
        return true;
    }
    let ext = if initial.mime_type.contains("webm") || initial.mime_type.contains("opus") {
        "webm"
    } else {
        "m4a"
    };
    let (_rel, final_path) = cache.audio_blob_path(track_uri, ext);
    let prewarm_path = final_path.with_extension(format!("{ext}.prewarm"));
    let meta_path = final_path.with_extension(format!("{ext}.prewarm.meta"));
    if prewarm_path.exists() && meta_path.exists() {
        if let Ok(raw) = std::fs::read(&meta_path)
            && let Ok(meta) = serde_json::from_slice::<PrewarmMeta>(&raw)
                && meta.video_id == initial.video_id && meta.itag == initial.itag {
                    return true;
                }
        let _ = std::fs::remove_file(&prewarm_path);
        let _ = std::fs::remove_file(&meta_path);
    }
    if let Some(parent) = prewarm_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let end = initial
        .content_length
        .map(|l| (PREWARM_BYTES - 1).min(l.saturating_sub(1)))
        .unwrap_or(PREWARM_BYTES - 1);
    let mut pw_req = http
        .get(&initial.url)
        .timeout(Duration::from_secs(6))
        .header(RANGE, format!("bytes=0-{end}"));
    if is_googlevideo_url(&initial.url) {
        pw_req = pw_req.header(
            reqwest::header::USER_AGENT,
            crate::ytm::innertube_fast::user_agent_for_backend(initial.source_backend),
        );
    }
    let resp = match pw_req.send().await
    {
        Ok(r) if r.status().as_u16() == 206 => r,
        _ => return false,
    };
    let total_len = match resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total)
    {
        Some(tot) => tot,
        None => return false,
    };
    if let Some(expected) = initial.content_length.filter(|&n| n > 0)
        && total_len != expected {
            return false;
        }
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let last_modified = resp
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let Ok(bytes) = resp.bytes().await else {
        return false;
    };
    if bytes.is_empty() || bytes.len() as u64 > PREWARM_BYTES {
        return false;
    }
    let meta = PrewarmMeta {
        video_id: initial.video_id.clone(),
        itag: initial.itag,
        content_length: total_len,
        etag,
        last_modified,
        bytes_len: bytes.len() as u64,
    };
    let Ok(meta_json) = serde_json::to_vec(&meta) else {
        return false;
    };
    let nonce = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let tmp_data = final_path.with_extension(format!("{ext}.{nonce}.pwtmp"));
    let tmp_meta = final_path.with_extension(format!("{ext}.{nonce}.pwmtmp"));
    if std::fs::write(&tmp_data, &bytes).is_ok() && std::fs::write(&tmp_meta, &meta_json).is_ok() {
        let ok_data = std::fs::rename(&tmp_data, &prewarm_path).is_ok();
        let ok_meta = std::fs::rename(&tmp_meta, &meta_path).is_ok();
        if ok_data && ok_meta {
            return true;
        }
        let _ = std::fs::remove_file(&prewarm_path);
        let _ = std::fs::remove_file(&meta_path);
    }
    let _ = std::fs::remove_file(&tmp_data);
    let _ = std::fs::remove_file(&tmp_meta);
    false
}

impl HttpRangeMediaSource {
    #[allow(clippy::too_many_arguments)]
    pub fn open_remote(
        track_uri: String,
        initial: ResolvedStream,
        prefer_opus: bool,
        budget_bytes: u64,
        pin_on_complete: bool,
        cache: UnifiedCacheManager,
        resolver: Arc<YtmAudioResolver>,
        http: Client,
        rt: Handle,
        cancel: Arc<AtomicBool>,
    ) -> Result<(Self, Arc<AtomicU64>), std::io::Error> {
        Self::open_remote_with_opts(
            track_uri,
            initial,
            prefer_opus,
            budget_bytes,
            pin_on_complete,
            cache,
            resolver,
            http,
            rt,
            cancel,
            false,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_remote_with_opts(
        track_uri: String,
        initial: ResolvedStream,
        prefer_opus: bool,
        budget_bytes: u64,
        pin_on_complete: bool,
        cache: UnifiedCacheManager,
        resolver: Arc<YtmAudioResolver>,
        http: Client,
        rt: Handle,
        cancel: Arc<AtomicBool>,
        skip_initial_read_ahead: bool,
        http_abort: Option<Arc<AtomicBool>>,
    ) -> Result<(Self, Arc<AtomicU64>), std::io::Error> {
        let ext = if initial.mime_type.contains("webm") || initial.mime_type.contains("opus") {
            "webm"
        } else {
            "m4a"
        };
        let (final_rel, final_path) = cache.audio_blob_path(&track_uri, ext);
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Unique per-session temp path so Repeat-One or rapid skip never truncates another reader
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let part_path = final_path.with_extension(format!("{ext}.{}.part", &nonce[..12]));

        let content_length = initial.content_length.unwrap_or(0);
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&part_path)?;

        let num_chunks = if content_length > 0 {
            content_length.div_ceil(CHUNK_SIZE) as usize
        } else {
            0
        };

        let mut chunks_done = vec![false; num_chunks];
        let mut initial_buffered = 0u64;
        let mut used_prewarm = false;
        if let Some(pw_bytes) = try_consume_prewarm(&final_path, ext, &initial) {
            let mut f_ref = &file;
            if f_ref.seek(SeekFrom::Start(0)).is_ok() && f_ref.write_all(&pw_bytes).is_ok() {
                let _ = f_ref.flush();
                initial_buffered = pw_bytes.len() as u64;
                used_prewarm = initial_buffered > 0;
                let full_chunks = (pw_bytes.len() as u64 / CHUNK_SIZE) as usize;
                for ci in 0..full_chunks {
                    if ci < chunks_done.len() {
                        chunks_done[ci] = true;
                    }
                }
            }
        }

        let buffered_bytes = Arc::new(AtomicU64::new(initial_buffered));
        let state = Arc::new(Mutex::new(SharedRangeState {
            file: Some(file),
            chunks_done,
            stream_url: initial.url,
            source_backend: initial.source_backend.to_string(),
            excluded_backends: Vec::new(),
            content_length,
            mime_type: initial.mime_type,
            promoted: false,
            full_response_eof: false,
        }));

        let src = Self {
            track_uri,
            video_id: initial.video_id,
            prefer_opus,
            budget_bytes,
            pin_on_complete,
            part_path,
            final_rel,
            final_path,
            cache,
            resolver,
            http,
            rt,
            state,
            cursor: 0,
            buffered_bytes: buffered_bytes.clone(),
            cancel,
            http_abort,
            seek_epoch: Arc::new(AtomicU64::new(0)),
            last_ahead_start: None,
            used_prewarm,
        };

        // Pre-fetch chunk 0 immediately (zero HEAD round-trip — uses initial.content_length directly)
        // so Symphonia probe() succeeds with zero stall.
        let _ = src.ensure_chunk(0)?;
        // Pipeline chunks 1 & 2 asynchronously when starting from offset 0 so Symphonia never stalls on RTT.
        // Skip when opening directly for a non-zero seek so initial chunks never compete with the target seek range.
        if !skip_initial_read_ahead {
            src.spawn_read_ahead(1, 2);
        }
        Ok((src, buffered_bytes))
    }

    pub fn used_prewarm(&self) -> bool {
        self.used_prewarm
    }

    /// Fires a lightweight non-blocking background range GET for `count` chunks starting at
    /// `start_chunk`. Never holds `std::sync::Mutex` across `.await` and exits cleanly on cancel
    /// or after `Drop` closes `st.file`.
    fn spawn_read_ahead(&self, start_chunk: usize, count: usize) {
        if count == 0 || self.cancel.load(Ordering::Acquire) {
            return;
        }
        let (url, backend, total_len, should_skip) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.promoted || st.full_response_eof || st.file.is_none() {
                return;
            }
            let total = st.content_length;
            let start = start_chunk as u64 * CHUNK_SIZE;
            if total > 0 && start >= total {
                return;
            }
            let all_done = (start_chunk..start_chunk + count).all(|ci| {
                if total > 0 && (ci as u64 * CHUNK_SIZE) >= total {
                    true
                } else {
                    ci < st.chunks_done.len() && st.chunks_done[ci]
                }
            });
            (
                st.stream_url.clone(),
                st.source_backend.clone(),
                total,
                all_done,
            )
        };
        if should_skip {
            return;
        }

        let start = start_chunk as u64 * CHUNK_SIZE;
        let batch_bytes = CHUNK_SIZE * count as u64;
        let end = if total_len > 0 {
            (start + batch_bytes - 1).min(total_len.saturating_sub(1))
        } else {
            start + batch_bytes - 1
        };
        let expected_len = if total_len > 0 {
            end.saturating_sub(start) + 1
        } else {
            0
        };
        let range_hdr = bounded_range_header(start, batch_bytes, total_len);
        let media_ua = crate::ytm::innertube_fast::user_agent_for_backend(&backend);
        let my_epoch = self.seek_epoch.load(Ordering::Acquire);
        let seek_epoch = self.seek_epoch.clone();
        let http = self.http.clone();
        let state = self.state.clone();
        let buffered_bytes = self.buffered_bytes.clone();
        let cancel = self.cancel.clone();
        let part_path = self.part_path.clone();
        let final_path = self.final_path.clone();
        let final_rel = self.final_rel.clone();
        let track_uri = self.track_uri.clone();
        let cache = self.cache.clone();
        let budget_bytes = self.budget_bytes;
        let pin_on_complete = self.pin_on_complete;

        self.rt.spawn(async move {
            if cancel.load(Ordering::Acquire) || seek_epoch.load(Ordering::Acquire) != my_epoch {
                return;
            }
            let cancel_poll = cancel.clone();
            let epoch_poll = seek_epoch.clone();
            let fetched = tokio::select! {
                r = async move {
                    let mut req = http.get(&url).timeout(Duration::from_secs(8));
                    if is_googlevideo_url(&url) {
                        req = req.header(reqwest::header::USER_AGENT, media_ua);
                    }
                    req = req.header(RANGE, range_hdr);
                    let resp = req.send().await.ok()?;
                    if resp.status().as_u16() != 206 {
                        return None;
                    }
                    resp.bytes().await.ok()
                } => r,
                _ = async move {
                    while !cancel_poll.load(Ordering::Acquire)
                        && epoch_poll.load(Ordering::Acquire) == my_epoch
                    {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                } => None,
            };
            let Some(bytes) = fetched else {
                return;
            };
            if bytes.is_empty()
                || cancel.load(Ordering::Acquire)
                || seek_epoch.load(Ordering::Acquire) != my_epoch
            {
                return;
            }
            if expected_len > 0 && (bytes.len() as u64) < expected_len {
                return;
            }

            let written_len = bytes.len() as u64;
            let promote_info = {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                if cancel.load(Ordering::Acquire)
                    || seek_epoch.load(Ordering::Acquire) != my_epoch
                    || st.promoted
                    || st.full_response_eof
                    || st.file.is_none()
                {
                    return;
                }
                let chunks_covered = written_len.div_ceil(CHUNK_SIZE) as usize;
                let last_idx = start_chunk + chunks_covered.saturating_sub(1);
                if last_idx >= st.chunks_done.len() {
                    st.chunks_done.resize(last_idx + 1, false);
                }
                let Some(f) = st.file.as_mut() else {
                    return;
                };
                if f.seek(SeekFrom::Start(start)).is_err() || f.write_all(&bytes).is_err() {
                    return;
                }
                let _ = f.flush();
                let full_chunks = (written_len / CHUNK_SIZE) as usize;
                for slot in &mut st.chunks_done[start_chunk..(start_chunk + full_chunks)] {
                    *slot = true;
                }
                if st.content_length > 0 && start + written_len >= st.content_length {
                    let tail = ((st.content_length - 1) / CHUNK_SIZE) as usize;
                    if tail < st.chunks_done.len() {
                        st.chunks_done[tail] = true;
                    }
                }
                buffered_bytes.fetch_add(written_len, Ordering::Relaxed);
                if !st.promoted && st.content_length > 0 && st.chunks_done.iter().all(|&d| d) {
                    st.file.take();
                    let total = st.content_length;
                    let mime = st.mime_type.clone();
                    if promote_file(&part_path, &final_path) {
                        st.promoted = true;
                        Some((total, mime))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some((total, mime)) = promote_info {
                let _ = cache.register_audio_file(
                    &track_uri,
                    &final_rel,
                    &mime,
                    total,
                    pin_on_complete,
                    budget_bytes,
                );
            }
        });
    }

    fn ensure_open_file<'a>(&self, st: &'a mut SharedRangeState) -> Result<&'a mut File, std::io::Error> {
        if st.file.is_none() {
            let target = if st.promoted { &self.final_path } else { &self.part_path };
            let f = if st.promoted {
                File::open(target)?
            } else {
                OpenOptions::new().read(true).write(true).open(target)?
            };
            st.file = Some(f);
        }
        st
            .file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("range file handle missing"))
    }

    /// Returns `Ok(true)` if chunk is available, `Ok(false)` on clean EOF (HTTP 416 / past end).
    fn ensure_chunk(&self, chunk_idx: usize) -> Result<bool, std::io::Error> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }

        let (already_done, url, cur_backend, mut excluded_backends, total_len, expected_mime, promoted, full_eof) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let done = st.promoted || (chunk_idx < st.chunks_done.len() && st.chunks_done[chunk_idx]);
            (
                done,
                st.stream_url.clone(),
                st.source_backend.clone(),
                st.excluded_backends.clone(),
                st.content_length,
                st.mime_type.clone(),
                st.promoted,
                st.full_response_eof,
            )
        };
        if already_done {
            return Ok(true);
        }
        if promoted || full_eof {
            return Ok(false);
        }

        let start = chunk_idx as u64 * CHUNK_SIZE;
        if total_len > 0 && start >= total_len {
            return Ok(false);
        }
        // Keep chunk 0 at 64 KiB for instant start; batch 256 KiB afterwards to avoid CDN throttling.
        let batch_chunks = if chunk_idx == 0 { 1 } else { STEADY_CHUNKS };
        let batch_bytes = CHUNK_SIZE * batch_chunks as u64;
        let end = if total_len > 0 {
            (start + batch_bytes - 1).min(total_len.saturating_sub(1))
        } else {
            start + batch_bytes - 1
        };

        let mut current_url = url;
        let mut current_backend = cur_backend;
        let mut used_query_range = false;
        let mut transient_retries = 0usize;

        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            if self.http_abort.as_ref().is_some_and(|f| f.load(Ordering::Acquire)) {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "seek_interrupt"));
            }
            let http = self.http.clone();
            let req_url = if used_query_range {
                append_range_query(&current_url, start, end)
            } else {
                current_url.clone()
            };
            let use_header_range = !used_query_range;
            let range_hdr = bounded_range_header(start, batch_bytes, total_len);
            let media_ua = crate::ytm::innertube_fast::user_agent_for_backend(&current_backend);
            let cancel_poll = self.cancel.clone();
            let abort_poll = self.http_abort.clone();

            let fetch_res = self.rt.block_on(async move {
                let fut = async move {
                    let mut req = http
                        .get(&req_url)
                        .timeout(Duration::from_secs(10));
                    if is_googlevideo_url(&req_url) {
                        req = req.header(reqwest::header::USER_AGENT, media_ua);
                    }
                    if use_header_range {
                        req = req.header(RANGE, range_hdr);
                    }
                    let resp = req.send().await?;
                    let status = resp.status();
                    let content_range = resp
                        .headers()
                        .get(reqwest::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let code = status.as_u16();
                    if code == 400 || code == 403 || code == 410 || code == 416 || (!status.is_success() && code != 206) {
                        return Ok::<_, reqwest::Error>((code, content_range, None));
                    }
                    let data = resp.bytes().await?;
                    Ok((code, content_range, Some(data)))
                };
                tokio::select! {
                    r = fut => Some(r),
                    _ = async move {
                        while !cancel_poll.load(Ordering::Acquire)
                            && !abort_poll.as_ref().is_some_and(|f| f.load(Ordering::Acquire))
                        {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    } => None,
                }
            });

            let Some(fetch_res) = fetch_res else {
                let reason = if self.cancel.load(Ordering::Acquire) {
                    "cancelled"
                } else {
                    "seek_interrupt"
                };
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, reason));
            };

            match fetch_res {
                Ok((416, _, None)) => {
                    return Ok(false);
                }
                Ok((200, _, Some(bytes))) if use_header_range && chunk_idx == 0 => {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let len = bytes.len() as u64;
                    st.content_length = len;
                    st.full_response_eof = true;
                    let f = self.ensure_open_file(&mut st)?;
                    f.seek(SeekFrom::Start(0))?;
                    f.write_all(&bytes)?;
                    f.flush()?;
                    self.buffered_bytes.fetch_add(len, Ordering::Relaxed);
                    st.chunks_done = vec![true];
                    st.file.take();
                    let mime = st.mime_type.clone();
                    if promote_file(&self.part_path, &self.final_path) {
                        st.promoted = true;
                        drop(st);
                        let _ = self.cache.register_audio_file(
                            &self.track_uri,
                            &self.final_rel,
                            &mime,
                            len,
                            self.pin_on_complete,
                            self.budget_bytes,
                        );
                    }
                    return Ok(len > 0);
                }
                Ok((200 | 206, content_range, Some(bytes))) => {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    // Re-check after releasing the lock during the HTTP fetch: pipelined
                    // read-ahead may have already written this range and promoted part -> final
                    // (leaving st.file either None or opened read-only).
                    if st.promoted || st.full_response_eof {
                        return Ok(true);
                    }
                    if st.content_length == 0
                        && let Some(cr) = content_range
                            && let Some(tot) = parse_content_range_total(&cr) {
                                st.content_length = tot;
                                let nc = tot.div_ceil(CHUNK_SIZE) as usize;
                                st.chunks_done.resize(nc, false);
                            }
                    let expected_len = if st.content_length > 0 {
                        (st.content_length.saturating_sub(start)).min(end - start + 1)
                    } else {
                        bytes.len() as u64
                    };
                    if (bytes.len() as u64) < expected_len && !bytes.is_empty() && st.content_length > 0 {
                        // Transient truncated CDN response — retry before failing, never return false EOF
                        drop(st);
                        if transient_retries < RETRY_BACKOFF_MS.len() {
                            let delay = RETRY_BACKOFF_MS[transient_retries];
                            transient_retries += 1;
                            self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(delay)).await });
                            continue;
                        }
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::ConnectionReset,
                            format!("short range read: got {} expected {}", bytes.len(), expected_len),
                        ));
                    }
                    if bytes.is_empty() {
                        drop(st);
                        if transient_retries < RETRY_BACKOFF_MS.len() {
                            let delay = RETRY_BACKOFF_MS[transient_retries];
                            transient_retries += 1;
                            self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(delay)).await });
                            continue;
                        }
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::ConnectionReset,
                            "empty range body before content_length",
                        ));
                    }

                    let written_len = bytes.len() as u64;
                    let chunks_covered = written_len.div_ceil(CHUNK_SIZE) as usize;
                    let last_idx = chunk_idx + chunks_covered.saturating_sub(1);
                    if last_idx >= st.chunks_done.len() {
                        st.chunks_done.resize(last_idx + 1, false);
                    }
                    let f = self.ensure_open_file(&mut st)?;
                    f.seek(SeekFrom::Start(start))?;
                    f.write_all(&bytes)?;
                    let _ = f.flush();
                    // Only mark chunks fully written (or the final partial chunk at EOF)
                    let full_chunks = (written_len / CHUNK_SIZE) as usize;
                    for slot in &mut st.chunks_done[chunk_idx..(chunk_idx + full_chunks)] {
                        *slot = true;
                    }
                    if st.content_length > 0 && start + written_len >= st.content_length {
                        let tail = ((st.content_length - 1) / CHUNK_SIZE) as usize;
                        if tail < st.chunks_done.len() {
                            st.chunks_done[tail] = true;
                        }
                    }
                    self.buffered_bytes.fetch_add(written_len, Ordering::Relaxed);

                    if !st.promoted && st.content_length > 0 && st.chunks_done.iter().all(|&d| d) {
                        st.file.take();
                        let total = st.content_length;
                        let mime = st.mime_type.clone();
                        if promote_file(&self.part_path, &self.final_path) {
                            st.promoted = true;
                            drop(st);
                            let _ = self.cache.register_audio_file(
                                &self.track_uri,
                                &self.final_rel,
                                &mime,
                                total,
                                self.pin_on_complete,
                                self.budget_bytes,
                            );
                        }
                    }
                    return Ok(true);
                }
                Ok((400 | 403, _, None)) if !used_query_range && is_googlevideo_url(&current_url) => {
                    used_query_range = true;
                    tracing::debug!("Range header rejected on googlevideo for {}, retrying with &range= query param", self.video_id);
                    continue;
                }
                Ok((400 | 403 | 410, _, None)) if excluded_backends.len() < 6 => {
                    if !excluded_backends.contains(&current_backend) {
                        excluded_backends.push(current_backend.clone());
                    }
                    {
                        self.state.lock().unwrap_or_else(|e| e.into_inner()).excluded_backends = excluded_backends.clone();
                    }
                    used_query_range = false;
                    transient_retries = 0;
                    tracing::info!(
                        "HTTP 403/410 at offset {start} for {} (backend={current_backend}), rotating InnerTube client (excluded={:?})",
                        self.video_id,
                        excluded_backends
                    );
                    let fresh = self.rt.block_on(self.resolver.resolve_fresh_excluding(
                        &self.video_id,
                        self.prefer_opus,
                        &excluded_backends,
                    ));
                    match fresh {
                        Ok(s) => {
                            let cand_backend = s.source_backend.to_string();
                            let mime_ok = s.mime_type == expected_mime
                                || (s.mime_type.contains("webm") && expected_mime.contains("webm"))
                                || (s.mime_type.contains("mp4") && expected_mime.contains("mp4"));
                            let len_ok = total_len == 0
                                || s.content_length.map(|l| l == total_len).unwrap_or(true);
                            if !mime_ok || !len_ok {
                                tracing::info!(
                                    "skipping mismatched rotation candidate {cand_backend} for {} (mime={} vs {expected_mime}, len={:?} vs {total_len})",
                                    self.video_id,
                                    s.mime_type,
                                    s.content_length
                                );
                                if !excluded_backends.contains(&cand_backend) {
                                    excluded_backends.push(cand_backend.clone());
                                }
                                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                                st.excluded_backends = excluded_backends.clone();
                                continue;
                            }
                            tracing::info!(
                                "rotated {} stream: {current_backend} -> {cand_backend} at offset {start}",
                                self.video_id
                            );
                            current_url = s.url.clone();
                            current_backend = cand_backend.clone();
                            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                            st.stream_url = s.url;
                            st.source_backend = cand_backend;
                            st.excluded_backends = excluded_backends.clone();
                            continue;
                        }
                        Err(e) => {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::PermissionDenied,
                                e.to_string(),
                            ));
                        }
                    }
                }
                Ok((status, _, _)) if (status == 429 || status >= 500) && transient_retries < RETRY_BACKOFF_MS.len() => {
                    let delay = RETRY_BACKOFF_MS[transient_retries];
                    transient_retries += 1;
                    self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(delay)).await });
                    continue;
                }
                Ok((status, _, _)) => {
                    tracing::warn!(
                        "HTTP range error {status} for {} (range={start}-{end}, total={total_len}, query_mode={used_query_range})",
                        self.video_id
                    );
                    return Err(std::io::Error::other(format!("HTTP range error {status} ({start}-{end})")));
                }
                Err(e) => {
                    if transient_retries < RETRY_BACKOFF_MS.len() {
                        let delay = RETRY_BACKOFF_MS[transient_retries];
                        transient_retries += 1;
                        self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(delay)).await });
                        continue;
                    }
                    if excluded_backends.len() < 6 {
                        if !excluded_backends.contains(&current_backend) {
                            excluded_backends.push(current_backend.clone());
                        }
                        used_query_range = false;
                        transient_retries = 0;
                        if let Ok(s) = self.rt.block_on(self.resolver.resolve_fresh_excluding(
                            &self.video_id,
                            self.prefer_opus,
                            &excluded_backends,
                        )) {
                            let len_ok = total_len == 0
                                || s.content_length.map(|l| l == total_len).unwrap_or(true);
                            if len_ok {
                                current_url = s.url.clone();
                                current_backend = s.source_backend.to_string();
                                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                                st.stream_url = s.url;
                                st.source_backend = current_backend.clone();
                                st.excluded_backends = excluded_backends.clone();
                                continue;
                            }
                        }
                    }
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, e));
                }
            }
        }
    }
}

/// Promotes `.part` -> final cache path safely on Windows (handles existing destination).
fn promote_file(part: &PathBuf, final_path: &PathBuf) -> bool {
    if final_path.exists() {
        // Another concurrent load already promoted this content-addressed blob cleanly
        let _ = std::fs::remove_file(part);
        return true;
    }
    std::fs::rename(part, final_path).is_ok()
}

impl Read for HttpRangeMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let total = self.state.lock().unwrap_or_else(|e| e.into_inner()).content_length;
        if total > 0 && self.cursor >= total {
            return Ok(0);
        }
        let chunk_idx = (self.cursor / CHUNK_SIZE) as usize;
        if !self.ensure_chunk(chunk_idx)? {
            return Ok(0);
        }

        // Continuously keep the next steady batch pipelined ahead of Symphonia's read cursor
        // so chunk boundaries (incl. ~1 MiB / ~60s) and post-seek jumps never stall on HTTP RTT.
        let base_ahead = (chunk_idx / STEADY_CHUNKS + 1) * STEADY_CHUNKS;
        if chunk_idx.is_multiple_of(STEADY_CHUNKS) || self.last_ahead_start.is_none() {
            let candidate_opt = {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if st.promoted || st.full_response_eof {
                    None
                } else {
                    let cand = if base_ahead < st.chunks_done.len() && st.chunks_done[base_ahead] {
                        base_ahead + STEADY_CHUNKS
                    } else {
                        base_ahead
                    };
                    let in_bounds = total == 0 || (cand as u64 * CHUNK_SIZE) < total;
                    let not_done = cand >= st.chunks_done.len() || !st.chunks_done[cand];
                    if in_bounds && not_done {
                        Some(cand)
                    } else {
                        None
                    }
                }
            };
            if let Some(cand) = candidate_opt
                && self.last_ahead_start != Some(cand)
            {
                self.last_ahead_start = Some(cand);
                self.spawn_read_ahead(cand, STEADY_CHUNKS);
            }
        }

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let total_now = st.content_length;
        if total_now > 0 && self.cursor >= total_now {
            return Ok(0);
        }
        let chunk_end =
            ((chunk_idx as u64 + 1) * CHUNK_SIZE).min(if total_now > 0 { total_now } else { u64::MAX });
        let avail = chunk_end.saturating_sub(self.cursor) as usize;
        let to_read = buf.len().min(avail);
        if to_read == 0 {
            return Ok(0);
        }

        // Inline open-if-closed so post-promotion reads seamlessly hit final_path
        if st.file.is_none() {
            let target = if st.promoted { &self.final_path } else { &self.part_path };
            st.file = Some(if st.promoted {
                File::open(target)?
            } else {
                OpenOptions::new().read(true).write(true).open(target)?
            });
        }
        let f = st
            .file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("range file handle missing"))?;
        f.seek(SeekFrom::Start(self.cursor))?;
        let n = f.read(&mut buf[..to_read])?;
        if n == 0 && total_now > 0 && self.cursor < total_now {
            // Never return a premature Ok(0) EOF to Symphonia before reaching content_length.
            if chunk_idx < st.chunks_done.len() {
                st.chunks_done[chunk_idx] = false;
            }
            drop(st);
            if !self.ensure_chunk(chunk_idx)? {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    format!("short file read at {} < {}", self.cursor, total_now),
                ));
            }
            let mut st2 = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let f2 = self.ensure_open_file(&mut st2)?;
            f2.seek(SeekFrom::Start(self.cursor))?;
            let n2 = f2.read(&mut buf[..to_read])?;
            if n2 == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    format!("persistent short read at {} < {}", self.cursor, total_now),
                ));
            }
            self.cursor += n2 as u64;
            return Ok(n2);
        }
        self.cursor += n as u64;
        Ok(n)
    }
}

impl Seek for HttpRangeMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let total = self.state.lock().unwrap_or_else(|e| e.into_inner()).content_length;
        let new_pos = match pos {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.cursor as i128 + d as i128,
            SeekFrom::End(d) => {
                if total == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "unknown stream length",
                    ));
                }
                total as i128 + d as i128
            }
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "negative seek",
            ));
        }
        let clamped = if total > 0 {
            (new_pos as u64).min(total)
        } else {
            new_pos as u64
        };
        let old_chunk = (self.cursor / CHUNK_SIZE) as usize;
        let new_chunk = (clamped / CHUNK_SIZE) as usize;
        if new_chunk.abs_diff(old_chunk) > 2 {
            // Cancel obsolete in-flight read-ahead tasks from the pre-seek window.
            self.seek_epoch.fetch_add(1, Ordering::AcqRel);
            self.last_ahead_start = None;
        }
        self.cursor = clamped;
        Ok(self.cursor)
    }
}

impl MediaSource for HttpRangeMediaSource {
    fn is_seekable(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).content_length > 0
    }

    fn byte_len(&self) -> Option<u64> {
        let len = self.state.lock().unwrap_or_else(|e| e.into_inner()).content_length;
        if len > 0 { Some(len) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_promote_file_succeeds_after_handle_drop() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("track.webm.abc123.part");
        let final_path = dir.path().join("track.webm");

        let mut f = OpenOptions::new().create_new(true).read(true).write(true).open(&part).unwrap();
        f.write_all(b"opus-bytes").unwrap();
        f.flush().unwrap();
        let mut opt = Some(f);
        opt.take(); // Crucial: release OS handle before rename!

        assert!(promote_file(&part, &final_path));
        assert!(final_path.exists());
        assert!(!part.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), b"opus-bytes");
    }

    fn test_stream(video_id: &str, itag: Option<u32>, content_length: Option<u64>) -> ResolvedStream {
        ResolvedStream {
            video_id: video_id.into(),
            url: "https://example.invalid/audio".into(),
            mime_type: "audio/webm".into(),
            content_length,
            bitrate_kbps: 128,
            itag,
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "test",
        }
    }

    fn seed_prewarm(final_path: &std::path::Path, meta: &PrewarmMeta, data: &[u8]) {
        std::fs::write(final_path.with_extension("webm.prewarm"), data).unwrap();
        std::fs::write(
            final_path.with_extension("webm.prewarm.meta"),
            serde_json::to_vec(meta).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn prewarm_accepts_matching_fingerprint_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let final_path = dir.path().join("track.webm");
        let data = vec![0x42u8; 64];
        let meta = PrewarmMeta {
            video_id: "vid1".into(),
            itag: Some(251),
            content_length: 100_000,
            etag: Some("\"abc\"".into()),
            last_modified: None,
            bytes_len: data.len() as u64,
        };
        seed_prewarm(&final_path, &meta, &data);

        let got = try_consume_prewarm(&final_path, "webm", &test_stream("vid1", Some(251), Some(100_000)));
        assert_eq!(got, Some(data));
        assert!(!final_path.with_extension("webm.prewarm").exists());
        assert!(!final_path.with_extension("webm.prewarm.meta").exists());
    }

    #[test]
    fn prewarm_discards_mismatched_video_id_itag_or_length() {
        let dir = tempfile::tempdir().unwrap();
        let final_path = dir.path().join("track.webm");
        let data = vec![0x99u8; 32];
        let meta = PrewarmMeta {
            video_id: "vid_old".into(),
            itag: Some(251),
            content_length: 100_000,
            etag: None,
            last_modified: None,
            bytes_len: data.len() as u64,
        };

        // Mismatched video_id (e.g. after Fix Match)
        seed_prewarm(&final_path, &meta, &data);
        assert!(try_consume_prewarm(&final_path, "webm", &test_stream("vid_new", Some(251), Some(100_000))).is_none());
        assert!(!final_path.with_extension("webm.prewarm").exists());

        // Mismatched itag
        seed_prewarm(&final_path, &meta, &data);
        assert!(try_consume_prewarm(&final_path, "webm", &test_stream("vid_old", Some(140), Some(100_000))).is_none());
        assert!(!final_path.with_extension("webm.prewarm.meta").exists());

        // Mismatched content_length
        seed_prewarm(&final_path, &meta, &data);
        assert!(try_consume_prewarm(&final_path, "webm", &test_stream("vid_old", Some(251), Some(200_000))).is_none());
        assert!(!final_path.with_extension("webm.prewarm").exists());
    }

    #[test]
    fn parses_content_range_total_strictly() {
        assert_eq!(parse_content_range_total("bytes 0-65535/1234567"), Some(1_234_567));
        assert_eq!(parse_content_range_total("bytes 0-65535/*"), None);
        assert_eq!(parse_content_range_total("bytes 0-0/0"), None);
    }

    #[test]
    fn bounded_range_header_is_never_open_ended() {
        let h1 = bounded_range_header(0, CHUNK_SIZE, 0);
        assert_eq!(h1, "bytes=0-65535");
        assert!(!h1.ends_with('-'));

        let h2 = bounded_range_header(100_000, CHUNK_SIZE * 4, 120_000);
        assert_eq!(h2, "bytes=100000-119999");
        assert!(!h2.ends_with('-'));

        // Exact EOF clamping prevents HTTP 416 off-by-one
        let h3 = bounded_range_header(119_999, CHUNK_SIZE * 4, 120_000);
        assert_eq!(h3, "bytes=119999-119999");
    }

    #[test]
    fn append_range_query_replaces_existing_range_param() {
        let u1 = "https://rr1---sn-foo.googlevideo.com/videoplayback?itag=251&range=0-100&mime=audio";
        let out = append_range_query(u1, 65536, 327679);
        assert!(!out.contains("range=0-100"));
        assert!(out.contains("range=65536-327679"));
        assert!(out.contains("itag=251"));
        assert!(out.contains("mime=audio"));
    }

    #[test]
    fn append_range_query_handles_no_query_and_multiple_edge_cases() {
        let u_none = "https://rr1.googlevideo.com/videoplayback";
        assert_eq!(
            append_range_query(u_none, 0, 65535),
            "https://rr1.googlevideo.com/videoplayback?range=0-65535"
        );
        let u_no_range = "https://rr1.googlevideo.com/videoplayback?itag=251";
        assert_eq!(
            append_range_query(u_no_range, 10, 20),
            "https://rr1.googlevideo.com/videoplayback?itag=251&range=10-20"
        );
        let u_dup_range = "https://rr1.googlevideo.com/videoplayback?range=0-1&itag=251&range=2-3&";
        let out = append_range_query(u_dup_range, 100, 200);
        assert_eq!(out.matches("range=").count(), 1);
        assert!(out.ends_with("range=100-200"));
    }

    #[test]
    fn prewarm_meta_matches_validates_all_edge_cases() {
        let base = test_stream("vid1", Some(251), Some(100_000));
        let valid = PrewarmMeta {
            video_id: "vid1".into(),
            itag: Some(251),
            content_length: 100_000,
            etag: Some("\"e1\"".into()),
            last_modified: Some("Mon, 01 Jan 2026 00:00:00 GMT".into()),
            bytes_len: 1024,
        };
        assert!(prewarm_meta_matches(&valid, &base, 1024));
        // Zero actual_len rejected
        assert!(!prewarm_meta_matches(&valid, &base, 0));
        // actual_len != meta.bytes_len rejected
        assert!(!prewarm_meta_matches(&valid, &base, 512));
        // Exceeds PREWARM_BYTES rejected
        let oversized = PrewarmMeta {
            bytes_len: PREWARM_BYTES + 1,
            ..valid.clone()
        };
        assert!(!prewarm_meta_matches(&oversized, &base, PREWARM_BYTES + 1));
        // Mismatched video_id, itag, content_length
        assert!(!prewarm_meta_matches(&valid, &test_stream("vid2", Some(251), Some(100_000)), 1024));
        assert!(!prewarm_meta_matches(&valid, &test_stream("vid1", Some(140), Some(100_000)), 1024));
        assert!(!prewarm_meta_matches(&valid, &test_stream("vid1", Some(251), Some(99_999)), 1024));
        // Unknown stream content_length allows matching meta
        assert!(prewarm_meta_matches(&valid, &test_stream("vid1", Some(251), None), 1024));
    }

    #[derive(Clone)]
    struct RecordedReq {
        method: String,
        target: String,
        range: Option<String>,
    }

    fn deterministic_payload(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| ((i * 31 + 17) ^ (i >> 8)) as u8)
            .collect()
    }

    fn sha256_bytes(data: &[u8]) -> [u8; 32] {
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        h.update(data);
        h.finalize().into()
    }

    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> Option<RecordedReq> {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::with_capacity(2048);
        let mut tmp = [0u8; 1024];
        loop {
            let n = sock.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16_384 {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let mut lines = text.split("\r\n");
        let req_line = lines.next()?;
        let mut req_parts = req_line.split_whitespace();
        let method = req_parts.next()?.to_string();
        let target = req_parts.next()?.to_string();
        let mut range = None;
        for line in lines {
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("range") {
                    range = Some(v.trim().to_string());
                }
        }
        Some(RecordedReq { method, target, range })
    }

    fn parse_range_bounds(range_hdr: &str) -> Option<(u64, u64)> {
        let spec = range_hdr.strip_prefix("bytes=")?;
        let (s, e) = spec.split_once('-')?;
        if s.is_empty() || e.is_empty() {
            return None;
        }
        Some((s.parse().ok()?, e.parse().ok()?))
    }

    fn open_mock_env(
        rt: &tokio::runtime::Runtime,
        url: String,
        content_length: Option<u64>,
    ) -> (tempfile::TempDir, HttpRangeMediaSource) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open_in_memory().unwrap();
        let cache = UnifiedCacheManager::new(db, dir.path().join("cache")).unwrap();
        let resolver = Arc::new(YtmAudioResolver::new(dir.path().join("rp"), None));
        let http = Client::builder().no_proxy().build().unwrap();
        let initial = ResolvedStream {
            video_id: "mockvid".into(),
            url,
            mime_type: "audio/webm".into(),
            content_length,
            bitrate_kbps: 128,
            itag: Some(251),
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "VISIONOS",
        };
        let (src, _buf) = HttpRangeMediaSource::open_remote(
            "spotify:track:mock".into(),
            initial,
            true,
            100 * 1024 * 1024,
            false,
            cache,
            resolver,
            http,
            rt.handle().clone(),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        (dir, src)
    }

    async fn spawn_mock_range_server<F>(
        handler: F,
    ) -> (String, Arc<Mutex<Vec<RecordedReq>>>)
    where
        F: Fn(RecordedReq, usize) -> (u16, Option<String>, Vec<u8>) + Send + Sync + 'static,
    {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = recorded.clone();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            let mut req_idx = 0usize;
            while let Ok((mut sock, _)) = listener.accept().await {
                let req_opt = read_http_request(&mut sock).await;
                let Some(req) = req_opt else {
                    continue;
                };
                rec_clone.lock().unwrap().push(req.clone());
                let cur = req_idx;
                req_idx += 1;
                let (status, content_range, body) = handler(req, cur);
                let reason = match status {
                    200 => "OK",
                    206 => "Partial Content",
                    403 => "Forbidden",
                    416 => "Range Not Satisfiable",
                    429 => "Too Many Requests",
                    503 => "Service Unavailable",
                    _ => "Error",
                };
                let mut hdr = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if let Some(cr) = content_range {
                    hdr.push_str(&format!("Content-Range: {cr}\r\n"));
                }
                hdr.push_str("\r\n");
                let _ = sock.write_all(hdr.as_bytes()).await;
                if !body.is_empty() {
                    let _ = sock.write_all(&body).await;
                }
                let _ = sock.flush().await;
            }
        });
        (format!("http://{addr}/audio"), recorded)
    }

    #[test]
    fn mock_server_assembles_multi_chunk_exact_sha256_with_bounded_ranges() {
        // 1.5 MiB + 1 byte (non-aligned, forces exact 1-byte EOF boundary chunk)
        let payload = Arc::new(deterministic_payload(1_572_865));
        let total = payload.len() as u64;
        let expected_sha = sha256_bytes(&payload);
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |req, _| {
            let Some(rng) = req.range.as_deref() else {
                return (400, None, Vec::new());
            };
            let Some((s, e)) = parse_range_bounds(rng) else {
                return (400, None, Vec::new());
            };
            if s >= total {
                return (416, Some(format!("bytes */{total}")), Vec::new());
            }
            let e = e.min(total - 1);
            let slice = p_srv[s as usize..=e as usize].to_vec();
            (206, Some(format!("bytes {s}-{e}/{total}")), slice)
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, Some(total));
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();

        assert_eq!(out.len(), payload.len());
        assert_eq!(sha256_bytes(&out), expected_sha);

        let reqs = recorded.lock().unwrap();
        assert!(reqs.len() >= 2, "expected multi-chunk fetches, got {}", reqs.len());
        for r in reqs.iter() {
            assert_eq!(r.target, "/audio");
            let rng = r.range.as_deref().expect("every request must carry bounded Range header");
            assert!(!rng.ends_with('-'), "open-ended Range forbidden: {rng}");
            let (s, e) = parse_range_bounds(rng).expect("Range must specify both start and end");
            assert!(s <= e && e < total, "invalid range bounds: {rng} for total {total}");
        }
    }

    #[test]
    fn mock_server_handles_200_ok_fallback_on_offset_zero() {
        let payload = Arc::new(deterministic_payload(80_000));
        let expected_sha = sha256_bytes(&payload);
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |_, _| {
            (200, None, p_srv.to_vec())
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, None);
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();

        assert_eq!(out.len(), payload.len());
        assert_eq!(sha256_bytes(&out), expected_sha);
        assert_eq!(recorded.lock().unwrap().len(), 1);
    }

    #[test]
    fn mock_server_handles_416_eof_cleanly() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (url, _recorded) = rt.block_on(spawn_mock_range_server(|_, _| {
            (416, Some("bytes */0".into()), Vec::new())
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, None);
        let mut buf = [0u8; 64];
        let n = src.read(&mut buf).unwrap();
        assert_eq!(n, 0, "416 must return clean EOF (0 bytes)");
    }

    #[test]
    fn mock_server_retries_429_and_503_without_false_eof() {
        let payload = Arc::new(deterministic_payload(100_000));
        let total = payload.len() as u64;
        let expected_sha = sha256_bytes(&payload);
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |req, idx| {
            // First request returns 429, second returns 503, subsequent return 206
            if idx == 0 {
                return (429, None, Vec::new());
            }
            if idx == 1 {
                return (503, None, Vec::new());
            }
            let (s, e) = req
                .range
                .as_deref()
                .and_then(parse_range_bounds)
                .unwrap_or((0, total - 1));
            let e = e.min(total - 1);
            (
                206,
                Some(format!("bytes {s}-{e}/{total}")),
                p_srv[s as usize..=e as usize].to_vec(),
            )
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, Some(total));
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();

        assert_eq!(out.len(), payload.len());
        assert_eq!(sha256_bytes(&out), expected_sha);
        assert!(
            recorded.lock().unwrap().len() >= 4,
            "expected retries after 429 and 503"
        );
    }

    #[test]
    fn mock_server_seek_beyond_start_reads_exact_tail_byte() {
        let payload = Arc::new(deterministic_payload(131_073)); // 128 KiB + 1 byte
        let total = payload.len() as u64;
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, _recorded) = rt.block_on(spawn_mock_range_server(move |req, _| {
            let (s, e) = req
                .range
                .as_deref()
                .and_then(parse_range_bounds)
                .unwrap_or((0, total - 1));
            if s >= total {
                return (416, Some(format!("bytes */{total}")), Vec::new());
            }
            let e = e.min(total - 1);
            (
                206,
                Some(format!("bytes {s}-{e}/{total}")),
                p_srv[s as usize..=e as usize].to_vec(),
            )
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, Some(total));
        let pos = src.seek(SeekFrom::End(-1)).unwrap();
        assert_eq!(pos, total - 1);
        let mut tail = [0u8; 4];
        let n = src.read(&mut tail).unwrap();
        assert_eq!(n, 1);
        assert_eq!(tail[0], payload[payload.len() - 1]);
        // Next read at EOF returns 0 without 416 error
        assert_eq!(src.read(&mut tail).unwrap(), 0);
    }

    #[test]
    fn mock_server_zero_head_and_pipelines_read_ahead_chunks_1_and_2() {
        let payload = Arc::new(deterministic_payload(320_000)); // ~5 chunks (64 KiB each)
        let total = payload.len() as u64;
        let expected_sha = sha256_bytes(&payload);
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |req, _| {
            if req.method == "HEAD" {
                return (405, None, Vec::new());
            }
            let Some(rng) = req.range.as_deref() else {
                return (400, None, Vec::new());
            };
            let Some((s, e)) = parse_range_bounds(rng) else {
                return (400, None, Vec::new());
            };
            if s >= total {
                return (416, Some(format!("bytes */{total}")), Vec::new());
            }
            let e = e.min(total - 1);
            (
                206,
                Some(format!("bytes {s}-{e}/{total}")),
                p_srv[s as usize..=e as usize].to_vec(),
            )
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, Some(total));
        assert!(!src.used_prewarm());

        // Wait briefly for the background pipelined read-ahead (chunks 1 & 2) to land
        // BEFORE calling src.read()!
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if recorded.lock().unwrap().len() >= 2 {
                let st = src.state.lock().unwrap();
                if st.chunks_done.len() >= 3 && st.chunks_done[0] && st.chunks_done[1] && st.chunks_done[2] {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        {
            let reqs = recorded.lock().unwrap();
            assert_eq!(
                reqs.iter().filter(|r| r.method.eq_ignore_ascii_case("HEAD")).count(),
                0,
                "open_remote must NEVER issue a HEAD request"
            );
            assert!(
                reqs.len() >= 2,
                "expected chunk 0 + pipelined read-ahead request, got {}",
                reqs.len()
            );
            assert_eq!(reqs[0].range.as_deref(), Some("bytes=0-65535"));
            assert_eq!(reqs[1].range.as_deref(), Some("bytes=65536-196607"));
        }

        // Verify the full file still assembles byte-for-byte with zero corruption
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), payload.len());
        assert_eq!(sha256_bytes(&out), expected_sha);
    }

    #[test]
    fn mock_server_streams_over_2mb_and_recovers_at_1mb_boundary() {
        let payload = Arc::new(deterministic_payload(2_200_000)); // > 2 MiB
        let total = payload.len() as u64;
        let expected_sha = sha256_bytes(&payload);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fault_injected = Arc::new(AtomicBool::new(false));

        let p_srv = payload.clone();
        let fi = fault_injected.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |req, _| {
            let Some(rng) = req.range.as_deref() else {
                return (400, None, Vec::new());
            };
            let Some((s, e)) = parse_range_bounds(rng) else {
                return (400, None, Vec::new());
            };
            if s >= total {
                return (416, Some(format!("bytes */{total}")), Vec::new());
            }
            // Inject a transient 503 right at the ~1 MiB boundary (~60s mark) once
            if s <= 1_048_576 && e >= 1_048_576 && !fi.swap(true, Ordering::AcqRel) {
                return (503, None, Vec::new());
            }
            let e = e.min(total - 1);
            (
                206,
                Some(format!("bytes {s}-{e}/{total}")),
                p_srv[s as usize..=e as usize].to_vec(),
            )
        }));

        let (_dir, mut src) = open_mock_env(&rt, url, Some(total));
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();

        assert!(fault_injected.load(Ordering::Acquire), "1 MiB fault must have fired");
        assert_eq!(out.len(), payload.len(), "no premature EOF or restart allowed");
        assert_eq!(sha256_bytes(&out), expected_sha, "byte continuity must match SHA-256");
        assert!(recorded.lock().unwrap().len() >= 9, "expected multi-chunk requests across > 2 MiB");
    }

    #[test]
    fn mock_server_sparse_random_access_seek_skips_intermediate_chunks() {
        // 3 MiB payload (48 chunks of 64 KiB)
        let payload = Arc::new(deterministic_payload(3 * 1024 * 1024));
        let total = payload.len() as u64;
        let rt = tokio::runtime::Runtime::new().unwrap();

        let p_srv = payload.clone();
        let (url, recorded) = rt.block_on(spawn_mock_range_server(move |req, _| {
            let Some(rng) = req.range.as_deref() else {
                return (400, None, Vec::new());
            };
            let Some((s, e)) = parse_range_bounds(rng) else {
                return (400, None, Vec::new());
            };
            if s >= total {
                return (416, Some(format!("bytes */{total}")), Vec::new());
            }
            let e = e.min(total - 1);
            (
                206,
                Some(format!("bytes {s}-{e}/{total}")),
                p_srv[s as usize..=e as usize].to_vec(),
            )
        }));

        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open_in_memory().unwrap();
        let cache = UnifiedCacheManager::new(db, dir.path().join("cache")).unwrap();
        let resolver = Arc::new(YtmAudioResolver::new(dir.path().join("rp"), None));
        let http = Client::builder().no_proxy().build().unwrap();
        let initial = ResolvedStream {
            video_id: "sparsevid".into(),
            url,
            mime_type: "audio/webm".into(),
            content_length: Some(total),
            bitrate_kbps: 128,
            itag: Some(251),
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "VISIONOS",
        };
        let (mut src, _buf) = HttpRangeMediaSource::open_remote_with_opts(
            "spotify:track:sparse".into(),
            initial,
            true,
            100 * 1024 * 1024,
            false,
            cache,
            resolver,
            http,
            rt.handle().clone(),
            Arc::new(AtomicBool::new(false)),
            true,
            None,
        )
        .unwrap();

        assert!(src.is_seekable());
        assert_eq!(src.byte_len(), Some(total));

        // Jump straight to byte 1_800_000 (chunk 27)
        let pos = src.seek(SeekFrom::Start(1_800_000)).unwrap();
        assert_eq!(pos, 1_800_000);
        let mut mid = vec![0u8; 4096];
        src.read_exact(&mut mid).unwrap();
        assert_eq!(&mid[..], &payload[1_800_000..1_804_096]);

        // Jump to SeekFrom::End(-65536) (last 64 KiB chunk)
        let tail_pos = src.seek(SeekFrom::End(-65_536)).unwrap();
        assert_eq!(tail_pos, total - 65_536);
        let mut tail = vec![0u8; 65_536];
        src.read_exact(&mut tail).unwrap();
        assert_eq!(&tail[..], &payload[(total - 65_536) as usize..]);

        // Assert intermediate chunks 2..=6 (and in fact 1..=26) were NEVER requested!
        let reqs = recorded.lock().unwrap();
        for r in reqs.iter() {
            let (s, e) = parse_range_bounds(r.range.as_deref().unwrap()).unwrap();
            let overlaps_intermediate = CHUNK_SIZE <= e && 27 * CHUNK_SIZE > s;
            assert!(
                !overlaps_intermediate,
                "sparse seek illegally fetched intermediate range bytes={s}-{e}"
            );
        }
    }
}
