use async_trait::async_trait;

use crate::domain::{MatchCandidate, ResolvedStream};
use crate::error::CoreError;

#[async_trait]
pub trait AudioResolver: Send + Sync {
    async fn search_candidates(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, CoreError>;

    async fn resolve_stream(
        &self,
        video_id: &str,
        prefer_opus: bool,
    ) -> Result<ResolvedStream, CoreError>;
}
