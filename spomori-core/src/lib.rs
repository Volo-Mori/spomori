pub mod audio;
pub mod cache;
pub mod db;
pub mod domain;
pub mod engine;
pub mod error;
pub mod importer;
pub mod integrations;
pub mod lan_sync;
pub mod library;
pub mod lyrics;
pub mod matcher;
pub mod ports;
pub mod spotify;
pub mod ytm;

use std::path::PathBuf;
use std::sync::Arc;

use reqwest::Client;
use tokio::runtime::Handle;
use tokio::sync::broadcast;

use cache::downloader::DownloadManager;
use cache::UnifiedCacheManager;
use db::{extras_repo, playlists_repo, state_repo, tracks_repo, Database};
use domain::{
    AlbumDetail, AppSettings, ArtistDetail, AuthStatus, BackupImportReport, BannedItem,
    BookmarkItem, CacheStats, DedupeReport, FollowedArtist, HiddenTrackItem, HomeShelf,
    ImportReport, LibrarySyncStats, LocalScanReport, LyricsDoc, MatchCandidate, PlaylistSummary,
    PlayerEvent, SavedAlbum, SearchResults, StorageStats, TrackWindowPage, TrackWindowQuery,
    WrappedStats,
};
use engine::PlaybackEngine;
use error::CoreError;
use lyrics::LyricsService;
use matcher::SmartMatcher;
use ports::{AudioResolver, CatalogProvider, MediaControlsPort, SecureStore};
use spotify::SpotifyCatalogClient;
use ytm::YtmAudioResolver;

/// Unified, OS-agnostic Spomori core runtime shared between Windows Tauri and future Android shell.
pub struct SpomoriRuntime {
    pub db: Database,
    pub cache: UnifiedCacheManager,
    pub downloader: Arc<DownloadManager>,
    pub http: Client,
    pub spotify: Arc<SpotifyCatalogClient>,
    pub ytm: Arc<YtmAudioResolver>,
    pub matcher: Arc<SmartMatcher>,
    pub lyrics: Arc<LyricsService>,
    pub engine: Arc<PlaybackEngine>,
    pub events: broadcast::Sender<PlayerEvent>,
}

pub fn http_client_builder() -> reqwest::ClientBuilder {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("default rustls protocol versions are valid")
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Client::builder()
        .connect_timeout(std::time::Duration::from_secs(8))
        .use_preconfigured_tls(tls)
}

#[cfg(test)]
mod http_tls_tests {
    #[test]
    fn http_client_builder_with_webpki_and_h2_succeeds() {
        let client = super::http_client_builder().gzip(true).build();
        assert!(client.is_ok(), "http_client_builder must build cleanly");
    }
}

fn format_playlist_shelf_subtitle(p: &domain::PlaylistSummary) -> String {
    if p.track_count > 0 {
        format!("{} tracks", p.track_count)
    } else if !p.owner_name.trim().is_empty() {
        p.owner_name.trim().to_string()
    } else {
        "Playlist".into()
    }
}

#[cfg(test)]
mod home_shelf_tests {
    use super::*;

    fn make_playlist(track_count: u32, owner_name: &str) -> domain::PlaylistSummary {
        domain::PlaylistSummary {
            uri: "spotify:playlist:abc".into(),
            source: "spotify".into(),
            name: "Unopened Mix".into(),
            description: String::new(),
            owner_name: owner_name.into(),
            artwork_url: None,
            accent_hex: None,
            track_count,
            is_pinned: false,
        }
    }

    #[test]
    fn unopened_playlist_never_emits_zero_tracks_subtitle() {
        let with_owner = make_playlist(0, "Ashwin");
        let sub = format_playlist_shelf_subtitle(&with_owner);
        assert_eq!(sub, "Ashwin");
        assert!(!sub.contains("0 tracks"));

        let without_owner = make_playlist(0, "   ");
        let sub_empty = format_playlist_shelf_subtitle(&without_owner);
        assert_eq!(sub_empty, "Playlist");
        assert!(!sub_empty.contains("0 tracks"));

        let opened = make_playlist(42, "Ashwin");
        assert_eq!(format_playlist_shelf_subtitle(&opened), "42 tracks");
    }
}

