use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::Deserialize;
use tokio::sync::RwLock;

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
    device_make: Option<&'static str>,
    device_model: Option<&'static str>,
    os_name: Option<&'static str>,
    os_version: Option<&'static str>,
    android_sdk_version: Option<u32>,
}

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const IOS_UA: &str = "com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const ANDROID_MUSIC_UA: &str = "com.google.android.apps.youtube.music/7.27.52 (Linux; U; Android 14) gzip";
const ANDROID_UA: &str = "com.google.android.youtube/21.26.364 (Linux; U; Android 14) gzip";
const TV_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36";
const MWEB_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";

const CLIENT_COUNT: usize = 8;

/// Ordered InnerTube client profiles (Metrolist / NewPipe / yt-dlp 2026 playbook).
/// `VISIONOS` (1.02) is #1 because it requires zero PoToken and serves full 100%
/// unthrottled `itag=251` Opus / `itag=140` AAC streams past 1 MiB.
const CLIENT_PROFILES: &[InnerTubeClientProfile] = &[
    InnerTubeClientProfile {
        name: "VISIONOS",
        client_name: "VISIONOS",
        client_version: "1.02",
        user_agent: VISIONOS_UA,
        client_header_id: "101",
        device_make: Some("Apple"),
        device_model: Some("RealityDevice17,1"),
        os_name: Some("visionOS"),
        os_version: Some("26.5.23O471"),
        android_sdk_version: None,
    },
    InnerTubeClientProfile {
        name: "ANDROID_VR",
        client_name: "ANDROID_VR",
        client_version: "1.65.10",
        user_agent: ANDROID_VR_UA,
        client_header_id: "28",
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        os_name: Some("Android"),
        os_version: Some("12L"),
        android_sdk_version: Some(32),
    },
    InnerTubeClientProfile {
        name: "IOS",
        client_name: "IOS",
        client_version: "21.26.4",
        user_agent: IOS_UA,
        client_header_id: "5",
        device_make: Some("Apple"),
        device_model: Some("iPhone16,2"),
        os_name: Some("iPhone"),
        os_version: Some("18.3.2.22D82"),
        android_sdk_version: None,
    },
    InnerTubeClientProfile {
        name: "ANDROID_MUSIC",
        client_name: "ANDROID_MUSIC",
        client_version: "7.27.52",
        user_agent: ANDROID_MUSIC_UA,
        client_header_id: "21",
        device_make: None,
        device_model: None,
        os_name: Some("Android"),
        os_version: Some("14"),
        android_sdk_version: Some(34),
    },
    InnerTubeClientProfile {
        name: "ANDROID",
        client_name: "ANDROID",
        client_version: "21.26.364",
        user_agent: ANDROID_UA,
        client_header_id: "3",
        device_make: None,
        device_model: None,
        os_name: Some("Android"),
        os_version: Some("14"),
        android_sdk_version: Some(34),
    },
    InnerTubeClientProfile {
        name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        client_name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        client_version: "2.0",
        user_agent: TV_UA,
        client_header_id: "85",
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        android_sdk_version: None,
    },
    InnerTubeClientProfile {
        name: "WEB_EMBEDDED_PLAYER",
        client_name: "WEB_EMBEDDED_PLAYER",
        client_version: "1.20260101.01.00",
        user_agent: TV_UA,
        client_header_id: "56",
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        android_sdk_version: None,
    },
    InnerTubeClientProfile {
        name: "MWEB",
        client_name: "MWEB",
        client_version: "2.20260101.00.00",
        user_agent: MWEB_UA,
        client_header_id: "2",
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        android_sdk_version: None,
    },
];

/// Returns the matching User-Agent for `googlevideo.com` requests so the CDN
/// sees the same client UA that resolved the stream URL.
pub fn user_agent_for_backend(backend: &str) -> &'static str {
    CLIENT_PROFILES
        .iter()
        .find(|p| p.name == backend)
        .map(|p| p.user_agent)
        .unwrap_or(VISIONOS_UA)
}

