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
    PlayCount,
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
pub struct StorageStats {
    pub downloads_bytes: u64,
    pub downloads_count: u32,
    pub temp_cache_bytes: u64,
    pub temp_cache_count: u32,
    pub max_cache_mb: u64,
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
    #[serde(default = "default_true")]
    pub sponsorblock_enabled: bool,
    #[serde(default)]
    pub trim_silence: bool,
    #[serde(default)]
    pub skip_silence: bool,
    #[serde(default)]
    pub discord_rpc_enabled: bool,
    #[serde(default)]
    pub lastfm_enabled: bool,
    #[serde(default)]
    pub listenbrainz_enabled: bool,
    #[serde(default)]
    pub local_music_dirs: Vec<String>,
}

fn default_true() -> bool {
    true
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
            sponsorblock_enabled: true,
            trim_silence: false,
            skip_silence: false,
            discord_rpc_enabled: false,
            lastfm_enabled: false,
            listenbrainz_enabled: false,
            local_music_dirs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannedItem {
    pub kind: String, // "track" | "artist"
    pub item_key: String,
    pub label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenTrackItem {
    pub track_uri: String,
    pub title: String,
    pub artist: String,
    pub artwork_url: Option<String>,
    pub hidden_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupImportReport {
    pub playlists_restored: u32,
    pub hidden_tracks_restored: u32,
    pub removals_restored: u32,
    pub artists_restored: u32,
    pub history_restored: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryTrackItem {
    pub track: Track,
    pub played_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkItem {
    pub id: i64,
    pub track_uri: String,
    pub track_title: String,
    pub artists_display: String,
    pub artwork_url: Option<String>,
    pub position_ms: u64,
    pub note: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeReport {
    pub removed_count: u32,
    pub remaining_count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalScanReport {
    pub folders_scanned: u32,
    pub files_found: u32,
    pub tracks_imported: u32,
    pub errors: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrappedTopTrack {
    pub uri: String,
    pub title: String,
    pub artists_display: String,
    pub artwork_url: Option<String>,
    pub play_count: u32,
    pub listened_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrappedTopArtist {
    pub name: String,
    pub play_count: u32,
    pub listened_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrappedStats {
    pub range: String, // "7d" | "30d" | "all"
    pub total_minutes: u64,
    pub total_plays: u32,
    pub current_streak_days: u32,
    pub hourly_plays: Vec<u32>, // len 24
    pub top_tracks: Vec<WrappedTopTrack>,
    pub top_artists: Vec<WrappedTopArtist>,
    pub most_skipped: Vec<WrappedTopTrack>,
}
