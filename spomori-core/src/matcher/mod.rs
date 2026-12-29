pub mod normalize;

use std::sync::Arc;

use crate::db::{matches_repo, now_ms, Database};
use crate::domain::{MatchCandidate, Track, TrackMatch};
use crate::error::CoreError;
use crate::ports::AudioResolver;

use normalize::{clean_title_for_search, jaccard_similarity, levenshtein_similarity, normalize_text, variant_mismatch_penalty};

pub struct SmartMatcher {
    db: Database,
    resolver: Arc<dyn AudioResolver>,
}

impl SmartMatcher {
    pub fn new(db: Database, resolver: Arc<dyn AudioResolver>) -> Self {
        Self { db, resolver }
    }

    pub fn score_candidate(track: &Track, cand: &mut MatchCandidate) -> f32 {
        let mut score = 0.0_f32;

        // 1. Official ATV (Art Track Video / Topic) bias
        if cand.is_atv {
            score += 0.35;
        }

        // 2. Title similarity (best of Jaccard & Levenshtein)
        let title_sim = jaccard_similarity(&track.title, &cand.title)
            .max(levenshtein_similarity(&clean_title_for_search(&track.title), &clean_title_for_search(&cand.title)));
        score += 0.30 * title_sim;

        // 3. Primary artist match
        let primary_artist = track
            .artists
            .first()
            .map(|a| a.name.as_str())
            .unwrap_or(&track.artists_display);
        let p_norm = normalize_text(primary_artist);
        let c_artist_norm = normalize_text(&cand.artist);
        let artist_sim = if !p_norm.is_empty() && c_artist_norm.contains(&p_norm) {
            1.0
        } else {
            jaccard_similarity(&track.artists_display, &cand.artist)
        };
        score += 0.20 * artist_sim;

        // 4. Duration proximity gate
        let delta_ms = if track.duration_ms > 0 && cand.duration_ms > 0 {
            cand.duration_ms as i64 - track.duration_ms as i64
        } else {
            0
        };
        cand.duration_delta_ms = delta_ms;
        let abs_delta = delta_ms.unsigned_abs();
        if track.duration_ms > 0 && cand.duration_ms > 0 {
            if abs_delta <= 2_500 {
                score += 0.15;
            } else if abs_delta <= 7_000 {
                let frac = 1.0 - ((abs_delta - 2_500) as f32 / 4_500.0);
                score += 0.15 * frac;
            } else if abs_delta > 12_000 {
                score -= 0.45;
            } else {
                score -= 0.15;
            }
        } else {
            score += 0.05;
        }

        // 5. Variant mismatch guard
        score += variant_mismatch_penalty(&track.title, &track.album_name, &cand.title);

        let final_score = score.clamp(0.0, 1.0);
        cand.score = final_score;
        final_score
    }

