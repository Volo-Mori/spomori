use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::Deserialize;

use crate::domain::ResolvedStream;
use crate::error::CoreError;

use super::ytdlp_fallback::parse_expire_param;

#[derive(Clone, Copy)]
struct InnerTubeClientProfile {
    name: &'static str,
    client_name: &'static str,
    client_version: &'static str,
    user_agent: &'static str,
    client_header_id: &'static str,
}

const CLIENT_PROFILES: &[InnerTubeClientProfile] = &[
    InnerTubeClientProfile {
        name: "ANDROID_VR",
        client_name: "ANDROID_VR",
        client_version: "1.61.48",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        client_header_id: "28",
    },
    InnerTubeClientProfile {
        name: "IOS",
        client_name: "IOS",
        client_version: "20.10.4",
        user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        client_header_id: "5",
    },
    InnerTubeClientProfile {
        name: "ANDROID",
        client_name: "ANDROID",
        client_version: "20.10.38",
        user_agent: "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip",
        client_header_id: "3",
    },
    InnerTubeClientProfile {
        name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        client_name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        client_version: "2.0",
        user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
        client_header_id: "85",
    },
];

const COOLDOWN_DURATION: Duration = Duration::from_secs(300); // 5 min per-client cooldown

#[derive(Deserialize)]
struct PlayerResponse {
    #[serde(rename = "streamingData")]
    streaming_data: Option<StreamingData>,
}

#[derive(Deserialize)]
struct StreamingData {
    #[serde(rename = "adaptiveFormats")]
    adaptive_formats: Option<Vec<AdaptiveFormat>>,
}

#[derive(Deserialize)]
struct AdaptiveFormat {
    itag: Option<u32>,
    url: Option<String>,
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    bitrate: Option<u64>,
    #[serde(rename = "contentLength")]
    content_length: Option<String>,
    #[serde(rename = "loudnessDb")]
    loudness_db: Option<f32>,
}

/// Pure-Rust, connection-pooled InnerTube `/youtubei/v1/player` fast-path resolver.
/// Resolves direct un-ciphered audio streams in ~150-350 ms with zero subprocess spawn.
/// 100% platform-agnostic (powers both Windows desktop and future Android M3).
pub struct InnerTubeFastResolver {
    http: Client,
    cooldowns: Mutex<[Option<Instant>; 4]>,
}

