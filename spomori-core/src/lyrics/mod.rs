use regex::Regex;
use reqwest::Client;
use serde::Deserialize;

use crate::db::{state_repo, Database};
use crate::domain::{LyricLine, LyricWord, LyricsDoc, Track};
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
    let word_re = Regex::new(r"<(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?>").expect("valid regex");
    let mut lines = Vec::new();
    for row in raw.lines() {
        let mut last_end = 0usize;
        let mut stamps = Vec::new();
        for cap in re.captures_iter(row) {
            let m = cap[1].parse::<u64>().unwrap_or(0);
            let s = cap[2].parse::<u64>().unwrap_or(0);
            let frac = cap.get(3).map(|f| f.as_str()).unwrap_or("0");
            let ms = parse_frac_ms(frac);
            stamps.push((m * 60 + s) * 1000 + ms);
            last_end = cap.get(0).unwrap().end();
        }
        let body = row[last_end..].trim();
        let words = parse_enhanced_words(body, &word_re);
        let plain_text = if words.is_empty() {
            body.to_string()
        } else {
            words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
        };
        for t in stamps {
            lines.push(LyricLine {
                time_ms: t,
                text: plain_text.clone(),
                words: words.clone(),
            });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn parse_frac_ms(frac: &str) -> u64 {
    match frac.len() {
        1 => frac.parse::<u64>().unwrap_or(0) * 100,
        2 => frac.parse::<u64>().unwrap_or(0) * 10,
        _ => frac[..3.min(frac.len())].parse::<u64>().unwrap_or(0),
    }
}

fn parse_enhanced_words(body: &str, word_re: &Regex) -> Vec<LyricWord> {
    if !body.contains('<') {
        return Vec::new();
    }
    let matches: Vec<_> = word_re.captures_iter(body).collect();
    if matches.is_empty() {
        return Vec::new();
    }
    let mut words = Vec::with_capacity(matches.len());
    for (i, cap) in matches.iter().enumerate() {
        let full = cap.get(0).unwrap();
        let m = cap[1].parse::<u64>().unwrap_or(0);
        let s = cap[2].parse::<u64>().unwrap_or(0);
        let frac = cap.get(3).map(|f| f.as_str()).unwrap_or("0");
        let time_ms = (m * 60 + s) * 1000 + parse_frac_ms(frac);
        let text_start = full.end();
        let text_end = matches
            .get(i + 1)
            .map(|nc| nc.get(0).unwrap().start())
            .unwrap_or(body.len());
        let text = body[text_start..text_end].to_string();
        if !text.is_empty() {
            words.push(LyricWord { time_ms, text });
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_enhanced_word_timestamps() {
        let lrc = "[00:12.50]<00:12.50>Hello <00:13.00>world <00:13.50>tonight";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].time_ms, 12_500);
        assert_eq!(lines[0].text, "Hello world tonight");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[1].time_ms, 13_000);
        assert_eq!(lines[0].words[1].text, "world ");
    }

    #[test]
    fn parses_plain_synced_lrc_without_words() {
        let lrc = "[01:02.34]Simple line";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].time_ms, 62_340);
        assert!(lines[0].words.is_empty());
    }
}
