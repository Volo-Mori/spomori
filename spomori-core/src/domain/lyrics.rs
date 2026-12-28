use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsDoc {
    pub track_uri: String,
    pub synced: bool,
    pub instrumental: bool,
    pub lines: Vec<LyricLine>,
    pub plain_lyrics: Option<String>,
    pub source: String,
}
