use std::path::Path;

use crate::domain::{PlaybackStatus, Track};

pub trait MediaControlsPort: Send + Sync {
    fn set_metadata(&self, track: &Track, cover_local_path: Option<&Path>);
    fn set_playback(&self, status: PlaybackStatus, position_ms: u64, duration_ms: u64);
}

#[derive(Default)]
pub struct NoopMediaControls;

impl MediaControlsPort for NoopMediaControls {
    fn set_metadata(&self, _track: &Track, _cover_local_path: Option<&Path>) {}
    fn set_playback(&self, _status: PlaybackStatus, _position_ms: u64, _duration_ms: u64) {}
}
