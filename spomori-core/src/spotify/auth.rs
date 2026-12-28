use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use totp_rs::{Algorithm, Totp};

use crate::db::{state_repo, Database};
use crate::domain::AuthStatus;
use crate::error::CoreError;
use crate::ports::SecureStore;

pub const KEY_SP_DC: &str = "spotify.sp_dc";
const SETTING_TOTP_CFG: &str = "spotify.totp_config";
pub const SPOTIFY_APP_VERSION: &str = "896000000";
pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

// Verified live from Spotify web-player.702c8a60.js (2026-12-28).
// Auto-refreshed & cached in SQLite whenever Spotify rotates versions.
const DEFAULT_TOTP_VER: u32 = 61;
const DEFAULT_TOTP_STR: &str = r#",7/*F("rLJ2oxaKL^f+E1xvP@N"#;

#[derive(Debug, Clone)]
pub struct SpotifyTokens {
    pub access_token: String,
    pub client_id: String,
    pub client_token: Option<String>,
    pub expires_at_unix_ms: i64,
    pub is_anonymous: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TotpSecretConfig {
    version: u32,
    secret_bytes: Vec<u8>,
}

#[derive(Default)]
struct RefreshBreaker {
    last_bundle_refresh: Option<Instant>,
    last_token_failure: Option<Instant>,
    consecutive_failures: u32,
}

impl RefreshBreaker {
    fn can_refresh_bundle(&self) -> bool {
        self.last_bundle_refresh
            .map(|t| t.elapsed() >= Duration::from_secs(120))
            .unwrap_or(true)
    }

    fn is_token_circuit_open(&self) -> bool {
        self.consecutive_failures >= 3
            && self
                .last_token_failure
                .map(|t| t.elapsed() < Duration::from_secs(60))
                .unwrap_or(false)
    }

    fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.last_token_failure = None;
    }

    fn record_failure(&mut self) {
        self.consecutive_failures += 1;
        self.last_token_failure = Some(Instant::now());
    }
}

#[derive(Deserialize)]
struct ServerTimeResponse {
    #[serde(rename = "serverTime")]
    server_time: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccessTokenResponse {
    access_token: String,
    client_id: Option<String>,
    access_token_expiration_timestamp_ms: i64,
    is_anonymous: Option<bool>,
}

#[derive(Serialize)]
struct ClientTokenRequest<'a> {
    client_data: ClientData<'a>,
}

#[derive(Serialize)]
struct ClientData<'a> {
    client_version: &'a str,
    client_id: &'a str,
    js_sdk_data: JsSdkData<'a>,
}

#[derive(Serialize)]
struct JsSdkData<'a> {
    device_brand: &'a str,
    device_model: &'a str,
    os: &'a str,
    os_version: &'a str,
    device_id: &'a str,
    device_type: &'a str,
}

#[derive(Deserialize)]
struct ClientTokenResponse {
    granted_token: Option<GrantedToken>,
}

#[derive(Deserialize)]
struct GrantedToken {
    token: String,
}

pub struct SpotifyAuth {
    http: Client,
    db: Database,
    store: Arc<dyn SecureStore>,
    tokens: RwLock<Option<SpotifyTokens>>,
    totp_cfg: RwLock<TotpSecretConfig>,
    time_skew_sec: RwLock<Option<i64>>,
    breaker: RwLock<RefreshBreaker>,
    device_id: String,
}

impl SpotifyAuth {
    pub fn new(http: Client, db: Database, store: Arc<dyn SecureStore>) -> Self {
        let initial_cfg = db
            .read(|c| state_repo::get_setting::<TotpSecretConfig>(c, SETTING_TOTP_CFG))
            .ok()
            .flatten()
            .filter(|cfg| cfg.version >= DEFAULT_TOTP_VER && !cfg.secret_bytes.is_empty())
            .unwrap_or_else(|| TotpSecretConfig {
                version: DEFAULT_TOTP_VER,
                secret_bytes: derive_secret_from_str(DEFAULT_TOTP_STR),
            });

        Self {
            http,
            db,
            store,
            tokens: RwLock::new(None),
            totp_cfg: RwLock::new(initial_cfg),
            time_skew_sec: RwLock::new(None),
            breaker: RwLock::new(RefreshBreaker::default()),
            device_id: uuid::Uuid::new_v4().to_string(),
        }
    }

