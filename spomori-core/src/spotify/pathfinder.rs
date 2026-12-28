use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use regex::Regex;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::db::{state_repo, Database};
use crate::error::CoreError;

use super::auth::SpotifyAuth;

const PATHFINDER_V2_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const PATHFINDER_V1_URL: &str = "https://api-partner.spotify.com/pathfinder/v1/query";
use super::auth::{SPOTIFY_APP_VERSION, USER_AGENT};

#[derive(Serialize)]
struct PersistedQueryExt<'a> {
    version: u8,
    #[serde(rename = "sha256Hash")]
    sha256_hash: &'a str,
}

#[derive(Serialize)]
struct PathfinderExtensions<'a> {
    #[serde(rename = "persistedQuery")]
    persisted_query: PersistedQueryExt<'a>,
}

#[derive(Serialize)]
struct PathfinderRequest<'a> {
    variables: &'a Value,
    #[serde(rename = "operationName")]
    operation_name: &'a str,
    extensions: PathfinderExtensions<'a>,
}

pub struct PathfinderClient {
    http: Client,
    db: Database,
    auth: Arc<SpotifyAuth>,
    last_heal_at: Mutex<Option<Instant>>,
}

impl PathfinderClient {
    pub fn new(http: Client, db: Database, auth: Arc<SpotifyAuth>) -> Self {
        Self {
            http,
            db,
            auth,
            last_heal_at: Mutex::new(None),
        }
    }

    pub async fn query(
        &self,
        operation_name: &str,
        variables: Value,
        require_user: bool,
    ) -> Result<Value, CoreError> {
        let hash = self
            .db
            .read(|conn| state_repo::get_pathfinder_hash(conn, operation_name))?
            .ok_or_else(|| CoreError::PathfinderHashExpired(operation_name.to_string()))?;

        match self
            .execute_query(operation_name, &hash, &variables, require_user)
            .await
        {
            Ok(v) => Ok(v),
            Err(CoreError::PathfinderHashExpired(_)) => {
                tracing::warn!("Pathfinder hash expired for '{operation_name}', running self-heal");
                self.heal_hashes().await?;
                let refreshed = self
                    .db
                    .read(|conn| state_repo::get_pathfinder_hash(conn, operation_name))?
                    .ok_or_else(|| CoreError::PathfinderHashExpired(operation_name.to_string()))?;
                self.execute_query(operation_name, &refreshed, &variables, require_user)
                    .await
            }
            Err(e) => Err(e),
        }
    }

    async fn execute_query(
        &self,
        operation_name: &str,
        sha256_hash: &str,
        variables: &Value,
        require_user: bool,
    ) -> Result<Value, CoreError> {
        let tokens = self.auth.get_valid_tokens(require_user).await?;
        let payload = PathfinderRequest {
            variables,
            operation_name,
            extensions: PathfinderExtensions {
                persisted_query: PersistedQueryExt {
                    version: 1,
                    sha256_hash,
                },
            },
        };

        let mut req = self
            .http
            .post(PATHFINDER_V2_URL)
            .header("Authorization", format!("Bearer {}", tokens.access_token))
            .header("App-Platform", "WebPlayer")
            .header("spotify-app-version", SPOTIFY_APP_VERSION)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json;charset=UTF-8")
            .header("Origin", "https://open.spotify.com")
            .header("Referer", "https://open.spotify.com/")
            .header("User-Agent", USER_AGENT);
        if let Some(ct) = tokens.client_token.as_deref() {
            req = req.header("client-token", ct);
        }

        let resp = req.json(&payload).send().await?;
        let status = resp.status();
        if status.as_u16() == 404 {
            // Fallback to v1 GET only when v2 route returns 404
            return self
                .execute_v1_fallback(operation_name, sha256_hash, variables, &tokens)
                .await;
        }
        if status.as_u16() == 429 {
            return Err(CoreError::RateLimited("Spotify Pathfinder rate limited".into()));
        }
        if status.as_u16() == 401 {
            return Err(CoreError::AuthFailed("Spotify token rejected (401)".into()));
        }
        let body: Value = resp.json().await?;
        if let Some(errors) = body.get("errors").and_then(|e| e.as_array()) {
            let expired = errors.iter().any(|err| {
                err.get("message")
                    .and_then(|m| m.as_str())
                    .map(|s| s.contains("PersistedQueryNotFound"))
                    .unwrap_or(false)
            });
            if expired {
                return Err(CoreError::PathfinderHashExpired(operation_name.to_string()));
            }
            if body.get("data").is_none() || body["data"].is_null() {
                return Err(CoreError::SpotifyApi(format!("{errors:?}")));
            }
        }
        if !status.is_success() {
            return Err(CoreError::SpotifyApi(format!("HTTP {status}")));
        }
        Ok(body)
    }

