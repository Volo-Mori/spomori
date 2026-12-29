use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::domain::{QueueEntry, QueueSummary, RepeatMode};

/// Named queue workspace so users can switch between mixes without losing state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedQueue {
    pub id: String,
    pub name: String,
    pub context_uri: Option<String>,
    pub entries: Vec<QueueEntry>,
    pub original_order: Vec<QueueEntry>,
    pub current_index: usize,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
}

impl NamedQueue {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            context_uri: None,
            entries: Vec::new(),
            original_order: Vec::new(),
            current_index: 0,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
        }
    }
}

/// Manages multiple named queues + true cycle-guaranteed Fisher-Yates shuffle
/// preserving exact back-navigation history so Back always returns to the exact previous song.
pub struct PlayQueue {
    pub context_uri: Option<String>,
    pub entries: Vec<QueueEntry>,
    pub original_order: Vec<QueueEntry>,
    pub played_history: Vec<QueueEntry>,
    pub current_index: usize,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
    pub active_id: String,
    pub workspaces: Vec<NamedQueue>,
}

impl Default for PlayQueue {
    fn default() -> Self {
        let default_ws = NamedQueue::new("default".into(), "Main Queue".into());
        Self {
            context_uri: None,
            entries: Vec::new(),
            original_order: Vec::new(),
            played_history: Vec::new(),
            current_index: 0,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
            active_id: "default".into(),
            workspaces: vec![default_ws],
        }
    }
}

impl PlayQueue {
    pub fn make_entry(track_uri: String, is_user_queued: bool) -> QueueEntry {
        QueueEntry {
            uid: uuid::Uuid::new_v4().simple().to_string(),
            track_uri,
            is_user_queued,
        }
    }

    pub fn list_workspaces(&self) -> Vec<QueueSummary> {
        self.workspaces
            .iter()
            .map(|w| {
                let is_active = w.id == self.active_id;
                QueueSummary {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    track_count: if is_active { self.entries.len() } else { w.entries.len() },
                    is_active,
                }
            })
            .collect()
    }