    pub fn has_sp_dc(&self) -> bool {
        self.store
            .get_secret(KEY_SP_DC)
            .ok()
            .flatten()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    /// Injects a live access token captured directly from the ephemeral login WebView as an instant fallback.
    pub async fn seed_captured_access_token(
        &self,
        access_token: String,
        client_id: Option<String>,
        expires_at_unix_ms: i64,
        is_anonymous: bool,
    ) {
        if access_token.len() < 20 || expires_at_unix_ms <= local_unix_ms() + 60_000 {
            return;
        }
        let cid = client_id.unwrap_or_else(|| "d8a5ed958d274c2e8ee717e6a4b0971d".to_string());
        let client_token = self.fetch_client_token(&cid).await.ok();
        *self.tokens.write().await = Some(SpotifyTokens {
            access_token,
            client_id: cid,
            client_token,
            expires_at_unix_ms,
            is_anonymous,
        });
        self.breaker.write().await.record_success();
    }

    pub async fn set_sp_dc(&self, sp_dc: &str) -> Result<AuthStatus, CoreError> {
        let cleaned = sp_dc.trim().trim_matches('"');
        if cleaned.len() < 16 {
            return Err(CoreError::InvalidInput("sp_dc cookie looks too short".into()));
        }
        self.store.set_secret(KEY_SP_DC, cleaned)?;
        // Reset breaker when user supplies a fresh cookie
        *self.breaker.write().await = RefreshBreaker::default();
        // Keep a valid captured non-anonymous token if already seeded, otherwise mint fresh
        let tok = self.get_valid_tokens(true).await?;
        Ok(AuthStatus {
            authenticated: !tok.is_anonymous,
            user_name: None,
            user_uri: None,
            avatar_url: None,
            expires_at_unix_ms: Some(tok.expires_at_unix_ms),
            has_client_token: tok.client_token.is_some(),
        })
    }

    pub async fn logout(&self) -> Result<(), CoreError> {
        self.store.delete_secret(KEY_SP_DC)?;
        *self.tokens.write().await = None;
        *self.breaker.write().await = RefreshBreaker::default();
        Ok(())
    }

    pub async fn status(&self) -> AuthStatus {
        let has_dc = self.has_sp_dc();
        let guard = self.tokens.read().await;
        if let Some(t) = guard.as_ref() {
            AuthStatus {
                authenticated: (has_dc || !t.is_anonymous) && !t.is_anonymous,
                user_name: None,
                user_uri: None,
                avatar_url: None,
                expires_at_unix_ms: Some(t.expires_at_unix_ms),
                has_client_token: t.client_token.is_some(),
            }
        } else {
            AuthStatus {
                authenticated: has_dc,
                ..Default::default()
            }
        }
    }

    pub async fn get_valid_tokens(&self, require_user: bool) -> Result<SpotifyTokens, CoreError> {
        let now_ms = local_unix_ms();
        {
            let guard = self.tokens.read().await;
            if let Some(t) = guard.as_ref() {
                if (!require_user || !t.is_anonymous) && t.expires_at_unix_ms > now_ms + 60_000 {
                    return Ok(t.clone());
                }
            }
        }

        if self.breaker.read().await.is_token_circuit_open() {
            return Err(CoreError::RateLimited(
                "Spotify token refresh paused after repeated failures; retry in 60s.".into(),
            ));
        }

        let sp_dc = self.store.get_secret(KEY_SP_DC)?;
        if require_user && sp_dc.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(CoreError::AuthRequired);
        }

        match self.mint_tokens_with_retry(sp_dc.as_deref()).await {
            Ok(minted) => {
                if require_user && minted.is_anonymous {
                    self.breaker.write().await.record_failure();
                    return Err(CoreError::AuthFailed(
                        "Spotify returned an anonymous session; please sign in again.".into(),
                    ));
                }
                self.breaker.write().await.record_success();
                *self.tokens.write().await = Some(minted.clone());
                Ok(minted)
            }
            Err(e) => {
                self.breaker.write().await.record_failure();
                Err(e)
            }
        }
    }

