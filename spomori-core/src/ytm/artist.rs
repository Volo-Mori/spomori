use std::time::Duration;

use reqwest::Client;
use serde_json::{json, Value};

use crate::domain::{ArtistDetail, ArtistRef, ShelfItem, Track};
use crate::error::CoreError;

/// Extracts the primary artist name from multi-artist credits like
/// `"Powfu, beabadoobee"`, `"Gotye feat. Kimbra"`, or `"Artist A & Artist B"`.
pub fn split_primary_artist(credit: &str) -> String {
    let trimmed = credit.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut cut = trimmed.len();
    for sep in [", ", " feat. ", " ft. ", " featuring ", " x ", " & "] {
        if let Some(pos) = lower.find(sep)
            && pos > 0
            && pos < cut
        {
            cut = pos;
        }
    }
    trimmed[..cut].trim().to_string()
}

/// Pure-Rust zero-login universal artist fetcher using YouTube Music InnerTube `WEB_REMIX`.
pub struct ArtistClient {
    http: Client,
}

impl Default for ArtistClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtistClient {
    pub fn new() -> Self {
        let http = crate::http_client_builder()
            .gzip(true)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .timeout(Duration::from_secs(7))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    pub async fn fetch_artist_profile(
        &self,
        artist_name_or_id: &str,
    ) -> Result<ArtistDetail, CoreError> {
        let raw_key = artist_name_or_id.trim();
        if raw_key.is_empty() {
            return Err(CoreError::InvalidInput("empty artist identifier".into()));
        }

        let (browse_id, fallback_name) = if raw_key.starts_with("UC") && raw_key.len() >= 16 {
            (raw_key.to_string(), raw_key.to_string())
        } else {
            let primary = split_primary_artist(raw_key);
            let id = self.search_artist_browse_id(&primary).await?;
            (id, primary)
        };

        let body = json!({
            "browseId": browse_id,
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
            .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
            .header("User-Agent", "Mozilla/5.0")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!(
                "YTM artist browse returned HTTP {}",
                resp.status().as_u16()
            )));
        }

        let json: Value = resp.json().await?;
        Ok(parse_artist_browse(&json, &browse_id, &fallback_name))
    }

    async fn search_artist_browse_id(&self, name: &str) -> Result<String, CoreError> {
        let body = json!({
            "query": name,
            "params": "EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D",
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
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("User-Agent", "Mozilla/5.0")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!(
                "YTM artist search returned HTTP {}",
                resp.status().as_u16()
            )));
        }

        let json: Value = resp.json().await?;
        extract_first_uc_browse_id(&json)
            .ok_or_else(|| CoreError::NotFound(format!("Artist not found: {name}")))
    }
}

fn runs_text(v: &Value) -> String {
    v.get("runs")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .or_else(|| v.get("simpleText").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_default()
}

fn best_thumb(v: &Value) -> Option<String> {
    v.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| v.pointer("/musicImmersiveHeaderRenderer/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"))
        .or_else(|| v.pointer("/thumbnails"))
        .and_then(|t| t.as_array())
        .and_then(|arr| arr.last())
        .and_then(|item| item.get("url"))
        .and_then(|u| u.as_str())
        .map(String::from)
}

fn extract_first_uc_browse_id(root: &Value) -> Option<String> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(id) = node.get("browseId").and_then(|b| b.as_str())
            && id.starts_with("UC")
            && id.len() >= 16
        {
            return Some(id.to_string());
        }
        match node {
            Value::Object(map) => {
                for v in map.values() {
                    stack.push(v);
                }
            }
            Value::Array(arr) => {
                for v in arr.iter().rev() {
                    stack.push(v);
                }
            }
            _ => {}
        }
    }
    None
}

/// Defensively parses InnerTube `WEB_REMIX` `/browse` JSON into `ArtistDetail`.
pub fn parse_artist_browse(root: &Value, browse_id: &str, fallback_name: &str) -> ArtistDetail {
    let header = root
        .pointer("/header/musicImmersiveHeaderRenderer")
        .or_else(|| root.pointer("/header/musicVisualHeaderRenderer"))
        .unwrap_or(&Value::Null);

    let name = {
        let parsed = runs_text(header.get("title").unwrap_or(&Value::Null));
        if parsed.trim().is_empty() {
            fallback_name.to_string()
        } else {
            parsed.trim().to_string()
        }
    };
    let artwork_url = best_thumb(header.get("thumbnail").unwrap_or(&Value::Null))
        .or_else(|| best_thumb(root.get("header").unwrap_or(&Value::Null)));
    let bio = {
        let d = runs_text(header.get("description").unwrap_or(&Value::Null));
        if d.trim().is_empty() { None } else { Some(d.trim().to_string()) }
    };

    let mut top_tracks = Vec::new();
    let mut albums = Vec::new();
    let mut singles = Vec::new();
    let mut related_artists = Vec::new();

    if let Some(sections) = root
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|s| s.as_array())
    {
        for sec in sections {
            if let Some(shelf) = sec.get("musicShelfRenderer")
                && let Some(contents) = shelf.get("contents").and_then(|c| c.as_array())
            {
                for item in contents.iter().take(10) {
                    if let Some(r) = item.get("musicResponsiveListItemRenderer")
                        && let Some(t) = parse_song_item(r, &name, browse_id)
                    {
                        top_tracks.push(t);
                    }
                }
            } else if let Some(carousel) = sec.get("musicCarouselShelfRenderer") {
                let heading = runs_text(
                    carousel
                        .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title")
                        .unwrap_or(&Value::Null),
                )
                .to_ascii_lowercase();
                if let Some(contents) = carousel.get("contents").and_then(|c| c.as_array()) {
                    for item in contents.iter().take(12) {
                        if let Some(card) = item.get("musicTwoRowItemRenderer")
                            && let Some(si) = parse_carousel_item(card, &heading)
                        {
                            if heading.contains("single") {
                                singles.push(si);
                            } else if heading.contains("fan") || heading.contains("artist") {
                                related_artists.push(si);
                            } else {
                                albums.push(si);
                            }
                        }
                    }
                }
            }
        }
    }

    ArtistDetail {
        uri: format!("ytm:artist:{browse_id}"),
        name,
        artwork_url,
        accent_hex: Some("#1db954".to_string()),
        monthly_listeners: None,
        followers: None,
        bio,
        top_tracks,
        albums,
        singles,
        related_artists,
    }
}

