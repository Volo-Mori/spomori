use std::io::Read;
use std::path::Path;

use crate::db::{playlists_repo, tracks_repo, Database};
use crate::domain::{ArtistRef, ImportReport, PlaylistSummary, Track};
use crate::error::CoreError;

fn make_track(
    uri: String,
    title: String,
    artists_str: String,
    album_name: String,
    duration_ms: u64,
    isrc: Option<String>,
    explicit: bool,
) -> Track {
    let source_id = uri.rsplit(':').next().unwrap_or(&uri).to_string();
    let artists: Vec<ArtistRef> = artists_str
        .split([';', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|name| ArtistRef {
            uri: String::new(),
            name: name.to_string(),
        })
        .collect();
    let artists_display = artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Track {
        uri,
        source: "import".into(),
        source_id,
        title,
        artists,
        artists_display,
        album_uri: None,
        album_name,
        track_number: None,
        disc_number: None,
        duration_ms,
        isrc,
        explicit,
        artwork_url: None,
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: false,
        is_pinned_audio: false,
        matched_video_id: None,
    }
}

pub fn import_exportify_path(db: &Database, path: &Path) -> Result<ImportReport, CoreError> {
    let mut report = ImportReport {
        job_id: uuid::Uuid::new_v4().to_string(),
        format: "exportify".into(),
        playlists_created: 0,
        tracks_imported: 0,
        liked_tracks_imported: 0,
        skipped: 0,
        warnings: Vec::new(),
    };

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "zip" {
        let file = std::fs::File::open(path)
            .map_err(|e| CoreError::Import(format!("open zip failed: {e}")))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| CoreError::Import(format!("invalid zip: {e}")))?;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| CoreError::Import(e.to_string()))?;
            let name = entry
                .name()
                .map_err(|e| CoreError::Import(e.to_string()))?
                .to_string();
            if name.to_ascii_lowercase().ends_with(".csv") {
                let mut buf = Vec::new();
                entry
                    .read_to_end(&mut buf)
                    .map_err(|e| CoreError::Import(e.to_string()))?;
                let pl_name = Path::new(&name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported Playlist")
                    .replace('_', " ");
                import_csv_bytes(db, &pl_name, &buf, &mut report)?;
            }
        }
    } else {
        let buf = std::fs::read(path)
            .map_err(|e| CoreError::Import(format!("read csv failed: {e}")))?;
        let pl_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported Playlist")
            .replace('_', " ");
        import_csv_bytes(db, &pl_name, &buf, &mut report)?;
    }

    Ok(report)
}

pub fn import_csv_bytes(
    db: &Database,
    playlist_name: &str,
    bytes: &[u8],
    report: &mut ImportReport,
) -> Result<(), CoreError> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(bytes);
    let headers = rdr
        .headers()
        .map_err(|e| CoreError::Import(format!("csv headers: {e}")))?
        .clone();

    let col = |names: &[&str]| -> Option<usize> {
        headers.iter().position(|h| {
            let clean = h.trim_start_matches('\u{feff}').to_ascii_lowercase();
            names.iter().any(|n| clean == *n)
        })
    };

    let idx_uri = col(&["track uri", "uri", "spotify uri"]);
    let idx_title = col(&["track name", "title", "name"]);
    let idx_artist = col(&["artist name(s)", "artist name", "artists", "artist"]);
    let idx_album = col(&["album name", "album"]);
    let idx_dur = col(&["duration (ms)", "duration ms", "duration"]);
    let idx_isrc = col(&["isrc"]);
    let idx_explicit = col(&["explicit"]);

    let Some(title_i) = idx_title else {
        return Err(CoreError::Import("CSV missing 'Track Name' column".into()));
    };

    let mut tracks = Vec::new();
    for rec in rdr.records() {
        let Ok(row) = rec else {
            report.skipped += 1;
            continue;
        };
        let title = row.get(title_i).unwrap_or("").trim().to_string();
        if title.is_empty() {
            report.skipped += 1;
            continue;
        }
        let artist = idx_artist
            .and_then(|i| row.get(i))
            .unwrap_or("")
            .trim()
            .to_string();
        let album = idx_album
            .and_then(|i| row.get(i))
            .unwrap_or("")
            .trim()
            .to_string();
        let uri = idx_uri
            .and_then(|i| row.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let id = uuid::Uuid::new_v4().simple().to_string();
                format!("local:track:{id}")
            });
        let dur_ms = idx_dur
            .and_then(|i| row.get(i))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let isrc = idx_isrc
            .and_then(|i| row.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let explicit = idx_explicit
            .and_then(|i| row.get(i))
            .map(|s| s.eq_ignore_ascii_case("true") || s == "1")
            .unwrap_or(false);

        tracks.push(make_track(uri, title, artist, album, dur_ms, isrc, explicit));
    }

    if tracks.is_empty() {
        report.warnings.push(format!("No tracks found in '{playlist_name}'"));
        return Ok(());
    }

    let is_liked = playlist_name.eq_ignore_ascii_case("liked songs")
        || playlist_name.eq_ignore_ascii_case("your library");
    let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();

    db.write(|conn| {
        tracks_repo::upsert_tracks_batch(conn, &tracks, is_liked)?;
        if !is_liked {
            let pl = PlaylistSummary {
                uri: format!("spomori:playlist:{}", uuid::Uuid::new_v4().simple()),
                source: "import".into(),
                name: playlist_name.to_string(),
                description: "Imported via Exportify".into(),
                owner_name: "Imported".into(),
                artwork_url: None,
                accent_hex: None,
                track_count: uris.len() as u32,
                is_pinned: false,
            };
            playlists_repo::upsert_playlist(conn, &pl, None)?;
            playlists_repo::replace_playlist_items(conn, &pl.uri, &uris)?;
            report.playlists_created += 1;
        } else {
            report.liked_tracks_imported += tracks.len() as u32;
        }
        Ok(())
    })?;

    report.tracks_imported += tracks.len() as u32;
    Ok(())
}
