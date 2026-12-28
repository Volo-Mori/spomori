use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub category: String,
}

#[derive(Deserialize)]
struct SbApiSegment {
    segment: [f64; 2],
    #[serde(default)]
    category: String,
}

/// Fetches SponsorBlock `music_offtopic` segments for a YouTube video ID.
/// Returns `Ok(vec![])` on 404 (no segments submitted) so callers can cache the empty result.
pub async fn fetch_music_offtopic_segments(
    http: &Client,
    video_id: &str,
) -> Result<Vec<SkipSegment>, reqwest::Error> {
    if video_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    let url = format!(
        "https://sponsor.ajay.app/api/skipSegments?videoID={}&categories=%5B%22music_offtopic%22%5D",
        urlencoding::encode(video_id.trim())
    );
    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(3))
        .header("User-Agent", "Spomori/0.2 (https://github.com/spomori)")
        .send()
        .await?;
    if resp.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let raw: Vec<SbApiSegment> = resp.json().await.unwrap_or_default();
    Ok(parse_sb_segments(raw))
}

fn parse_sb_segments(raw: Vec<SbApiSegment>) -> Vec<SkipSegment> {
    let mut out: Vec<SkipSegment> = raw
        .into_iter()
        .filter_map(|s| {
            let start = (s.segment[0].max(0.0) * 1000.0).round() as u64;
            let end = (s.segment[1].max(0.0) * 1000.0).round() as u64;
            if end > start + 250 {
                Some(SkipSegment {
                    start_ms: start,
                    end_ms: end,
                    category: if s.category.is_empty() {
                        "music_offtopic".into()
                    } else {
                        s.category
                    },
                })
            } else {
                None
            }
        })
        .collect();
    out.sort_by_key(|s| s.start_ms);
    out
}

/// If `position_ms` falls inside any SponsorBlock skip segment (with a small 100ms guard),
/// returns the destination `end_ms` to jump to.
pub fn next_skip_target(position_ms: u64, segments: &[SkipSegment]) -> Option<u64> {
    for seg in segments {
        if position_ms >= seg.start_ms && position_ms + 100 < seg.end_ms {
            return Some(seg.end_ms);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_finds_skip_target() {
        let segs = parse_sb_segments(vec![
            SbApiSegment {
                segment: [0.0, 14.5],
                category: "music_offtopic".into(),
            },
            SbApiSegment {
                segment: [180.0, 195.2],
                category: String::new(),
            },
        ]);
        assert_eq!(segs.len(), 2);
        assert_eq!(next_skip_target(500, &segs), Some(14_500));
        assert_eq!(next_skip_target(14_500, &segs), None);
        assert_eq!(next_skip_target(182_000, &segs), Some(195_200));
        assert_eq!(next_skip_target(195_150, &segs), None);
    }
}
