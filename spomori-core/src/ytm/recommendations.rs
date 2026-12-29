use std::collections::HashSet;
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::domain::{ArtistRef, Track};
use crate::error::CoreError;
use crate::matcher::normalize::normalize_text;

const MIN_REC_DURATION_MS: u64 = 45_000;
const MAX_REC_DURATION_MS: u64 = 600_000; // 10 min

/// Pure-Rust zero-login YouTube Music recommendation engine.
/// Queries InnerTube `/youtubei/v1/next` (`playlistId = "RDAMVM" + video_id`)
/// using `WEB_REMIX` context, filters out already-present tracks and non-music mixes,
/// and returns clean, deduplicated recommended tracks with pre-populated `yt_video_id`.
pub struct RecommendationsClient {
    http: Client,
}

impl Default for RecommendationsClient {
    fn default() -> Self {
        Self::new()
    }
}

impl RecommendationsClient {
    pub fn new() -> Self {
        let http = crate::http_client_builder()
            .gzip(true)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    pub async fn fetch_radio_next(
        &self,
        video_id: &str,
        limit: usize,
    ) -> Result<Vec<Track>, CoreError> {
        let body = serde_json::json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true,
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20250101.01.00",
                    "hl": "en",
                    "gl": "US"
                }
            }
        });

        let resp = self
            .http
            .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
            .header("Content-Type", "application/json")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
            )
            .json(&body)
            .send()
            .await
            .map_err(|e| CoreError::Network(format!("recommendations /next: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!(
                "recommendations /next HTTP {}",
                resp.status()
            )));
        }

        let json: Value = resp
            .json()
            .await
            .map_err(|e| CoreError::Network(format!("recommendations json: {e}")))?;
        Ok(parse_next_radio_tracks(&json, limit))
    }
}

/// Parses InnerTube `/youtubei/v1/next` `playlistPanelVideoRenderer` entries into `Track` items.
pub fn parse_next_radio_tracks(json: &Value, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();
    collect_panel_videos(json, &mut seen_ids, &mut out, limit);
    out
}

