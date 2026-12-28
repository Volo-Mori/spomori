use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    AuthRequired,
    AuthFailed,
    RateLimited,
    Network,
    SpotifyApi,
    PathfinderHashExpired,
    NotFound,
    MatchFailed,
    StreamUnavailable,
    AudioDevice,
    Decode,
    Database,
    Cache,
    Import,
    InvalidInput,
    Internal,
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Spotify authentication required")]
    AuthRequired,

    #[error("Authentication failed: {0}")]
    AuthFailed(String),

    #[error("Rate limited: {0}")]
    RateLimited(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("Spotify API error: {0}")]
    SpotifyApi(String),

    #[error("Pathfinder persisted query hash expired for operation: {0}")]
    PathfinderHashExpired(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Track match failed: {0}")]
    MatchFailed(String),

    #[error("Audio stream unavailable: {0}")]
    StreamUnavailable(String),

    #[error("Audio device error: {0}")]
    AudioDevice(String),

    #[error("Audio decode error: {0}")]
    Decode(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("Cache error: {0}")]
    Cache(String),

    #[error("Import error: {0}")]
    Import(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl CoreError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::AuthRequired => ErrorCode::AuthRequired,
            Self::AuthFailed(_) => ErrorCode::AuthFailed,
            Self::RateLimited(_) => ErrorCode::RateLimited,
            Self::Network(_) => ErrorCode::Network,
            Self::SpotifyApi(_) => ErrorCode::SpotifyApi,
            Self::PathfinderHashExpired(_) => ErrorCode::PathfinderHashExpired,
            Self::NotFound(_) => ErrorCode::NotFound,
            Self::MatchFailed(_) => ErrorCode::MatchFailed,
            Self::StreamUnavailable(_) => ErrorCode::StreamUnavailable,
            Self::AudioDevice(_) => ErrorCode::AudioDevice,
            Self::Decode(_) => ErrorCode::Decode,
            Self::Database(_) => ErrorCode::Database,
            Self::Cache(_) => ErrorCode::Cache,
            Self::Import(_) => ErrorCode::Import,
            Self::InvalidInput(_) => ErrorCode::InvalidInput,
            Self::Internal(_) => ErrorCode::Internal,
        }
    }
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e.to_string())
    }
}

impl From<reqwest::Error> for CoreError {
    fn from(e: reqwest::Error) -> Self {
        if e.status().map(|s| s.as_u16()) == Some(429) {
            Self::RateLimited(e.to_string())
        } else {
            Self::Network(e.to_string())
        }
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        Self::Internal(format!("json error: {e}"))
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Cache(e.to_string())
    }
}