fn parse_song_item(r: &Value, artist_name: &str, artist_id: &str) -> Option<Track> {
    let video_id = r
        .pointer("/playlistItemData/videoId")
        .or_else(|| r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
        .and_then(|v| v.as_str())?
        .to_string();

    let title = r
        .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text")
        .map(runs_text)
        .unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }

    let sub = r
        .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text")
        .map(runs_text)
        .unwrap_or_default();

    Some(Track {
        uri: format!("ytm:track:{video_id}"),
        source: "ytm".into(),
        source_id: video_id.clone(),
        title: title.trim().to_string(),
        artists: vec![ArtistRef {
            uri: format!("ytm:artist:{artist_id}"),
            name: artist_name.to_string(),
        }],
        artists_display: artist_name.to_string(),
        album_uri: None,
        album_name: sub.trim().to_string(),
        track_number: None,
        disc_number: None,
        duration_ms: 0,
        isrc: None,
        explicit: false,
        artwork_url: best_thumb(r),
        accent_hex: None,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: false,
        is_pinned_audio: false,
        matched_video_id: Some(video_id),
    })
}

fn parse_carousel_item(card: &Value, heading: &str) -> Option<ShelfItem> {
    let browse_id = card
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(|b| b.as_str())?;
    let title = runs_text(card.get("title").unwrap_or(&Value::Null));
    if title.trim().is_empty() {
        return None;
    }
    let subtitle = runs_text(card.get("subtitle").unwrap_or(&Value::Null));
    let is_artist = heading.contains("fan") || heading.contains("artist");
    let (uri, kind) = if is_artist {
        (format!("ytm:artist:{browse_id}"), "artist")
    } else {
        (format!("ytm:album:{browse_id}"), "album")
    };
    Some(ShelfItem {
        uri,
        kind: kind.to_string(),
        title: title.trim().to_string(),
        subtitle: subtitle.trim().to_string(),
        artwork_url: best_thumb(card.pointer("/thumbnailRenderer").unwrap_or(&Value::Null)),
        accent_hex: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_primary_artist_handles_multi_credits() {
        assert_eq!(split_primary_artist("Powfu, beabadoobee"), "Powfu");
        assert_eq!(split_primary_artist("Gotye feat. Kimbra"), "Gotye");
        assert_eq!(split_primary_artist("Artist A & Artist B"), "Artist A");
        assert_eq!(split_primary_artist("Radiohead"), "Radiohead");
        assert_eq!(split_primary_artist("  "), "");
    }

    #[test]
    fn parse_artist_browse_extracts_songs_albums_and_bio() {
        let sample = json!({
            "header": {
                "musicImmersiveHeaderRenderer": {
                    "title": { "runs": [{ "text": "bôa" }] },
                    "description": { "runs": [{ "text": "English alternative rock band." }] },
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": { "thumbnails": [{ "url": "https://img/boa.jpg" }] }
                        }
                    }
                }
            },
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": { "videoId": "v1234567890" },
                                                        "flexColumns": [
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Duvet" }] } } },
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Twilight" }] } } }
                                                        ]
                                                    }
                                                }]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "Albums" }] } } },
                                                "contents": [{
                                                    "musicTwoRowItemRenderer": {
                                                        "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_123" } },
                                                        "title": { "runs": [{ "text": "Twilight" }] },
                                                        "subtitle": { "runs": [{ "text": "Album · 2001" }] }
                                                    }
                                                }]
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let detail = parse_artist_browse(&sample, "UCtest1234567890", "fallback");
        assert_eq!(detail.name, "bôa");
        assert_eq!(detail.artwork_url.as_deref(), Some("https://img/boa.jpg"));
        assert_eq!(detail.bio.as_deref(), Some("English alternative rock band."));
        assert_eq!(detail.top_tracks.len(), 1);
        assert_eq!(detail.top_tracks[0].title, "Duvet");
        assert_eq!(detail.albums.len(), 1);
        assert_eq!(detail.albums[0].title, "Twilight");
    }
}