    pub async fn server_time_sec(&self) -> i64 {
        if let Some(skew) = *self.time_skew_sec.read().await {
            return local_unix_sec() + skew;
        }
        for url in [
            "https://open.spotify.com/api/server-time",
            "https://open.spotify.com/server-time",
        ] {
            if let Ok(r) = self
                .http
                .get(url)
                .header("User-Agent", USER_AGENT)
                .header("Origin", "https://open.spotify.com")
                .header("Referer", "https://open.spotify.com/")
                .send()
                .await
            {
                if let Ok(body) = r.json::<ServerTimeResponse>().await {
                    let skew = body.server_time - local_unix_sec();
                    *self.time_skew_sec.write().await = Some(skew);
                    return body.server_time;
                }
            }
        }
        local_unix_sec()
    }

    async fn mint_tokens_with_retry(&self, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        // Attempt 1: cached / current live TOTP secret
        match self.exchange_token(sp_dc).await {
            Ok(mut tok) => {
                tok.client_token = self.fetch_client_token(&tok.client_id).await.ok();
                return Ok(tok);
            }
            Err(first_err) => {
                tracing::warn!("Spotify /api/token failed ({first_err}); checking bundle refresh");
                if !self.breaker.read().await.can_refresh_bundle() {
                    return Err(first_err);
                }
            }
        }

        // Attempt 2: scrape live web-player JS bundle for rotated TOTP table (cooldown guarded)
        {
            self.breaker.write().await.last_bundle_refresh = Some(Instant::now());
        }
        if let Ok(true) = self.refresh_totp_secret_from_bundle().await {
            if let Ok(mut tok) = self.exchange_token(sp_dc).await {
                tok.client_token = self.fetch_client_token(&tok.client_id).await.ok();
                return Ok(tok);
            }
        }

        // Final fallback: legacy endpoint
        let mut tok = self.exchange_token_legacy(sp_dc).await?;
        tok.client_token = self.fetch_client_token(&tok.client_id).await.ok();
        Ok(tok)
    }

    fn compute_totp(&self, cfg: &TotpSecretConfig, ts_sec: i64) -> Result<String, CoreError> {
        #[allow(deprecated)]
        let totp = Totp::new(Algorithm::SHA1, 6, 1, 30, cfg.secret_bytes.clone())
            .map_err(|e| CoreError::AuthFailed(format!("totp init: {e}")))?;
        Ok(totp.generate(ts_sec.max(0) as u64).to_string())
    }

    async fn exchange_token(&self, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        let server_ts = self.server_time_sec().await;
        let local_ts = local_unix_sec();
        let cfg = self.totp_cfg.read().await.clone();
        let code_local = self.compute_totp(&cfg, local_ts)?;
        let code_server = self.compute_totp(&cfg, server_ts)?;
        // Matches Spotify's live web-player.js eV("init", productType, serverTime) query shape
        let url = format!(
            "https://open.spotify.com/api/token?reason=init&productType=web-player&totp={code_local}&totpServer={code_server}&totpVer={ver}",
            ver = cfg.version
        );
        self.request_token_url(&url, sp_dc).await
    }

    async fn exchange_token_legacy(&self, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        let server_ts = self.server_time_sec().await;
        let cfg = self.totp_cfg.read().await.clone();
        let code = self.compute_totp(&cfg, server_ts)?;
        let url = format!(
            "https://open.spotify.com/get_access_token?reason=transport&productType=web-player&totp={code}&totpVer={ver}&ts={ts}",
            ver = cfg.version,
            ts = server_ts
        );
        self.request_token_url(&url, sp_dc).await
    }

