use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use crate::db::{playlists_repo, tracks_repo, Database};
use crate::domain::{ArtistRef, ImportReport, PlaylistSummary, Track};
use crate::error::CoreError;

#[derive(Deserialize)]
struct GdprPlaylistsFile {
    playlists: Vec<GdprPlaylist>,
}

#[derive(Deserialize)]
struct GdprPlaylist {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    items: Vec<GdprPlaylistItem>,
}

#[derive(Deserialize)]
struct GdprPlaylistItem {
    track: Option<GdprTrack>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GdprTrack {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    album_name: String,
    #[serde(default)]
    track_uri: String,
}

#[derive(Deserialize)]
struct GdprYourLibrary {
    #[serde(default)]
    tracks: Vec<GdprLibraryTrack>,
}

#[derive(Deserialize)]
struct GdprLibraryTrack {
    artist: String,
    album: String,
    track: String,
    uri: String,
}

fn gdpr_track(uri: String, title: String, artist: String, album: String, liked: bool) -> Track {
    let source_id = uri.rsplit(':').next().unwrap_or(&uri).to_string();
    Track {
        uri: if uri.is_empty() {
            format!("local:track:{}", uuid::Uuid::new_v4().simple())
        } else {
            uri
        },
        source: "import".into(),
        source_id,
        title,
        artists: vec![ArtistRef {
            uri: String::new(),
            name: artist.clone(),
        }],
        artists_display: artist,
        album_uri: None,
        album_name: album,
        track_number: None,
        disc_number: None,
        duration_ms: 0,
        isrc: None,
        explicit: false,
        artwork_url: None,
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: liked,
        is_pinned_audio: false,
        matched_video_id: None,
    }
}

pub fn import_gdpr_zip(db: &Database, path: &Path) -> Result<ImportReport, CoreError> {
    let mut report = ImportReport {
        job_id: uuid::Uuid::new_v4().to_string(),
        format: "spotify_gdpr_zip".into(),
        playlists_created: 0,
        tracks_imported: 0,
        liked_tracks_imported: 0,
        skipped: 0,
        warnings: Vec::new(),
    };

    let file = std::fs::File::open(path)
        .map_err(|e| CoreError::Import(format!("open gdpr zip: {e}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| CoreError::Import(format!("invalid gdpr zip: {e}")))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| CoreError::Import(e.to_string()))?;
        let fname = entry
            .name()
            .map_err(|e| CoreError::Import(e.to_string()))?
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();

        if fname.eq_ignore_ascii_case("YourLibrary.json") {
            let mut buf = String::new();
            entry
                .read_to_string(&mut buf)
                .map_err(|e| CoreError::Import(e.to_string()))?;
            if let Ok(lib) = serde_json::from_str::<GdprYourLibrary>(&buf) {
                let tracks: Vec<Track> = lib
                    .tracks
                    .into_iter()
                    .map(|t| gdpr_track(t.uri, t.track, t.artist, t.album, true))
                    .collect();
                let count = tracks.len() as u32;
                db.write(|conn| tracks_repo::upsert_tracks_batch(conn, &tracks, true))?;
                report.liked_tracks_imported += count;
                report.tracks_imported += count;
            } else {
                report.warnings.push("Failed to parse YourLibrary.json".into());
            }
        } else if fname.starts_with("Playlist") && fname.ends_with(".json") {
            let mut buf = String::new();
            entry
                .read_to_string(&mut buf)
                .map_err(|e| CoreError::Import(e.to_string()))?;
            if let Ok(pl_file) = serde_json::from_str::<GdprPlaylistsFile>(&buf) {
                for pl in pl_file.playlists {
                    let tracks: Vec<Track> = pl
                        .items
                        .into_iter()
                        .filter_map(|item| item.track)
                        .map(|t| gdpr_track(t.track_uri, t.track_name, t.artist_name, t.album_name, false))
                        .collect();
                    if tracks.is_empty() {
                        continue;
                    }
                    let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                    let summary = PlaylistSummary {
                        uri: format!("spomori:playlist:{}", uuid::Uuid::new_v4().simple()),
                        source: "import".into(),
                        name: pl.name,
                        description: pl.description.unwrap_or_else(|| "Imported from Spotify Data Export".into()),
                        owner_name: "Imported".into(),
                        artwork_url: None,
                        accent_hex: None,
                        track_count: uris.len() as u32,
                        is_pinned: false,
                    };
                    db.write(|conn| {
                        tracks_repo::upsert_tracks_batch(conn, &tracks, false)?;
                        playlists_repo::upsert_playlist(conn, &summary, None)?;
                        playlists_repo::replace_playlist_items(conn, &summary.uri, &uris)?;
                        Ok(())
                    })?;
                    report.playlists_created += 1;
                    report.tracks_imported += tracks.len() as u32;
                }
            } else {
                report.warnings.push(format!("Failed to parse {fname}"));
            }
        }
    }

    Ok(report)
}
