use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub job_id: String,
    pub format: String,
    pub playlists_created: u32,
    pub tracks_imported: u32,
    pub liked_tracks_imported: u32,
    pub skipped: u32,
    pub warnings: Vec<String>,
}