    pub async fn resolve_or_match(&self, track: &Track) -> Result<TrackMatch, CoreError> {
        // 1. Check persisted SQLite match first (manual pins & verified failover overrides win even for direct YTM URIs)
        if let Some(existing) = self.db.read(|conn| matches_repo::get_match(conn, &track.uri))? {
            return Ok(existing);
        }

        // 2. Direct YTM track needs no matching when no failover override exists
        if track.source == "ytm" {
            return Ok(TrackMatch {
                track_uri: track.uri.clone(),
                ytm_video_id: track.source_id.clone(),
                matched_title: track.title.clone(),
                matched_artist: track.artists_display.clone(),
                matched_duration_ms: track.duration_ms,
                is_atv: true,
                confidence: 1.0,
                match_method: "direct_ytm".into(),
                is_manual_pin: false,
                verified_at: now_ms(),
            });
        }

        // 3. ISRC-first query when available
        if let Some(isrc) = track.isrc.as_deref().filter(|s| !s.is_empty())
            && let Ok(mut cands) = self.resolver.search_candidates(isrc, 5).await {
                for c in &mut cands {
                    Self::score_candidate(track, c);
                }
                cands.sort_by(|a, b| b.score.total_cmp(&a.score));
                if let Some(best) = cands.first()
                    && best.duration_delta_ms.unsigned_abs() <= 4_500 && best.score >= 0.45 {
                        let m = TrackMatch {
                            track_uri: track.uri.clone(),
                            ytm_video_id: best.video_id.clone(),
                            matched_title: best.title.clone(),
                            matched_artist: best.artist.clone(),
                            matched_duration_ms: best.duration_ms,
                            is_atv: best.is_atv,
                            confidence: best.score.max(0.92),
                            match_method: "isrc".into(),
                            is_manual_pin: false,
                            verified_at: now_ms(),
                        };
                        self.db.write(|conn| matches_repo::upsert_match(conn, &m))?;
                        return Ok(m);
                    }
            }

        // 4. Scored metadata + ATV query
        let primary_artist = track
            .artists
            .first()
            .map(|a| a.name.as_str())
            .unwrap_or(&track.artists_display);
        let q = format!("{} {}", primary_artist, clean_title_for_search(&track.title));
        let mut cands = self.resolver.search_candidates(q.trim(), 8).await?;
        if cands.is_empty() {
            return Err(CoreError::MatchFailed(format!("no YouTube Music results for '{}'", track.title)));
        }
        for c in &mut cands {
            Self::score_candidate(track, c);
        }
        cands.sort_by(|a, b| b.score.total_cmp(&a.score));
        let best = cands.remove(0);

        let method = if best.is_atv { "atv_meta" } else { "fallback_meta" };
        let m = TrackMatch {
            track_uri: track.uri.clone(),
            ytm_video_id: best.video_id,
            matched_title: best.title,
            matched_artist: best.artist,
            matched_duration_ms: best.duration_ms,
            is_atv: best.is_atv,
            confidence: best.score,
            match_method: method.into(),
            is_manual_pin: false,
            verified_at: now_ms(),
        };
        self.db.write(|conn| matches_repo::upsert_match(conn, &m))?;
        Ok(m)
    }

    pub async fn get_candidates(
        &self,
        track: &Track,
        custom_query: Option<&str>,
    ) -> Result<Vec<MatchCandidate>, CoreError> {
        let query = match custom_query.map(str::trim).filter(|s| !s.is_empty()) {
            Some(q) => q.to_string(),
            None => {
                let primary_artist = track
                    .artists
                    .first()
                    .map(|a| a.name.as_str())
                    .unwrap_or(&track.artists_display);
                format!("{} {}", primary_artist, clean_title_for_search(&track.title))
            }
        };
        let mut cands = self.resolver.search_candidates(&query, 10).await?;
        for c in &mut cands {
            Self::score_candidate(track, c);
        }
        cands.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(cands)
    }

    pub fn pin_manual_match(&self, track_uri: &str, cand: &MatchCandidate) -> Result<TrackMatch, CoreError> {
        let m = TrackMatch {
            track_uri: track_uri.to_string(),
            ytm_video_id: cand.video_id.clone(),
            matched_title: cand.title.clone(),
            matched_artist: cand.artist.clone(),
            matched_duration_ms: cand.duration_ms,
            is_atv: cand.is_atv,
            confidence: cand.score.max(0.5),
            match_method: "manual_pin".into(),
            is_manual_pin: true,
            verified_at: now_ms(),
        };
        self.db.write(|conn| matches_repo::upsert_match(conn, &m))?;
        Ok(m)
    }

    pub async fn get_failover_candidates(
        &self,
        track: &Track,
        exclude_ids: &[String],
        limit: usize,
    ) -> Result<Vec<TrackMatch>, CoreError> {
        let primary_artist = track
            .artists
            .first()
            .map(|a| a.name.as_str())
            .unwrap_or(&track.artists_display);
        let q = format!("{} {}", primary_artist, clean_title_for_search(&track.title));
        let mut cands = self.resolver.search_candidates(q.trim(), 12).await?;
        cands.retain(|c| !exclude_ids.iter().any(|ex| ex == &c.video_id));
        for c in &mut cands {
            Self::score_candidate(track, c);
        }
        cands.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(cands
            .into_iter()
            .take(limit)
            .map(|best| TrackMatch {
                track_uri: track.uri.clone(),
                ytm_video_id: best.video_id,
                matched_title: best.title,
                matched_artist: best.artist,
                matched_duration_ms: best.duration_ms,
                is_atv: best.is_atv,
                confidence: best.score,
                match_method: "failover".into(),
                is_manual_pin: false,
                verified_at: now_ms(),
            })
            .collect())
    }