fn collect_panel_videos(
    val: &Value,
    seen_ids: &mut HashSet<String>,
    out: &mut Vec<Track>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(renderer) = map.get("playlistPanelVideoRenderer")
                && let Some(track) = parse_panel_renderer(renderer)
                && seen_ids.insert(track.source_id.clone())
            {
                out.push(track);
                if out.len() >= limit {
                    return;
                }
            }
            for v in map.values() {
                collect_panel_videos(v, seen_ids, out, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_panel_videos(v, seen_ids, out, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn parse_panel_renderer(r: &Value) -> Option<Track> {
    let video_id = r.get("videoId")?.as_str()?.trim();
    if video_id.is_empty() {
        return None;
    }
    let title = r
        .get("title")
        .and_then(|t| t.get("runs"))
        .and_then(|runs| runs.get(0))
        .and_then(|run| run.get("text"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let mut artists = Vec::new();
    if let Some(runs) = r
        .get("shortBylineText")
        .or_else(|| r.get("longBylineText"))
        .and_then(|t| t.get("runs"))
        .and_then(|a| a.as_array())
    {
        for run in runs {
            let txt = run.get("text").and_then(|s| s.as_str()).unwrap_or("").trim();
            if txt.is_empty() || txt == "•" || txt == "," || txt == "&" {
                continue;
            }
            // Stop at album/view metadata after bullet separator
            if txt.contains("views") || txt.contains("likes") {
                break;
            }
            let browse_id = run
                .get("navigationEndpoint")
                .and_then(|n| n.get("browseEndpoint"))
                .and_then(|b| b.get("browseId"))
                .and_then(|s| s.as_str())
                .unwrap_or("");
            if !browse_id.is_empty() && browse_id.starts_with("UC") {
                artists.push(ArtistRef {
                    uri: format!("ytm:artist:{browse_id}"),
                    name: txt.to_string(),
                });
            } else if artists.is_empty() {
                artists.push(ArtistRef {
                    uri: "ytm:artist:unknown".into(),
                    name: txt.to_string(),
                });
                break;
            } else {
                break;
            }
        }
    }
    let artists_display = artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let duration_ms = r
        .get("lengthText")
        .and_then(|t| t.get("runs"))
        .and_then(|runs| runs.get(0))
        .and_then(|run| run.get("text"))
        .and_then(|s| s.as_str())
        .map(parse_duration_ms)
        .unwrap_or(0);

    let artwork_url = r
        .get("thumbnail")
        .and_then(|t| t.get("thumbnails"))
        .and_then(|a| a.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|s| s.as_str())
        .map(str::to_string);

    Some(Track {
        uri: format!("ytm:track:{video_id}"),
        source: "ytm".into(),
        source_id: video_id.to_string(),
        title: title.to_string(),
        artists,
        artists_display,
        album_uri: None,
        album_name: String::new(),
        track_number: None,
        disc_number: None,
        duration_ms,
        isrc: None,
        explicit: false,
        artwork_url,
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        matched_video_id: Some(video_id.to_string()),
        is_liked: false,
        is_pinned_audio: false,
    })
}

fn parse_duration_ms(s: &str) -> u64 {
    let parts: Vec<u64> = s
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<u64>().ok())
        .collect();
    match parts.as_slice() {
        [m, sec] => (m * 60 + sec) * 1000,
        [h, m, sec] => (h * 3600 + m * 60 + sec) * 1000,
        _ => 0,
    }
}

/// Deduplicates candidate recommendations against existing playlist tracks
/// by URI, video ID, and normalized `(title, primary_artist)`, and filters out
/// non-music/mix durations (`< 45s` or `> 10 min`).
pub fn filter_recommendations(
    candidates: Vec<Track>,
    existing_tracks: &[Track],
    limit: usize,
) -> Vec<Track> {
    let mut blocked_uris = HashSet::new();
    let mut blocked_vids = HashSet::new();
    let mut blocked_keys = HashSet::new();

    for t in existing_tracks {
        blocked_uris.insert(t.uri.clone());
        if let Some(ref vid) = t.matched_video_id {
            blocked_vids.insert(vid.clone());
        }
        blocked_keys.insert(track_dedupe_key(&t.title, &t.artists_display));
    }

    let mut out = Vec::new();
    for c in candidates {
        if c.duration_ms > 0
            && (c.duration_ms < MIN_REC_DURATION_MS || c.duration_ms > MAX_REC_DURATION_MS)
        {
            continue;
        }
        if blocked_uris.contains(&c.uri) || blocked_vids.contains(&c.source_id) {
            continue;
        }
        let key = track_dedupe_key(&c.title, &c.artists_display);
        if !blocked_keys.insert(key) {
            continue;
        }
        blocked_uris.insert(c.uri.clone());
        blocked_vids.insert(c.source_id.clone());
        out.push(c);
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn track_dedupe_key(title: &str, artists_display: &str) -> (String, String) {
    let primary = artists_display
        .split([',', '&'])
        .next()
        .unwrap_or("")
        .trim();
    (normalize_text(title), normalize_text(primary))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_track(uri: &str, vid: &str, title: &str, artist: &str, dur_ms: u64) -> Track {
        Track {
            uri: uri.into(),
            source: "ytm".into(),
            source_id: vid.into(),
            title: title.into(),
            artists: vec![],
            artists_display: artist.into(),
            album_uri: None,
            album_name: String::new(),
            track_number: None,
            disc_number: None,
            duration_ms: dur_ms,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            matched_video_id: Some(vid.into()),
            is_liked: false,
            is_pinned_audio: false,
        }
    }

    #[test]
    fn parses_next_radio_fixture_and_filters_dupes_and_long_mixes() {
        let fixture = serde_json::json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "musicQueueRenderer": {
                                            "content": {
                                                "playlistPanelRenderer": {
                                                    "contents": [
                                                        {
                                                            "playlistPanelVideoRenderer": {
                                                                "videoId": "vid_existing",
                                                                "title": { "runs": [{ "text": "Duvet" }] },
                                                                "shortBylineText": { "runs": [{ "text": "bôa" }] },
                                                                "lengthText": { "runs": [{ "text": "3:23" }] },
                                                                "thumbnail": { "thumbnails": [{ "url": "https://img/duvet.jpg" }] }
                                                            }
                                                        },
                                                        {
                                                            "playlistPanelVideoRenderer": {
                                                                "videoId": "vid_short",
                                                                "title": { "runs": [{ "text": "Intro Skit" }] },
                                                                "shortBylineText": { "runs": [{ "text": "Artist" }] },
                                                                "lengthText": { "runs": [{ "text": "0:25" }] }
                                                            }
                                                        },
                                                        {
                                                            "playlistPanelVideoRenderer": {
                                                                "videoId": "vid_long",
                                                                "title": { "runs": [{ "text": "1 Hour Lo-Fi Mix" }] },
                                                                "shortBylineText": { "runs": [{ "text": "Mixes" }] },
                                                                "lengthText": { "runs": [{ "text": "1:00:00" }] }
                                                            }
                                                        },
                                                        {
                                                            "playlistPanelVideoRenderer": {
                                                                "videoId": "vid_good",
                                                                "title": { "runs": [{ "text": "Lovers Rock" }] },
                                                                "shortBylineText": { "runs": [{ "text": "TV Girl", "navigationEndpoint": { "browseEndpoint": { "browseId": "UC123" } } }] },
                                                                "lengthText": { "runs": [{ "text": "3:33" }] },
                                                                "thumbnail": { "thumbnails": [{ "url": "https://img/tvgirl.jpg" }] }
                                                            }
                                                        }
                                                    ]
                                                }
                                            }
                                        }
                                    }
                                }
                            }]
                        }
                    }
                }
            }
        });

        let parsed = parse_next_radio_tracks(&fixture, 12);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[3].title, "Lovers Rock");
        assert_eq!(parsed[3].duration_ms, 213_000);
        assert_eq!(parsed[3].artwork_url.as_deref(), Some("https://img/tvgirl.jpg"));

        let existing = vec![mock_track("spotify:track:1", "vid_other", "Duvet", "bôa", 203_000)];
        let filtered = filter_recommendations(parsed, &existing, 12);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].source_id, "vid_good");
    }

    #[test]
    fn duration_parser_handles_mm_ss_and_hh_mm_ss() {
        assert_eq!(parse_duration_ms("3:23"), 203_000);
        assert_eq!(parse_duration_ms("1:02:03"), 3_723_000);
        assert_eq!(parse_duration_ms("invalid"), 0);
    }
}