const COOLDOWN_DURATION: Duration = Duration::from_secs(30); // Short cooldown on transient/429 only
const VISITOR_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone)]
struct VisitorSession {
    visitor_data: String,
    api_key: Option<String>,
    fetched_at: Instant,
}

#[derive(Deserialize)]
struct PlayerResponse {
    #[serde(rename = "playabilityStatus")]
    playability_status: Option<PlayabilityStatus>,
    #[serde(rename = "streamingData")]
    streaming_data: Option<StreamingData>,
}

#[derive(Deserialize)]
struct PlayabilityStatus {
    status: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct StreamingData {
    #[serde(rename = "adaptiveFormats")]
    adaptive_formats: Option<Vec<AdaptiveFormat>>,
}

#[derive(Clone, Deserialize)]
struct AdaptiveFormat {
    itag: Option<u32>,
    url: Option<String>,
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    bitrate: Option<u64>,
    #[serde(rename = "averageBitrate")]
    average_bitrate: Option<u64>,
    #[serde(rename = "contentLength")]
    content_length: Option<String>,
    #[serde(rename = "loudnessDb")]
    loudness_db: Option<f32>,
}

/// Extracts a quoted JSON string field like `"VISITOR_DATA":"..."` without pulling in regex.
/// Handles escaped quotes (`\"`) and backslashes (`\\`) inside the value.
fn extract_json_str_field(html: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = html.find(&needle)? + needle.len();
    let rest = &html[start..];
    let mut out = String::new();
    let mut chars = rest.chars();
    let mut closed = false;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            {
                let esc = chars.next()?;
                out.push(esc)
            }
        } else if ch == '"' {
            closed = true;
            break;
        } else {
            out.push(ch);
        }
    }
    if !closed || out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Pure-Rust, connection-pooled InnerTube `/youtubei/v1/player` fast-path resolver.
