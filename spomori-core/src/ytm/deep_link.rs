use reqwest::Client;
use serde_json::Value;

use crate::domain::{ArtistRef, Track};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkTarget {
    YouTubeVideo(String),
    SpotifyTrack(String),
}

/// Parses a shared URL or text snippet (from Android `ACTION_SEND` / `ACTION_VIEW`)
/// into a playable YouTube video ID or Spotify track ID.
pub fn parse_shared_url(input: &str) -> Option<DeepLinkTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Handle direct spotify:track:<id> URI
    if let Some(id) = trimmed.strip_prefix("spotify:track:") {
        let clean = take_id_chars(id);
        if is_valid_spotify_id(&clean) {
            return Some(DeepLinkTarget::SpotifyTrack(clean));
        }
    }

    // Extract the first URL token if the user shared text like "Listen: https://youtu.be/..."
    for token in trimmed.split_whitespace() {
        let candidate = token.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | ',' | ';'));
        if let Some(target) = parse_single_url(candidate) {
            return Some(target);
        }
    }

    parse_single_url(trimmed)
}

fn parse_single_url(raw: &str) -> Option<DeepLinkTarget> {
    let normalized = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else if raw.starts_with("open.spotify.com/")
        || raw.starts_with("youtu.be/")
        || raw.starts_with("youtube.com/")
        || raw.starts_with("www.youtube.com/")
        || raw.starts_with("music.youtube.com/")
    {
        format!("https://{raw}")
    } else {
        return None;
    };

    let without_scheme = normalized
        .strip_prefix("https://")
        .or_else(|| normalized.strip_prefix("http://"))?;
    let slash = without_scheme.find('/')?;
    let (host_raw, rest) = (&without_scheme[..slash], &without_scheme[slash + 1..]);
    let host = host_raw.to_ascii_lowercase();
    let (path, query) = match rest.find('?') {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };
    let path = path.split('#').next().unwrap_or(path);

    if host == "open.spotify.com" {
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        // Supports /track/<id> and /intl-en/track/<id>
        for i in 0..segs.len() {
            if segs[i] == "track"
                && let Some(raw_id) = segs.get(i + 1)
            {
                let id = take_id_chars(raw_id);
                if is_valid_spotify_id(&id) {
                    return Some(DeepLinkTarget::SpotifyTrack(id));
                }
            }
        }
        return None;
    }

    if host == "youtu.be" {
        let id = take_yt_id(path.split('/').next().unwrap_or(""));
        if id.len() >= 6 {
            return Some(DeepLinkTarget::YouTubeVideo(id));
        }
        return None;
    }

    if matches!(
        host.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
    ) {
        if let Some(q) = query {
            let q = q.split('#').next().unwrap_or(q);
            for pair in q.split('&') {
                if let Some(val) = pair.strip_prefix("v=") {
                    let id = take_yt_id(val);
                    if id.len() >= 6 {
                        return Some(DeepLinkTarget::YouTubeVideo(id));
                    }
                }
            }
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 2 && matches!(segs[0], "shorts" | "embed" | "live") {
            let id = take_yt_id(segs[1]);
            if id.len() >= 6 {
                return Some(DeepLinkTarget::YouTubeVideo(id));
            }
        }
    }

    None
}

fn take_id_chars(s: &str) -> String {
    s.chars().take_while(|c| c.is_ascii_alphanumeric()).collect()
}

fn take_yt_id(s: &str) -> String {
    s.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn is_valid_spotify_id(id: &str) -> bool {
    id.len() >= 10 && id.len() <= 32
}

/// Fetches lightweight metadata for a YouTube video via InnerTube WEB_REMIX `/player`.
pub async fn fetch_yt_track_metadata(http: &Client, video_id: &str) -> Option<Track> {
    let body = serde_json::json!({
        "videoId": video_id,
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250101.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    let resp = http
        .post("https://music.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let vd = val.get("videoDetails")?;
    let title = vd.get("title")?.as_str()?.trim().to_string();
    let author = vd
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("YouTube")
        .trim()
        .to_string();
    let dur_ms = vd
        .get("lengthSeconds")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .map(|s| s * 1000)
        .unwrap_or(0);
    let art = vd
        .get("thumbnail")
        .and_then(|t| t.get("thumbnails"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(String::from);

    Some(Track {
        uri: format!("ytm:track:{video_id}"),
        source: "ytm".into(),
        source_id: video_id.to_string(),
        title,
        artists: vec![ArtistRef {
            uri: format!("name:{author}"),
            name: author.clone(),
        }],
        artists_display: author,
        album_uri: None,
        album_name: String::new(),
        track_number: None,
        disc_number: None,
        duration_ms: dur_ms,
        isrc: None,
        explicit: false,
        artwork_url: art,
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: false,
        is_pinned_audio: false,
        matched_video_id: Some(video_id.to_string()),
    })
}

/// Fetches unauthenticated Spotify track title/thumbnail via oEmbed.
pub async fn fetch_spotify_oembed(http: &Client, track_id: &str) -> Option<(String, Option<String>)> {
    let url = format!(
        "https://open.spotify.com/oembed?url={}",
        urlencoding::encode(&format!("https://open.spotify.com/track/{track_id}"))
    );
    let resp = http.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let title = val.get("title")?.as_str()?.trim().to_string();
    let thumb = val
        .get("thumbnail_url")
        .and_then(Value::as_str)
        .map(String::from);
    Some((title, thumb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_shared_urls() {
        assert_eq!(
            parse_shared_url("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc123"),
            Some(DeepLinkTarget::SpotifyTrack("4cOdK2wGLETKBW3PvgPWqT".into()))
        );
        assert_eq!(
            parse_shared_url("https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT"),
            Some(DeepLinkTarget::SpotifyTrack("4cOdK2wGLETKBW3PvgPWqT".into()))
        );
        assert_eq!(
            parse_shared_url("https://youtu.be/dQw4w9WgXcQ?si=xyz"),
            Some(DeepLinkTarget::YouTubeVideo("dQw4w9WgXcQ".into()))
        );
        assert_eq!(
            parse_shared_url("https://music.youtube.com/watch?v=3GTtmpnWYIM&feature=share"),
            Some(DeepLinkTarget::YouTubeVideo("3GTtmpnWYIM".into()))
        );
        assert_eq!(
            parse_shared_url("Listen to this! https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s"),
            Some(DeepLinkTarget::YouTubeVideo("dQw4w9WgXcQ".into()))
        );
        assert_eq!(parse_shared_url("https://example.com/not-music"), None);
    }
}