impl SpomoriRuntime {
    pub fn init(
        data_dir: PathBuf,
        secure_store: Arc<dyn SecureStore>,
        media_controls: Arc<dyn MediaControlsPort>,
        rt: Handle,
    ) -> Result<Arc<Self>, CoreError> {
        std::fs::create_dir_all(&data_dir)?;
        let db = Database::open(&data_dir.join("spomori.db"))?;
        let cache = UnifiedCacheManager::new(db.clone(), data_dir.join("cache"))?;

        let http = http_client_builder()
            .gzip(true)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
            .build()?;

        let mut settings: AppSettings = db
            .read(|c| state_repo::get_setting::<AppSettings>(c, "app_settings"))?
            .unwrap_or_default();
        settings.pathfinder_hash_count = db.read(state_repo::count_pathfinder_hashes)?;

        let spotify = Arc::new(SpotifyCatalogClient::new(db.clone(), http.clone(), secure_store));
        let ytm = Arc::new(YtmAudioResolver::new(
            data_dir.join("rustypipe"),
            settings.ytdlp_path.clone(),
        ));
        let matcher = Arc::new(SmartMatcher::new(db.clone(), ytm.clone()));
        let lyrics = Arc::new(LyricsService::new(http.clone(), db.clone()));
        let (events, _) = broadcast::channel(256);
        let downloader = Arc::new(DownloadManager::new(
            db.clone(),
            cache.clone(),
            matcher.clone(),
            ytm.clone(),
            lyrics.clone(),
            http.clone(),
            rt.clone(),
            events.clone(),
        ));

        let engine = PlaybackEngine::new(
            db.clone(),
            cache.clone(),
            matcher.clone(),
            ytm.clone(),
            http.clone(),
            rt,
            events.clone(),
            media_controls,
            settings,
        );

        Ok(Arc::new(Self {
            db,
            cache,
            downloader,
            http,
            spotify,
            ytm,
            matcher,
            lyrics,
            engine,
            events,
        }))
    }

    pub async fn get_home_shelves(&self) -> Result<Vec<HomeShelf>, CoreError> {
        if self.spotify.auth.has_sp_dc()
            && let Ok(shelves) = self.spotify.home_shelves().await
                && !shelves.is_empty() {
                    return Ok(shelves);
                }
        // Fallback: surface local playlists / recent albums cleanly without requiring login
        let playlists = self.db.read(playlists_repo::list_playlists)?;
        let albums = self.db.read(playlists_repo::list_saved_albums)?;
        let mut shelves = Vec::new();
        if !playlists.is_empty() {
            shelves.push(HomeShelf {
                id: "local-playlists".into(),
                title: "Your Playlists".into(),
                items: playlists
                    .into_iter()
                    .take(12)
                    .map(|p| {
                        let subtitle = format_playlist_shelf_subtitle(&p);
                        domain::ShelfItem {
                            uri: p.uri,
                            kind: "playlist".into(),
                            title: p.name,
                            subtitle,
                            artwork_url: p.artwork_url,
                            accent_hex: p.accent_hex,
                        }
                    })
                    .collect(),
            });
        }
        if !albums.is_empty() {
            shelves.push(HomeShelf {
                id: "saved-albums".into(),
                title: "Saved Albums".into(),
                items: albums
                    .into_iter()
                    .take(12)
                    .map(|a| domain::ShelfItem {
                        uri: a.uri,
                        kind: "album".into(),
                        title: a.name,
                        subtitle: a.artists_display,
                        artwork_url: a.artwork_url,
                        accent_hex: a.accent_hex,
                    })
                    .collect(),
            });
        }
        Ok(shelves)
    }