    fn save_active_to_workspace(&mut self) {
        if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == self.active_id) {
            ws.context_uri = self.context_uri.clone();
            ws.entries = self.entries.clone();
            ws.original_order = self.original_order.clone();
            ws.current_index = self.current_index;
            ws.shuffle = self.shuffle;
            ws.repeat_mode = self.repeat_mode;
        }
    }

    pub fn create_workspace(&mut self, name: String) -> String {
        self.save_active_to_workspace();
        let trimmed = name.trim();
        let id = format!("q_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let label = if trimmed.is_empty() {
            format!("Queue {}", self.workspaces.len() + 1)
        } else {
            trimmed.to_string()
        };
        let ws = NamedQueue::new(id.clone(), label);
        self.workspaces.push(ws);
        self.switch_workspace(&id);
        id
    }

    pub fn switch_workspace(&mut self, id: &str) -> bool {
        if id == self.active_id {
            return true;
        }
        self.save_active_to_workspace();
        let Some(ws) = self.workspaces.iter().find(|w| w.id == id).cloned() else {
            return false;
        };
        self.active_id = ws.id;
        self.context_uri = ws.context_uri;
        self.entries = ws.entries;
        self.original_order = ws.original_order;
        self.current_index = ws.current_index.min(self.entries.len().saturating_sub(1));
        self.shuffle = ws.shuffle;
        self.repeat_mode = ws.repeat_mode;
        self.played_history.clear();
        true
    }

    pub fn delete_workspace(&mut self, id: &str) -> bool {
        if self.workspaces.len() <= 1 || id == "default" {
            return false;
        }
        let idx = match self.workspaces.iter().position(|w| w.id == id) {
            Some(i) => i,
            None => return false,
        };
        self.workspaces.remove(idx);
        if self.active_id == id {
            let next_id = self.workspaces[0].id.clone();
            self.active_id = "__deleted__".into();
            self.switch_workspace(&next_id);
        }
        true
    }

    pub fn set_context(&mut self, context_uri: Option<String>, track_uris: Vec<String>, start_index: usize) {
        self.context_uri = context_uri;
        self.played_history.clear();
        let orig: Vec<QueueEntry> = track_uris
            .into_iter()
            .map(|u| Self::make_entry(u, false))
            .collect();
        self.original_order = orig.clone();
        if self.shuffle && orig.len() > 1 {
            let mut active = orig;
            let safe_idx = start_index.min(active.len().saturating_sub(1));
            let current = active.remove(safe_idx);
            // True Fisher-Yates shuffle guaranteeing zero repeats until full cycle finishes
            Self::fisher_yates(&mut active);
            active.insert(0, current);
            self.entries = active;
            self.current_index = 0;
        } else {
            self.entries = orig;
            self.current_index = start_index.min(self.entries.len().saturating_sub(1));
        }
        self.save_active_to_workspace();
    }

    fn fisher_yates(slice: &mut [QueueEntry]) {
        let mut rng = rand::rng();
        slice.shuffle(&mut rng);
    }

    pub fn current(&self) -> Option<&QueueEntry> {
        self.entries.get(self.current_index)
    }

    pub fn lookahead(&self, count: usize) -> Vec<String> {
        if self.repeat_mode == RepeatMode::One {
            return self
                .current()
                .map(|e| vec![e.track_uri.clone(); count])
                .unwrap_or_default();
        }
        let mut out = Vec::new();
        for i in 1..=count {
            if let Some(e) = self.entries.get(self.current_index + i) {
                out.push(e.track_uri.clone());
            } else if self.repeat_mode == RepeatMode::All && !self.entries.is_empty() {
                let idx = (self.current_index + i) % self.entries.len();
                out.push(self.entries[idx].track_uri.clone());
            }
        }
        out
    }

    /// Advances on manual user Next skip even when `RepeatMode::One` is active.
    pub fn advance_manual(&mut self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let saved_repeat = self.repeat_mode;
        if saved_repeat == RepeatMode::One {
            self.repeat_mode = RepeatMode::All;
        }
        let res = self.advance();
        self.repeat_mode = saved_repeat;
        self.save_active_to_workspace();
        res
    }

    pub fn advance(&mut self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        if self.repeat_mode == RepeatMode::One {
            return self.current().map(|e| e.track_uri.clone());
        }
        if let Some(cur) = self.current().cloned() {
            self.played_history.push(cur);
            if self.played_history.len() > 200 {
                self.played_history.remove(0);
            }
        }
        if self.current_index + 1 < self.entries.len() {
            self.current_index += 1;
            self.save_active_to_workspace();
            return self.current().map(|e| e.track_uri.clone());
        }
        if self.repeat_mode == RepeatMode::All {
            if self.shuffle && self.entries.len() > 1 {
                // Start a fresh Fisher-Yates cycle with zero immediate repeat of the song that just ended
                let last_uid = self.played_history.last().map(|e| e.uid.clone());
                Self::fisher_yates(&mut self.entries);
                if let Some(uid) = last_uid
                    && self.entries[0].uid == uid {
                        let len = self.entries.len();
                        self.entries.swap(0, len - 1);
                    }
            }
            self.current_index = 0;
            self.save_active_to_workspace();
            return self.current().map(|e| e.track_uri.clone());
        }
        None
    }

    pub fn previous(&mut self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        // Always return to the exact previous played song in history when available
        if let Some(prev) = self.played_history.pop()
            && let Some(idx) = self.entries.iter().position(|e| e.uid == prev.uid) {
                self.current_index = idx;
                self.save_active_to_workspace();
                return Some(prev.track_uri);
            }
        if self.current_index > 0 {
            self.current_index -= 1;
        } else if self.repeat_mode == RepeatMode::All {
            self.current_index = self.entries.len() - 1;
        }
        self.save_active_to_workspace();
        self.current().map(|e| e.track_uri.clone())
    }

    pub fn set_shuffle(&mut self, enabled: bool) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        let current_uid = self.current().map(|e| e.uid.clone());
        if enabled {
            if self.entries.len() > 1 {
                let cur = self.entries.remove(self.current_index.min(self.entries.len() - 1));
                let mut rest = self.entries.split_off(0);
                Self::fisher_yates(&mut rest);
                rest.insert(0, cur);
                self.entries = rest;
                self.current_index = 0;
            }
        } else if !self.original_order.is_empty() {
            self.entries = self.original_order.clone();
            if let Some(uid) = current_uid
                && let Some(idx) = self.entries.iter().position(|e| e.uid == uid) {
                    self.current_index = idx;
                }
        }
        self.save_active_to_workspace();
    }

    pub fn enqueue_next(&mut self, track_uri: String) {
        let entry = Self::make_entry(track_uri, true);
        let insert_at = (self.current_index + 1).min(self.entries.len());
        self.entries.insert(insert_at, entry);
        self.save_active_to_workspace();
    }

    pub fn enqueue_end(&mut self, track_uri: String) {
        self.entries.push(Self::make_entry(track_uri, true));
        self.save_active_to_workspace();
    }

    pub fn remove_by_uid(&mut self, uid: &str) {
        if let Some(idx) = self.entries.iter().position(|e| e.uid == uid) {
            self.entries.remove(idx);
            if idx < self.current_index && self.current_index > 0 {
                self.current_index -= 1;
            } else if self.current_index >= self.entries.len() && !self.entries.is_empty() {
                self.current_index = self.entries.len() - 1;
            }
            self.save_active_to_workspace();
        }
    }

    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.entries.len() || to >= self.entries.len() || from == to {
            return;
        }
        let item = self.entries.remove(from);
        self.entries.insert(to, item);
        if self.current_index == from {
            self.current_index = to;
        } else if from < self.current_index && to >= self.current_index {
            self.current_index -= 1;
        } else if from > self.current_index && to <= self.current_index {
            self.current_index += 1;
        }
        self.save_active_to_workspace();
    }

    pub fn clear_up_next(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.entries.truncate((self.current_index + 1).min(self.entries.len()));
        self.save_active_to_workspace();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn fisher_yates_shuffle_covers_full_cycle_without_repeats_and_preserves_back_history() {
        let mut q = PlayQueue::default();
        let uris: Vec<String> = (0..25).map(|i| format!("spotify:track:{i}")).collect();
        q.set_shuffle(true);
        q.set_context(Some("ctx".into()), uris.clone(), 5);

        let mut seen = HashSet::new();
        let mut order = Vec::new();
        let first = q.current().unwrap().track_uri.clone();
        assert_eq!(first, "spotify:track:5");
        seen.insert(first.clone());
        order.push(first);

        for _ in 1..25 {
            let next = q.advance().expect("should advance full cycle");
            assert!(seen.insert(next.clone()), "repeat detected before cycle ended: {next}");
            order.push(next);
        }
        assert_eq!(seen.len(), 25);

        // Back must walk back in exact reverse order
        for expected in order.iter().rev().skip(1) {
            assert_eq!(q.previous().as_deref(), Some(expected.as_str()));
        }
    }

    #[test]
    fn multi_queue_workspaces_preserve_independent_mixes() {
        let mut q = PlayQueue::default();
        q.set_context(None, vec!["t:1".into(), "t:2".into()], 0);
        let q2 = q.create_workspace("Gym Mix".into());
        q.set_context(None, vec!["g:1".into(), "g:2".into(), "g:3".into()], 1);
        assert_eq!(q.entries.len(), 3);
        assert_eq!(q.current().unwrap().track_uri, "g:2");

        assert!(q.switch_workspace("default"));
        assert_eq!(q.entries.len(), 2);
        assert_eq!(q.current().unwrap().track_uri, "t:1");

        assert!(q.switch_workspace(&q2));
        assert_eq!(q.current().unwrap().track_uri, "g:2");

        assert!(q.delete_workspace(&q2));
        assert_eq!(q.active_id, "default");
        assert_eq!(q.list_workspaces().len(), 1);
    }

    #[test]
    fn queue_enqueue_next_and_end_order() {
        let mut q = PlayQueue::default();
        q.set_context(None, vec!["t:1".into(), "t:2".into(), "t:3".into()], 0);
        q.enqueue_next("t:next".into());
        q.enqueue_end("t:end".into());

        assert_eq!(q.current().unwrap().track_uri, "t:1");
        assert_eq!(q.advance().as_deref(), Some("t:next"));
        assert!(q.current().unwrap().is_user_queued);
        assert_eq!(q.advance().as_deref(), Some("t:2"));
        assert_eq!(q.advance().as_deref(), Some("t:3"));
        assert_eq!(q.advance().as_deref(), Some("t:end"));
        assert_eq!(q.advance(), None);
    }

    #[test]
    fn queue_reorder_updates_active_index_and_handles_bounds() {
        let mut q = PlayQueue::default();
        q.set_context(None, vec!["t:0".into(), "t:1".into(), "t:2".into(), "t:3".into()], 1);
        assert_eq!(q.current().unwrap().track_uri, "t:1");

        // Move item after active (3) before active (0) -> active shifts right to 2
        q.reorder(3, 0);
        assert_eq!(q.current_index, 2);
        assert_eq!(q.current().unwrap().track_uri, "t:1");
        assert_eq!(q.entries[0].track_uri, "t:3");

        // Move active item (2) to index 0 -> active follows to 0
        q.reorder(2, 0);
        assert_eq!(q.current_index, 0);
        assert_eq!(q.current().unwrap().track_uri, "t:1");

        // Out-of-bounds reorder is a safe no-op
        q.reorder(99, 0);
        q.reorder(0, 99);
        assert_eq!(q.entries.len(), 4);
        assert_eq!(q.current().unwrap().track_uri, "t:1");
    }

    #[test]
    fn queue_repeat_one_and_repeat_all_behavior() {
        let mut q = PlayQueue::default();
        q.set_context(None, vec!["t:1".into(), "t:2".into()], 0);

        q.repeat_mode = RepeatMode::One;
        assert_eq!(q.advance().as_deref(), Some("t:1"));
        assert_eq!(q.advance().as_deref(), Some("t:1"));

        q.repeat_mode = RepeatMode::All;
        assert_eq!(q.advance().as_deref(), Some("t:2"));
        assert_eq!(q.advance().as_deref(), Some("t:1"));
        assert_eq!(q.lookahead(2), vec!["t:2".to_string(), "t:1".to_string()]);
    }

    #[test]
    fn queue_remove_and_reorder_update_current_index() {
        let mut q = PlayQueue::default();
        q.set_context(None, vec!["t:0".into(), "t:1".into(), "t:2".into(), "t:3".into()], 2);
        let cur_uid = q.current().unwrap().uid.clone();
        let uid0 = q.entries[0].uid.clone();

        q.remove_by_uid(&uid0);
        assert_eq!(q.current().unwrap().uid, cur_uid);
        assert_eq!(q.current_index, 1);

        q.reorder(1, 0);
        assert_eq!(q.current().unwrap().uid, cur_uid);
        assert_eq!(q.current_index, 0);
    }

    #[test]
    fn queue_ban_trashbin_filtering_with_db() {
        use crate::db::{extras_repo, Database};
        use crate::domain::{ArtistRef, Track};

        let db = Database::open_in_memory().unwrap();
        let make = |id: &str, artist: &str| Track {
            uri: format!("spotify:track:{id}"),
            source: "spotify".into(),
            source_id: id.into(),
            title: id.into(),
            artists: vec![ArtistRef { uri: format!("spotify:artist:{artist}"), name: artist.into() }],
            artists_display: artist.into(),
            album_uri: None,
            album_name: String::new(),
            track_number: None,
            disc_number: None,
            duration_ms: 180_000,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: false,
            is_pinned_audio: false,
            matched_video_id: None,
        };
        let t1 = make("1", "Good");
        let t2 = make("2", "BannedArtist");
        let t3 = make("3", "AlsoGood");
        db.write(|c| extras_repo::ban_item(c, "artist", "BannedArtist", "BannedArtist")).unwrap();

        let allowed: Vec<String> = [&t1, &t2, &t3]
            .into_iter()
            .filter(|t| !db.read(|c| extras_repo::is_track_banned(c, t)).unwrap_or(false))
            .map(|t| t.uri.clone())
            .collect();

        let mut q = PlayQueue::default();
        q.set_context(None, allowed, 0);
        assert_eq!(q.entries.len(), 2);
        assert_eq!(q.current().unwrap().track_uri, t1.uri);
        assert_eq!(q.advance().as_deref(), Some(t3.uri.as_str()));
    }

    #[test]
    fn repeat_one_loops_same_track_and_lookahead_and_repeat_all_wraps_to_zero() {
        let mut q = PlayQueue::default();
        q.set_context(
            Some("spotify:playlist:mix".into()),
            vec!["t:1".into(), "t:2".into(), "t:3".into()],
            1,
        );
        q.repeat_mode = RepeatMode::One;

        // Standby lookahead MUST return current track (never t:3!)
        assert_eq!(q.lookahead(2), vec!["t:2".to_string(), "t:2".to_string()]);
        // Auto-EOF advance repeats t:2 endlessly
        assert_eq!(q.advance().as_deref(), Some("t:2"));
        assert_eq!(q.current_index, 1);
        // Manual Next skips to t:3 while keeping RepeatMode::One intact
        assert_eq!(q.advance_manual().as_deref(), Some("t:3"));
        assert_eq!(q.current_index, 2);
        assert_eq!(q.repeat_mode, RepeatMode::One);

        // Repeat All wraps last track (index 2) cleanly back to index 0
        q.repeat_mode = RepeatMode::All;
        assert_eq!(q.lookahead(1), vec!["t:1".to_string()]);
        assert_eq!(q.advance().as_deref(), Some("t:1"));
        assert_eq!(q.current_index, 0);
    }
}
