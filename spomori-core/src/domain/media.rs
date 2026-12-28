use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRef {
    pub uri: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub uri: String,
    pub source: String,
    pub source_id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub artists_display: String,
    pub album_uri: Option<String>,
    pub album_name: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_ms: u64,
    pub isrc: Option<String>,
    pub explicit: bool,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub loudness_lufs: Option<f32>,
    pub replaygain_db: Option<f32>,
    pub is_liked: bool,
    pub is_pinned_audio: bool,
    pub matched_video_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub uri: String,
    pub source: String,
    pub name: String,
    pub description: String,
    pub owner_name: String,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub track_count: u32,
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAlbum {
    pub uri: String,
    pub name: String,
    pub artists_display: String,
    pub release_date: Option<String>,
    pub total_tracks: u32,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub saved_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowedArtist {
    pub uri: String,
    pub name: String,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub followers: Option<u64>,
    pub followed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub uri: String,
    pub kind: String, // "playlist" | "album" | "artist" | "track"
    pub title: String,
    pub subtitle: String,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeShelf {
    pub id: String,
    pub title: String,
    pub items: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<ShelfItem>,
    pub artists: Vec<ShelfItem>,
    pub playlists: Vec<ShelfItem>,
    pub source: String, // "spotify" | "ytm" | "local"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    pub uri: String,
    pub name: String,
    pub artists: Vec<ArtistRef>,
    pub artists_display: String,
    pub release_date: Option<String>,
    pub copyright: Option<String>,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub total_tracks: u32,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    pub uri: String,
    pub name: String,
    pub artwork_url: Option<String>,
    pub accent_hex: Option<String>,
    pub monthly_listeners: Option<u64>,
    pub followers: Option<u64>,
    pub bio: Option<String>,
    pub top_tracks: Vec<Track>,
    pub albums: Vec<ShelfItem>,
    pub singles: Vec<ShelfItem>,
    pub related_artists: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySyncStats {
    pub liked_tracks: u32,
    pub playlists: u32,
    pub saved_albums: u32,
    pub followed_artists: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub authenticated: bool,
    pub user_name: Option<String>,
    pub user_uri: Option<String>,
    pub avatar_url: Option<String>,
    pub expires_at_unix_ms: Option<i64>,
    pub has_client_token: bool,
}
