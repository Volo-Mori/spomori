use rand::seq::SliceRandom;

use crate::domain::{QueueEntry, RepeatMode};

pub struct PlayQueue {
    pub context_uri: Option<String>,
    pub entries: Vec<QueueEntry>,
    pub original_order: Vec<QueueEntry>,
    pub current_index: usize,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
}

impl Default for PlayQueue {
    fn default() -> Self {
        Self {
            context_uri: None,
            entries: Vec::new(),
            original_order: Vec::new(),
            current_index: 0,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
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

    pub fn set_context(&mut self, context_uri: Option<String>, track_uris: Vec<String>, start_index: usize) {
        self.context_uri = context_uri;
        let orig: Vec<QueueEntry> = track_uris
            .into_iter()
            .map(|u| Self::make_entry(u, false))
            .collect();
        self.original_order = orig.clone();
        if self.shuffle && orig.len() > 1 {
            let mut active = orig;
            let current = active.remove(start_index.min(active.len().saturating_sub(1)));
            let mut rng = rand::rng();
            active.shuffle(&mut rng);
            active.insert(0, current);
            self.entries = active;
            self.current_index = 0;
        } else {
            self.entries = orig;
            self.current_index = start_index.min(self.entries.len().saturating_sub(1));
        }
    }

    pub fn current(&self) -> Option<&QueueEntry> {
        self.entries.get(self.current_index)
    }

    pub fn lookahead(&self, count: usize) -> Vec<String> {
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

    pub fn advance(&mut self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        if self.repeat_mode == RepeatMode::One {
            return self.current().map(|e| e.track_uri.clone());
        }
        if self.current_index + 1 < self.entries.len() {
            self.current_index += 1;
            return self.current().map(|e| e.track_uri.clone());
        }
        if self.repeat_mode == RepeatMode::All {
            self.current_index = 0;
            return self.current().map(|e| e.track_uri.clone());
        }
        None
    }

    pub fn previous(&mut self) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        if self.current_index > 0 {
            self.current_index -= 1;
        } else if self.repeat_mode == RepeatMode::All {
            self.current_index = self.entries.len() - 1;
        }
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
                let mut rng = rand::rng();
                rest.shuffle(&mut rng);
                rest.insert(0, cur);
                self.entries = rest;
                self.current_index = 0;
            }
        } else if !self.original_order.is_empty() {
            self.entries = self.original_order.clone();
            if let Some(uid) = current_uid {
                if let Some(idx) = self.entries.iter().position(|e| e.uid == uid) {
                    self.current_index = idx;
                }
            }
        }
    }

    pub fn enqueue_next(&mut self, track_uri: String) {
        let entry = Self::make_entry(track_uri, true);
        let insert_at = (self.current_index + 1).min(self.entries.len());
        self.entries.insert(insert_at, entry);
    }

    pub fn enqueue_end(&mut self, track_uri: String) {
        self.entries.push(Self::make_entry(track_uri, true));
    }

    pub fn remove_by_uid(&mut self, uid: &str) {
        if let Some(idx) = self.entries.iter().position(|e| e.uid == uid) {
            self.entries.remove(idx);
            if idx < self.current_index && self.current_index > 0 {
                self.current_index -= 1;
            } else if self.current_index >= self.entries.len() && !self.entries.is_empty() {
                self.current_index = self.entries.len() - 1;
            }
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
    }

    pub fn clear_up_next(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.entries.truncate((self.current_index + 1).min(self.entries.len()));
    }
}
