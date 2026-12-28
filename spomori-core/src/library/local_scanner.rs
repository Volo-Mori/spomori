use std::fs::File;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};
use symphonia_core::formats::probe::Hint;
use symphonia_core::formats::{FormatOptions, TrackType};
use symphonia_core::io::MediaSourceStream;
use symphonia_core::meta::{MetadataOptions, StandardTag};

use crate::audio::decoder::build_probe;
use crate::db::{tracks_repo, Database};
use crate::domain::{ArtistRef, LocalScanReport, Track};
use crate::error::CoreError;

const SUPPORTED_EXTS: &[&str] = &["flac", "mp3", "opus", "ogg", "m4a", "wav"];

pub fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| {
            let low = s.to_ascii_lowercase();
            SUPPORTED_EXTS.contains(&low.as_str())
        })
        .unwrap_or(false)
}

pub fn local_track_uri(path: &Path) -> String {
    let mut hasher = Sha1::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("local://{}", &digest[..16])
}

/// Recursively collects audio files under `root` without adding any external walkdir crate.
fn collect_audio_files(root: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_audio_files(&p, out, depth + 1);
        } else if is_supported_audio(&p) {
            out.push(p);
        }
    }
}

/// Probes metadata via `symphonia` (falls back gracefully to filename parsing).
pub fn probe_local_track(path: &Path) -> Track {
    let uri = local_track_uri(path);
    let abs_path = path.to_string_lossy().to_string();
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track")
        .to_string();

    let (mut title, mut artist) = parse_filename_artist_title(&fallback_title);
    let mut album_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Local Music")
        .to_string();
    let mut track_number: Option<u32> = None;
    let mut duration_ms: u64 = 0;

    if let Ok(file) = File::open(path) {
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        if let Ok(mut probed) =
            build_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        {
            if let Some(t) = probed.default_track(TrackType::Audio) {
                if let (Some(dur), Some(tb)) = (t.duration, t.time_base) {
                    if let Some(d) = tb.calc_duration(dur) {
                        duration_ms = (d.as_secs_f64() * 1000.0).round() as u64;
                    }
                }
            }
            if let Some(meta) = probed.metadata().current() {
                for tag in &meta.media.tags {
                    if let Some(std_tag) = &tag.std {
                        match std_tag {
                            StandardTag::TrackTitle(v) if !v.trim().is_empty() => {
                                title = v.trim().to_string();
                            }
                            StandardTag::Artist(v) | StandardTag::AlbumArtist(v)
                                if !v.trim().is_empty() =>
                            {
                                artist = v.trim().to_string();
                            }
                            StandardTag::Album(v) if !v.trim().is_empty() => {
                                album_name = v.trim().to_string();
                            }
                            StandardTag::TrackNumber(n) => {
                                track_number = Some(*n as u32);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    Track {
        uri,
        source: "local".into(),
        source_id: abs_path,
        title,
        artists: vec![ArtistRef {
            uri: format!("local:artist:{}", crate::matcher::normalize::normalize_text(&artist)),
            name: artist.clone(),
        }],
        artists_display: artist,
        album_uri: None,
        album_name,
        track_number,
        disc_number: Some(1),
        duration_ms,
        isrc: None,
        explicit: false,
        artwork_url: None,
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: false,
        is_pinned_audio: true,
        matched_video_id: None,
    }
}

fn parse_filename_artist_title(stem: &str) -> (String, String) {
    if let Some((a, t)) = stem.split_once(" - ") {
        let artist = a.trim();
        let title = t.trim();
        if !artist.is_empty() && !title.is_empty() {
            return (title.to_string(), artist.to_string());
        }
    }
    (stem.trim().to_string(), "Local Artist".to_string())
}

pub fn scan_local_folders(db: &Database, dirs: &[String]) -> Result<LocalScanReport, CoreError> {
    let mut report = LocalScanReport::default();
    let mut files = Vec::new();
    for dir in dirs {
        let p = Path::new(dir.trim());
        if p.exists() && p.is_dir() {
            report.folders_scanned += 1;
            collect_audio_files(p, &mut files, 0);
        } else {
            report.errors += 1;
        }
    }
    report.files_found = files.len() as u32;
    let tracks: Vec<Track> = files.iter().map(|p| probe_local_track(p)).collect();
    if !tracks.is_empty() {
        db.write(|c| tracks_repo::upsert_tracks_batch(c, &tracks, false))?;
        report.tracks_imported = tracks.len() as u32;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_artist_title_from_filename() {
        let (t, a) = parse_filename_artist_title("Daft Punk - Instant Crush");
        assert_eq!(a, "Daft Punk");
        assert_eq!(t, "Instant Crush");

        let (t2, a2) = parse_filename_artist_title("SoloTrack");
        assert_eq!(a2, "Local Artist");
        assert_eq!(t2, "SoloTrack");
    }

    #[test]
    fn supports_expected_audio_extensions() {
        assert!(is_supported_audio(Path::new("a.flac")));
        assert!(is_supported_audio(Path::new("b.MP3")));
        assert!(is_supported_audio(Path::new("c.opus")));
        assert!(is_supported_audio(Path::new("d.ogg")));
        assert!(is_supported_audio(Path::new("e.m4a")));
        assert!(is_supported_audio(Path::new("f.wav")));
        assert!(!is_supported_audio(Path::new("g.txt")));
    }
}
