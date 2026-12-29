use std::sync::OnceLock;

use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;

use crate::db::{matches_repo, state_repo, Database};
use crate::domain::{LyricLine, LyricWord, LyricsDoc, Track};
use crate::error::CoreError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    id: Option<i64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
    instrumental: Option<bool>,
    duration: Option<f64>,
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
        let dur_sec = track.duration_ms / 1000;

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
            _ => {
                let cleaned = clean_title_for_lyrics(&track.title);
                if cleaned != track.title {
                    let retry_url = format!(
                        "https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}",
                        urlencoding::encode(&cleaned),
                        urlencoding::encode(artist),
                        dur_sec
                    );
                    match self
                        .http
                        .get(&retry_url)
                        .header("User-Agent", "Spomori/1.2 (https://github.com/Volo-Mori/spomori)")
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => r.json().await.ok(),
                        _ => self.search_fallback(&cleaned, artist, dur_sec).await,
                    }
                } else {
                    self.search_fallback(&track.title, artist, dur_sec).await
                }
            }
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
            let ytm_vid = track
                .matched_video_id
                .clone()
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    if track.source == "ytm" && !track.source_id.is_empty() {
                        Some(track.source_id.clone())
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    self.db
                        .read(|c| matches_repo::get_match(c, &track.uri))
                        .ok()
                        .flatten()
                        .map(|m| m.ytm_video_id)
                });
            if let Some(vid) = ytm_vid
                && let Some((lines, plain)) = fetch_ytm_lyrics(&self.http, &vid).await
            {
                let synced = !lines.is_empty();
                let raw_lrc = if synced {
                    Some(
                        lines
                            .iter()
                            .map(|l| {
                                let m = l.time_ms / 60_000;
                                let s = (l.time_ms / 1000) % 60;
                                let cs = (l.time_ms % 1000) / 10;
                                format!("[{m:02}:{s:02}.{cs:02}]{}", l.text)
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                } else {
                    None
                };
                let doc = LyricsDoc {
                    track_uri: track.uri.clone(),
                    synced,
                    instrumental: false,
                    lines,
                    plain_lyrics: plain,
                    source: "ytm".into(),
                };
                let _ = self.db.write(|conn| {
                    state_repo::put_cached_lyrics(conn, &doc, raw_lrc.as_deref(), None)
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
            }
        };
        Ok(doc)
    }

    async fn search_fallback(
        &self,
        title: &str,
        artist: &str,
        target_dur_sec: u64,
    ) -> Option<LrcLibResponse> {
        let q = format!("{artist} {title}");
        let url = format!(
            "https://lrclib.net/api/search?q={}",
            urlencoding::encode(q.trim())
        );
        let r = self
            .http
            .get(&url)
            .header("User-Agent", "Spomori/1.2 (https://github.com/Volo-Mori/spomori)")
            .send()
            .await
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        let mut list: Vec<LrcLibResponse> = r.json().await.ok()?;
        list.sort_by_key(|x| {
            let has_sync = i32::from(x.synced_lyrics.is_none());
            let dur_diff = x
                .duration
                .map(|d| (d.round() as i64 - target_dur_sec as i64).abs())
                .unwrap_or(9999);
            (has_sync, dur_diff)
        });
        list.into_iter().next()
    }
}

/// Strips noisy release suffixes (`(Remastered 2009)`, `(Deluxe)`, `- Sped Up`, `feat. ...`)
/// so multi-pass LRCLIB lookups match real master lyrics cleanly.
pub fn clean_title_for_lyrics(title: &str) -> String {
    static RE_PARENS: OnceLock<Option<Regex>> = OnceLock::new();
    static RE_DASH: OnceLock<Option<Regex>> = OnceLock::new();
    let re_p = RE_PARENS.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[](remaster(?:ed)?|deluxe|bonus|explicit|clean|single|radio edit|acoustic|live|sped up|slowed|reverb|feat\.?|ft\.?)[^)\]]*[\)\]]").ok()
    });
    let re_d = RE_DASH.get_or_init(|| {
        Regex::new(r"(?i)\s*-\s*(\d{4}\s+)?(remaster(?:ed)?|deluxe|bonus|sped up|slowed(?:\s*\+\s*reverb)?|live|acoustic|radio edit|mono|stereo).*$").ok()
    });
    let mut s = title.to_string();
    if let Some(re) = re_p.as_ref() {
        s = re.replace_all(&s, "").into_owned();
    }
    if let Some(re) = re_d.as_ref() {
        s = re.replace_all(&s, "").into_owned();
    }
    s.trim().to_string()
}

fn line_ts_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?\]").ok())
        .as_ref()
}

fn word_ts_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?>").ok())
        .as_ref()
}

