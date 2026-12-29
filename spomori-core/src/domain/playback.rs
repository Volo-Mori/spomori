use serde::{Deserialize, Serialize};

use super::dsp::{DspPreset, DspStudioConfig, EqConfig};
use super::media::Track;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackStatus {
    Stopped,
    Buffering,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "all" => Self::All,
            "one" => Self::One,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[derive(Default)]
pub enum SleepTimerMode {
    #[default]
    Off,
    Minutes { minutes: u32 },
    EndOfTrack,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSummary {
    pub id: String,
    pub name: String,
    pub track_count: usize,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub uid: String,
    pub track_uri: String,
    pub is_user_queued: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub current_track: Option<Track>,
    pub context_uri: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub buffered_ms: u64,
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
    pub crossfade_secs: f32,
    pub replaygain_enabled: bool,
    pub eq: EqConfig,
    pub dsp: DspStudioConfig,
    pub loop_a_ms: Option<u64>,
    pub loop_b_ms: Option<u64>,
    pub sleep_timer_active: bool,
    pub sleep_timer_end_of_track: bool,
    pub sleep_timer_remaining_ms: Option<u64>,
    pub active_queue_id: String,
    pub queue_index: usize,
    pub queue_len: usize,
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub playback_gen: u64,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            current_track: None,
            context_uri: None,
            position_ms: 0,
            duration_ms: 0,
            buffered_ms: 0,
            volume: 0.85,
            muted: false,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
            crossfade_secs: 0.0,
            replaygain_enabled: true,
            eq: EqConfig::default(),
            dsp: DspStudioConfig::default(),
            loop_a_ms: None,
            loop_b_ms: None,
            sleep_timer_active: false,
            sleep_timer_end_of_track: false,
            sleep_timer_remaining_ms: None,
            active_queue_id: "default".into(),
            queue_index: 0,
            queue_len: 0,
            audio_codec: None,
            playback_gen: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlayerCommand {
    #[serde(rename_all = "camelCase")]
    PlayTrack {
        #[serde(alias = "track_uri")]
        track_uri: String,
    },
    #[serde(rename_all = "camelCase")]
    PlayContext {
        #[serde(alias = "context_uri")]
        context_uri: String,
        #[serde(alias = "track_uris")]
        track_uris: Vec<String>,
        #[serde(alias = "start_index")]
        start_index: usize,
    },
    Play,
    Pause,
    TogglePlayPause,
    Next,
    Previous,
    #[serde(rename_all = "camelCase")]
    Seek {
        #[serde(alias = "position_ms")]
        position_ms: u64,
    },
    SetVolume {
        volume: f32,
    },
    SetMute {
        muted: bool,
    },
    SetShuffle {
        enabled: bool,
    },
    SetRepeat {
        mode: RepeatMode,
    },
    SetCrossfade {
        seconds: f32,
    },
    SetReplayGain {
        enabled: bool,
    },
    SetEq {
        config: EqConfig,
    },
    SetDsp {
        config: DspStudioConfig,
    },
    ApplyDspPreset {
        preset: DspPreset,
    },
    SetLoopA {
        ms: Option<u64>,
    },
    SetLoopB {
        ms: Option<u64>,
    },
    ClearLoop,
    SetSleepTimer {
        mode: SleepTimerMode,
    },
    #[serde(rename_all = "camelCase")]
    EnqueueNext {
        #[serde(alias = "track_uri")]
        track_uri: String,
    },
    #[serde(rename_all = "camelCase")]
    EnqueueEnd {
        #[serde(alias = "track_uri")]
        track_uri: String,
    },
    RemoveQueueItem {
        uid: String,
    },
    #[serde(rename_all = "camelCase")]
    ReorderQueue {
        #[serde(alias = "from_index")]
        from_index: usize,
        #[serde(alias = "to_index")]
        to_index: usize,
    },
    JumpToQueueIndex {
        index: usize,
    },
    SwitchQueue {
        id: String,
    },
    CreateQueue {
        name: String,
    },
    DeleteQueue {
        id: String,
    },
    ClearUpNext,
    ReloadCurrentTrackStream,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlayerEvent {
    #[serde(rename_all = "camelCase")]
    Tick {
        position_ms: u64,
        duration_ms: u64,
        buffered_ms: u64,
        is_playing: bool,
        playback_gen: u64,
        track_uri: String,
    },
    StateChanged {
        snapshot: Box<PlaybackSnapshot>,
    },
    #[serde(rename_all = "camelCase")]
    QueueChanged {
        entries: Vec<QueueEntry>,
        current_index: usize,
    },
    #[serde(rename_all = "camelCase")]
    MatchResolved {
        track_uri: String,
        ytm_video_id: String,
        confidence: f32,
    },
    #[serde(rename_all = "camelCase")]
    ImportProgress {
        job_id: String,
        stage: String,
        done: u32,
        total: u32,
    },
    #[serde(rename_all = "camelCase")]
    PlaylistDownloadProgress {
        playlist_uri: String,
        current_track_uri: Option<String>,
        completed: u32,
        total: u32,
        failed: u32,
        active: bool,
    },
    #[serde(rename_all = "camelCase")]
    TrackDownloadState {
        track_uri: String,
        state: String,
    },
    Warning {
        code: String,
        message: String,
    },
}