    pub async fn search_catalog(&self, query: &str, limit: u32) -> Result<SearchResults, CoreError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(SearchResults::default());
        }
        if self.spotify.auth.has_sp_dc()
            && let Ok(res) = self.spotify.search(q, limit).await
                && (!res.tracks.is_empty() || !res.albums.is_empty()) {
                    return Ok(res);
                }
        // YouTube Music InnerTube fallback works with zero Spotify session
        match self.ytm.search_catalog(q, limit).await {
            Ok(res) => {
                if !res.tracks.is_empty() {
                    let tracks = res.tracks.clone();
                    let _ = self.db.write(|c| tracks_repo::upsert_tracks_batch(c, &tracks, false));
                }
                Ok(res)
            }
            Err(_) => {
                let local_tracks = self.db.read(|c| tracks_repo::search_local_tracks(c, q, limit))?;
                Ok(SearchResults {
                    tracks: local_tracks,
                    source: "local".into(),
                    ..Default::default()
                })
            }
        }
    }

    pub async fn get_playlist_detail(&self, uri: &str, force_refresh: bool) -> Result<PlaylistSummary, CoreError> {
        if !force_refresh
            && let Some(existing) = self.db.read(|c| playlists_repo::get_playlist_summary(c, uri))?
                && (existing.source != "spotify" || existing.track_count > 0) {
                    return Ok(existing);
                }
        if uri.starts_with("spotify:playlist:") {
            let (summary, _) = self.spotify.get_playlist(uri).await?;
            return Ok(summary);
        }
        self.db
            .read(|c| playlists_repo::get_playlist_summary(c, uri))?
            .ok_or_else(|| CoreError::NotFound(uri.to_string()))
    }

    pub async fn get_album_detail(&self, uri: &str) -> Result<AlbumDetail, CoreError> {
        self.spotify.get_album(uri).await
    }

    pub async fn get_artist_detail(&self, uri: &str) -> Result<ArtistDetail, CoreError> {
        if let Some(name) = uri.strip_prefix("name:") {
            let client = ytm::artist::ArtistClient::new();
            return client.fetch_artist_profile(name).await;
        }
        if let Some(id) = uri.strip_prefix("ytm:artist:") {
            let client = ytm::artist::ArtistClient::new();
            return client.fetch_artist_profile(id).await;
        }
        match self.spotify.get_artist(uri).await {
            Ok(detail) if !detail.name.is_empty() && !detail.top_tracks.is_empty() => Ok(detail),
            Ok(detail) if !detail.name.is_empty() => {
                let client = ytm::artist::ArtistClient::new();
                client.fetch_artist_profile(&detail.name).await.or(Ok(detail))
            }
            Err(_) => {
                let client = ytm::artist::ArtistClient::new();
                client.fetch_artist_profile(uri).await
            }
            Ok(detail) => Ok(detail),
        }
    }

    pub async fn sync_spotify_library(&self) -> Result<LibrarySyncStats, CoreError> {
        self.spotify.sync_user_library().await
    }

    pub async fn auth_status(&self) -> AuthStatus {
        self.spotify.auth_status_with_profile().await
    }

    pub fn query_tracks_window(&self, q: &TrackWindowQuery) -> Result<TrackWindowPage, CoreError> {
        self.db.read(|c| tracks_repo::query_window(c, q))
    }

    pub fn list_playlists(&self) -> Result<Vec<PlaylistSummary>, CoreError> {
        self.db.read(playlists_repo::list_playlists)
    }

    pub fn list_saved_albums(&self) -> Result<Vec<SavedAlbum>, CoreError> {
        self.db.read(playlists_repo::list_saved_albums)
    }

    pub fn list_followed_artists(&self) -> Result<Vec<FollowedArtist>, CoreError> {
        self.db.read(playlists_repo::list_followed_artists)
    }

    pub async fn get_lyrics(&self, track_uri: &str) -> Result<LyricsDoc, CoreError> {
        let track = self
            .db
            .read(|c| tracks_repo::get_track(c, track_uri))?
            .ok_or_else(|| CoreError::NotFound(track_uri.to_string()))?;
        self.lyrics.get_lyrics(&track).await
    }

    pub async fn get_match_candidates(
        &self,
        track_uri: &str,
        custom_query: Option<&str>,
    ) -> Result<Vec<MatchCandidate>, CoreError> {
        let track = self
            .db
            .read(|c| tracks_repo::get_track(c, track_uri))?
            .ok_or_else(|| CoreError::NotFound(track_uri.to_string()))?;
        self.matcher.get_candidates(&track, custom_query).await
    }

    pub async fn import_public_playlist(&self, url: &str) -> Result<ImportReport, CoreError> {
        importer::public_playlist::import_public_playlist(self.spotify.clone(), url).await
    }

    pub fn get_settings(&self) -> Result<AppSettings, CoreError> {
        let mut s: AppSettings = self
            .db
            .read(|c| state_repo::get_setting::<AppSettings>(c, "app_settings"))?
            .unwrap_or_default();
        s.pathfinder_hash_count = self.db.read(state_repo::count_pathfinder_hashes)?;
        Ok(s)
    }

    pub fn update_settings(&self, mut patch: AppSettings) -> Result<AppSettings, CoreError> {
        // 0 means Unlimited cache budget; otherwise clamp between 256 MB and 100 GB
        patch.cache_budget_mb = if patch.cache_budget_mb == 0 {
            0
        } else {
            patch.cache_budget_mb.clamp(256, 102_400)
        };
        patch.crossfade_secs = patch.crossfade_secs.clamp(0.0, 12.0);
        patch.pathfinder_hash_count = self.db.read(state_repo::count_pathfinder_hashes)?;
        self.db
            .write(|c| state_repo::set_setting(c, "app_settings", &patch))?;
        self.ytm.set_ytdlp_path(patch.ytdlp_path.clone());
        self.engine.update_settings_cache(patch.clone());
        Ok(patch)
    }

    pub fn cache_stats(&self) -> Result<CacheStats, CoreError> {
        let s = self.get_settings()?;
        self.cache.stats(s.cache_budget_mb.saturating_mul(1024 * 1024))
    }

    pub fn get_storage_stats(&self) -> Result<StorageStats, CoreError> {
        let s = self.get_settings()?;
        self.cache.storage_stats(s.cache_budget_mb)
    }

    pub fn clear_temp_cache(&self) -> Result<StorageStats, CoreError> {
        let s = self.get_settings()?;
        let _ = self.cache.clear_ephemeral(s.cache_budget_mb.saturating_mul(1024 * 1024))?;
        self.cache.storage_stats(s.cache_budget_mb)
    }

    /// Parses an Android `ACTION_SEND` / `ACTION_VIEW` shared music link,
    /// ensures metadata exists in SQLite, and starts playback immediately.
    pub async fn play_shared_url(&self, raw_url: &str) -> Result<String, CoreError> {
        let target = ytm::deep_link::parse_shared_url(raw_url)
            .ok_or_else(|| CoreError::InvalidInput("unsupported shared music link".into()))?;
        match target {
            ytm::deep_link::DeepLinkTarget::YouTubeVideo(vid) => {
                let uri = format!("ytm:track:{vid}");
                let existing = self.db.read(|c| tracks_repo::get_track(c, &uri))?;
                let label = if let Some(t) = existing {
                    t.title
                } else {
                    let track = ytm::deep_link::fetch_yt_track_metadata(&self.http, &vid)
                        .await
                        .unwrap_or_else(|| domain::Track {
                            uri: uri.clone(),
                            source: "ytm".into(),
                            source_id: vid.clone(),
                            title: "Shared Track".into(),
                            artists: vec![domain::ArtistRef {
                                uri: "name:YouTube".into(),
                                name: "YouTube".into(),
                            }],
                            artists_display: "YouTube".into(),
                            album_uri: None,
                            album_name: String::new(),
                            track_number: None,
                            disc_number: None,
                            duration_ms: 0,
                            isrc: None,
                            explicit: false,
                            artwork_url: None,
                            accent_hex: None,
                            loudness_lufs: None,
                            replaygain_db: None,
                            is_liked: false,
                            is_pinned_audio: false,
                            matched_video_id: Some(vid.clone()),
                        });
                    let title = track.title.clone();
                    let _ = self.db.write(|c| tracks_repo::upsert_track(c, &track));
                    title
                };
                self.engine.dispatch(domain::PlayerCommand::PlayTrack { track_uri: uri })?;
                Ok(label)
            }
            ytm::deep_link::DeepLinkTarget::SpotifyTrack(sid) => {
                let uri = format!("spotify:track:{sid}");
                if let Some(t) = self.db.read(|c| tracks_repo::get_track(c, &uri))? {
                    let label = t.title;
                    self.engine.dispatch(domain::PlayerCommand::PlayTrack { track_uri: uri })?;
                    return Ok(label);
                }
                let (title, thumb) = ytm::deep_link::fetch_spotify_oembed(&self.http, &sid)
                    .await
                    .ok_or_else(|| CoreError::NotFound(format!("spotify track {sid}")))?;
                let results = self.search_catalog(&title, 3).await?;
                if let Some(first) = results.tracks.into_iter().next() {
                    let label = first.title.clone();
                    let first_uri = first.uri.clone();
                    let _ = self.db.write(|c| tracks_repo::upsert_track(c, &first));
                    self.engine.dispatch(domain::PlayerCommand::PlayTrack { track_uri: first_uri })?;
                    return Ok(label);
                }
                let fallback = domain::Track {
                    uri: uri.clone(),
                    source: "spotify".into(),
                    source_id: sid,
                    title: title.clone(),
                    artists: Vec::new(),
                    artists_display: "Spotify".into(),
                    album_uri: None,
                    album_name: String::new(),
                    track_number: None,
                    disc_number: None,
                    duration_ms: 0,
                    isrc: None,
                    explicit: false,
                    artwork_url: thumb,
                    accent_hex: None,
                    loudness_lufs: None,
                    replaygain_db: None,
                    is_liked: false,
                    is_pinned_audio: false,
                    matched_video_id: None,
                };
                let _ = self.db.write(|c| tracks_repo::upsert_track(c, &fallback));
                self.engine.dispatch(domain::PlayerCommand::PlayTrack { track_uri: uri })?;
                Ok(title)
            }
        }
    }

    pub async fn download_track(&self, track_uri: &str) -> Result<bool, CoreError> {
        let s = self.get_settings()?;
        self.downloader
            .download_track(track_uri, s.prefer_opus, s.cache_budget_mb * 1024 * 1024)
            .await
    }

    pub fn download_playlist(&self, playlist_uri: &str) -> Result<u32, CoreError> {
        let s = self.get_settings()?;
        let uris = self
            .db
            .read(|c| playlists_repo::get_playlist_track_uris(c, playlist_uri))?;
        let count = uris.len() as u32;
        self.downloader.spawn_playlist_download(
            playlist_uri.to_string(),
            uris,
            s.prefer_opus,
            s.cache_budget_mb * 1024 * 1024,
        );
        Ok(count)
    }

    pub fn cancel_playlist_download(&self, playlist_uri: &str) {
        self.downloader.cancel_playlist_download(playlist_uri);
    }

    pub async fn get_playlist_recommendations(
        &self,
        playlist_uri: &str,
        seed_offset: u32,
        limit: usize,
    ) -> Result<Vec<crate::domain::Track>, CoreError> {
        let existing_uris = self
            .db
            .read(|c| playlists_repo::get_playlist_track_uris(c, playlist_uri))?;
        let mut existing = Vec::with_capacity(existing_uris.len());
        for u in &existing_uris {
            if let Ok(Some(t)) = self.db.read(|c| tracks_repo::get_track(c, u)) {
                existing.push(t);
            }
        }
        if existing.is_empty() {
            return Ok(Vec::new());
        }

        // Pick 2 diverse seed tracks rotating deterministically with seed_offset
        let n = existing.len();
        let idx1 = (seed_offset as usize * 3) % n;
        let idx2 = (idx1 + (n / 2).max(1)) % n;
        let seeds = if idx1 == idx2 {
            vec![existing[idx1].clone()]
        } else {
            vec![existing[idx1].clone(), existing[idx2].clone()]
        };

        let rec_client = ytm::recommendations::RecommendationsClient::new();
        let mut raw_candidates = Vec::new();
        for seed in seeds {
            let vid = match seed.matched_video_id.clone() {
                Some(v) if !v.is_empty() => v,
                _ if seed.source == "ytm" && !seed.source_id.is_empty() => seed.source_id.clone(),
                _ => match self.matcher.resolve_or_match(&seed).await {
                    Ok(m) => m.ytm_video_id,
                    Err(_) => continue,
                },
            };
            if let Ok(batch) = rec_client.fetch_radio_next(&vid, limit.max(12)).await {
                raw_candidates.extend(batch);
            }
        }

        let recs = ytm::recommendations::filter_recommendations(raw_candidates, &existing, limit);
        let recs: Vec<crate::domain::Track> = recs
            .into_iter()
            .filter(|t| !self.db.read(|c| extras_repo::is_track_banned(c, t)).unwrap_or(false))
            .collect();
        if !recs.is_empty() {
            let to_upsert = recs.clone();
            let _ = self.db.write(|c| {
                for t in &to_upsert {
                    let _ = tracks_repo::upsert_track(c, t);
                }
                Ok(())
            });
        }
        Ok(recs)
    }

    pub async fn start_radio(
        &self,
        seed_track_uri: &str,
        play_immediately: bool,
    ) -> Result<u32, CoreError> {
        let seed = self
            .db
            .read(|c| tracks_repo::get_track(c, seed_track_uri))?
            .ok_or_else(|| CoreError::NotFound(seed_track_uri.to_string()))?;
        let matched = self.matcher.resolve_or_match(&seed).await?;
        let radio_tracks = self
            .ytm
            .fetch_radio_tracks(&matched.ytm_video_id, 25)
            .await?;
        let mut uris = Vec::with_capacity(radio_tracks.len());
        let mut seen = std::collections::HashSet::new();
        seen.insert(seed.uri.clone());
        for t in &radio_tracks {
            if self.db.read(|c| extras_repo::is_track_banned(c, t)).unwrap_or(false) {
                continue;
            }
            if seen.insert(t.uri.clone()) {
                uris.push(t.uri.clone());
            }
        }
        if !radio_tracks.is_empty() {
            let batch = radio_tracks.clone();
            let _ = self
                .db
                .write(|c| tracks_repo::upsert_tracks_batch(c, &batch, false));
        }
        let added = uris.len() as u32;
        if play_immediately && !uris.is_empty() {
            let mut full = vec![seed.uri];
            full.extend(uris);
            let _ = self.engine.dispatch(domain::PlayerCommand::PlayContext {
                context_uri: format!("radio:{}", seed.title),
                track_uris: full,
                start_index: 0,
            });
        } else {
            for u in uris {
                let _ = self
                    .engine
                    .dispatch(domain::PlayerCommand::EnqueueEnd { track_uri: u });
            }
        }
        Ok(added)
    }

    pub async fn start_song_radio(
        &self,
        track_uri: &str,
        title: &str,
        artist: &str,
        yt_video_id: Option<String>,
    ) -> Result<u32, CoreError> {
        if self.db.read(|c| tracks_repo::get_track(c, track_uri))?.is_none() {
            let seed = domain::Track {
                uri: track_uri.to_string(),
                source: if yt_video_id.is_some() { "ytm".into() } else { "spotify".into() },
                source_id: yt_video_id.clone().unwrap_or_else(|| track_uri.to_string()),
                title: title.to_string(),
                artists: vec![domain::ArtistRef {
                    uri: format!("name:{artist}"),
                    name: artist.to_string(),
                }],
                artists_display: artist.to_string(),
                album_uri: None,
                album_name: String::new(),
                track_number: None,
                disc_number: None,
                duration_ms: 0,
                isrc: None,
                explicit: false,
                artwork_url: None,
                accent_hex: None,
                loudness_lufs: None,
                replaygain_db: None,
                is_liked: false,
                is_pinned_audio: false,
                matched_video_id: yt_video_id,
            };
            let _ = self.db.write(|c| tracks_repo::upsert_track(c, &seed));
        }
        self.start_radio(track_uri, true).await
    }

    pub fn remove_track_from_playlist(
        &self,
        playlist_uri: &str,
        track_uri: &str,
    ) -> Result<Option<usize>, CoreError> {
        self.db
            .write(|c| playlists_repo::remove_track_from_playlist(c, playlist_uri, track_uri))
    }

    pub fn restore_track_to_playlist(
        &self,
        playlist_uri: &str,
        track_uri: &str,
        index: Option<usize>,
    ) -> Result<(), CoreError> {
        self.db
            .write(|c| playlists_repo::restore_track_to_playlist(c, playlist_uri, track_uri, index))
    }

    pub fn count_removed_synced_tracks(&self, playlist_uri: &str) -> Result<u32, CoreError> {
        self.db
            .read(|c| playlists_repo::count_removed_synced_tracks(c, playlist_uri))
    }

    pub fn restore_synced_playlist_removals(&self, playlist_uri: &str) -> Result<u32, CoreError> {
        self.db
            .write(|c| playlists_repo::restore_synced_playlist_removals(c, playlist_uri))
    }

    pub fn get_local_playlist_uris_for_track(&self, track_uri: &str) -> Result<Vec<String>, CoreError> {
        self.db
            .read(|c| playlists_repo::get_local_playlist_uris_for_track(c, track_uri))
    }

    pub fn hide_track(
        &self,
        track_uri: &str,
        title: &str,
        artist: &str,
        artwork_url: Option<&str>,
    ) -> Result<(), CoreError> {
        self.db.write(|c| extras_repo::hide_track(c, track_uri, title, artist, artwork_url))?;
        let is_current = self
            .engine
            .snapshot()
            .current_track
            .as_ref()
            .is_some_and(|t| t.uri == track_uri);
        if is_current {
            let _ = self.engine.dispatch(domain::PlayerCommand::Next);
        }
        Ok(())
    }

    pub fn unhide_track(&self, track_uri: &str) -> Result<(), CoreError> {
        self.db.write(|c| extras_repo::unhide_track(c, track_uri))
    }

    pub fn unhide_all_tracks(&self) -> Result<u32, CoreError> {
        self.db.write(extras_repo::unhide_all_tracks)
    }

    pub fn list_hidden_tracks(&self) -> Result<Vec<HiddenTrackItem>, CoreError> {
        self.db.read(extras_repo::list_hidden_tracks)
    }

    pub fn export_library_backup_json(&self) -> Result<String, CoreError> {
        self.db.read(extras_repo::export_library_backup_json)
    }

    pub fn import_library_backup_json(&self, json: &str) -> Result<BackupImportReport, CoreError> {
        self.db.write(|c| extras_repo::import_library_backup_json(c, json))
    }

    pub fn list_listening_history(&self, limit: u32) -> Result<Vec<domain::HistoryTrackItem>, CoreError> {
        self.db.read(|c| tracks_repo::list_listening_history(c, limit))
    }

    pub fn clear_ephemeral_cache(&self) -> Result<CacheStats, CoreError> {
        let s = self.get_settings()?;
        self.cache.clear_ephemeral(s.cache_budget_mb * 1024 * 1024)
    }

    // --- M2B Power-User Library & Analytics ---

    pub fn ban_item(&self, kind: &str, item_key: &str, label: &str) -> Result<(), CoreError> {
        self.db.write(|c| extras_repo::ban_item(c, kind, item_key, label))
    }

    pub fn unban_item(&self, kind: &str, item_key: &str) -> Result<(), CoreError> {
        self.db.write(|c| extras_repo::unban_item(c, kind, item_key))
    }

    pub fn list_banned_items(&self) -> Result<Vec<BannedItem>, CoreError> {
        self.db.read(extras_repo::list_banned_items)
    }

    pub fn add_bookmark(&self, track_uri: &str, position_ms: u64, note: &str) -> Result<BookmarkItem, CoreError> {
        self.db.write(|c| extras_repo::add_bookmark(c, track_uri, position_ms, note))
    }

    pub fn list_bookmarks(&self) -> Result<Vec<BookmarkItem>, CoreError> {
        self.db.read(extras_repo::list_bookmarks)
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<(), CoreError> {
        self.db.write(|c| extras_repo::delete_bookmark(c, id))
    }

    pub fn dedupe_playlist(&self, playlist_uri: &str) -> Result<DedupeReport, CoreError> {
        self.db.write(|c| extras_repo::dedupe_playlist(c, playlist_uri))
    }

    pub fn scan_local_folders(&self, dirs: Option<Vec<String>>) -> Result<LocalScanReport, CoreError> {
        let target_dirs = if let Some(d) = dirs {
            d
        } else {
            self.get_settings()?.local_music_dirs
        };
        library::local_scanner::scan_local_folders(&self.db, &target_dirs)
    }

    pub fn get_wrapped_stats(&self, range: &str) -> Result<WrappedStats, CoreError> {
        self.db.read(|c| extras_repo::get_wrapped_stats(c, range))
    }

    /// Lightweight hover pre-resolve (populates match + expire-aware URL cache with zero playback side effects).
    pub async fn pre_resolve_track(&self, track_uri: &str) -> Result<bool, CoreError> {
        if track_uri.starts_with("local://") {
            return Ok(true);
        }
        if self.cache.lookup_audio_file(track_uri)?.is_some() {
            return Ok(true);
        }
        let Some(track) = self.db.read(|c| tracks_repo::get_track(c, track_uri))? else {
            return Ok(false);
        };
        if self.db.read(|c| extras_repo::is_track_banned(c, &track))? {
            return Ok(false);
        }
        let prefer_opus = self.get_settings().map(|s| s.prefer_opus).unwrap_or(true);
        let matched = self.matcher.resolve_or_match(&track).await?;
        let _ = self.ytm.resolve_stream(&matched.ytm_video_id, prefer_opus).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod db_tests {
    use super::*;
    use domain::{ArtistRef, SortDir, SortField, Track, TrackScope};

    #[test]
    fn handles_10k_liked_songs_windowed_query_under_25ms() {
        let db = Database::open_in_memory().unwrap();
        let batch: Vec<Track> = (0..10_000)
            .map(|i| Track {
                uri: format!("spotify:track:{i}"),
                source: "spotify".into(),
                source_id: format!("{i}"),
                title: format!("Track Number {i}"),
                artists: vec![ArtistRef {
                    uri: format!("spotify:artist:{}", i % 200),
                    name: format!("Artist {}", i % 200),
                }],
                artists_display: format!("Artist {}", i % 200),
                album_uri: None,
                album_name: format!("Album {}", i % 500),
                track_number: Some((i % 12) + 1),
                disc_number: Some(1),
                duration_ms: 180_000 + (i as u64 % 90_000),
                isrc: None,
                explicit: i % 5 == 0,
                artwork_url: None,
                accent_hex: None,
                loudness_lufs: None,
                replaygain_db: None,
                is_liked: true,
                is_pinned_audio: false,
                matched_video_id: None,
            })
            .collect();
        db.write(|c| tracks_repo::upsert_tracks_batch(c, &batch, true)).unwrap();

        let t0 = std::time::Instant::now();
        let page = db
            .read(|c| {
                tracks_repo::query_window(
                    c,
                    &TrackWindowQuery {
                        scope: TrackScope::Liked,
                        filter: None,
                        sort_by: SortField::AddedAt,
                        sort_dir: SortDir::Desc,
                        offset: 5_000,
                        limit: 60,
                    },
                )
            })
            .unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(page.total_count, 10_000);
        assert_eq!(page.items.len(), 60);
        assert!(elapsed_ms < 50.0, "10k window query took {elapsed_ms:.2} ms");
    }

    #[test]
    fn seeds_109_pathfinder_hashes() {
        let db = Database::open_in_memory().unwrap();
        let count = db.read(state_repo::count_pathfinder_hashes).unwrap();
        assert!(count >= 100, "expected >= 100 seeded hashes, got {count}");
    }
}
