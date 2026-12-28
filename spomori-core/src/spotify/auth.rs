use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use totp_rs::{Algorithm, Totp};

use crate::domain::AuthStatus;
use crate::error::CoreError;
use crate::ports::SecureStore;

pub const KEY_SP_DC: &str = "spotify.sp_dc";
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

// Known fallback cipher-derived TOTP secret version + raw bytes (XOR decoded against index % 33 + 9).
// SpotifyAuth auto-refreshes from Spotify's live web-player bundle whenever rotation occurs.
const DEFAULT_TOTP_VER: u32 = 19;
const DEFAULT_TOTP_CIPHER: &[u8] = &[
    59, 92, 46, 86, 51, 90, 52, 87, 50, 91, 49, 88, 56, 84, 57, 83, 55, 85,
];

#[derive(Debug, Clone)]
pub struct SpotifyTokens {
    pub access_token: String,
    pub client_id: String,
    pub client_token: Option<String>,
    pub expires_at_unix_ms: i64,
    pub is_anonymous: bool,
}

#[derive(Debug, Clone)]
struct TotpSecretConfig {
    version: u32,
    secret_bytes: Vec<u8>,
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
    store: Arc<dyn SecureStore>,
    tokens: RwLock<Option<SpotifyTokens>>,
    totp_cfg: RwLock<TotpSecretConfig>,
    time_skew_sec: RwLock<Option<i64>>,
    device_id: String,
}