impl Default for InnerTubeFastResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl InnerTubeFastResolver {
    pub fn new() -> Self {
        let http = crate::http_client_builder()
            .gzip(true)
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(90))
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            cooldowns: Mutex::new([None, None, None, None]),
        }
    }

    pub fn client(&self) -> &Client {
        &self.http
    }

    pub fn reset_cooldowns(&self) {
        if let Ok(mut g) = self.cooldowns.lock() {
            *g = [None, None, None, None];
        }
    }

    pub async fn resolve_direct(
        &self,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, CoreError> {
        self.resolve_direct_excluding(video_id, prefer_opus, &[]).await
    }

    pub async fn resolve_direct_excluding(
        &self,
        video_id: &str,
        prefer_opus: bool,
        excluded_backends: &[String],
    ) -> Result<ResolvedStream, CoreError> {
        let mut last_err = String::from("all InnerTube fast-path clients on cooldown");
        for (idx, profile) in CLIENT_PROFILES.iter().enumerate() {
            if excluded_backends.iter().any(|b| b == profile.name) {
                continue;
            }
            let on_cooldown = self
                .cooldowns
                .lock()
                .ok()
                .and_then(|g| g[idx])
                .is_some_and(|until| Instant::now() < until);
            if on_cooldown {
                continue;
            }

            match self.try_profile(profile, video_id, prefer_opus).await {
                Ok(stream) => return Ok(stream),
                Err(e) => {
                    last_err = format!("{}: {e}", profile.name);
                    if let Ok(mut g) = self.cooldowns.lock() {
                        g[idx] = Some(Instant::now() + COOLDOWN_DURATION);
                    }
                }
            }
        }
        Err(CoreError::StreamUnavailable(last_err))
    }

    async fn try_profile(
        &self,
        p: &InnerTubeClientProfile,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, String> {
        let body = serde_json::json!({
            "videoId": video_id,
            "context": {
                "client": {
                    "clientName": p.client_name,
                    "clientVersion": p.client_version,
                    "hl": "en",
                    "gl": "US"
                }
            },
            "contentCheckOk": true,
            "racyCheckOk": true
        });

        let resp = self
            .http
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("User-Agent", p.user_agent)
            .header("X-YouTube-Client-Name", p.client_header_id)
            .header("X-YouTube-Client-Version", p.client_version)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let parsed: PlayerResponse = resp.json().await.map_err(|e| e.to_string())?;
        let formats = parsed
            .streaming_data
            .and_then(|s| s.adaptive_formats)
            .unwrap_or_default();

        let mut stream = pick_best_audio_format(&formats, video_id, prefer_opus)
            .ok_or_else(|| "no direct audio format (JS challenge or unavailable)".to_string())?;
        stream.source_backend = p.name;
        Ok(stream)
    }
}

fn pick_best_audio_format(
    formats: &[AdaptiveFormat],
    video_id: &str,
    prefer_opus: bool,
) -> Option<ResolvedStream> {
    let best = formats
        .iter()
        .filter(|f| {
            f.url.as_deref().is_some_and(|u| u.starts_with("http"))
                && f.mime_type
                    .as_deref()
                    .is_some_and(|m| m.starts_with("audio/"))
        })
        .max_by_key(|f| {
            let mime = f.mime_type.as_deref().unwrap_or("");
            let is_opus = mime.contains("opus") || mime.contains("webm");
            let codec_rank = if prefer_opus {
                i64::from(is_opus) * 1_000_000
            } else {
                i64::from(!is_opus) * 1_000_000
            };
            codec_rank + f.bitrate.unwrap_or(0) as i64
        })?;

    let url = best.url.clone()?;
    let raw_mime = best.mime_type.as_deref().unwrap_or("audio/webm");
    let mime_type = if raw_mime.contains("webm") || raw_mime.contains("opus") {
        "audio/webm".to_string()
    } else {
        "audio/mp4".to_string()
    };
    let content_length = best
        .content_length
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0);
    let expires_at_unix_ms = parse_expire_param(&url)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis() + 5 * 3600 * 1000);

    Some(ResolvedStream {
        video_id: video_id.to_string(),
        url,
        mime_type,
        content_length,
        bitrate_kbps: (best.bitrate.unwrap_or(128_000) / 1000) as u32,
        itag: best.itag,
        loudness_db: best.loudness_db,
        expires_at_unix_ms,
        source_backend: "innertube-fast",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_opus_when_preferred_and_skips_ciphered_formats() {
        let formats = vec![
            AdaptiveFormat {
                itag: Some(251),
                url: None, // ciphered — must be skipped!
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(160_000),
                content_length: Some("3000000".into()),
                loudness_db: Some(-12.5),
            },
            AdaptiveFormat {
                itag: Some(250),
                url: Some("https://rr1.googlevideo.com/videoplayback?expire=2000000000".into()),
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(72_000),
                content_length: Some("1500000".into()),
                loudness_db: Some(-14.0),
            },
            AdaptiveFormat {
                itag: Some(140),
                url: Some("https://rr1.googlevideo.com/videoplayback?expire=2000000000".into()),
                mime_type: Some("audio/mp4; codecs=\"mp4a.40.2\"".into()),
                bitrate: Some(128_000),
                content_length: Some("2500000".into()),
                loudness_db: Some(-14.0),
            },
        ];

        let opus = pick_best_audio_format(&formats, "abc", true).unwrap();
        assert_eq!(opus.itag, Some(250));
        assert_eq!(opus.mime_type, "audio/webm");
        assert_eq!(opus.source_backend, "innertube-fast");
        assert_eq!(opus.expires_at_unix_ms, 2_000_000_000_000);

        let aac = pick_best_audio_format(&formats, "abc", false).unwrap();
        assert_eq!(aac.itag, Some(140));
        assert_eq!(aac.mime_type, "audio/mp4");
    }

    #[test]
    fn client_profile_names_are_distinct_for_rotation() {
        let mut seen = std::collections::HashSet::new();
        for p in CLIENT_PROFILES {
            assert!(seen.insert(p.name), "duplicate InnerTube client name: {}", p.name);
        }
        assert!(seen.len() >= 3, "expected at least 3 distinct fallback clients");
    }
}