    pub fn save_verified_match(&self, m: &TrackMatch) -> Result<(), CoreError> {
        self.db.write(|conn| matches_repo::upsert_match(conn, m))
    }

    pub fn clear_match(&self, track_uri: &str) -> Result<(), CoreError> {
        self.db.write(|conn| matches_repo::delete_match(conn, track_uri))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ArtistRef;
    use crate::ports::AudioResolver;

    struct DummyResolver;
    #[async_trait::async_trait]
    impl AudioResolver for DummyResolver {
        async fn search_candidates(&self, _: &str, _: usize) -> Result<Vec<MatchCandidate>, CoreError> {
            Ok(vec![])
        }
        async fn resolve_stream(&self, _: &str, _: bool) -> Result<crate::domain::ResolvedStream, CoreError> {
            Err(CoreError::StreamUnavailable("dummy".into()))
        }
    }

    fn sample_track(title: &str, artist: &str, duration_ms: u64) -> Track {
        Track {
            uri: "spotify:track:test".into(),
            source: "spotify".into(),
            source_id: "test".into(),
            title: title.into(),
            artists: vec![ArtistRef { uri: "spotify:artist:1".into(), name: artist.into() }],
            artists_display: artist.into(),
            album_uri: None,
            album_name: "After Hours".into(),
            track_number: Some(1),
            disc_number: Some(1),
            duration_ms,
            isrc: Some("USUG11904206".into()),
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: false,
            is_pinned_audio: false,
            matched_video_id: None,
        }
    }

    #[test]
    fn prefers_atv_over_live_and_slowed() {
        let track = sample_track("Blinding Lights", "The Weeknd", 200_000);
        let mut atv = MatchCandidate {
            video_id: "good".into(),
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            album: Some("After Hours".into()),
            duration_ms: 201_000,
            is_atv: true,
            thumbnail_url: None,
            score: 0.0,
            duration_delta_ms: 0,
        };
        let mut slowed = MatchCandidate {
            video_id: "bad1".into(),
            title: "Blinding Lights (Slowed + Reverb)".into(),
            artist: "Random Channel".into(),
            album: None,
            duration_ms: 235_000,
            is_atv: false,
            thumbnail_url: None,
            score: 0.0,
            duration_delta_ms: 0,
        };
        let mut live = MatchCandidate {
            video_id: "bad2".into(),
            title: "Blinding Lights (Live at Wembley)".into(),
            artist: "The Weeknd".into(),
            album: None,
            duration_ms: 205_000,
            is_atv: false,
            thumbnail_url: None,
            score: 0.0,
            duration_delta_ms: 0,
        };
        let s_atv = SmartMatcher::score_candidate(&track, &mut atv);
        let s_slowed = SmartMatcher::score_candidate(&track, &mut slowed);
        let s_live = SmartMatcher::score_candidate(&track, &mut live);
        assert!(s_atv > 0.9, "expected ATV > 0.9, got {s_atv}");
        assert!(s_atv > s_live + 0.5, "ATV {s_atv} should crush live {s_live}");
        assert!(s_slowed < 0.2, "slowed should be penalized hard, got {s_slowed}");
    }

    #[test]
    fn keeps_live_when_source_is_live() {
        let track = sample_track("Creep (Live)", "Radiohead", 240_000);
        let mut live = MatchCandidate {
            video_id: "live".into(),
            title: "Creep (Live)".into(),
            artist: "Radiohead".into(),
            album: None,
            duration_ms: 241_000,
            is_atv: true,
            thumbnail_url: None,
            score: 0.0,
            duration_delta_ms: 0,
        };
        let s = SmartMatcher::score_candidate(&track, &mut live);
        assert!(s > 0.85, "expected matching live > 0.85, got {s}");
    }

    #[test]
    fn dummy_matcher_constructs() {
        let db = Database::open_in_memory().unwrap();
        let _ = SmartMatcher::new(db, Arc::new(DummyResolver));
    }
}
