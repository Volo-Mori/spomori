use std::sync::Arc;

use regex::Regex;

use crate::domain::ImportReport;
use crate::error::CoreError;
use crate::ports::CatalogProvider;
use crate::spotify::SpotifyCatalogClient;

pub fn extract_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if let Some(id) = trimmed.strip_prefix("spotify:playlist:") {
        return Some(id.to_string());
    }
    let re = Regex::new(r"open\.spotify\.com/playlist/([A-Za-z0-9]+)").ok()?;
    re.captures(trimmed).map(|c| c[1].to_string())
}

pub async fn import_public_playlist(
    spotify: Arc<SpotifyCatalogClient>,
    url: &str,
) -> Result<ImportReport, CoreError> {
    let id = extract_playlist_id(url)
        .ok_or_else(|| CoreError::InvalidInput("Expected a Spotify playlist URL or URI".into()))?;
    let uri = format!("spotify:playlist:{id}");
    let (_summary, tracks) = spotify.get_playlist(&uri).await?;
    Ok(ImportReport {
        job_id: uuid::Uuid::new_v4().to_string(),
        format: "public_spotify_url".into(),
        playlists_created: 1,
        tracks_imported: tracks.len() as u32,
        liked_tracks_imported: 0,
        skipped: 0,
        warnings: Vec::new(),
    })
}
