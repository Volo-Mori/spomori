#[cfg(not(any(target_os = "android", target_os = "ios")))]
use serde::Deserialize;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tokio::process::Command;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::domain::ResolvedStream;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::error::CoreError;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Deserialize)]
struct YtDlpFormat {
    url: Option<String>,
    ext: Option<String>,
    acodec: Option<String>,
    vcodec: Option<String>,
    abr: Option<f64>,
    filesize: Option<u64>,
    format_id: Option<String>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Deserialize)]
struct YtDlpJson {
    formats: Option<Vec<YtDlpFormat>>,
    url: Option<String>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub async fn resolve_via_ytdlp(
    video_id: &str,
    prefer_opus: bool,
    custom_path: Option<&str>,
) -> Result<ResolvedStream, CoreError> {
    let bin = custom_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("yt-dlp");
    let url = format!("https://music.youtube.com/watch?v={video_id}");

    let mut cmd = Command::new(bin);
    cmd.kill_on_drop(true);
    cmd.args([
        "-J",
        "--no-playlist",
        "--no-warnings",
        "--no-check-formats",
        "--skip-download",
        "-f",
        if prefer_opus {
            "251/250/140/bestaudio"
        } else {
            "140/251/bestaudio"
        },
        &url,
    ]);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let output = cmd
        .output()
        .await
        .map_err(|e| CoreError::StreamUnavailable(format!("yt-dlp exec failed: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(CoreError::StreamUnavailable(format!(
            "yt-dlp failed: {}",
            stderr.chars().take(200).collect::<String>()
        )));
    }

    let parsed: YtDlpJson = serde_json::from_slice(&output.stdout)
        .map_err(|e| CoreError::StreamUnavailable(format!("yt-dlp json parse failed: {e}")))?;

    let formats = parsed.formats.unwrap_or_default();
    let audio_only: Vec<&YtDlpFormat> = formats
        .iter()
        .filter(|f| {
            f.url.is_some()
                && f.vcodec.as_deref().map(|v| v == "none").unwrap_or(true)
                && f.acodec.as_deref().map(|a| a != "none").unwrap_or(false)
        })
        .collect();

    let best = audio_only
        .iter()
        .max_by_key(|f| {
            let is_opus = f.acodec.as_deref().map(|a| a.contains("opus")).unwrap_or(false);
            let codec_rank = if prefer_opus {
                i32::from(is_opus) * 10_000
            } else {
                i32::from(!is_opus) * 10_000
            };
            codec_rank + f.abr.unwrap_or(0.0) as i32
        })
        .copied();

    let (stream_url, mime_type, bitrate_kbps, content_length, itag) = if let Some(f) = best {
        let mime = if f.acodec.as_deref().map(|a| a.contains("opus")).unwrap_or(false)
            || f.ext.as_deref() == Some("webm")
        {
            "audio/webm"
        } else {
            "audio/mp4"
        };
        (
            f.url.clone().unwrap_or_default(),
            mime.to_string(),
            f.abr.unwrap_or(128.0) as u32,
            f.filesize,
            f.format_id.as_deref().and_then(|s| s.parse::<u32>().ok()),
        )
    } else if let Some(u) = parsed.url {
        (u, "audio/webm".to_string(), 128, None, None)
    } else {
        return Err(CoreError::StreamUnavailable("yt-dlp returned no audio formats".into()));
    };

    let expires_at_unix_ms = parse_expire_param(&stream_url)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis() + 5 * 3600 * 1000);

    Ok(ResolvedStream {
        video_id: video_id.to_string(),
        url: stream_url,
        mime_type,
        content_length,
        bitrate_kbps,
        itag,
        loudness_db: None,
        expires_at_unix_ms,
        source_backend: "yt-dlp",
    })
}

pub fn parse_expire_param(url: &str) -> Option<i64> {
    let query = url.split('?').nth(1)?;
    for part in query.split('&') {
        if let Some(val) = part.strip_prefix("expire=") {
            if let Ok(sec) = val.parse::<i64>() {
                return Some(sec * 1000);
            }
        }
    }
    None
}
