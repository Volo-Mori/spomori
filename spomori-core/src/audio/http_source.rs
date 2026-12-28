use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};

use reqwest::header::RANGE;
use reqwest::Client;
use symphonia_core::io::MediaSource;
use tokio::runtime::Handle;

use crate::cache::UnifiedCacheManager;
use crate::domain::ResolvedStream;
use crate::ytm::YtmAudioResolver;

const CHUNK_SIZE: u64 = 256 * 1024; // 256 KiB chunks

struct SharedRangeState {
    file: File,
    chunks_done: Vec<bool>,
    stream_url: String,
    content_length: u64,
    mime_type: String,
    promoted: bool,
}

/// Seekable HTTP Range-streaming MediaSource backed by a local sparse `.part` file.
/// Supports seamless mid-stream HTTP 403/410 fresh URL re-resolve & range resume.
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
        let part_path = final_path.with_extension(format!("{ext}.part"));

        let content_length = initial.content_length.unwrap_or(0);
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(true)
            .open(&part_path)?;

        let num_chunks = if content_length > 0 {
            content_length.div_ceil(CHUNK_SIZE) as usize
        } else {
            0
        };

        let buffered_bytes = Arc::new(AtomicU64::new(0));
        let state = Arc::new(Mutex::new(SharedRangeState {
            file,
            chunks_done: vec![false; num_chunks],
            stream_url: initial.url,
            content_length,
            mime_type: initial.mime_type,
            promoted: false,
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

        // Pre-fetch chunk 0 immediately so Symphonia probe() succeeds with zero wait
        src.ensure_chunk(0)?;
        Ok((src, buffered_bytes))
    }

    fn ensure_chunk(&self, chunk_idx: usize) -> Result<(), std::io::Error> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }

        let (already_done, url, total_len) = {
            let st = self.state.lock().unwrap();
            let done = chunk_idx < st.chunks_done.len() && st.chunks_done[chunk_idx];
            (done, st.stream_url.clone(), st.content_length)
        };
        if already_done {
            return Ok(());
        }

        let start = chunk_idx as u64 * CHUNK_SIZE;
        let end = if total_len > 0 {
            (start + CHUNK_SIZE - 1).min(total_len.saturating_sub(1))
        } else {
            start + CHUNK_SIZE - 1
        };

        let mut current_url = url;
        let mut refreshed = false;

        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            let http = self.http.clone();
            let req_url = current_url.clone();
            let range_hdr = format!("bytes={start}-{end}");

            let fetch_res = self.rt.block_on(async move {
                let resp = http.get(&req_url).header(RANGE, range_hdr).send().await?;
                let status = resp.status();
                let content_range = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                if status.as_u16() == 403 || status.as_u16() == 410 {
                    return Ok::<_, reqwest::Error>((status.as_u16(), content_range, None));
                }
                if !status.is_success() && status.as_u16() != 206 {
                    return Ok((status.as_u16(), content_range, None));
                }
                let data = resp.bytes().await?;
                Ok((status.as_u16(), content_range, Some(data)))
            });

            match fetch_res {
                Ok((code, content_range, Some(bytes))) => {
                    let mut st = self.state.lock().unwrap();
                    if st.content_length == 0 {
                        if let Some(cr) = content_range {
                            if let Some(total_str) = cr.split('/').nth(1) {
                                if let Ok(tot) = total_str.trim().parse::<u64>() {
                                    st.content_length = tot;
                                    let nc = tot.div_ceil(CHUNK_SIZE) as usize;
                                    st.chunks_done.resize(nc, false);
                                }
                            }
                        } else if code == 200 {
                            st.content_length = bytes.len() as u64;
                            st.chunks_done.resize(1, false);
                        }
                    }
                    if chunk_idx >= st.chunks_done.len() {
                        st.chunks_done.resize(chunk_idx + 1, false);
                    }
                    st.file.seek(SeekFrom::Start(start))?;
                    st.file.write_all(&bytes)?;
                    st.chunks_done[chunk_idx] = true;
                    self.buffered_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);

                    // Promote atomically once all chunks have landed
                    if !st.promoted && !st.chunks_done.is_empty() && st.chunks_done.iter().all(|&d| d) {
                        let _ = st.file.flush();
                        st.promoted = true;
                        let total = st.content_length;
                        let mime = st.mime_type.clone();
                        drop(st);
                        if std::fs::rename(&self.part_path, &self.final_path).is_ok() {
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
                    return Ok(());
                }
                Ok((403 | 410, _, None)) if !refreshed => {
                    // Mid-stream URL expiry — re-resolve fresh URL in place
                    refreshed = true;
                    tracing::warn!("HTTP 403/410 mid-stream for {}, refreshing URL", self.video_id);
                    let fresh = self.rt.block_on(
                        self.resolver.resolve_fresh(&self.video_id, self.prefer_opus),
                    );
                    match fresh {
                        Ok(s) => {
                            current_url = s.url.clone();
                            self.state.lock().unwrap().stream_url = s.url;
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
                Ok((status, _, _)) => {
                    return Err(std::io::Error::other(format!("HTTP range error {status}")));
                }
                Err(e) => {
                    if !refreshed {
                        refreshed = true;
                        if let Ok(s) = self.rt.block_on(
                            self.resolver.resolve_fresh(&self.video_id, self.prefer_opus),
                        ) {
                            current_url = s.url.clone();
                            self.state.lock().unwrap().stream_url = s.url;
                            continue;
                        }
                    }
                    return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e));
                }
            }
        }
    }
}

impl Read for HttpRangeMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let total = self.state.lock().unwrap().content_length;
        if total > 0 && self.cursor >= total {
            return Ok(0);
        }
        let chunk_idx = (self.cursor / CHUNK_SIZE) as usize;
        self.ensure_chunk(chunk_idx)?;

        let chunk_end = ((chunk_idx as u64 + 1) * CHUNK_SIZE).min(if total > 0 { total } else { u64::MAX });
        let avail = (chunk_end.saturating_sub(self.cursor)) as usize;
        let to_read = buf.len().min(avail);
        if to_read == 0 {
            return Ok(0);
        }

        let mut st = self.state.lock().unwrap();
        st.file.seek(SeekFrom::Start(self.cursor))?;
        let n = st.file.read(&mut buf[..to_read])?;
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
        self.cursor = new_pos as u64;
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
