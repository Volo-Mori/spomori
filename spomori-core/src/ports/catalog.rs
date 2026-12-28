use async_trait::async_trait;

use crate::domain::{AlbumDetail, ArtistDetail, HomeShelf, LibrarySyncStats, PlaylistSummary, SearchResults, Track};
use crate::error::CoreError;

#[async_trait]
pub trait CatalogProvider: Send + Sync {
    async fn home_shelves(&self) -> Result<Vec<HomeShelf>, CoreError>;
    async fn search(&self, query: &str, limit: u32) -> Result<SearchResults, CoreError>;
    async fn get_playlist(&self, uri: &str) -> Result<(PlaylistSummary, Vec<Track>), CoreError>;
    async fn get_album(&self, uri: &str) -> Result<AlbumDetail, CoreError>;
    async fn get_artist(&self, uri: &str) -> Result<ArtistDetail, CoreError>;
    async fn sync_user_library(&self) -> Result<LibrarySyncStats, CoreError>;
}
