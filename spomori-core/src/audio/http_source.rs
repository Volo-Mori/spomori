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
    if let Some(expected_len) = initial.content_length.filter(|&n| n > 0) {
        if meta.content_length != expected_len {
            return false;
        }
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
}

impl Drop for HttpRangeMediaSource {
    fn drop(&mut self) {
        let promoted = {
            let mut st = self.state.lock().unwrap();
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
        if let Ok(raw) = std::fs::read(&meta_path) {
            if let Ok(meta) = serde_json::from_slice::<PrewarmMeta>(&raw) {
                if meta.video_id == initial.video_id && meta.itag == initial.itag {
                    return true;
                }
            }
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
    if let Some(expected) = initial.content_length.filter(|&n| n > 0) {
        if total_len != expected {
            return false;
        }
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
        if let Some(pw_bytes) = try_consume_prewarm(&final_path, ext, &initial) {
            let mut f_ref = &file;
            if f_ref.seek(SeekFrom::Start(0)).is_ok() && f_ref.write_all(&pw_bytes).is_ok() {
                let _ = f_ref.flush();
                initial_buffered = pw_bytes.len() as u64;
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
        };

        // Pre-fetch chunk 0 immediately so Symphonia probe() succeeds with zero stall
        let _ = src.ensure_chunk(0)?;
        Ok((src, buffered_bytes))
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
        Ok(st.file.as_mut().unwrap())
    }

    /// Returns `Ok(true)` if chunk is available, `Ok(false)` on clean EOF (HTTP 416 / past end).
    fn ensure_chunk(&self, chunk_idx: usize) -> Result<bool, std::io::Error> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }

        let (already_done, url, cur_backend, mut excluded_backends, total_len, expected_mime, promoted, full_eof) = {
            let st = self.state.lock().unwrap();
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
                        while !cancel_poll.load(Ordering::Acquire) {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    } => None,
                }
            });

            let Some(fetch_res) = fetch_res else {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            };

            match fetch_res {
                Ok((416, _, None)) => {
                    return Ok(false);
                }
                Ok((200, _, Some(bytes))) if use_header_range && chunk_idx == 0 => {
                    let mut st = self.state.lock().unwrap();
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
                    let mut st = self.state.lock().unwrap();
                    if st.content_length == 0 {
                        if let Some(cr) = content_range {
                            if let Some(tot) = parse_content_range_total(&cr) {
                                st.content_length = tot;
                                let nc = tot.div_ceil(CHUNK_SIZE) as usize;
                                st.chunks_done.resize(nc, false);
                            }
                        }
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
                            self.rt.block_on(tokio::time::sleep(Duration::from_millis(delay)));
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
                            self.rt.block_on(tokio::time::sleep(Duration::from_millis(delay)));
                            continue;
                        }
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::ConnectionReset,
                            "empty range body before content_length",
                        ));
                    }

                    let written_len = bytes.len() as u64;
                    let chunks_covered = ((written_len + CHUNK_SIZE - 1) / CHUNK_SIZE) as usize;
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
                    for ci in chunk_idx..(chunk_idx + full_chunks) {
                        st.chunks_done[ci] = true;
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
                        self.state.lock().unwrap().excluded_backends = excluded_backends.clone();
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
                                let mut st = self.state.lock().unwrap();
                                st.excluded_backends = excluded_backends.clone();
                                continue;
                            }
                            tracing::info!(
                                "rotated {} stream: {current_backend} -> {cand_backend} at offset {start}",
                                self.video_id
                            );
                            current_url = s.url.clone();
                            current_backend = cand_backend.clone();
                            let mut st = self.state.lock().unwrap();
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
                Ok((status, _, _)) if status >= 500 && transient_retries < RETRY_BACKOFF_MS.len() => {
                    let delay = RETRY_BACKOFF_MS[transient_retries];
                    transient_retries += 1;
                    self.rt.block_on(tokio::time::sleep(Duration::from_millis(delay)));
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
                        self.rt.block_on(tokio::time::sleep(Duration::from_millis(delay)));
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
                                let mut st = self.state.lock().unwrap();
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
        let total = self.state.lock().unwrap().content_length;
        if total > 0 && self.cursor >= total {
            return Ok(0);
        }
        let chunk_idx = (self.cursor / CHUNK_SIZE) as usize;
        if !self.ensure_chunk(chunk_idx)? {
            return Ok(0);
        }

        let mut st = self.state.lock().unwrap();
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
        let f = st.file.as_mut().unwrap();
        f.seek(SeekFrom::Start(self.cursor))?;
        let n = f.read(&mut buf[..to_read])?;
        self.cursor += n as u64;
        Ok(n)
    }
}

impl Seek for HttpRangeMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let total = self.state.lock().unwrap().content_length;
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
        self.cursor = clamped;
        Ok(self.cursor)
    }
}

impl MediaSource for HttpRangeMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        let len = self.state.lock().unwrap().content_length;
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
}