    async fn request_token_url(&self, url: &str, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        let mut req = self
            .http
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("App-Platform", "WebPlayer")
            .header("spotify-app-version", SPOTIFY_APP_VERSION)
            .header("Referer", "https://open.spotify.com/")
            .header("Origin", "https://open.spotify.com")
            .header("Accept", "application/json");
        if let Some(dc) = sp_dc.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.header("Cookie", format!("sp_dc={dc}"));
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(CoreError::AuthFailed(format!(
                "token endpoint HTTP {status}: {}",
                text.chars().take(180).collect::<String>()
            )));
        }
        let body: AccessTokenResponse = resp.json().await?;
        Ok(SpotifyTokens {
            access_token: body.access_token,
            client_id: body
                .client_id
                .unwrap_or_else(|| "d8a5ed958d274c2e8ee717e6a4b0971d".to_string()),
            client_token: None,
            expires_at_unix_ms: body.access_token_expiration_timestamp_ms,
            is_anonymous: body.is_anonymous.unwrap_or(false),
        })
    }

    async fn fetch_client_token(&self, client_id: &str) -> Result<String, CoreError> {
        let payload = ClientTokenRequest {
            client_data: ClientData {
                client_version: "1.2.60.0",
                client_id,
                js_sdk_data: JsSdkData {
                    device_brand: "unknown",
                    device_model: "unknown",
                    os: "windows",
                    os_version: "NT 10.0",
                    device_id: &self.device_id,
                    device_type: "computer",
                },
            },
        };
        let resp = self
            .http
            .post("https://clienttoken.spotify.com/v1/clienttoken")
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .header("User-Agent", USER_AGENT)
            .header("Origin", "https://open.spotify.com")
            .header("Referer", "https://open.spotify.com/")
            .json(&payload)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(CoreError::AuthFailed(format!(
                "clienttoken HTTP {}",
                resp.status()
            )));
        }
        let parsed: ClientTokenResponse = resp.json().await?;
        parsed
            .granted_token
            .map(|g| g.token)
            .ok_or_else(|| CoreError::AuthFailed("clienttoken missing granted_token".into()))
    }

    /// Scans Spotify's live `web-player.*.js` bundle for BOTH 2026 string-table secrets
    /// (`{secret:'...',version:61}`) and legacy numeric byte arrays (`{secret:[...],version:19}`).
    async fn refresh_totp_secret_from_bundle(&self) -> Result<bool, CoreError> {
        let html = self
            .http
            .get("https://open.spotify.com/")
            .header("User-Agent", USER_AGENT)
            .send()
            .await?
            .text()
            .await?;
        let chunk_re = Regex::new(
            r#"https://open\.spotifycdn\.com/cdn/build/web-player/web-player\.[a-zA-Z0-9]+\.js"#,
        )
        .map_err(|e| CoreError::Internal(e.to_string()))?;

        let mut urls: Vec<String> = chunk_re
            .find_iter(&html)
            .map(|m| m.as_str().to_string())
            .collect();
        urls.sort();
        urls.dedup();

        for chunk_url in urls {
            let Ok(resp) = self
                .http
                .get(&chunk_url)
                .header("User-Agent", USER_AGENT)
                .send()
                .await
            else {
                continue;
            };
            let Ok(js) = resp.text().await else { continue };
            if let Some(cfg) = parse_totp_secret_from_js(&js) {
                tracing::info!("Refreshed Spotify TOTP secret to version {}", cfg.version);
                let _ = self
                    .db
                    .write(|c| state_repo::set_setting(c, SETTING_TOTP_CFG, &cfg));
                *self.totp_cfg.write().await = cfg;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Parses the highest-version Spotify TOTP secret from a live web-player JS chunk.
/// Supports both 2026 string-literal format and legacy numeric array format.
fn parse_totp_secret_from_js(js: &str) -> Option<TotpSecretConfig> {
    let mut best: Option<TotpSecretConfig> = None;

    // Format A (2026+): {secret:'...',version:61} or {secret:"...",version:61}
    if let Ok(re_single) = Regex::new(r#"\{secret:'((?:\\.|[^'\\]){10,128})',version:(\d{2,4})\}"#) {
        for cap in re_single.captures_iter(js) {
            if let Ok(ver) = cap[2].parse::<u32>() {
                let raw = unescape_js_string(&cap[1]);
                if best.as_ref().map(|b| ver > b.version).unwrap_or(true) {
                    best = Some(TotpSecretConfig {
                        version: ver,
                        secret_bytes: derive_secret_from_str(&raw),
                    });
                }
            }
        }
    }
    if let Ok(re_double) = Regex::new(r#"\{secret:"((?:\\.|[^"\\]){10,128})",version:(\d{2,4})\}"#) {
        for cap in re_double.captures_iter(js) {
            if let Ok(ver) = cap[2].parse::<u32>() {
                let raw = unescape_js_string(&cap[1]);
                if best.as_ref().map(|b| ver > b.version).unwrap_or(true) {
                    best = Some(TotpSecretConfig {
                        version: ver,
                        secret_bytes: derive_secret_from_str(&raw),
                    });
                }
            }
        }
    }

    // Format B (legacy): secret:[59,92,...],version:19
    if let Ok(re_arr) = Regex::new(r#"secret\s*:\s*\[([0-9,\s]+)\]\s*,\s*version\s*:\s*(\d{1,4})"#) {
        for cap in re_arr.captures_iter(js) {
            let nums: Vec<u8> = cap[1]
                .split(',')
                .filter_map(|s| s.trim().parse::<u8>().ok())
                .collect();
            if nums.len() >= 10 {
                if let Ok(ver) = cap[2].parse::<u32>() {
                    if best.as_ref().map(|b| ver > b.version).unwrap_or(true) {
                        best = Some(TotpSecretConfig {
                            version: ver,
                            secret_bytes: derive_secret_from_cipher(&nums),
                        });
                    }
                }
            }
        }
    }

    best
}

fn unescape_js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('x') => {
                    let h: String = chars.by_ref().take(2).collect();
                    if let Ok(v) = u8::from_str_radix(&h, 16) {
                        out.push(v as char);
                    }
                }
                Some('u') => {
                    let h: String = chars.by_ref().take(4).collect();
                    if let Ok(v) = u32::from_str_radix(&h, 16) {
                        if let Some(ch) = char::from_u32(v) {
                            out.push(ch);
                        }
                    }
                }
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn derive_secret_from_str(s: &str) -> Vec<u8> {
    let transformed: String = s
        .encode_utf16()
        .enumerate()
        .map(|(i, code)| ((code as u32) ^ (((i % 33) + 9) as u32)).to_string())
        .collect();
    transformed.into_bytes()
}

fn derive_secret_from_cipher(cipher: &[u8]) -> Vec<u8> {
    let transformed: String = cipher
        .iter()
        .enumerate()
        .map(|(i, b)| (*b ^ ((i % 33) + 9) as u8).to_string())
        .collect();
    transformed.into_bytes()
}

fn local_unix_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn local_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_2026_string_table_totp_secret() {
        let snippet = r#"let eB=[{secret:',7/*F("rLJ2oxaKL^f+E1xvP@N',version:61},{secret:'OmE{ZA.J^":0FG\\Uz?[@WW',version:60}]"#;
        let cfg = parse_totp_secret_from_js(snippet).expect("should parse totpVer 61");
        assert_eq!(cfg.version, 61);
        assert!(!cfg.secret_bytes.is_empty());
    }

    #[test]
    fn parses_escaped_js_secret_and_picks_highest_version() {
        let snippet = r#"[{secret:"abc\\def\"ghi123",version:62},{secret:'zzz1234567890',version:59}]"#;
        let cfg = parse_totp_secret_from_js(snippet).expect("should parse escaped secret");
        assert_eq!(cfg.version, 62);
        let unesc = unescape_js_string(r#"abc\\def\"ghi123"#);
        assert_eq!(unesc, r#"abc\def"ghi123"#);
    }

    #[test]
    fn breaker_pauses_after_3_failures() {
        let mut b = RefreshBreaker::default();
        assert!(!b.is_token_circuit_open());
        b.record_failure();
        b.record_failure();
        assert!(!b.is_token_circuit_open());
        b.record_failure();
        assert!(b.is_token_circuit_open());
        b.record_success();
        assert!(!b.is_token_circuit_open());
    }
}