/// Fetches timed or plain lyrics from YouTube Music InnerTube `WEB_REMIX`
/// (`/youtubei/v1/next` -> `MPLYt...` browseId -> `/youtubei/v1/browse`).
pub async fn fetch_ytm_lyrics(http: &Client, video_id: &str) -> Option<(Vec<LyricLine>, Option<String>)> {
    let next_body = serde_json::json!({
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
    let next_resp = http
        .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&next_body)
        .send()
        .await
        .ok()?;
    if !next_resp.status().is_success() {
        return None;
    }
    let next_val: Value = next_resp.json().await.ok()?;
    let browse_id = find_lyrics_browse_id(&next_val)?;

    let browse_body = serde_json::json!({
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
    let browse_resp = http
        .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&browse_body)
        .send()
        .await
        .ok()?;
    if !browse_resp.status().is_success() {
        return None;
    }
    let browse_val: Value = browse_resp.json().await.ok()?;
    parse_ytm_lyrics_json(&browse_val)
}

fn find_lyrics_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(id) = map.get("browseId").and_then(Value::as_str)
                && id.starts_with("MPLYt")
            {
                return Some(id.to_string());
            }
            for v in map.values() {
                if let Some(found) = find_lyrics_browse_id(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_lyrics_browse_id(v) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Parses YTM `/youtubei/v1/browse` lyrics response into synced lines (if `timedLyricsData`
/// is present) and/or plain lyrics text.
pub fn parse_ytm_lyrics_json(browse_val: &Value) -> Option<(Vec<LyricLine>, Option<String>)> {
    let mut timed = Vec::new();
    let mut plain_parts = Vec::new();
    collect_ytm_lyrics_nodes(browse_val, &mut timed, &mut plain_parts);

    if !timed.is_empty() {
        timed.sort_by_key(|l| l.time_ms);
        let plain = if plain_parts.is_empty() {
            Some(timed.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"))
        } else {
            Some(plain_parts.join("\n"))
        };
        return Some((timed, plain));
    }

    let plain_joined = plain_parts
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !plain_joined.is_empty() {
        return Some((Vec::new(), Some(plain_joined)));
    }
    None
}

fn collect_ytm_lyrics_nodes(val: &Value, timed: &mut Vec<LyricLine>, plain: &mut Vec<String>) {
    match val {
        Value::Object(map) => {
            if let Some(arr) = map.get("timedLyricsData").and_then(Value::as_array) {
                for item in arr {
                    let Some(text) = item.get("lyricLine").and_then(Value::as_str) else {
                        continue;
                    };
                    let start_ms = item
                        .get("cueRange")
                        .and_then(|c| c.get("startTimeMilliseconds"))
                        .and_then(|v| {
                            v.as_str()
                                .and_then(|s| s.parse::<u64>().ok())
                                .or_else(|| v.as_u64())
                        });
                    if let Some(time_ms) = start_ms {
                        timed.push(LyricLine {
                            time_ms,
                            text: text.trim().to_string(),
                            words: Vec::new(),
                        });
                    }
                }
            }
            if let Some(desc) = map
                .get("musicDescriptionShelfRenderer")
                .and_then(|r| r.get("description"))
                .and_then(|d| d.get("runs"))
                .and_then(Value::as_array)
            {
                let text = desc
                    .iter()
                    .filter_map(|r| r.get("text").and_then(Value::as_str))
                    .collect::<String>();
                if !text.trim().is_empty() {
                    plain.push(text);
                }
            }
            for v in map.values() {
                collect_ytm_lyrics_nodes(v, timed, plain);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_ytm_lyrics_nodes(v, timed, plain);
            }
        }
        _ => {}
    }
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let Some(re) = line_ts_regex() else {
        return Vec::new();
    };
    let word_re = word_ts_regex();
    let mut lines = Vec::new();
    for row in raw.lines() {
        let mut last_end = 0usize;
        let mut stamps = Vec::new();
        for cap in re.captures_iter(row) {
            let Some(full) = cap.get(0) else { continue };
            let m = cap[1].parse::<u64>().unwrap_or(0);
            let s = cap[2].parse::<u64>().unwrap_or(0);
            let frac = cap.get(3).map(|f| f.as_str()).unwrap_or("0");
            let ms = parse_frac_ms(frac);
            stamps.push((m * 60 + s) * 1000 + ms);
            last_end = full.end();
        }
        if stamps.is_empty() {
            continue;
        }
        let body = row[last_end..].trim();
        let words = word_re
            .map(|wr| parse_enhanced_words(body, wr))
            .unwrap_or_default();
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
        let Some(full) = cap.get(0) else { continue };
        let m = cap[1].parse::<u64>().unwrap_or(0);
        let s = cap[2].parse::<u64>().unwrap_or(0);
        let frac = cap.get(3).map(|f| f.as_str()).unwrap_or("0");
        let time_ms = (m * 60 + s) * 1000 + parse_frac_ms(frac);
        let text_start = full.end();
        let text_end = matches
            .get(i + 1)
            .and_then(|nc| nc.get(0))
            .map(|m| m.start())
            .unwrap_or(body.len());
        if text_start > text_end || !body.is_char_boundary(text_start) || !body.is_char_boundary(text_end) {
            continue;
        }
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

    #[test]
    fn parses_multi_timestamp_lines_and_sorts() {
        let lrc = "[00:10.00][01:20.50]Chorus line\n[00:05.00]Intro";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time_ms, 5_000);
        assert_eq!(lines[0].text, "Intro");
        assert_eq!(lines[1].time_ms, 10_000);
        assert_eq!(lines[1].text, "Chorus line");
        assert_eq!(lines[2].time_ms, 80_500);
        assert_eq!(lines[2].text, "Chorus line");
    }

    #[test]
    fn parses_unsorted_lines_chronologically() {
        let lrc = "[02:00.00]Third\n[00:01.00]First\n[00:45.25]Second";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["First", "Second", "Third"]);
    }

    #[test]
    fn parses_cjk_and_emoji_lyrics() {
        let lrc = "[00:03.20]Peace ✌️\n[00:06.40]forget卡点舞 🎵";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Peace ✌️");
        assert_eq!(lines[1].text, "forget卡点舞 🎵");
    }

    #[test]
    fn ignores_malformed_and_metadata_tags() {
        let lrc = "[ar:Artist]\n[ti:Title]\n[offset:+100]\n[bad:time]Nope\n[00:02.00]Real\n[not a tag]";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Real");
        assert_eq!(lines[0].time_ms, 2_000);
    }

    #[test]
    fn parses_1_2_and_3_digit_fractional_timestamps() {
        let lrc = "[00:01.5]A\n[00:02.25]B\n[00:03.125]C";
        let lines = parse_lrc(lrc);
        assert_eq!(lines[0].time_ms, 1_500);
        assert_eq!(lines[1].time_ms, 2_250);
        assert_eq!(lines[2].time_ms, 3_125);
    }

    #[test]
    fn timestamp_lookup_accuracy_with_partition_point() {
        let lrc = "[00:10.00]Line 0\n[00:20.00]Line 1\n[00:30.00]Line 2";
        let lines = parse_lrc(lrc);
        let lookup = |pos_ms: u64| lines.partition_point(|l| l.time_ms <= pos_ms).checked_sub(1);
        assert_eq!(lookup(0), None);
        assert_eq!(lookup(9_999), None);
        assert_eq!(lookup(10_000), Some(0));
        assert_eq!(lookup(19_999), Some(0));
        assert_eq!(lookup(20_000), Some(1));
        assert_eq!(lookup(45_000), Some(2));
    }

    #[test]
    fn parses_ytm_timed_and_plain_lyrics_json() {
        let timed_fixture = serde_json::json!({
            "contents": {
                "elementRenderer": {
                    "timedLyricsModel": {
                        "lyricsData": {
                            "timedLyricsData": [
                                { "lyricLine": "Second line", "cueRange": { "startTimeMilliseconds": "12500" } },
                                { "lyricLine": "First line", "cueRange": { "startTimeMilliseconds": "4200" } }
                            ]
                        }
                    }
                }
            }
        });
        let (lines, plain) = parse_ytm_lyrics_json(&timed_fixture).expect("timed lyrics");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].time_ms, 4200);
        assert_eq!(lines[0].text, "First line");
        assert_eq!(lines[1].time_ms, 12500);
        assert_eq!(plain.as_deref(), Some("First line\nSecond line"));

        let plain_fixture = serde_json::json!({
            "contents": {
                "sectionListRenderer": {
                    "contents": [{
                        "musicDescriptionShelfRenderer": {
                            "description": { "runs": [{ "text": "Plain verse one\n" }, { "text": "Plain verse two" }] }
                        }
                    }]
                }
            }
        });
        let (p_lines, p_text) = parse_ytm_lyrics_json(&plain_fixture).expect("plain lyrics");
        assert!(p_lines.is_empty());
        assert_eq!(p_text.as_deref(), Some("Plain verse one\nPlain verse two"));
    }

    #[test]
    fn clean_title_for_lyrics_strips_noisy_suffixes() {
        assert_eq!(clean_title_for_lyrics("Let It Be (Remastered 2009)"), "Let It Be");
        assert_eq!(clean_title_for_lyrics("Blinding Lights - Sped Up"), "Blinding Lights");
        assert_eq!(clean_title_for_lyrics("Song (feat. Artist)"), "Song");
        assert_eq!(clean_title_for_lyrics("Track [Deluxe Edition]"), "Track");
        assert_eq!(clean_title_for_lyrics("Duvet"), "Duvet");
    }
}
