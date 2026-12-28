use serde::{Deserialize, Serialize};

use super::media::Track;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrackScope {
    Liked,
    Playlist { uri: String },
    Album { uri: String },
    History,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortField {
    Position,
    Title,
    Artist,
    Album,
    Duration,
    AddedAt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortDir {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackWindowQuery {
    pub scope: TrackScope,
    pub filter: Option<String>,
    pub sort_by: SortField,
    pub sort_dir: SortDir,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackWindowPage {
    pub total_count: u32,
    pub offset: u32,
    pub items: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub audio_ephemeral_bytes: u64,
    pub audio_pinned_bytes: u64,
    pub artwork_bytes: u64,
    pub total_bytes: u64,
    pub budget_bytes: u64,
    pub pinned_track_count: u32,
    pub cached_track_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub cache_budget_mb: u64,
    pub crossfade_secs: f32,
    pub replaygain_enabled: bool,
    pub ytdlp_path: Option<String>,
    pub minimize_to_tray: bool,
    pub prefer_opus: bool,
    pub auto_heal_pathfinder: bool,
    pub pathfinder_hash_count: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            cache_budget_mb: 2048,
            crossfade_secs: 0.0,
            replaygain_enabled: true,
            ytdlp_path: None,
            minimize_to_tray: true,
            prefer_opus: true,
            auto_heal_pathfinder: true,
            pathfinder_hash_count: 109,
        }
    }
}