impl SpotifyAuth {
    pub fn new(http: Client, store: Arc<dyn SecureStore>) -> Self {
        Self {
            http,
            store,
            tokens: RwLock::new(None),
            totp_cfg: RwLock::new(TotpSecretConfig {
                version: DEFAULT_TOTP_VER,
                secret_bytes: derive_secret_from_cipher(DEFAULT_TOTP_CIPHER),
            }),
            time_skew_sec: RwLock::new(None),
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

    pub async fn set_sp_dc(&self, sp_dc: &str) -> Result<AuthStatus, CoreError> {
        let cleaned = sp_dc.trim().trim_matches('"');
        if cleaned.len() < 16 {
            return Err(CoreError::InvalidInput("sp_dc cookie looks too short".into()));
        }
        self.store.set_secret(KEY_SP_DC, cleaned)?;
        *self.tokens.write().await = None;
        // Validate immediately by minting tokens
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
        Ok(())
    }

    pub async fn status(&self) -> AuthStatus {
        let has_dc = self.has_sp_dc();
        let guard = self.tokens.read().await;
        if let Some(t) = guard.as_ref() {
            AuthStatus {
                authenticated: has_dc && !t.is_anonymous,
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
        let now_ms = chrono::Utc::now().timestamp_millis();
        {
            let guard = self.tokens.read().await;
            if let Some(t) = guard.as_ref() {
                if (!require_user || !t.is_anonymous) && t.expires_at_unix_ms > now_ms + 60_000 {
                    return Ok(t.clone());
                }
            }
        }

        let sp_dc = self.store.get_secret(KEY_SP_DC)?;
        if require_user && sp_dc.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(CoreError::AuthRequired);
        }

        let minted = self.mint_tokens_with_retry(sp_dc.as_deref()).await?;
        if require_user && minted.is_anonymous {
            return Err(CoreError::AuthFailed("Spotify returned anonymous session; sp_dc may be expired".into()));
        }
        *self.tokens.write().await = Some(minted.clone());
        Ok(minted)
    }

    async fn server_time_sec(&self) -> i64 {
        if let Some(skew) = *self.time_skew_sec.read().await {
            return local_unix_sec() + skew;
        }
        let resp = self
            .http
            .get("https://open.spotify.com/api/server-time")
            .header("User-Agent", USER_AGENT)
            .send()
            .await;
        if let Ok(r) = resp {
            if let Ok(body) = r.json::<ServerTimeResponse>().await {
                let skew = body.server_time - local_unix_sec();
                *self.time_skew_sec.write().await = Some(skew);
                return body.server_time;
            }
        }
        // Secondary endpoint fallback
        if let Ok(r) = self
            .http
            .get("https://open.spotify.com/server-time")
            .header("User-Agent", USER_AGENT)
            .send()
            .await
        {
            if let Ok(body) = r.json::<ServerTimeResponse>().await {
                let skew = body.server_time - local_unix_sec();
                *self.time_skew_sec.write().await = Some(skew);
                return body.server_time;
            }
        }
        local_unix_sec()
    }

    async fn mint_tokens_with_retry(&self, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        // Attempt 1 with current TOTP secret
        match self.exchange_token(sp_dc).await {
            Ok(mut tok) => {
                tok.client_token = self.fetch_client_token(&tok.client_id).await.ok();
                return Ok(tok);
            }
            Err(first_err) => {
                tracing::warn!("First Spotify token exchange failed ({first_err}), attempting TOTP secret refresh");
            }
        }

        // Attempt 2: scrape live web-player bundle for updated rotating TOTP secret
        if let Ok(updated) = self.refresh_totp_secret_from_bundle().await {
            if updated {
                if let Ok(mut tok) = self.exchange_token(sp_dc).await {
                    tok.client_token = self.fetch_client_token(&tok.client_id).await.ok();
                    return Ok(tok);
                }
            }
        }

        // Final fallback to legacy get_access_token path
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
        let ts_sec = self.server_time_sec().await;
        let cfg = self.totp_cfg.read().await.clone();
        let code = self.compute_totp(&cfg, ts_sec)?;
        let url = format!(
            "https://open.spotify.com/api/token?reason=init&productType=web-player&totp={code}&totpServer={code}&totpVer={ver}&sTime={ts}&cTime={ts}",
            ver = cfg.version,
            ts = ts_sec
        );
        self.request_token_url(&url, sp_dc).await
    }

    async fn exchange_token_legacy(&self, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        let ts_sec = self.server_time_sec().await;
        let cfg = self.totp_cfg.read().await.clone();
        let code = self.compute_totp(&cfg, ts_sec)?;
        let url = format!(
            "https://open.spotify.com/get_access_token?reason=transport&productType=web-player&totp={code}&totpVer={ver}&ts={ts}",
            ver = cfg.version,
            ts = ts_sec
        );
        self.request_token_url(&url, sp_dc).await
    }

    async fn request_token_url(&self, url: &str, sp_dc: Option<&str>) -> Result<SpotifyTokens, CoreError> {
        let mut req = self
            .http
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("App-Platform", "WebPlayer")
            .header("Referer", "https://open.spotify.com/")
            .header("Origin", "https://open.spotify.com");
        if let Some(dc) = sp_dc.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.header("Cookie", format!("sp_dc={dc}"));
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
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

    /// Scans Spotify's live web-player JS chunk for rotating `{secret: [...], version: N}` pairs.
    async fn refresh_totp_secret_from_bundle(&self) -> Result<bool, CoreError> {
        let html = self
            .http
            .get("https://open.spotify.com/")
            .header("User-Agent", USER_AGENT)
            .send()
            .await?
            .text()
            .await?;
        let chunk_re = Regex::new(r#"https://open\.spotifycdn\.com/cdn/build/web-player/web-player\.[a-zA-Z0-9]+\.js"#)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let Some(chunk_url) = chunk_re.find(&html).map(|m| m.as_str().to_string()) else {
            return Ok(false);
        };
        let js = self
            .http
            .get(&chunk_url)
            .header("User-Agent", USER_AGENT)
            .send()
            .await?
            .text()
            .await?;

        let secret_re = Regex::new(r#"secret\s*:\s*\[([0-9,\s]+)\]\s*,\s*version\s*:\s*(\d+)"#)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let mut best: Option<(u32, Vec<u8>)> = None;
        for cap in secret_re.captures_iter(&js) {
            let nums: Vec<u8> = cap[1]
                .split(',')
                .filter_map(|s| s.trim().parse::<u8>().ok())
                .collect();
            if nums.len() >= 10 {
                if let Ok(ver) = cap[2].parse::<u32>() {
                    if best.as_ref().map(|(v, _)| ver > *v).unwrap_or(true) {
                        best = Some((ver, nums));
                    }
                }
            }
        }
        if let Some((ver, cipher)) = best {
            let derived = derive_secret_from_cipher(&cipher);
            tracing::info!("Updated Spotify rotating TOTP secret to version {ver}");
            *self.totp_cfg.write().await = TotpSecretConfig {
                version: ver,
                secret_bytes: derived,
            };
            return Ok(true);
        }
        Ok(false)
    }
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
