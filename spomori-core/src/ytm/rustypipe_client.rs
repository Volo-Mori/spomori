#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod impl_mod {
use std::path::PathBuf;

use rustypipe::client::{ClientType, RustyPipe};
use rustypipe::model::AudioCodec;
use tokio::sync::OnceCell;

use crate::domain::{ArtistRef, MatchCandidate, ResolvedStream, SearchResults, ShelfItem, Track};
use crate::error::CoreError;

use crate::ytm::ytdlp_fallback::parse_expire_param;

pub struct RustyPipeClient {
    storage_dir: PathBuf,
    rp: OnceCell<RustyPipe>,
}

impl RustyPipeClient {
    pub fn new(storage_dir: PathBuf) -> Self {
        Self {
            storage_dir,
            rp: OnceCell::new(),
        }
    }

    async fn client(&self) -> Result<&RustyPipe, CoreError> {
        self.rp
            .get_or_try_init(|| async {
                std::fs::create_dir_all(&self.storage_dir)?;
                // RustyPipe automatically detects `rustypipe-botguard` binary on PATH if present
                RustyPipe::builder()
                    .storage_dir(&self.storage_dir)
                    .build()
                    .map_err(|e| CoreError::Internal(format!("rustypipe init failed: {e}")))
            })
            .await
    }

