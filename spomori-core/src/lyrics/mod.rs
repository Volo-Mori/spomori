use regex::Regex;
use reqwest::Client;
use serde::Deserialize;

use crate::db::{state_repo, Database};
use crate::domain::{LyricLine, LyricsDoc, Track};
use crate::error::CoreError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    id: Option<i64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
    instrumental: Option<bool>,
}

pub struct LyricsService {
    http: Client,
    db: Database,
}

impl LyricsService {
    pub fn new(http: Client, db: Database) -> Self {
        Self { http, db }
    }

    pub async fn get_lyrics(&self, track: &Track) -> Result<LyricsDoc, CoreError> {
        if let Some((synced, plain, instrumental)) = self
            .db
            .read(|conn| state_repo::get_cached_lyrics(conn, &track.uri))?
        {
            let lines = synced.as_deref().map(parse_lrc).unwrap_or_default();
            return Ok(LyricsDoc {
                track_uri: track.uri.clone(),
                synced: !lines.is_empty(),
                instrumental,
                lines,
                plain_lyrics: plain,
                source: "cache".into(),
            });
        }

        let artist = track
            .artists
            .first()
            .map(|a| a.name.as_str())
            .unwrap_or(&track.artists_display);
        let dur_sec = (track.duration_ms / 1000) as u64;

        let url = format!(
            "https://lrclib.net/api/get?track_name={}&artist_name={}&album_name={}&duration={}",
            urlencoding::encode(&track.title),
            urlencoding::encode(artist),
            urlencoding::encode(&track.album_name),
            dur_sec
        );

        let resp = self
            .http
            .get(&url)
            .header("User-Agent", "Spomori/0.1 (https://github.com/spomori)")
            .send()
            .await;

        let parsed: Option<LrcLibResponse> = match resp {
            Ok(r) if r.status().is_success() => r.json().await.ok(),
            _ => self.search_fallback(&track.title, artist).await,
        };

        let doc = if let Some(item) = parsed {
            let raw_lrc = item.synced_lyrics.clone();
            let lines = raw_lrc.as_deref().map(parse_lrc).unwrap_or_default();
            let doc = LyricsDoc {
                track_uri: track.uri.clone(),
                synced: !lines.is_empty(),
                instrumental: item.instrumental.unwrap_or(false),
                lines,
                plain_lyrics: item.plain_lyrics,
                source: "lrclib".into(),
            };
            let _ = self.db.write(|conn| {
                state_repo::put_cached_lyrics(conn, &doc, raw_lrc.as_deref(), item.id)
            });
            doc
        } else {
            LyricsDoc {
                track_uri: track.uri.clone(),
                synced: false,
                instrumental: false,
                lines: Vec::new(),
                plain_lyrics: None,
                source: "none".into(),
            }
        };
        Ok(doc)
    }

    async fn search_fallback(&self, title: &str, artist: &str) -> Option<LrcLibResponse> {
        let q = format!("{artist} {title}");
        let url = format!(
            "https://lrclib.net/api/search?q={}",
            urlencoding::encode(q.trim())
        );
        let r = self
            .http
            .get(&url)
            .header("User-Agent", "Spomori/0.1 (https://github.com/spomori)")
            .send()
            .await
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        let mut list: Vec<LrcLibResponse> = r.json().await.ok()?;
        list.sort_by_key(|x| i32::from(x.synced_lyrics.is_none()));
        list.into_iter().next()
    }
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let re = Regex::new(r"\[(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?\]").expect("valid regex");
    let mut lines = Vec::new();
    for row in raw.lines() {
        let mut last_end = 0usize;
        let mut stamps = Vec::new();
        for cap in re.captures_iter(row) {
            let m = cap[1].parse::<u64>().unwrap_or(0);
            let s = cap[2].parse::<u64>().unwrap_or(0);
            let frac = cap.get(3).map(|f| f.as_str()).unwrap_or("0");
            let ms = match frac.len() {
                1 => frac.parse::<u64>().unwrap_or(0) * 100,
                2 => frac.parse::<u64>().unwrap_or(0) * 10,
                _ => frac[..3.min(frac.len())].parse::<u64>().unwrap_or(0),
            };
            stamps.push((m * 60 + s) * 1000 + ms);
            last_end = cap.get(0).unwrap().end();
        }
        let text = row[last_end..].trim().to_string();
        for t in stamps {
            lines.push(LyricLine {
                time_ms: t,
                text: text.clone(),
            });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}
