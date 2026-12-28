use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::domain::{ArtistRef, MatchCandidate, SearchResults, Track};
use crate::error::CoreError;

/// Pure-Rust, zero-login YouTube Music / YouTube InnerTube search client.
/// Runs with zero `rquickjs` and zero subprocesses — powers Android search & discovery.
pub struct InnerTubeSearchClient {
    http: Client,
}

impl Default for InnerTubeSearchClient {
    fn default() -> Self {
        Self::new()
    }
}

impl InnerTubeSearchClient {
    pub fn new() -> Self {
        let http = crate::http_client_builder()
            .gzip(true)
            .pool_max_idle_per_host(6)
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    pub async fn search_tracks(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Track>, CoreError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        // 1. Try YouTube Music WEB_REMIX (returns clean songs with artwork, artists, duration)
        if let Ok(tracks) = self.search_ytm_web_remix(q, limit).await {
            if !tracks.is_empty() {
                return Ok(tracks);
            }
        }
        // 2. Fallback to standard YouTube InnerTube search
        self.search_youtube_web(q, limit).await
    }

    pub async fn search_catalog(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<SearchResults, CoreError> {
        let tracks = self.search_tracks(query, limit.clamp(1, 25) as usize).await?;
        Ok(SearchResults {
            tracks,
            source: "ytm".into(),
            ..Default::default()
        })
    }

    pub async fn search_candidates(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, CoreError> {
        let tracks = self.search_tracks(query, limit).await?;
        Ok(tracks
            .into_iter()
            .map(|t| MatchCandidate {
                video_id: t.source_id,
                title: t.title,
                artist: t.artists_display,
                album: if t.album_name.is_empty() {
                    None
                } else {
                    Some(t.album_name)
                },
                duration_ms: t.duration_ms,
                is_atv: true,
                thumbnail_url: t.artwork_url,
                score: 0.0,
                duration_delta_ms: 0,
            })
            .collect())
    }

    async fn search_ytm_web_remix(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Track>, CoreError> {
        // params="EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D" filters specifically to Songs on YTM
        let body = serde_json::json!({
            "query": query,
            "params": "EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D",
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20250115.01.00",
                    "hl": "en",
                    "gl": "US"
                }
            }
        });
        let resp = self
            .http
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0.0.0 Mobile Safari/537.36")
            .json(&body)
            .send()
            .await
            .map_err(|e| CoreError::Network(format!("ytm innertube search: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!("ytm search HTTP {}", resp.status())));
        }
        let val: Value = resp
            .json()
            .await
            .map_err(|e| CoreError::Network(format!("ytm search json: {e}")))?;
        Ok(parse_ytm_search_response(&val, limit))
    }

    async fn search_youtube_web(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Track>, CoreError> {
        let body = serde_json::json!({
            "query": query,
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20250115.00.00",
                    "hl": "en",
                    "gl": "US"
                }
            }
        });
        let resp = self
            .http
            .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0.0.0 Mobile Safari/537.36")
            .json(&body)
            .send()
            .await
            .map_err(|e| CoreError::Network(format!("yt innertube search: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!("yt search HTTP {}", resp.status())));
        }
        let val: Value = resp
            .json()
            .await
            .map_err(|e| CoreError::Network(format!("yt search json: {e}")))?;
        Ok(parse_youtube_web_search(&val, limit))
    }
}

pub fn parse_ytm_search_response(val: &Value, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    let mut renderers = Vec::new();
    collect_key_objects(val, "musicResponsiveListItemRenderer", &mut renderers, 0);

    for r in renderers {
        if out.len() >= limit {
            break;
        }
        let Some(video_id) = r
            .pointer("/playlistItemData/videoId")
            .or_else(|| r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };

        let title = r
            .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }

        let runs = r
            .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
            .and_then(|v| v.as_array());
        let mut artist = String::from("YouTube Music");
        let mut duration_ms = 0u64;
        if let Some(arr) = runs {
            if let Some(a) = arr.first().and_then(|x| x.get("text")).and_then(|v| v.as_str()) {
                let t = a.trim();
                if !t.is_empty() && t != "Song" && t != "Video" {
                    artist = t.to_string();
                }
            }
            for item in arr {
                if let Some(txt) = item.get("text").and_then(|v| v.as_str()) {
                    if let Some(d) = parse_duration_ms(txt) {
                        duration_ms = d;
                    }
                }
            }
        }

        let artwork_url = r
            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        out.push(Track {
            uri: format!("ytm:track:{video_id}"),
            source: "ytm".into(),
            source_id: video_id.to_string(),
            title,
            artists: vec![ArtistRef {
                uri: format!("ytm:artist:{}", crate::matcher::normalize::normalize_text(&artist)),
                name: artist.clone(),
            }],
            artists_display: artist,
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
            is_liked: false,
            is_pinned_audio: false,
            matched_video_id: Some(video_id.to_string()),
        });
    }
    out
}

pub fn parse_youtube_web_search(val: &Value, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    let mut renderers = Vec::new();
    collect_key_objects(val, "videoRenderer", &mut renderers, 0);

    for r in renderers {
        if out.len() >= limit {
            break;
        }
        let Some(video_id) = r.get("videoId").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = r
            .pointer("/title/runs/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let artist = r
            .pointer("/ownerText/runs/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("YouTube")
            .trim()
            .to_string();
        let duration_ms = r
            .pointer("/lengthText/simpleText")
            .and_then(|v| v.as_str())
            .and_then(parse_duration_ms)
            .unwrap_or(0);
        let artwork_url = r
            .pointer("/thumbnail/thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        out.push(Track {
            uri: format!("ytm:track:{video_id}"),
            source: "ytm".into(),
            source_id: video_id.to_string(),
            title,
            artists: vec![ArtistRef {
                uri: format!("ytm:artist:{}", crate::matcher::normalize::normalize_text(&artist)),
                name: artist.clone(),
            }],
            artists_display: artist,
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
            is_liked: false,
            is_pinned_audio: false,
            matched_video_id: Some(video_id.to_string()),
        });
    }
    out
}

fn collect_key_objects<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>, depth: usize) {
    if depth > 24 || out.len() >= 60 {
        return;
    }
    match v {
        Value::Object(map) => {
            if let Some(target) = map.get(key) {
                out.push(target);
            }
            for child in map.values() {
                collect_key_objects(child, key, out, depth + 1);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_key_objects(child, key, out, depth + 1);
            }
        }
        _ => {}
    }
}

pub fn parse_duration_ms(s: &str) -> Option<u64> {
    let t = s.trim();
    if !t.contains(':') || !t.chars().all(|c| c.is_ascii_digit() || c == ':') {
        return None;
    }
    let parts: Vec<u64> = t.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [m, sec] => Some((m * 60 + sec) * 1000),
        [h, m, sec] => Some((h * 3600 + m * 60 + sec) * 1000),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_duration_strings() {
        assert_eq!(parse_duration_ms("3:23"), Some(203_000));
        assert_eq!(parse_duration_ms("1:02:05"), Some(3_725_000));
        assert_eq!(parse_duration_ms("Song"), None);
    }

    #[test]
    fn parses_ytm_search_json() {
        let json = serde_json::json!({
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "playlistItemData": { "videoId": "abc123XYZ" },
                    "flexColumns": [
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Duvet" }] } } },
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [
                            { "text": "bôa" }, { "text": " • " }, { "text": "3:23" }
                        ] } } }
                    ],
                    "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                        { "url": "https://lh3.googleusercontent.com/art" }
                    ] } } }
                }
            }]
        });
        let tracks = parse_ytm_search_response(&json, 10);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].uri, "ytm:track:abc123XYZ");
        assert_eq!(tracks[0].title, "Duvet");
        assert_eq!(tracks[0].artists_display, "bôa");
        assert_eq!(tracks[0].duration_ms, 203_000);
        assert_eq!(tracks[0].artwork_url.as_deref(), Some("https://lh3.googleusercontent.com/art"));
    }

    #[test]
    fn parses_youtube_web_fallback_json() {
        let json = serde_json::json!({
            "contents": [{
                "videoRenderer": {
                    "videoId": "vid999",
                    "title": { "runs": [{ "text": "Midnight City" }] },
                    "ownerText": { "runs": [{ "text": "M83" }] },
                    "lengthText": { "simpleText": "4:03" },
                    "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/vid999/hq.jpg" }] }
                }
            }]
        });
        let tracks = parse_youtube_web_search(&json, 10);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].source_id, "vid999");
        assert_eq!(tracks[0].title, "Midnight City");
        assert_eq!(tracks[0].artists_display, "M83");
        assert_eq!(tracks[0].duration_ms, 243_000);
    }
}