/// Resolves direct un-ciphered audio streams in ~150-350 ms with zero subprocess spawn.
/// 100% platform-agnostic (powers both Windows desktop and Android).
pub struct InnerTubeFastResolver {
    http: Client,
    cooldowns: Mutex<[Option<Instant>; CLIENT_COUNT]>,
    visitor: RwLock<Option<VisitorSession>>,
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
            .tcp_nodelay(true)
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(90))
            .http2_adaptive_window(true)
            .http2_keep_alive_while_idle(true)
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            cooldowns: Mutex::new([None; CLIENT_COUNT]),
            visitor: RwLock::new(None),
        }
    }

    pub fn client(&self) -> &Client {
        &self.http
    }

    pub fn reset_cooldowns(&self) {
        if let Ok(mut g) = self.cooldowns.lock() {
            *g = [None; CLIENT_COUNT];
        }
    }

    /// Pre-warms DNS/TLS/HTTP2, `visitorData`, and `INNERTUBE_API_KEY` in the background
    /// so the very first user play tap pays 0 ms for session negotiation.
    pub async fn warm_session(&self) {
        let already_warm = {
            let guard = self.visitor.read().await;
            guard
                .as_ref()
                .is_some_and(|s| s.fetched_at.elapsed() < VISITOR_TTL)
        };
        if already_warm {
            return;
        }
        let sess = self.get_visitor_session("dQw4w9WgXcQ", false).await;
        tracing::debug!(
            "InnerTube session pre-warmed (visitor={}, api_key={})",
            sess.is_some(),
            sess.as_ref().and_then(|s| s.api_key.as_ref()).is_some()
        );
    }

    async fn get_visitor_session(&self, video_id: &str, force_refresh: bool) -> Option<VisitorSession> {
        if !force_refresh {
            let guard = self.visitor.read().await;
            if let Some(ref sess) = *guard
                && sess.fetched_at.elapsed() < VISITOR_TTL {
                    return Some(sess.clone());
                }
        }

        // Fetch visitorData + apiKey from watch page (gives full PoToken-free VISIONOS access)
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let sess = match self
            .http
            .get(&watch_url)
            .header("User-Agent", VISIONOS_UA)
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(html) = resp.text().await {
                    extract_json_str_field(&html, "VISITOR_DATA").map(|vd| VisitorSession {
                        visitor_data: vd,
                        api_key: extract_json_str_field(&html, "INNERTUBE_API_KEY"),
                        fetched_at: Instant::now(),
                    })
                } else {
                    None
                }
            }
            _ => None,
        };

        // Fallback to lightweight visitor_id endpoint if watch page was blocked
        let sess = match sess {
            Some(s) => Some(s),
            None => self.fetch_visitor_id_api().await,
        };

        if let Some(ref s) = sess {
            let mut guard = self.visitor.write().await;
            *guard = Some(s.clone());
        }
        sess
    }

    async fn fetch_visitor_id_api(&self) -> Option<VisitorSession> {
        let body = serde_json::json!({
            "context": {
                "client": {
                    "clientName": "VISIONOS",
                    "clientVersion": "1.02",
                    "hl": "en",
                    "gl": "US"
                }
            }
        });
        let resp = self
            .http
            .post("https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false")
            .header("User-Agent", VISIONOS_UA)
            .json(&body)
            .send()
            .await
            .ok()?;
        let val: serde_json::Value = resp.json().await.ok()?;
        let vd = val
            .get("responseContext")
            .and_then(|r| r.get("visitorData"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())?
            .to_string();
        Some(VisitorSession {
            visitor_data: vd,
            api_key: None,
            fetched_at: Instant::now(),
        })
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
        let mut session = self.get_visitor_session(video_id, false).await;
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

            match self.try_profile(profile, video_id, prefer_opus, session.as_ref()).await {
                Ok(stream) => return Ok(stream),
                Err((err_msg, should_cooldown, refresh_visitor)) => {
                    tracing::info!(
                        "InnerTube {} failed for {video_id}: {err_msg}",
                        profile.name
                    );
                    last_err = format!("{}: {err_msg}", profile.name);
                    if refresh_visitor
                        && let Some(fresh) = self.get_visitor_session(video_id, true).await {
                            session = Some(fresh.clone());
                            if let Ok(stream) = self
                                .try_profile(profile, video_id, prefer_opus, Some(&fresh))
                                .await
                            {
                                return Ok(stream);
                            }
                        }
                    if should_cooldown
                        && let Ok(mut g) = self.cooldowns.lock() {
                            g[idx] = Some(Instant::now() + COOLDOWN_DURATION);
                        }
                }
            }
        }
        Err(CoreError::StreamUnavailable(last_err))
    }

    /// Returns `(error_message, should_cooldown_client, should_refresh_visitor_data)`.
    async fn try_profile(
        &self,
        p: &InnerTubeClientProfile,
        video_id: &str,
        prefer_opus: bool,
        session: Option<&VisitorSession>,
    ) -> Result<ResolvedStream, (String, bool, bool)> {
        let mut client_obj = serde_json::json!({
            "clientName": p.client_name,
            "clientVersion": p.client_version,
            "userAgent": p.user_agent,
            "hl": "en",
            "gl": "US"
        });
        if let Some(map) = client_obj.as_object_mut() {
            if let Some(v) = p.device_make {
                map.insert("deviceMake".into(), v.into());
            }
            if let Some(v) = p.device_model {
                map.insert("deviceModel".into(), v.into());
            }
            if let Some(v) = p.os_name {
                map.insert("osName".into(), v.into());
            }
            if let Some(v) = p.os_version {
                map.insert("osVersion".into(), v.into());
            }
            if let Some(v) = p.android_sdk_version {
                map.insert("androidSdkVersion".into(), v.into());
            }
            if let Some(s) = session {
                map.insert("visitorData".into(), s.visitor_data.clone().into());
            }
        }

        let body = serde_json::json!({
            "videoId": video_id,
            "context": {
                "client": client_obj
            },
            "contentCheckOk": true,
            "racyCheckOk": true
        });

        let endpoint = match session.and_then(|s| s.api_key.as_deref()) {
            Some(key) => format!("https://www.youtube.com/youtubei/v1/player?prettyPrint=false&key={key}"),
            None => "https://www.youtube.com/youtubei/v1/player?prettyPrint=false".to_string(),
        };

        let mut req = self
            .http
            .post(&endpoint)
            .header("User-Agent", p.user_agent)
            .header("X-YouTube-Client-Name", p.client_header_id)
            .header("X-YouTube-Client-Version", p.client_version);
        if let Some(s) = session {
            req = req.header("X-Goog-Visitor-Id", &s.visitor_data);
        }

        let resp = req
            .json(&body)
            .send()
            .await
            .map_err(|e| (e.to_string(), true, false))?;

        let status = resp.status();
        if !status.is_success() {
            let cooldown = status.as_u16() == 429 || status.as_u16() == 403;
            return Err((format!("HTTP {status}"), cooldown, false));
        }

        let parsed: PlayerResponse = resp
            .json()
            .await
            .map_err(|e| (e.to_string(), false, false))?;
        let play_status = parsed
            .playability_status
            .as_ref()
            .and_then(|ps| ps.status.as_deref())
            .unwrap_or("UNKNOWN");
        let play_reason = parsed
            .playability_status
            .as_ref()
            .and_then(|ps| ps.reason.as_deref())
            .unwrap_or("");
        let formats = parsed
            .streaming_data
            .and_then(|s| s.adaptive_formats)
            .unwrap_or_default();

        match pick_best_audio_format(&formats, video_id, prefer_opus) {
            Some(mut stream) => {
                stream.source_backend = p.name;
                Ok(stream)
            }
            None => {
                let is_bot_gate = play_status == "LOGIN_REQUIRED"
                    || play_reason.to_ascii_lowercase().contains("bot");
                // Do NOT globally poison a healthy client for a single track's playability error!
                Err((
                    format!("playability={play_status} reason={play_reason}"),
                    false,
                    is_bot_gate && p.name == "VISIONOS",
                ))
            }
        }
    }
}