    async fn execute_v1_fallback(
        &self,
        operation_name: &str,
        sha256_hash: &str,
        variables: &Value,
        tokens: &super::auth::SpotifyTokens,
    ) -> Result<Value, CoreError> {
        let vars_json = serde_json::to_string(variables)?;
        let ext_json = serde_json::to_string(&PathfinderExtensions {
            persisted_query: PersistedQueryExt {
                version: 1,
                sha256_hash,
            },
        })?;
        let url = format!(
            "{PATHFINDER_V1_URL}?operationName={}&variables={}&extensions={}",
            urlencoding::encode(operation_name),
            urlencoding::encode(&vars_json),
            urlencoding::encode(&ext_json)
        );
        let mut req = self
            .http
            .get(url)
            .header("Authorization", format!("Bearer {}", tokens.access_token))
            .header("App-Platform", "WebPlayer")
            .header("spotify-app-version", SPOTIFY_APP_VERSION)
            .header("Origin", "https://open.spotify.com")
            .header("Referer", "https://open.spotify.com/")
            .header("User-Agent", USER_AGENT);
        if let Some(ct) = tokens.client_token.as_deref() {
            req = req.header("client-token", ct);
        }
        let body: Value = req.send().await?.json().await?;
        Ok(body)
    }

    /// Scrapes Spotify's live Web Player CDN bundles to refresh rotated persisted-query hashes.
    pub async fn heal_hashes(&self) -> Result<usize, CoreError> {
        {
            let mut last = self.last_heal_at.lock().await;
            if let Some(t) = *last {
                if t.elapsed() < Duration::from_secs(60) {
                    return Ok(0);
                }
            }
            *last = Some(Instant::now());
        }

        let html = self
            .http
            .get("https://open.spotify.com/")
            .header("User-Agent", USER_AGENT)
            .send()
            .await?
            .text()
            .await?;

        let url_re = Regex::new(r#"https://open\.spotifycdn\.com/cdn/build/web-player/[^"'\s]+\.js"#)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let hash_re = Regex::new(r#""([A-Za-z0-9_]+)","query","([0-9a-f]{64})""#)
            .map_err(|e| CoreError::Internal(e.to_string()))?;

        let mut bundle_urls: Vec<String> = url_re
            .find_iter(&html)
            .map(|m| m.as_str().to_string())
            .collect();
        bundle_urls.sort();
        bundle_urls.dedup();
        bundle_urls.truncate(20);

        let mut found = HashMap::new();
        for url in bundle_urls {
            if let Ok(resp) = self.http.get(&url).header("User-Agent", USER_AGENT).send().await {
                if let Ok(js) = resp.text().await {
                    for cap in hash_re.captures_iter(&js) {
                        found.insert(cap[1].to_string(), cap[2].to_string());
                    }
                }
            }
        }
        if found.is_empty() {
            return Ok(0);
        }
        let updated = self
            .db
            .write(|conn| state_repo::upsert_pathfinder_hashes(conn, &found, "healed"))?;
        tracing::info!("Self-healed {updated} Spotify Pathfinder query hashes");
        Ok(updated)
    }
}
