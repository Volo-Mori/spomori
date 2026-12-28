pub mod auth;
pub mod parsers;
pub mod pathfinder;

use std::sync::Arc;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

use crate::db::{now_ms, playlists_repo, tracks_repo, Database};
use crate::domain::{
    AlbumDetail, ArtistDetail, AuthStatus, HomeShelf, LibrarySyncStats, PlaylistSummary,
    SearchResults, Track,
};
use crate::error::CoreError;
use crate::ports::{CatalogProvider, SecureStore};

pub use auth::SpotifyAuth;
pub use pathfinder::PathfinderClient;

pub struct SpotifyCatalogClient {
    db: Database,
    pub auth: Arc<SpotifyAuth>,
    pub pathfinder: Arc<PathfinderClient>,
}

impl SpotifyCatalogClient {
    pub fn new(db: Database, http: Client, store: Arc<dyn SecureStore>) -> Self {
        let auth = Arc::new(SpotifyAuth::new(http.clone(), db.clone(), store));
        let pathfinder = Arc::new(PathfinderClient::new(http, db.clone(), auth.clone()));
        Self {
            db,
            auth,
            pathfinder,
        }
    }

    pub async fn auth_status_with_profile(&self) -> AuthStatus {
        let mut st = self.auth.status().await;
        if st.authenticated {
            if let Ok(v) = self
                .pathfinder
                .query("profileAttributes", json!({}), true)
                .await
            {
                st.user_name = v
                    .pointer("/data/me/profile/name")
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
                st.user_uri = v
                    .pointer("/data/me/profile/uri")
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
                st.avatar_url = v
                    .pointer("/data/me/profile/avatar/sources/0/url")
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
        }
        st
    }
}

#[async_trait]
impl CatalogProvider for SpotifyCatalogClient {
    async fn home_shelves(&self) -> Result<Vec<HomeShelf>, CoreError> {
        let vars = json!({
            "timeZone": "UTC",
            "sp_t": "",
            "facet": "",
            "sectionItemsLimit": 12,
            "homeEndUserIntegration": "INTEGRATION_WEB_PLAYER",
            "includeHomeChapterVideoCards": false,
            "includeEpisodeContentRatingsV2": false
        });
        let raw = self.pathfinder.query("home", vars, true).await?;
        Ok(parsers::parse_home_shelves(&raw))
    }

    async fn search(&self, query: &str, limit: u32) -> Result<SearchResults, CoreError> {
        let vars = json!({
            "searchTerm": query,
            "offset": 0,
            "limit": limit.clamp(1, 30),
            "numberOfTopResults": 5,
            "includeAudiobooks": false,
            "includeArtistHasConcertsField": false,
            "includePreReleases": false,
            "includeLocalConcertsField": false
        });
        let raw = self.pathfinder.query("searchDesktop", vars, false).await?;
        let res = parsers::parse_search_results(&raw);
        if !res.tracks.is_empty() {
            let tracks = res.tracks.clone();
            let _ = self.db.write(|conn| tracks_repo::upsert_tracks_batch(conn, &tracks, false));
        }
        Ok(res)
    }

    async fn get_playlist(&self, uri: &str) -> Result<(PlaylistSummary, Vec<Track>), CoreError> {
        let mut all_tracks = Vec::new();
        let mut offset = 0u32;
        let page = 100u32;
        let mut summary: Option<PlaylistSummary> = None;

        loop {
            let vars = json!({
                "uri": uri,
                "offset": offset,
                "limit": page,
                "enableWatchFeedEntrypoint": false
            });
            let raw = self.pathfinder.query("fetchPlaylist", vars, false).await?;
            let (sum, batch, total) = parsers::parse_playlist(&raw, uri);
            if summary.is_none() {
                summary = Some(sum);
            }
            let got = batch.len() as u32;
            all_tracks.extend(batch);
            offset += got;
            if got == 0 || offset >= total || offset >= 10_000 {
                break;
            }
        }

        let mut final_sum = summary.ok_or_else(|| CoreError::NotFound(uri.to_string()))?;
        final_sum.track_count = all_tracks.len() as u32;
        let track_uris: Vec<String> = all_tracks.iter().map(|t| t.uri.clone()).collect();
        self.db.write(|conn| {
            tracks_repo::upsert_tracks_batch(conn, &all_tracks, false)?;
            playlists_repo::upsert_playlist(conn, &final_sum, None)?;
            playlists_repo::replace_playlist_items(conn, &final_sum.uri, &track_uris)?;
            Ok(())
        })?;
        Ok((final_sum, all_tracks))
    }

    async fn get_album(&self, uri: &str) -> Result<AlbumDetail, CoreError> {
        let vars = json!({
            "uri": uri,
            "locale": "",
            "offset": 0,
            "limit": 100
        });
        let raw = self.pathfinder.query("getAlbum", vars, false).await?;
        let detail = parsers::parse_album(&raw, uri);
        if !detail.tracks.is_empty() {
            let tracks = detail.tracks.clone();
            let _ = self.db.write(|conn| tracks_repo::upsert_tracks_batch(conn, &tracks, false));
        }
        Ok(detail)
    }

    async fn get_artist(&self, uri: &str) -> Result<ArtistDetail, CoreError> {
        let vars = json!({
            "uri": uri,
            "locale": "",
            "includePrerelease": false
        });
        let raw = self.pathfinder.query("queryArtistOverview", vars, false).await?;
        let detail = parsers::parse_artist(&raw, uri);
        if !detail.top_tracks.is_empty() {
            let tracks = detail.top_tracks.clone();
            let _ = self.db.write(|conn| tracks_repo::upsert_tracks_batch(conn, &tracks, false));
        }
        Ok(detail)
    }

    async fn sync_user_library(&self) -> Result<LibrarySyncStats, CoreError> {
        let mut stats = LibrarySyncStats::default();
        let ts = now_ms();

        // 1. Library V3 (playlists, saved albums, followed artists)
        let lib_vars = json!({
            "filters": [],
            "order": null,
            "textFilter": "",
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
            "limit": 200,
            "offset": 0,
            "flatten": false,
            "expandedFolders": [],
            "folderUri": null,
            "includeFoldersWhenFlattening": true
        });
        if let Ok(raw_lib) = self.pathfinder.query("libraryV3", lib_vars, true).await {
            let (playlists, albums, artists) = parsers::parse_library_v3(&raw_lib, ts);
            stats.playlists = playlists.len() as u32;
            stats.saved_albums = albums.len() as u32;
            stats.followed_artists = artists.len() as u32;
            self.db.write(|conn| {
                for p in &playlists {
                    playlists_repo::upsert_playlist(conn, p, None)?;
                }
                for a in &albums {
                    playlists_repo::upsert_saved_album(conn, a)?;
                }
                for ar in &artists {
                    playlists_repo::upsert_followed_artist(conn, ar)?;
                }
                Ok(())
            })?;
        }

        // 2. Liked Songs (paginated up to 20,000 tracks)
        let mut offset = 0u32;
        let page = 100u32;
        loop {
            let vars = json!({
                "offset": offset,
                "limit": page
            });
            let raw = self.pathfinder.query("fetchLibraryTracks", vars, true).await?;
            let (batch, total) = parsers::parse_library_tracks(&raw);
            let got = batch.len() as u32;
            if got == 0 {
                break;
            }
            self.db.write(|conn| tracks_repo::upsert_tracks_batch(conn, &batch, true))?;
            stats.liked_tracks += got;
            offset += got;
            if offset >= total || offset >= 20_000 {
                break;
            }
        }

        Ok(stats)
    }
}