    pub async fn search_tracks_candidates(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, CoreError> {
        let rp = self.client().await?;
        let res = rp
            .query()
            .music_search_tracks(query)
            .await
            .map_err(|e| CoreError::Network(format!("rustypipe music_search_tracks: {e}")))?;

        let mut out = Vec::new();
        for item in res.items.items.into_iter().take(limit) {
            let artist = item
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let thumb = item.cover.last().map(|t| t.url.clone());
            out.push(MatchCandidate {
                video_id: item.id,
                title: item.name,
                artist,
                album: item.album.map(|a| a.name),
                duration_ms: item.duration.unwrap_or(0) as u64 * 1000,
                is_atv: true, // music_search_tracks returns YouTube Music ATV/Songs tab
                thumbnail_url: thumb,
                score: 0.0,
                duration_delta_ms: 0,
            });
        }
        Ok(out)
    }

    pub async fn search_catalog(&self, query: &str, limit: u32) -> Result<SearchResults, CoreError> {
        let rp = self.client().await?;
        let lim = limit.clamp(1, 25) as usize;
        let tracks_res = rp
            .query()
            .music_search_tracks(query)
            .await
            .map_err(|e| CoreError::Network(format!("ytm search tracks: {e}")))?;
        let tracks: Vec<Track> = tracks_res
            .items
            .items
            .into_iter()
            .take(lim)
            .map(|item| {
                let artists: Vec<ArtistRef> = item
                    .artists
                    .iter()
                    .map(|a| ArtistRef {
                        uri: format!("ytm:artist:{}", a.id.clone().unwrap_or_default()),
                        name: a.name.clone(),
                    })
                    .collect();
                let artists_display = artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                Track {
                    uri: format!("ytm:track:{}", item.id),
                    source: "ytm".into(),
                    source_id: item.id,
                    title: item.name,
                    artists,
                    artists_display,
                    album_uri: item.album.as_ref().map(|a| format!("ytm:album:{}", a.id)),
                    album_name: item.album.map(|a| a.name).unwrap_or_default(),
                    track_number: None,
                    disc_number: None,
                    duration_ms: item.duration.unwrap_or(0) as u64 * 1000,
                    isrc: None,
                    explicit: false,
                    artwork_url: item.cover.last().map(|t| t.url.clone()),
                    accent_hex: None,
                    loudness_lufs: None,
                    replaygain_db: None,
                    is_liked: false,
                    is_pinned_audio: false,
                    matched_video_id: None,
                }
            })
            .collect();

        let mut albums = Vec::new();
        if let Ok(al) = rp.query().music_search_albums(query).await {
            for a in al.items.items.into_iter().take(10) {
                albums.push(ShelfItem {
                    uri: format!("ytm:album:{}", a.id),
                    kind: "album".into(),
                    title: a.name,
                    subtitle: a
                        .artists
                        .first()
                        .map(|x| x.name.clone())
                        .unwrap_or_default(),
                    artwork_url: a.cover.last().map(|t| t.url.clone()),
                    accent_hex: None,
                });
            }
        }

        let mut artists = Vec::new();
        if let Ok(ar) = rp.query().music_search_artists(query).await {
            for a in ar.items.items.into_iter().take(10) {
                artists.push(ShelfItem {
                    uri: format!("ytm:artist:{}", a.id),
                    kind: "artist".into(),
                    title: a.name,
                    subtitle: "Artist".into(),
                    artwork_url: a.avatar.last().map(|t| t.url.clone()),
                    accent_hex: None,
                });
            }
        }

        Ok(SearchResults {
            tracks,
            albums,
            artists,
            playlists: Vec::new(),
            source: "ytm".into(),
        })
    }

    pub async fn fetch_radio_tracks(&self, video_id: &str, limit: usize) -> Result<Vec<Track>, CoreError> {
        let rp = self.client().await?;
        let radio = rp
            .query()
            .music_radio_track(video_id)
            .await
            .map_err(|e| CoreError::Network(format!("rustypipe music_radio_track: {e}")))?;

        let tracks = radio
            .items
            .into_iter()
            .take(limit)
            .map(|item| {
                let artists: Vec<ArtistRef> = item
                    .artists
                    .iter()
                    .map(|a| ArtistRef {
                        uri: format!("ytm:artist:{}", a.id.clone().unwrap_or_default()),
                        name: a.name.clone(),
                    })
                    .collect();
                let artists_display = artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                Track {
                    uri: format!("ytm:track:{}", item.id),
                    source: "ytm".into(),
                    source_id: item.id,
                    title: item.name,
                    artists,
                    artists_display,
                    album_uri: item.album.as_ref().map(|a| format!("ytm:album:{}", a.id)),
                    album_name: item.album.map(|a| a.name).unwrap_or_default(),
                    track_number: None,
                    disc_number: None,
                    duration_ms: item.duration.unwrap_or(0) as u64 * 1000,
                    isrc: None,
                    explicit: false,
                    artwork_url: item.cover.last().map(|t| t.url.clone()),
                    accent_hex: None,
                    loudness_lufs: None,
                    replaygain_db: None,
                    is_liked: false,
                    is_pinned_audio: false,
                    matched_video_id: None,
                }
            })
            .collect();
        Ok(tracks)
    }

    pub async fn resolve_stream(
        &self,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, CoreError> {
        let rp = self.client().await?;
        let player = rp
            .query()
            .player_from_client(video_id, ClientType::Desktop)
            .await
            .map_err(|e| CoreError::StreamUnavailable(format!("rustypipe player: {e}")))?;

        let best = player
            .audio_streams
            .iter()
            .max_by_key(|s| {
                let is_opus = matches!(s.codec, AudioCodec::Opus);
                let codec_bonus = if prefer_opus {
                    i32::from(is_opus) * 1_000_000
                } else {
                    i32::from(!is_opus) * 1_000_000
                };
                codec_bonus + s.bitrate as i32
            })
            .ok_or_else(|| CoreError::StreamUnavailable("no audio streams returned".into()))?;

        let expires_at_unix_ms = parse_expire_param(&best.url)
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis() + 5 * 3600 * 1000);

        Ok(ResolvedStream {
            video_id: video_id.to_string(),
            url: best.url.clone(),
            mime_type: best.mime.clone(),
            content_length: Some(best.size),
            bitrate_kbps: best.bitrate / 1000,
            itag: Some(best.itag),
            loudness_db: best.track.as_ref().and_then(|_| None),
            expires_at_unix_ms,
            source_backend: "rustypipe",
        })
    }
}
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod impl_mod {
    use std::path::PathBuf;

    use crate::domain::{MatchCandidate, ResolvedStream, SearchResults, Track};
    use crate::error::CoreError;
    use crate::ytm::innertube_search::InnerTubeSearchClient;

    /// Pure-Rust mobile client (zero `rquickjs-sys`, zero `yt-dlp`).
    /// Search runs via `InnerTubeSearchClient`; playback runs via `InnerTubeFastResolver`.
    pub struct RustyPipeClient {
        _storage_dir: PathBuf,
        search: InnerTubeSearchClient,
    }

    impl RustyPipeClient {
        pub fn new(storage_dir: PathBuf) -> Self {
            Self {
                _storage_dir: storage_dir,
                search: InnerTubeSearchClient::new(),
            }
        }

        pub async fn search_tracks_candidates(
            &self,
            query: &str,
            limit: usize,
        ) -> Result<Vec<MatchCandidate>, CoreError> {
            self.search.search_candidates(query, limit).await
        }

        pub async fn search_catalog(
            &self,
            query: &str,
            limit: u32,
        ) -> Result<SearchResults, CoreError> {
            self.search.search_catalog(query, limit).await
        }

        pub async fn fetch_radio_tracks(
            &self,
            _video_id: &str,
            _limit: usize,
        ) -> Result<Vec<Track>, CoreError> {
            Ok(Vec::new())
        }

        pub async fn resolve_stream(
            &self,
            _video_id: &str,
            _prefer_opus: bool,
        ) -> Result<ResolvedStream, CoreError> {
            Err(CoreError::StreamUnavailable(
                "rustypipe disabled on mobile; using pure-Rust InnerTube fast-path".into(),
            ))
        }
    }
}

pub use impl_mod::RustyPipeClient;