/// Strict audiophile ranking for adaptive audio streams:
/// prioritizes `itag 774` (256k Opus) > `251` (128-160k Opus) > `141` (256k AAC) > `140` (128k AAC)
/// > `250` > `249` > `139` > `599/600`, using bitrate descending as tie-breaker.
fn format_quality_rank(f: &AdaptiveFormat, prefer_opus: bool) -> (u8, i64) {
    let itag_tier = match f.itag {
        Some(774) => 8,
        Some(251) => if prefer_opus { 7 } else { 5 },
        Some(141) => if prefer_opus { 6 } else { 7 },
        Some(140) => if prefer_opus { 5 } else { 6 },
        Some(250) => 4,
        Some(249) => 3,
        Some(139) => 2,
        Some(599 | 600) => 1,
        _ => {
            let mime = f.mime_type.as_deref().unwrap_or("");
            let is_opus = mime.contains("opus") || mime.contains("webm");
            if is_opus == prefer_opus { 5 } else { 4 }
        }
    };
    let br = f.average_bitrate.or(f.bitrate).unwrap_or(0) as i64;
    (itag_tier, br)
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
        .max_by_key(|f| format_quality_rank(f, prefer_opus))?;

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
    fn picks_highest_bitrate_and_skips_ciphered_formats() {
        let formats = vec![
            AdaptiveFormat {
                itag: Some(251),
                url: None, // ciphered — must be skipped!
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(160_000),
                average_bitrate: None,
                content_length: Some("3000000".into()),
                loudness_db: Some(-12.5),
            },
            AdaptiveFormat {
                itag: Some(250),
                url: Some("https://rr1.googlevideo.com/videoplayback?expire=2000000000".into()),
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(72_000),
                average_bitrate: None,
                content_length: Some("1500000".into()),
                loudness_db: Some(-14.0),
            },
            AdaptiveFormat {
                itag: Some(140),
                url: Some("https://rr1.googlevideo.com/videoplayback?expire=2000000000".into()),
                mime_type: Some("audio/mp4; codecs=\"mp4a.40.2\"".into()),
                bitrate: Some(128_000),
                average_bitrate: None,
                content_length: Some("2500000".into()),
                loudness_db: Some(-14.0),
            },
        ];

        // Audiophile ranker picks 140 (128k AAC) over low-bitrate 250 (72k Opus)
        let best = pick_best_audio_format(&formats, "abc", true).unwrap();
        assert_eq!(best.itag, Some(140));
        assert_eq!(best.mime_type, "audio/mp4");
        assert_eq!(best.source_backend, "innertube-fast");
        assert_eq!(best.expires_at_unix_ms, 2_000_000_000_000);

        let aac = pick_best_audio_format(&formats, "abc", false).unwrap();
        assert_eq!(aac.itag, Some(140));
        assert_eq!(aac.mime_type, "audio/mp4");
    }

    #[test]
    fn picks_highest_bitrate_itag_order() {
        let mk = |itag: u32, mime: &str, br: u64| AdaptiveFormat {
            itag: Some(itag),
            url: Some("https://rr1.googlevideo.com/videoplayback?expire=2000000000".into()),
            mime_type: Some(mime.into()),
            bitrate: Some(br),
            average_bitrate: Some(br),
            content_length: Some("3000000".into()),
            loudness_db: None,
        };
        let all = vec![
            mk(139, "audio/mp4", 48_000),
            mk(249, "audio/webm; codecs=\"opus\"", 50_000),
            mk(250, "audio/webm; codecs=\"opus\"", 70_000),
            mk(140, "audio/mp4", 128_000),
            mk(141, "audio/mp4", 256_000),
            mk(251, "audio/webm; codecs=\"opus\"", 160_000),
            mk(774, "audio/webm; codecs=\"opus\"", 256_000),
        ];
        assert_eq!(pick_best_audio_format(&all, "x", true).unwrap().itag, Some(774));
        let no_774: Vec<_> = all.iter().filter(|f| f.itag != Some(774)).cloned().collect();
        assert_eq!(pick_best_audio_format(&no_774, "x", true).unwrap().itag, Some(251));
        assert_eq!(pick_best_audio_format(&no_774, "x", false).unwrap().itag, Some(141));
    }

    #[test]
    fn visionos_is_primary_and_client_profile_names_are_distinct() {
        assert_eq!(CLIENT_PROFILES[0].name, "VISIONOS");
        let mut seen = std::collections::HashSet::new();
        for p in CLIENT_PROFILES {
            assert!(seen.insert(p.name), "duplicate InnerTube client name: {}", p.name);
        }
        assert!(seen.len() >= 4, "expected at least 4 distinct fallback clients");
    }

    #[test]
    fn user_agent_matches_backend() {
        assert_eq!(CLIENT_PROFILES.len(), CLIENT_COUNT);
        assert_eq!(user_agent_for_backend("VISIONOS"), VISIONOS_UA);
        assert_eq!(user_agent_for_backend("IOS"), IOS_UA);
        assert_eq!(user_agent_for_backend("ANDROID"), ANDROID_UA);
        assert_eq!(user_agent_for_backend("ANDROID_VR"), ANDROID_VR_UA);
        assert_eq!(user_agent_for_backend("ANDROID_MUSIC"), ANDROID_MUSIC_UA);
        assert_eq!(user_agent_for_backend("MWEB"), MWEB_UA);
    }

    #[test]
    fn extract_json_str_field_parses_visitor_and_key() {
        let sample = r#"{"VISITOR_DATA":"Cgt12345","INNERTUBE_API_KEY":"AIzaSyTestKey"}"#;
        assert_eq!(
            extract_json_str_field(sample, "VISITOR_DATA").as_deref(),
            Some("Cgt12345")
        );
        assert_eq!(
            extract_json_str_field(sample, "INNERTUBE_API_KEY").as_deref(),
            Some("AIzaSyTestKey")
        );
        assert_eq!(extract_json_str_field(sample, "MISSING"), None);
    }

    #[test]
    fn extract_json_str_field_handles_empty_unterminated_and_escaped_quotes() {
        assert_eq!(extract_json_str_field(r#"{"K":""}"#, "K"), None);
        assert_eq!(extract_json_str_field(r#"{"K":"abc"#, "K"), None);
        assert_eq!(
            extract_json_str_field(r#"{"K":"a\"b\\c"}"#, "K").as_deref(),
            Some(r#"a"b\c"#)
        );
    }

    #[test]
    fn user_agent_unknown_backend_falls_back_to_visionos() {
        assert_eq!(user_agent_for_backend("UNKNOWN_CLIENT"), VISIONOS_UA);
        assert_eq!(user_agent_for_backend(""), VISIONOS_UA);
    }

    #[test]
    fn pick_best_audio_format_ranks_bitrate_missing_length_and_fallback_expire() {
        let formats = vec![
            AdaptiveFormat {
                itag: Some(250),
                url: Some("https://rr1.googlevideo.com/videoplayback?mime=audio".into()),
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(70_000),
                average_bitrate: None,
                content_length: None,
                loudness_db: None,
            },
            AdaptiveFormat {
                itag: Some(251),
                url: Some("https://rr1.googlevideo.com/videoplayback?mime=audio".into()),
                mime_type: Some("audio/webm; codecs=\"opus\"".into()),
                bitrate: Some(160_000),
                average_bitrate: None,
                content_length: None, // missing contentLength allowed
                loudness_db: Some(-10.0),
            },
            AdaptiveFormat {
                itag: Some(18),
                url: Some("https://rr1.googlevideo.com/videoplayback?mime=video".into()),
                mime_type: Some("video/mp4".into()),
                bitrate: Some(900_000),
                average_bitrate: None,
                content_length: Some("5000000".into()),
                loudness_db: None,
            },
            AdaptiveFormat {
                itag: Some(999),
                url: Some("ftp://invalid.example/audio".into()),
                mime_type: Some("audio/webm".into()),
                bitrate: Some(999_000),
                average_bitrate: None,
                content_length: Some("5000000".into()),
                loudness_db: None,
            },
        ];

        let before_ms = chrono::Utc::now().timestamp_millis();
        let best = pick_best_audio_format(&formats, "vid-no-exp", true).unwrap();
        assert_eq!(best.itag, Some(251));
        assert_eq!(best.bitrate_kbps, 160);
        assert_eq!(best.content_length, None);
        // Fallback expire is ~5 hours in the future
        assert!(best.expires_at_unix_ms >= before_ms + 4 * 3600 * 1000);
        assert!(pick_best_audio_format(&[], "empty", true).is_none());
    }

    #[test]
    fn fast_resolver_initializes_and_resets_cooldowns() {
        let resolver = InnerTubeFastResolver::new();
        if let Ok(mut g) = resolver.cooldowns.lock() {
            g[0] = Some(Instant::now() + Duration::from_secs(60));
        }
        resolver.reset_cooldowns();
        let g = resolver.cooldowns.lock().unwrap();
        assert!(g.iter().all(|c| c.is_none()));
    }

    #[tokio::test]
    async fn warm_session_returns_immediately_when_visitor_cached_and_fresh() {
        let resolver = InnerTubeFastResolver::new();
        {
            let mut guard = resolver.visitor.write().await;
            *guard = Some(VisitorSession {
                visitor_data: "cached_vd".into(),
                api_key: Some("cached_key".into()),
                fetched_at: Instant::now(),
            });
        }
        resolver.reset_cooldowns();
        // Should return instantly without overwriting the cached fresh session
        resolver.warm_session().await;
        let guard = resolver.visitor.read().await;
        let sess = guard.as_ref().unwrap();
        assert_eq!(sess.visitor_data, "cached_vd");
        assert_eq!(sess.api_key.as_deref(), Some("cached_key"));
    }
}
