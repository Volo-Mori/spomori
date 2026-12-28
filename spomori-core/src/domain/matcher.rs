use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchCandidate {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub is_atv: bool,
    pub thumbnail_url: Option<String>,
    pub score: f32,
    pub duration_delta_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMatch {
    pub track_uri: String,
    pub ytm_video_id: String,
    pub matched_title: String,
    pub matched_artist: String,
    pub matched_duration_ms: u64,
    pub is_atv: bool,
    pub confidence: f32,
    pub match_method: String,
    pub is_manual_pin: bool,
    pub verified_at: i64,
}

#[derive(Debug, Clone)]
pub struct ResolvedStream {
    pub video_id: String,
    pub url: String,
    pub mime_type: String,
    pub content_length: Option<u64>,
    pub bitrate_kbps: u32,
    pub itag: Option<u32>,
    pub loudness_db: Option<f32>,
    pub expires_at_unix_ms: i64,
    pub source_backend: &'static str,
}
