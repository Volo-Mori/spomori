pub mod queue;

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use reqwest::Client;
use tokio::runtime::Handle;
use tokio::sync::broadcast;

use crate::audio::decoder::{run_decode_loop, run_decode_loop_with_seek, DecodeParams, SeekControl};
use crate::audio::eq::compute_band_coeffs;
use crate::audio::http_source::{prewarm_first_bytes, HttpRangeMediaSource};
use crate::audio::mixer::RtDspCmd;
use crate::audio::output::AudioSink;
use crate::audio::spectrum::SpectrumTap;
use crate::audio::sponsorblock::{fetch_music_offtopic_segments, next_skip_target, SkipSegment};
use crate::cache::UnifiedCacheManager;
use crate::db::{extras_repo, state_repo, tracks_repo, Database};
use crate::domain::{
    db_to_linear, AppSettings, DspPreset, DspStudioConfig, EqConfig, PlaybackSnapshot,
    PlaybackStatus, PlayerCommand, PlayerEvent, QueueEntry, QueueSummary, SleepTimerMode,
};
use crate::error::CoreError;
use crate::matcher::SmartMatcher;
use crate::ports::{AudioResolver, MediaControlsPort};
use crate::ytm::YtmAudioResolver;

use queue::PlayQueue;

type ActiveSeekSlot = Arc<Mutex<Option<(String, Arc<SeekControl>)>>>;

pub struct PlaybackEngine {
    db: Database,
    cache: UnifiedCacheManager,
    matcher: Arc<SmartMatcher>,
    ytm: Arc<YtmAudioResolver>,
    http: Client,
    rt: Handle,
    events: broadcast::Sender<PlayerEvent>,
    media_controls: Arc<dyn MediaControlsPort>,
    sink: Mutex<Option<Arc<AudioSink>>>,
    state: Arc<Mutex<EngineState>>,
    decode_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    standby_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    standby_track_uri: Arc<Mutex<Option<String>>>,
    last_handoff_seq: Arc<AtomicU64>,
    consecutive_errors: Arc<AtomicU64>,
    active_decoded_frames: Arc<AtomicU64>,
    active_duration_ms: Arc<AtomicU64>,
    active_skip_segments: Arc<Mutex<Vec<SkipSegment>>>,
    ban_skip_depth: Arc<AtomicU64>,
    playback_gen: Arc<AtomicU64>,
    active_seek_ctrl: ActiveSeekSlot,
    dead_video_ids: Arc<Mutex<HashMap<String, Instant>>>,
}

const DEAD_VIDEO_TTL: Duration = Duration::from_secs(30 * 60);

/// Pure helper deciding whether a finished cached playback should evict & self-heal.
#[inline]
pub(crate) fn should_self_heal_cache(
    is_local: bool,
    is_cached_blob: bool,
    decode_err: bool,
    decoded_frames: u64,
    cancelled: bool,
) -> bool {
    !is_local && is_cached_blob && !cancelled && (decode_err || decoded_frames == 0)
}

/// Resolves a stream across a primary candidate plus up to 5 failover candidates,
/// marking dead IDs so subsequent plays skip unplayable (`LOGIN_REQUIRED`/`403`) uploads.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn resolve_stream_with_failover<R, F, Fut>(
    initial_vid: Option<String>,
    mut tried_ids: Vec<String>,
    mut resolve_fn: R,
    fetch_failover: F,
) -> Result<(String, crate::domain::ResolvedStream, bool), String>
where
    R: FnMut(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::domain::ResolvedStream, String>> + Send>>,
    F: FnOnce(Vec<String>) -> Fut,
    Fut: std::future::Future<Output = Vec<String>>,
{
    let mut last_err = String::from("no playable stream candidates found");
    if let Some(vid) = initial_vid {
        if !tried_ids.contains(&vid) {
            tried_ids.push(vid.clone());
        }
        match resolve_fn(vid.clone()).await {
            Ok(s) => return Ok((vid, s, false)),
            Err(e) => {
                last_err = format!("{vid}: {e}");
            }
        }
    }

    let backups = fetch_failover(tried_ids.clone()).await;
    for cand_vid in backups.into_iter().take(5) {
        if tried_ids.contains(&cand_vid) {
            continue;
        }
        tried_ids.push(cand_vid.clone());
        match resolve_fn(cand_vid.clone()).await {
            Ok(s) => return Ok((cand_vid, s, true)),
            Err(e) => {
                last_err = format!("{cand_vid}: {e}");
            }
        }
    }
    Err(last_err)
}

struct EngineState {
    snapshot: PlaybackSnapshot,
    queue: PlayQueue,
    settings: AppSettings,
    position_offset_ms: u64,
    sleep_deadline_unix_ms: Option<i64>,
    sleep_end_of_track: bool,
    active_play_id: Option<i64>,
    active_listened_ms: u64,
    active_last_flush_ms: u64,
    active_last_tick_pos_ms: Option<u64>,
}

impl PlaybackEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: Database,
        cache: UnifiedCacheManager,
        matcher: Arc<SmartMatcher>,
        ytm: Arc<YtmAudioResolver>,
        http: Client,
        rt: Handle,
        events: broadcast::Sender<PlayerEvent>,
        media_controls: Arc<dyn MediaControlsPort>,
        settings: AppSettings,
    ) -> Arc<Self> {
        let eq: EqConfig = db
            .read(|c| state_repo::get_setting::<EqConfig>(c, "eq_config"))
            .ok()
            .flatten()
            .unwrap_or_default();
        let dsp: DspStudioConfig = db
            .read(|c| state_repo::get_setting::<DspStudioConfig>(c, "dsp_config"))
            .ok()
            .flatten()
            .unwrap_or_default();

        let mut queue = PlayQueue::default();
        let mut snapshot = PlaybackSnapshot {
            eq: eq.clone(),
            dsp: dsp.clone(),
            crossfade_secs: settings.crossfade_secs.clamp(0.0, 12.0),
            replaygain_enabled: settings.replaygain_enabled,
            ..Default::default()
        };

        if let Ok(Some(saved)) = db.read(state_repo::load_queue_state) {
            queue.context_uri = saved.context_uri.clone();
            queue.entries = saved.entries;
            queue.original_order = saved.original_order;
            queue.current_index = saved.current_index;
            queue.shuffle = saved.shuffle;
            queue.repeat_mode = saved.repeat_mode;
            snapshot.context_uri = saved.context_uri;
            snapshot.shuffle = saved.shuffle;
            snapshot.repeat_mode = saved.repeat_mode;
            snapshot.queue_index = queue.current_index;
            snapshot.queue_len = queue.entries.len();
            snapshot.position_ms = saved.position_ms;
            if let Some(cur) = queue.current() {
                snapshot.current_track = db
                    .read(|c| tracks_repo::get_track(c, &cur.track_uri))
                    .ok()
                    .flatten();
                snapshot.duration_ms = snapshot
                    .current_track
                    .as_ref()
                    .map(|t| t.duration_ms)
                    .unwrap_or(0);
            }
        }

        let sink = AudioSink::open_default(&eq, &dsp)
            .map(|s| {
                s.send_cmd(RtDspCmd::SetSkipSilence(settings.skip_silence));
                Arc::new(s)
            })
            .map_err(|e| tracing::warn!("Audio sink init deferred: {e}"))
            .ok();

        let engine = Arc::new(Self {
            db,
            cache,
            matcher,
            ytm,
            http,
            rt,
            events,
            media_controls,
            sink: Mutex::new(sink),
            state: Arc::new(Mutex::new(EngineState {
                snapshot,
                queue,
                settings,
                position_offset_ms: 0,
                sleep_deadline_unix_ms: None,
                sleep_end_of_track: false,
                active_play_id: None,
                active_listened_ms: 0,
                active_last_flush_ms: 0,
                active_last_tick_pos_ms: None,
            })),
            decode_cancel: Arc::new(Mutex::new(None)),
            standby_cancel: Arc::new(Mutex::new(None)),
            standby_track_uri: Arc::new(Mutex::new(None)),
            last_handoff_seq: Arc::new(AtomicU64::new(0)),
            consecutive_errors: Arc::new(AtomicU64::new(0)),
            active_decoded_frames: Arc::new(AtomicU64::new(0)),
            active_duration_ms: Arc::new(AtomicU64::new(0)),
            active_skip_segments: Arc::new(Mutex::new(Vec::new())),
            ban_skip_depth: Arc::new(AtomicU64::new(0)),
            playback_gen: Arc::new(AtomicU64::new(0)),
            active_seek_ctrl: Arc::new(Mutex::new(None)),
            dead_video_ids: Arc::new(Mutex::new(HashMap::new())),
        });

        engine.spawn_ticker();
        // Boot pre-warm: fetch InnerTube visitorData + API key + warm DNS/TLS/HTTP2 in background
        let ytm_warm = engine.ytm.clone();
        engine.rt.spawn(async move {
            ytm_warm.warm_session().await;
        });
        engine
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.state.lock().unwrap().snapshot.clone()
    }

    pub fn queue_entries(&self) -> (Vec<QueueEntry>, usize) {
        let st = self.state.lock().unwrap();
        (st.queue.entries.clone(), st.queue.current_index)
    }

    pub fn list_queues(&self) -> Vec<QueueSummary> {
        self.state.lock().unwrap().queue.list_workspaces()
    }

    pub fn spectrum_tap(&self) -> Option<Arc<SpectrumTap>> {
        self.sink.lock().unwrap().as_ref().map(|s| s.spectrum_tap.clone())
    }

    pub fn set_spectrum_active(&self, active: bool) {
        if let Some(tap) = self.spectrum_tap() {
            tap.set_active(active);
        }
    }

    pub fn set_dsp(&self, config: DspStudioConfig) -> Result<DspStudioConfig, CoreError> {
        let clean = config.sanitized();
        self.db
            .write(|c| state_repo::set_setting(c, "dsp_config", &clean))?;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink.send_cmd(RtDspCmd::SetDsp {
                speed: clean.speed,
                pitch_ratio: clean.pitch_ratio(),
                reverb_wet: clean.reverb_wet,
                reverb_room: clean.reverb_room_size,
            });
        }
        {
            let mut st = self.state.lock().unwrap();
            st.snapshot.dsp = clean.clone();
        }
        self.emit_state();
        Ok(clean)
    }

    pub fn apply_dsp_preset(&self, preset: DspPreset) -> Result<(DspStudioConfig, EqConfig), CoreError> {
        let (dsp_cfg, eq_opt) = DspStudioConfig::from_preset(preset);
        let dsp = self.set_dsp(dsp_cfg)?;
        let eq = if let Some(eq_cfg) = eq_opt {
            self.set_eq(eq_cfg)?
        } else {
            self.snapshot().eq
        };
        Ok((dsp, eq))
    }

    pub fn update_settings_cache(&self, settings: AppSettings) {
        let mut st = self.state.lock().unwrap();
        st.snapshot.crossfade_secs = settings.crossfade_secs.clamp(0.0, 12.0);
        st.snapshot.replaygain_enabled = settings.replaygain_enabled;
        st.settings = settings;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            let frames = (st.snapshot.crossfade_secs * sink.sample_rate as f32) as u64;
            sink.send_cmd(RtDspCmd::SetCrossfadeFrames(frames));
            sink.send_cmd(RtDspCmd::SetSkipSilence(st.settings.skip_silence));
        }
    }

    pub fn set_eq(&self, config: EqConfig) -> Result<EqConfig, CoreError> {
        let clean = config.sanitized();
        self.db
            .write(|c| state_repo::set_setting(c, "eq_config", &clean))?;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            let coeffs = compute_band_coeffs(sink.sample_rate as f32, &clean.bands_db);
            let preamp = db_to_linear(clean.effective_preamp_db());
            sink.send_cmd(RtDspCmd::SetEq {
                enabled: clean.enabled,
                preamp_linear: preamp,
                coeffs,
            });
        }
        {
            let mut st = self.state.lock().unwrap();
            st.snapshot.eq = clean.clone();
        }
        self.emit_state();
        Ok(clean)
    }

    pub fn dispatch(self: &Arc<Self>, cmd: PlayerCommand) -> Result<(), CoreError> {
        match cmd {
            PlayerCommand::PlayTrack { track_uri } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.set_context(None, vec![track_uri.clone()], 0);
                    st.snapshot.context_uri = None;
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                    st.snapshot.queue_index = 0;
                    st.snapshot.queue_len = 1;
                }
                self.persist_queue();
                self.emit_queue();
                self.start_track_by_uri(track_uri, 0);
            }
            PlayerCommand::PlayContext {
                context_uri,
                track_uris,
                start_index,
            } => {
                if track_uris.is_empty() {
                    return Ok(());
                }
                let start_uri = {
                    let mut st = self.state.lock().unwrap();
                    st.queue
                        .set_context(Some(context_uri.clone()), track_uris, start_index);
                    st.snapshot.context_uri = Some(context_uri);
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                    st.snapshot.queue_index = st.queue.current_index;
                    st.snapshot.queue_len = st.queue.entries.len();
                    st.queue.current().map(|e| e.track_uri.clone())
                };
                self.persist_queue();
                self.emit_queue();
                if let Some(u) = start_uri {
                    self.start_track_by_uri(u, 0);
                }
            }
            PlayerCommand::Play => {
                let maybe_start = {
                    let st = self.state.lock().unwrap();
                    if st.snapshot.status == PlaybackStatus::Stopped {
                        st.queue.current().map(|e| (e.track_uri.clone(), st.snapshot.position_ms))
                    } else {
                        None
                    }
                };
                if let Some((u, pos)) = maybe_start {
                    self.start_track_by_uri(u, pos);
                } else {
                    if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                        sink.send_cmd(RtDspCmd::SetFadeMultiplier(1.0));
                        sink.send_cmd(RtDspCmd::SetPlaying(true));
                    }
                    self.state.lock().unwrap().snapshot.status = PlaybackStatus::Playing;
                    self.emit_state();
                }
            }
            PlayerCommand::Pause => {
                self.flush_active_play_history(false);
                if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                    sink.send_cmd(RtDspCmd::SetPlaying(false));
                }
                self.state.lock().unwrap().snapshot.status = PlaybackStatus::Paused;
                self.persist_queue();
                self.emit_state();
            }
            PlayerCommand::TogglePlayPause => {
                let status = self.state.lock().unwrap().snapshot.status;
                if status == PlaybackStatus::Playing {
                    self.dispatch(PlayerCommand::Pause)?;
                } else {
                    self.dispatch(PlayerCommand::Play)?;
                }
            }
            PlayerCommand::Next => {
                let next_uri = {
                    let mut st = self.state.lock().unwrap();
                    let u = st.queue.advance_manual();
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                    st.snapshot.queue_index = st.queue.current_index;
                    st.snapshot.queue_len = st.queue.entries.len();
                    u
                };
                self.persist_queue();
                self.emit_queue();
                if let Some(u) = next_uri {
                    self.start_track_by_uri(u, 0);
                } else {
                    self.stop_playback();
                }
            }
            PlayerCommand::Previous => {
                let (pos, cur_uri) = {
                    let st = self.state.lock().unwrap();
                    (
                        st.snapshot.position_ms,
                        st.queue.current().map(|e| e.track_uri.clone()),
                    )
                };
                if pos > 3000 {
                    if let Some(u) = cur_uri {
                        self.start_track_by_uri(u, 0);
                    }
                } else {
                    let prev_uri = {
                        let mut st = self.state.lock().unwrap();
                        let max_hops = st.queue.entries.len().max(1);
                        let mut found = None;
                        for _ in 0..max_hops {
                            let Some(u) = st.queue.previous() else { break };
                            let banned = self
                                .db
                                .read(|c| {
                                    tracks_repo::get_track(c, &u)?
                                        .map(|t| extras_repo::is_track_banned(c, &t))
                                        .transpose()
                                        .map(|o| o.unwrap_or(false))
                                })
                                .unwrap_or(false);
                            if !banned {
                                found = Some(u);
                                break;
                            }
                        }
                        st.snapshot.loop_a_ms = None;
                        st.snapshot.loop_b_ms = None;
                        st.snapshot.queue_index = st.queue.current_index;
                        found
                    };
                    self.persist_queue();
                    self.emit_queue();
                    if let Some(u) = prev_uri {
                        self.start_track_by_uri(u, 0);
                    }
                }
            }
            PlayerCommand::Seek { position_ms } => {
                let (cur_uri, dur_ms) = {
                    let st = self.state.lock().unwrap();
                    (
                        st.queue.current().map(|e| e.track_uri.clone()),
                        st.snapshot.duration_ms,
                    )
                };
                if let Some(u) = cur_uri {
                    let target = if dur_ms > 0 {
                        position_ms.min(dur_ms)
                    } else {
                        position_ms
                    };
                    self.cancel_standby();
                    let live_ctrl = self
                        .active_seek_ctrl
                        .lock()
                        .unwrap()
                        .as_ref()
                        .filter(|(uri, ctrl)| uri == &u && ctrl.is_alive())
                        .map(|(_, ctrl)| ctrl.clone());

                    if let Some(ctrl) = live_ctrl {
                        let epoch = self.playback_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                            sink.send_cmd(RtDspCmd::FlushActiveDeck);
                            sink.telemetry.active_played_frames.store(0, Ordering::Release);
                            let deck = sink.telemetry.active_deck.load(Ordering::Acquire);
                            if deck == 0 {
                                sink.telemetry.deck_a_eof.store(false, Ordering::Release);
                                sink.telemetry.deck_a_finished.store(false, Ordering::Release);
                            } else {
                                sink.telemetry.deck_b_eof.store(false, Ordering::Release);
                                sink.telemetry.deck_b_finished.store(false, Ordering::Release);
                            }
                        }
                        let (is_playing, decoded_ms) = {
                            let mut st = self.state.lock().unwrap();
                            st.snapshot.position_ms = target;
                            st.snapshot.playback_gen = epoch;
                            st.position_offset_ms = target;
                            st.active_last_tick_pos_ms = Some(target);
                            let playing = st.snapshot.status == PlaybackStatus::Playing;
                            let buf_ms = st.snapshot.buffered_ms;
                            (playing, buf_ms)
                        };
                        ctrl.request(target);
                        self.emit_state();
                        let _ = self.events.send(PlayerEvent::Tick {
                            position_ms: target,
                            duration_ms: dur_ms,
                            buffered_ms: decoded_ms,
                            is_playing,
                            playback_gen: epoch,
                            track_uri: u,
                        });
                    } else {
                        self.start_track_by_uri(u, target);
                    }
                }
            }
            PlayerCommand::SetVolume { volume } => {
                let v = volume.clamp(0.0, 1.0);
                if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                    sink.send_cmd(RtDspCmd::SetVolume(v));
                }
                self.state.lock().unwrap().snapshot.volume = v;
                self.emit_state();
            }
            PlayerCommand::SetMute { muted } => {
                if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                    sink.send_cmd(RtDspCmd::SetMute(muted));
                }
                self.state.lock().unwrap().snapshot.muted = muted;
                self.emit_state();
            }
            PlayerCommand::SetShuffle { enabled } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.set_shuffle(enabled);
                    st.snapshot.shuffle = enabled;
                    st.snapshot.queue_index = st.queue.current_index;
                }
                self.cancel_standby();
                self.persist_queue();
                self.emit_queue();
                self.emit_state();
            }
            PlayerCommand::SetRepeat { mode } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.repeat_mode = mode;
                    st.snapshot.repeat_mode = mode;
                }
                self.cancel_standby();
                self.persist_queue();
                self.emit_state();
            }
            PlayerCommand::SetCrossfade { seconds } => {
                let s = seconds.clamp(0.0, 12.0);
                if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                    sink.send_cmd(RtDspCmd::SetCrossfadeFrames((s * sink.sample_rate as f32) as u64));
                }
                let mut st = self.state.lock().unwrap();
                st.snapshot.crossfade_secs = s;
                st.settings.crossfade_secs = s;
                let patch = st.settings.clone();
                drop(st);
                let _ = self.db.write(|c| state_repo::set_setting(c, "app_settings", &patch));
                self.emit_state();
            }
            PlayerCommand::SetReplayGain { enabled } => {
                let mut st = self.state.lock().unwrap();
                st.snapshot.replaygain_enabled = enabled;
                st.settings.replaygain_enabled = enabled;
                let patch = st.settings.clone();
                drop(st);
                let _ = self.db.write(|c| state_repo::set_setting(c, "app_settings", &patch));
                self.emit_state();
            }
            PlayerCommand::SetEq { config } => {
                let _ = self.set_eq(config)?;
            }
            PlayerCommand::SetDsp { config } => {
                let _ = self.set_dsp(config)?;
            }
            PlayerCommand::ApplyDspPreset { preset } => {
                let _ = self.apply_dsp_preset(preset)?;
            }
            PlayerCommand::SetLoopA { ms } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.snapshot.loop_a_ms = ms;
                    if let (Some(a), Some(b)) = (st.snapshot.loop_a_ms, st.snapshot.loop_b_ms)
                        && b <= a {
                            st.snapshot.loop_b_ms = None;
                        }
                }
                self.cancel_standby();
                self.emit_state();
            }
            PlayerCommand::SetLoopB { ms } => {
                {
                    let mut st = self.state.lock().unwrap();
                    if let (Some(a), Some(b)) = (st.snapshot.loop_a_ms, ms) {
                        if b > a {
                            st.snapshot.loop_b_ms = Some(b);
                        }
                    } else if ms.is_none() {
                        st.snapshot.loop_b_ms = None;
                    }
                }
                self.cancel_standby();
                self.emit_state();
            }
            PlayerCommand::ClearLoop => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                }
                self.emit_state();
            }
            PlayerCommand::SetSleepTimer { mode } => {
                let mut st = self.state.lock().unwrap();
                match mode {
                    SleepTimerMode::Off => {
                        st.sleep_deadline_unix_ms = None;
                        st.sleep_end_of_track = false;
                        st.snapshot.sleep_timer_active = false;
                        st.snapshot.sleep_timer_end_of_track = false;
                        st.snapshot.sleep_timer_remaining_ms = None;
                        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                            sink.send_cmd(RtDspCmd::SetFadeMultiplier(1.0));
                        }
                    }
                    SleepTimerMode::Minutes { minutes } => {
                        let mins = minutes.clamp(1, 360) as i64;
                        let now = chrono::Utc::now().timestamp_millis();
                        st.sleep_deadline_unix_ms = Some(now + mins * 60_000);
                        st.sleep_end_of_track = false;
                        st.snapshot.sleep_timer_active = true;
                        st.snapshot.sleep_timer_end_of_track = false;
                        st.snapshot.sleep_timer_remaining_ms = Some((mins * 60_000) as u64);
                        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
                            sink.send_cmd(RtDspCmd::SetFadeMultiplier(1.0));
                        }
                    }
                    SleepTimerMode::EndOfTrack => {
                        st.sleep_deadline_unix_ms = None;
                        st.sleep_end_of_track = true;
                        st.snapshot.sleep_timer_active = true;
                        st.snapshot.sleep_timer_end_of_track = true;
                        st.snapshot.sleep_timer_remaining_ms = None;
                    }
                }
                drop(st);
                self.emit_state();
            }
            PlayerCommand::SwitchQueue { id } => {
                let target_uri = {
                    let mut st = self.state.lock().unwrap();
                    if !st.queue.switch_workspace(&id) {
                        return Err(CoreError::NotFound(format!("queue not found: {id}")));
                    }
                    st.snapshot.active_queue_id = st.queue.active_id.clone();
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                    st.snapshot.queue_index = st.queue.current_index;
                    st.snapshot.queue_len = st.queue.entries.len();
                    st.snapshot.shuffle = st.queue.shuffle;
                    st.snapshot.repeat_mode = st.queue.repeat_mode;
                    st.queue.current().map(|e| e.track_uri.clone())
                };
                self.cancel_standby();
                self.persist_queue();
                self.emit_queue();
                self.emit_state();
                if let Some(u) = target_uri {
                    self.start_track_by_uri(u, 0);
                }
            }
            PlayerCommand::CreateQueue { name } => {
                {
                    let mut st = self.state.lock().unwrap();
                    let id = st.queue.create_workspace(name);
                    st.snapshot.active_queue_id = id;
                    st.snapshot.queue_index = 0;
                    st.snapshot.queue_len = 0;
                }
                self.cancel_standby();
                self.emit_queue();
                self.emit_state();
            }
            PlayerCommand::DeleteQueue { id } => {
                {
                    let mut st = self.state.lock().unwrap();
                    if st.queue.delete_workspace(&id) {
                        st.snapshot.active_queue_id = st.queue.active_id.clone();
                        st.snapshot.queue_index = st.queue.current_index;
                        st.snapshot.queue_len = st.queue.entries.len();
                    }
                }
                self.cancel_standby();
                self.emit_queue();
                self.emit_state();
            }
            PlayerCommand::EnqueueNext { track_uri } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.enqueue_next(track_uri);
                    st.snapshot.queue_len = st.queue.entries.len();
                }
                self.cancel_standby();
                self.persist_queue();
                self.emit_queue();
            }
            PlayerCommand::EnqueueEnd { track_uri } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.enqueue_end(track_uri);
                    st.snapshot.queue_len = st.queue.entries.len();
                }
                self.persist_queue();
                self.emit_queue();
            }
            PlayerCommand::RemoveQueueItem { uid } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.remove_by_uid(&uid);
                    st.snapshot.queue_index = st.queue.current_index;
                    st.snapshot.queue_len = st.queue.entries.len();
                }
                self.persist_queue();
                self.emit_queue();
            }
            PlayerCommand::ReorderQueue { from_index, to_index } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.reorder(from_index, to_index);
                    st.snapshot.queue_index = st.queue.current_index;
                }
                self.cancel_standby();
                self.persist_queue();
                self.emit_queue();
            }
            PlayerCommand::JumpToQueueIndex { index } => {
                let target = {
                    let mut st = self.state.lock().unwrap();
                    if index >= st.queue.entries.len() {
                        return Ok(());
                    }
                    st.queue.current_index = index;
                    st.snapshot.loop_a_ms = None;
                    st.snapshot.loop_b_ms = None;
                    st.snapshot.queue_index = index;
                    st.queue.current().map(|e| e.track_uri.clone())
                };
                self.persist_queue();
                self.emit_queue();
                if let Some(u) = target {
                    self.start_track_by_uri(u, 0);
                }
            }
            PlayerCommand::ClearUpNext => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.queue.clear_up_next();
                    st.snapshot.queue_len = st.queue.entries.len();
                }
                self.cancel_standby();
                self.persist_queue();
                self.emit_queue();
            }
            PlayerCommand::ReloadCurrentTrackStream => {
                let (u, pos) = {
                    let st = self.state.lock().unwrap();
                    (
                        st.queue.current().map(|e| e.track_uri.clone()),
                        st.snapshot.position_ms,
                    )
                };
                if let Some(uri) = u {
                    self.start_track_by_uri(uri, pos);
                }
            }
        }
        Ok(())
    }

    fn flush_active_play_history(&self, force_complete: bool) {
        let update = {
            let mut st = self.state.lock().unwrap();
            let id = st.active_play_id;
            let listened = st.active_listened_ms;
            let dur = st.snapshot.duration_ms;
            if let Some(row_id) = id {
                st.active_last_flush_ms = listened;
                let completed = force_complete || (dur > 0 && listened * 10 >= dur * 8);
                Some((row_id, listened, completed))
            } else {
                None
            }
        };
        if let Some((row_id, listened, completed)) = update {
            let _ = self.db.write(|c| {
                state_repo::update_play_history(c, row_id, listened, completed)
            });
        }
    }

    fn stop_playback(&self) {
        self.flush_active_play_history(false);
        self.cancel_current_decode();
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink.send_cmd(RtDspCmd::SetPlaying(false));
            sink.send_cmd(RtDspCmd::FlushActiveDeck);
        }
        let mut st = self.state.lock().unwrap();
        st.snapshot.status = PlaybackStatus::Stopped;
        st.snapshot.position_ms = 0;
        drop(st);
        self.emit_state();
    }

    fn cancel_current_decode(&self) {
        if let Some(flag) = self.decode_cancel.lock().unwrap().take() {
            flag.store(true, Ordering::Release);
        }
        *self.active_seek_ctrl.lock().unwrap() = None;
        self.cancel_standby();
    }

    fn cancel_standby(&self) {
        if let Some(flag) = self.standby_cancel.lock().unwrap().take() {
            flag.store(true, Ordering::Release);
        }
        *self.standby_track_uri.lock().unwrap() = None;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink.send_cmd(RtDspCmd::FlushStandbyDeck);
        }
    }

    fn maybe_preload_standby(self: &Arc<Self>, sink: &Arc<AudioSink>, pos_ms: u64, dur_ms: u64) {
        if dur_ms == 0 || pos_ms >= dur_ms {
            return;
        }
        let (crossfade_secs, next_uri, prefer_opus, budget_bytes, replaygain_on, trim_silence, looping, repeat_one) = {
            let st = self.state.lock().unwrap();
            let next = st.queue.lookahead(1).into_iter().next();
            let is_loop = st.snapshot.loop_a_ms.is_some() && st.snapshot.loop_b_ms.is_some();
            (
                st.snapshot.crossfade_secs,
                next,
                st.settings.prefer_opus,
                st.settings.cache_budget_mb * 1024 * 1024,
                st.settings.replaygain_enabled,
                st.settings.trim_silence,
                is_loop,
                st.queue.repeat_mode == crate::domain::RepeatMode::One,
            )
        };
        if looping {
            return;
        }
        let remaining_ms = dur_ms.saturating_sub(pos_ms);
        let xfade_ms = if repeat_one {
            0
        } else {
            (crossfade_secs * 1000.0) as u64
        };
        let trigger_ms = (xfade_ms + 12_000).max(15_000);
        if remaining_ms > trigger_ms {
            return;
        }

        // Trigger equal-power crossfade once inside crossfade window with standby armed
        if xfade_ms > 0
            && remaining_ms <= xfade_ms
            && self.standby_track_uri.lock().unwrap().is_some()
        {
            sink.send_cmd(RtDspCmd::StartCrossfadeToOther);
            return;
        }

        let Some(target_uri) = next_uri else {
            return;
        };
        {
            let cur_sb = self.standby_track_uri.lock().unwrap();
            if cur_sb.as_deref() == Some(target_uri.as_str()) {
                return;
            }
        }

        // Arm standby deck (1 - active_deck)
        let active_idx = sink.telemetry.active_deck.load(Ordering::Acquire) as usize;
        let standby_idx = 1 - active_idx;
        let cancel = Arc::new(AtomicBool::new(false));
        *self.standby_cancel.lock().unwrap() = Some(cancel.clone());
        *self.standby_track_uri.lock().unwrap() = Some(target_uri.clone());

        let engine = self.clone();
        let sink_c = sink.clone();
        self.rt.spawn(async move {
            let Some(track) = engine.db.read(|c| tracks_repo::get_track(c, &target_uri)).ok().flatten() else {
                return;
            };
            if engine.db.read(|c| extras_repo::is_track_banned(c, &track)).unwrap_or(false) {
                return;
            }
            let is_local = track.source == "local" || track.uri.starts_with("local://");
            let cached = if is_local {
                None
            } else {
                engine.cache.lookup_audio_file(&track.uri).ok().flatten()
            };
            let remote_resolved = if !is_local && cached.is_none() {
                let Ok(m) = engine.matcher.resolve_or_match(&track).await else { return };
                engine.ytm.resolve_stream(&m.ytm_video_id, prefer_opus).await.ok()
            } else {
                None
            };
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let deck_tx_arc = sink_c.deck_producer(standby_idx);
            let output_rate = sink_c.sample_rate;
            let cache_c = engine.cache.clone();
            let ytm_c = engine.ytm.clone();
            let http_c = engine.http.clone();
            let rt_c = engine.rt.clone();
            let sink_d = sink_c.clone();
            let dur_dummy = Arc::new(AtomicU64::new(track.duration_ms));
            let dec_dummy = Arc::new(AtomicU64::new(0));

            std::thread::spawn(move || {
                let Ok(mut pcm_tx) = deck_tx_arc.lock() else { return };
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                if standby_idx == 0 {
                    sink_d.telemetry.deck_a_eof.store(false, Ordering::Release);
                    sink_d.telemetry.deck_a_finished.store(false, Ordering::Release);
                } else {
                    sink_d.telemetry.deck_b_eof.store(false, Ordering::Release);
                    sink_d.telemetry.deck_b_finished.store(false, Ordering::Release);
                }
                let (src, hint_ext, gain_linear): (Box<dyn symphonia_core::io::MediaSource>, Option<String>, f32) =
                    if is_local {
                        let p = std::path::Path::new(&track.source_id);
                        let Ok(f) = std::fs::File::open(p) else { return };
                        let ext = p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase());
                        (Box::new(f), ext, 1.0)
                    } else if let Some((path, mime)) = cached {
                        let Ok(f) = std::fs::File::open(&path) else { return };
                        let ext = if mime.contains("webm") { "webm" } else { "m4a" };
                        let rg = if replaygain_on { track.replaygain_db.unwrap_or(0.0).clamp(-12.0, 6.0) } else { 0.0 };
                        (Box::new(f), Some(ext.into()), db_to_linear(rg))
                    } else if let Some(resolved) = remote_resolved {
                        let ext = if resolved.mime_type.contains("webm") || resolved.mime_type.contains("opus") { "webm" } else { "m4a" };
                        let rg = if replaygain_on {
                            resolved.loudness_db.map(|l| (-14.0 - l).clamp(-12.0, 6.0)).or(track.replaygain_db).unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        let Ok((s, _)) = HttpRangeMediaSource::open_remote(
                            track.uri.clone(), resolved, prefer_opus, budget_bytes, false,
                            cache_c, ytm_c, http_c, rt_c, cancel.clone(),
                        ) else { return };
                        (Box::new(s), Some(ext.into()), db_to_linear(rg))
                    } else {
                        return;
                    };
                let _ = run_decode_loop(
                    src,
                    DecodeParams { hint_ext, output_rate, start_position_ms: 0, gain_linear, trim_silence },
                    &mut pcm_tx,
                    cancel.clone(),
                    dec_dummy,
                    dur_dummy,
                    |_| {},
                );
                if !cancel.load(Ordering::Acquire) {
                    if standby_idx == 0 {
                        sink_d.telemetry.deck_a_eof.store(true, Ordering::Release);
                    } else {
                        sink_d.telemetry.deck_b_eof.store(true, Ordering::Release);
                    }
                }
            });
        });
    }

    fn ensure_sink(&self) -> Result<Arc<AudioSink>, CoreError> {
        let mut guard = self.sink.lock().unwrap();
        let needs_reopen = guard
            .as_ref()
            .map(|s| s.device_failed.load(Ordering::Relaxed))
            .unwrap_or(true);
        if needs_reopen {
            let (eq, dsp) = {
                let st = self.state.lock().unwrap();
                (st.snapshot.eq.clone(), st.snapshot.dsp.clone())
            };
            let sink = Arc::new(AudioSink::open_default(&eq, &dsp)?);
            let vol = self.state.lock().unwrap().snapshot.volume;
            sink.send_cmd(RtDspCmd::SetVolume(vol));
            *guard = Some(sink);
        }
        Ok(guard.as_ref().unwrap().clone())
    }

    fn is_video_dead(&self, vid: &str) -> bool {
        let mut g = self.dead_video_ids.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|_, until| Instant::now() < *until);
        g.contains_key(vid)
    }

    fn mark_video_dead(&self, vid: &str) {
        self.ytm.invalidate_url(vid);
        let mut g = self.dead_video_ids.lock().unwrap_or_else(|e| e.into_inner());
        g.insert(vid.to_string(), Instant::now() + DEAD_VIDEO_TTL);
    }

    fn start_track_by_uri(self: &Arc<Self>, track_uri: String, start_ms: u64) {
        self.start_track_by_uri_opts(track_uri, start_ms, false);
    }

    fn start_track_by_uri_opts(self: &Arc<Self>, track_uri: String, start_ms: u64, skip_cache: bool) {
        let t_start = Instant::now();
        self.cancel_current_decode();
        let cancel = Arc::new(AtomicBool::new(false));
        *self.decode_cancel.lock().unwrap() = Some(cancel.clone());
        let seek_ctrl = Arc::new(SeekControl::new());
        *self.active_seek_ctrl.lock().unwrap() = Some((track_uri.clone(), seek_ctrl.clone()));

        let track_opt = self
            .db
            .read(|c| tracks_repo::get_track(c, &track_uri))
            .ok()
            .flatten();
        let Some(track) = track_opt else {
            let _ = self.events.send(PlayerEvent::Warning {
                code: "track_not_found".into(),
                message: format!("Track metadata missing for {track_uri}"),
            });
            return;
        };

        // Universal Trashbin: auto-skip banned tracks/artists with cycle guard
        if self.db.read(|c| extras_repo::is_track_banned(c, &track)).unwrap_or(false) {
            let q_len = self.state.lock().unwrap().queue.entries.len() as u64;
            let skips = self.ban_skip_depth.fetch_add(1, Ordering::Relaxed) + 1;
            if skips <= q_len.max(1) {
                let _ = self.dispatch(PlayerCommand::Next);
            } else {
                self.ban_skip_depth.store(0, Ordering::Relaxed);
                self.stop_playback();
                let _ = self.events.send(PlayerEvent::Warning {
                    code: "all_banned".into(),
                    message: "All queued tracks are banned in Trashbin.".into(),
                });
            }
            return;
        }
        self.ban_skip_depth.store(0, Ordering::Relaxed);
        self.active_skip_segments.lock().unwrap().clear();

        let epoch = self.playback_gen.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink.telemetry.active_played_frames.store(0, Ordering::Release);
        }
        let (prefer_opus, budget_bytes, replaygain_on, trim_silence, sb_enabled, ctx_uri, lookahead, prev_play) = {
            let mut st = self.state.lock().unwrap();
            let prev = st.active_play_id.map(|row_id| {
                let dur = st.snapshot.duration_ms;
                let listened = st.active_listened_ms;
                let completed = dur > 0 && listened * 10 >= dur * 8;
                (row_id, listened, completed)
            });
            st.active_play_id = None;
            st.active_listened_ms = 0;
            st.active_last_flush_ms = 0;
            st.active_last_tick_pos_ms = None;

            st.snapshot.status = PlaybackStatus::Buffering;
            st.snapshot.current_track = Some(track.clone());
            st.snapshot.position_ms = start_ms;
            st.snapshot.duration_ms = track.duration_ms;
            st.snapshot.buffered_ms = 0;
            st.snapshot.playback_gen = epoch;
            st.position_offset_ms = start_ms;
            (
                st.settings.prefer_opus,
                st.settings.cache_budget_mb * 1024 * 1024,
                st.settings.replaygain_enabled,
                st.settings.trim_silence,
                st.settings.sponsorblock_enabled,
                st.snapshot.context_uri.clone(),
                st.queue.lookahead(2),
                prev,
            )
        };
        self.emit_state();

        let engine = self.clone();
        let track_hk = track.clone();
        let cancel_hk = cancel.clone();
        let ctx_hk = ctx_uri.clone();
        self.rt.spawn(async move {
            let t_cache_start = Instant::now();
            let is_local = track.source == "local" || track.uri.starts_with("local://");
            // 1. Check local file or unified cache first (offline / pinned / previously streamed)
            let cached_file = if is_local {
                let p = std::path::PathBuf::from(&track.source_id);
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                Some((p, ext))
            } else if skip_cache {
                None
            } else {
                engine.cache.lookup_audio_file(&track.uri).ok().flatten()
            };
            let is_cached_blob = !is_local && cached_file.is_some();
            let t_cache_lookup_ms = t_cache_start.elapsed().as_millis() as u64;

            let mut t_yt_match_ms = 0u64;
            let (video_id, stream_opt) = if let Some((path, mime)) = cached_file {
                (None, Some((path, mime)))
            } else {
                // 2. Smart match (SQLite override -> ISRC -> ATV -> duration/variant guard)
                let t_match_start = Instant::now();
                let matched = match engine.matcher.resolve_or_match(&track).await {
                    Ok(m) => {
                        t_yt_match_ms = t_match_start.elapsed().as_millis() as u64;
                        let _ = engine.events.send(PlayerEvent::MatchResolved {
                            track_uri: track.uri.clone(),
                            ytm_video_id: m.ytm_video_id.clone(),
                            confidence: m.confidence,
                        });
                        m
                    }
                    Err(e) => {
                        engine.handle_playback_failure(format!("Match failed for '{}': {e}", track.title));
                        return;
                    }
                };
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                (Some(matched.ytm_video_id), None)
            };

            // SponsorBlock music_offtopic lookup (non-blocking, SQLite cached)
            if sb_enabled && !is_local
                && let Some(vid) = video_id.clone().or_else(|| track.matched_video_id.clone()) {
                    let eng_sb = engine.clone();
                    let cancel_sb = cancel.clone();
                    engine.rt.spawn(async move {
                        let segs = match eng_sb.db.read(|c| extras_repo::get_sponsorblock_segments(c, &vid)) {
                            Ok(Some(cached_s)) => cached_s,
                            _ => {
                                let fetched = fetch_music_offtopic_segments(&eng_sb.http, &vid)
                                    .await
                                    .unwrap_or_default();
                                let _ = eng_sb.db.write(|c| {
                                    extras_repo::put_sponsorblock_segments(c, &vid, &fetched)
                                });
                                fetched
                            }
                        };
                        if !cancel_sb.load(Ordering::Acquire) {
                            *eng_sb.active_skip_segments.lock().unwrap() = segs;
                        }
                    });
                }

            let sink = match engine.ensure_sink() {
                Ok(s) => s,
                Err(e) => {
                    engine.handle_playback_failure(format!("Audio device error: {e}"));
                    return;
                }
            };

            let sink_ret = sink.clone();
            let active_deck_idx = sink.telemetry.active_deck.load(Ordering::Acquire) as usize;
            let deck_tx_arc = sink.deck_producer(active_deck_idx);
            let output_rate = sink.sample_rate;
            let dec_frames = engine.active_decoded_frames.clone();
            let dur_out = engine.active_duration_ms.clone();
            let eng_codec = engine.clone();
            let cancel_dec = cancel.clone();

            // Resolve remote stream URL asynchronously (non-blocking),
            // then open HttpRangeMediaSource inside the dedicated OS decode thread
            // so Handle::block_on NEVER panics inside a Tokio worker!
            let mut t_resolve_ms = 0u64;
            let remote_resolved = if stream_opt.is_none() {
                let Some(primary_vid) = video_id else {
                    engine.handle_playback_failure("Missing matched video id".into());
                    return;
                };
                let t_res_start = Instant::now();
                let mut dead_exclude: Vec<String> = engine
                    .dead_video_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .filter(|(_, until)| Instant::now() < **until)
                    .map(|(k, _)| k.clone())
                    .collect();
                let initial_cand = if engine.is_video_dead(&primary_vid) {
                    None
                } else {
                    Some(primary_vid.clone())
                };
                let failover_map = Arc::new(Mutex::new(HashMap::<String, crate::domain::TrackMatch>::new()));
                let fm_cb = failover_map.clone();
                let eng_res = engine.clone();
                let eng_fo = engine.clone();
                let track_fo = track.clone();
                let fo_res = resolve_stream_with_failover(
                    initial_cand,
                    std::mem::take(&mut dead_exclude),
                    move |cand_id| {
                        let ytm_c = eng_res.ytm.clone();
                        let eng_m = eng_res.clone();
                        Box::pin(async move {
                            match ytm_c.resolve_stream(&cand_id, prefer_opus).await {
                                Ok(s) => Ok(s),
                                Err(e) => {
                                    tracing::warn!(
                                        target: "spomori::failover",
                                        video_id = %cand_id,
                                        error = %e,
                                        "candidate stream unavailable; marking dead for failover"
                                    );
                                    eng_m.mark_video_dead(&cand_id);
                                    Err(e.to_string())
                                }
                            }
                        })
                    },
                    move |exclude| async move {
                        let cands = eng_fo
                            .matcher
                            .get_failover_candidates(&track_fo, &exclude, 5)
                            .await
                            .unwrap_or_default();
                        let mut ids = Vec::with_capacity(cands.len());
                        let mut map = fm_cb.lock().unwrap_or_else(|e| e.into_inner());
                        for m in cands {
                            ids.push(m.ytm_video_id.clone());
                            map.insert(m.ytm_video_id.clone(), m);
                        }
                        ids
                    },
                )
                .await;

                match fo_res {
                    Ok((winner_vid, stream, used_failover)) => {
                        t_resolve_ms = t_res_start.elapsed().as_millis() as u64;
                        if used_failover || winner_vid != primary_vid {
                            tracing::info!(
                                target: "spomori::failover",
                                track_uri = %track.uri,
                                old_video_id = %primary_vid,
                                new_video_id = %winner_vid,
                                "failover succeeded; updating cached match"
                            );
                            let _ = engine.matcher.clear_match(&track.uri);
                            if let Some(m) = failover_map.lock().unwrap_or_else(|e| e.into_inner()).remove(&winner_vid) {
                                let _ = engine.matcher.save_verified_match(&m);
                                let _ = engine.events.send(PlayerEvent::MatchResolved {
                                    track_uri: track.uri.clone(),
                                    ytm_video_id: m.ytm_video_id,
                                    confidence: m.confidence,
                                });
                            }
                        }
                        Some(stream)
                    }
                    Err(e) => {
                        engine.handle_playback_failure(format!("Stream resolve failed: {e}"));
                        return;
                    }
                }
            } else {
                None
            };

            if cancel.load(Ordering::Acquire) {
                return;
            }

            engine.consecutive_errors.store(0, Ordering::Relaxed);
            sink.send_cmd(RtDspCmd::SetPlaying(true));
            {
                let mut st = engine.state.lock().unwrap();
                st.snapshot.status = PlaybackStatus::Playing;
            }
            engine.emit_state();

            // Pre-resolve next 2 queue tracks AND 512 KiB pre-warm the very next track for 0 ms start
            let eng_la = engine.clone();
            engine.rt.spawn(async move {
                for (idx, next_uri) in lookahead.into_iter().enumerate() {
                    if let Ok(Some(nt)) = eng_la.db.read(|c| tracks_repo::get_track(c, &next_uri)) {
                        if nt.source == "local" || nt.uri.starts_with("local://") {
                            continue;
                        }
                        if eng_la.db.read(|c| extras_repo::is_track_banned(c, &nt)).unwrap_or(false) {
                            continue;
                        }
                        if eng_la.cache.lookup_audio_file(&nt.uri).ok().flatten().is_none()
                            && let Ok(m) = eng_la.matcher.resolve_or_match(&nt).await
                                && let Ok(stream) = eng_la.ytm.resolve_stream(&m.ytm_video_id, prefer_opus).await
                                    && idx == 0 {
                                        let _ = prewarm_first_bytes(
                                            &nt.uri,
                                            &stream,
                                            &eng_la.cache,
                                            &eng_la.http,
                                        )
                                        .await;
                                    }
                    }
                }
            });

            let track_uri_clone = track.uri.clone();
            let seek_uri = track.uri.clone();
            let heal_uri = track.uri.clone();
            let ttfa_uri = track.uri.clone();
            let track_rg = track.replaygain_db;
            let cache_clone = engine.cache.clone();
            let cache_heal = engine.cache.clone();
            let ytm_clone = engine.ytm.clone();
            let http_clone = engine.http.clone();
            let rt_clone = engine.rt.clone();
            let rt_ttfa = engine.rt.clone();
            let eng_err = engine.clone();
            let eng_seek = engine.clone();
            let sink_seek = sink_ret.clone();
            let seek_ctrl_dec = seek_ctrl.clone();
            let seek_ctrl_cb = seek_ctrl.clone();
            let cancel_seek = cancel_dec.clone();
            let dur_seek = dur_out.clone();
            let dec_frames_ttfa = dec_frames.clone();
            let dec_frames_heal = dec_frames.clone();
            let cancel_ttfa = cancel_dec.clone();

            // Dedicated OS thread: acquires deck mutex ONLY after previous cancelled decoder exits,
            // guaranteeing zero stale audio bleed and zero orphaned ring buffers!
            std::thread::spawn(move || {
                let Ok(mut pcm_tx) = deck_tx_arc.lock() else {
                    return;
                };
                if cancel_dec.load(Ordering::Acquire) {
                    return;
                }

                // Flush stale frames atomically before pushing Track N frame 0
                sink_ret.send_cmd(RtDspCmd::FlushActiveDeck);
                sink_ret.telemetry.active_played_frames.store(0, Ordering::Release);
                if active_deck_idx == 0 {
                    sink_ret.telemetry.deck_a_eof.store(false, Ordering::Release);
                    sink_ret.telemetry.deck_a_finished.store(false, Ordering::Release);
                } else {
                    sink_ret.telemetry.deck_b_eof.store(false, Ordering::Release);
                    sink_ret.telemetry.deck_b_finished.store(false, Ordering::Release);
                }
                dec_frames.store(0, Ordering::Relaxed);
                dur_out.store(track.duration_ms, Ordering::Relaxed);

                let mut t_first_chunk_ms = 0u64;
                let mut ttfa_mode: &'static str = if is_local { "local" } else { "cached" };

                let (media_source, hint_ext, gain_linear): (
                    Box<dyn symphonia_core::io::MediaSource>,
                    Option<String>,
                    f32,
                ) = if let Some((path, mime)) = stream_opt {
                    let file = match std::fs::File::open(&path) {
                        Ok(f) => f,
                        Err(e) => {
                            eng_err.handle_playback_failure(format!("Cache read failed: {e}"));
                            return;
                        }
                    };
                    let ext = if is_local {
                        mime
                    } else if mime.contains("webm") {
                        "webm".to_string()
                    } else {
                        "m4a".to_string()
                    };
                    let rg_db = if !is_local && replaygain_on {
                        track_rg.unwrap_or(0.0).clamp(-12.0, 6.0)
                    } else {
                        0.0
                    };
                    (Box::new(file), if ext.is_empty() { None } else { Some(ext) }, db_to_linear(rg_db))
                } else {
                    let Some(resolved) = remote_resolved else {
                        return;
                    };
                    let ext = if resolved.mime_type.contains("webm") || resolved.mime_type.contains("opus") {
                        "webm"
                    } else {
                        "m4a"
                    };
                    let rg_db = if replaygain_on {
                        resolved
                            .loudness_db
                            .map(|l| (-14.0 - l).clamp(-12.0, 6.0))
                            .or(track_rg)
                            .unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let t_chunk_start = Instant::now();
                    match HttpRangeMediaSource::open_remote_with_opts(
                        track_uri_clone,
                        resolved,
                        prefer_opus,
                        budget_bytes,
                        false,
                        cache_clone,
                        ytm_clone,
                        http_clone,
                        rt_clone,
                        cancel_dec.clone(),
                        start_ms > 0,
                        Some(seek_ctrl_dec.abort_flag()),
                    ) {
                        Ok((src, _buf)) => {
                            t_first_chunk_ms = t_chunk_start.elapsed().as_millis() as u64;
                            ttfa_mode = if src.used_prewarm() {
                                "remote_prewarm"
                            } else {
                                "remote"
                            };
                            (Box::new(src), Some(ext.into()), db_to_linear(rg_db))
                        }
                        Err(e) => {
                            if !cancel_dec.load(Ordering::Acquire) {
                                eng_err.handle_playback_failure(format!("Stream open failed: {e}"));
                            }
                            return;
                        }
                    }
                };

                let t_pre_probe = Instant::now();
                let res = run_decode_loop_with_seek(
                    media_source,
                    DecodeParams {
                        hint_ext,
                        output_rate,
                        start_position_ms: start_ms,
                        gain_linear,
                        trim_silence,
                    },
                    &mut pcm_tx,
                    cancel_dec.clone(),
                    Some(seek_ctrl_dec),
                    dec_frames,
                    dur_out,
                    move |label| {
                        let t_probe_ms = t_pre_probe.elapsed().as_millis() as u64;
                        let t_post_probe = Instant::now();
                        let dec_w = dec_frames_ttfa.clone();
                        let cancel_w = cancel_ttfa.clone();
                        let uri_w = ttfa_uri.clone();
                        rt_ttfa.spawn(async move {
                            let deadline = Instant::now() + Duration::from_secs(15);
                            while dec_w.load(Ordering::Acquire) == 0 {
                                if cancel_w.load(Ordering::Acquire) || Instant::now() >= deadline {
                                    return;
                                }
                                tokio::time::sleep(Duration::from_millis(2)).await;
                            }
                            let t_first_pcm_ms = t_post_probe.elapsed().as_millis() as u64;
                            let t_total_ttfa_ms = t_start.elapsed().as_millis() as u64;
                            tracing::info!(
                                target: "spomori::ttfa",
                                track_uri = %uri_w,
                                mode = ttfa_mode,
                                t_cache_lookup_ms,
                                t_yt_match_ms,
                                t_resolve_ms,
                                t_first_chunk_ms,
                                t_probe_ms,
                                t_first_pcm_ms,
                                t_total_ttfa_ms,
                                "ttfa"
                            );
                        });

                        let mut st = eng_codec.state.lock().unwrap();
                        st.snapshot.audio_codec = Some(label);
                        drop(st);
                        eng_codec.emit_state();
                    },
                    move |target_ms, is_initial, seek_res| {
                        if cancel_seek.load(Ordering::Acquire) || seek_ctrl_cb.is_pending() {
                            return;
                        }
                        match seek_res {
                            Ok(actual_ms) => {
                                sink_seek.send_cmd(RtDspCmd::FlushActiveDeck);
                                sink_seek.telemetry.active_played_frames.store(0, Ordering::Release);
                                if active_deck_idx == 0 {
                                    sink_seek.telemetry.deck_a_eof.store(false, Ordering::Release);
                                    sink_seek.telemetry.deck_a_finished.store(false, Ordering::Release);
                                } else {
                                    sink_seek.telemetry.deck_b_eof.store(false, Ordering::Release);
                                    sink_seek.telemetry.deck_b_finished.store(false, Ordering::Release);
                                }
                                let epoch = eng_seek.playback_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let dur = dur_seek.load(Ordering::Relaxed);
                                let is_playing = {
                                    let mut st = eng_seek.state.lock().unwrap();
                                    st.position_offset_ms = actual_ms;
                                    st.snapshot.position_ms = actual_ms;
                                    st.snapshot.playback_gen = epoch;
                                    st.active_last_tick_pos_ms = Some(actual_ms);
                                    st.snapshot.status == PlaybackStatus::Playing
                                };
                                eng_seek.emit_state();
                                let _ = eng_seek.events.send(PlayerEvent::Tick {
                                    position_ms: actual_ms,
                                    duration_ms: dur,
                                    buffered_ms: actual_ms,
                                    is_playing,
                                    playback_gen: epoch,
                                    track_uri: seek_uri.clone(),
                                });
                            }
                            Err(e) => {
                                tracing::warn!(
                                    target: "spomori::seek",
                                    track_uri = %seek_uri,
                                    target_ms,
                                    is_initial,
                                    error = %e,
                                    "seek failed"
                                );
                                if is_initial {
                                    let epoch = eng_seek.playback_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                    let dur = dur_seek.load(Ordering::Relaxed);
                                    let is_playing = {
                                        let mut st = eng_seek.state.lock().unwrap();
                                        st.position_offset_ms = 0;
                                        st.snapshot.position_ms = 0;
                                        st.snapshot.playback_gen = epoch;
                                        st.active_last_tick_pos_ms = Some(0);
                                        st.snapshot.status == PlaybackStatus::Playing
                                    };
                                    eng_seek.emit_state();
                                    let _ = eng_seek.events.send(PlayerEvent::Tick {
                                        position_ms: 0,
                                        duration_ms: dur,
                                        buffered_ms: 0,
                                        is_playing,
                                        playback_gen: epoch,
                                        track_uri: seek_uri.clone(),
                                    });
                                } else {
                                    cancel_seek.store(true, Ordering::Release);
                                    let eng_fb = eng_seek.clone();
                                    let uri_fb = seek_uri.clone();
                                    eng_seek.rt.spawn(async move {
                                        eng_fb.start_track_by_uri(uri_fb, target_ms);
                                    });
                                }
                            }
                        }
                    },
                );
                let decode_err = match &res {
                    Ok(()) => false,
                    Err(err) => {
                        tracing::warn!("decode finished with error: {err}");
                        true
                    }
                };
                if should_self_heal_cache(
                    is_local,
                    is_cached_blob,
                    decode_err,
                    dec_frames_heal.load(Ordering::Acquire),
                    cancel_dec.load(Ordering::Acquire),
                ) {
                    tracing::warn!(
                        target: "spomori::cache",
                        track_uri = %heal_uri,
                        "corrupted cached audio detected; evicting and re-streaming"
                    );
                    let _ = cache_heal.evict_audio_file(&heal_uri);
                    let eng_heal = eng_err.clone();
                    let uri_h = heal_uri.clone();
                    let resume_ms = eng_err.snapshot().position_ms;
                    eng_err.rt.spawn(async move {
                        eng_heal.start_track_by_uri_opts(uri_h, resume_ms, true);
                    });
                    return;
                }
                if !cancel_dec.load(Ordering::Acquire) {
                    if active_deck_idx == 0 {
                        sink_ret.telemetry.deck_a_eof.store(true, Ordering::Release);
                    } else {
                        sink_ret.telemetry.deck_b_eof.store(true, Ordering::Release);
                    }
                }
            });
        });

        // Off-critical-path housekeeping: flush previous history, record new play,
        // materialize artwork, and update OS media controls alongside audio resolution.
        let eng_hk = self.clone();
        self.rt.spawn(async move {
            if let Some((row_id, listened, completed)) = prev_play {
                let _ = eng_hk.db.write(|c| {
                    state_repo::update_play_history(c, row_id, listened, completed)
                });
            }
            if !cancel_hk.load(Ordering::Acquire)
                && let Ok(new_play_id) = eng_hk
                    .db
                    .write(|c| state_repo::record_play(c, &track_hk.uri, ctx_hk.as_deref(), 0, false))
            {
                let mut st = eng_hk.state.lock().unwrap_or_else(|e| e.into_inner());
                if !cancel_hk.load(Ordering::Acquire) {
                    st.active_play_id = Some(new_play_id);
                }
            }
            if cancel_hk.load(Ordering::Acquire) {
                return;
            }
            let cover_local = track_hk
                .artwork_url
                .as_deref()
                .and_then(|u| eng_hk.cache.materialize_artwork_path(u).ok().flatten());
            if !cancel_hk.load(Ordering::Acquire) {
                eng_hk
                    .media_controls
                    .set_metadata(&track_hk, cover_local.as_deref());
            }
        });
    }

    fn handle_playback_failure(self: &Arc<Self>, msg: String) {
        let errs = self.consecutive_errors.fetch_add(1, Ordering::Relaxed) + 1;
        tracing::warn!("Playback failure #{errs}: {msg}");
        let _ = self.events.send(PlayerEvent::Warning {
            code: "playback_error".into(),
            message: msg,
        });
        if errs < 3 {
            // Skip once on isolated failure, halt after 3 consecutive failures (circuit breaker)
            let _ = self.dispatch(PlayerCommand::Next);
        } else {
            self.consecutive_errors.store(0, Ordering::Relaxed);
            self.stop_playback();
            let _ = self.events.send(PlayerEvent::Warning {
                code: "queue_halted".into(),
                message: "Stopped queue after 3 consecutive stream failures.".into(),
            });
        }
    }

    fn spawn_ticker(self: &Arc<Self>) {
        let engine = self.clone();
        self.rt.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(62)); // ~16 Hz
            loop {
                interval.tick().await;
                let (status, pos_offset, sink_opt, cur_gen, cur_uri) = {
                    let st = engine.state.lock().unwrap();
                    (
                        st.snapshot.status,
                        st.position_offset_ms,
                        engine.sink.lock().unwrap().clone(),
                        st.snapshot.playback_gen,
                        st.snapshot.current_track.as_ref().map(|t| t.uri.clone()).unwrap_or_default(),
                    )
                };
                if status != PlaybackStatus::Playing || cur_uri.is_empty() {
                    continue;
                }
                let seek_in_flight = engine
                    .active_seek_ctrl
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|(u, c)| u == &cur_uri && c.is_pending());
                if seek_in_flight {
                    continue;
                }
                let Some(sink) = sink_opt else {
                    continue;
                };
                let played_frames = sink.telemetry.active_played_frames.load(Ordering::Relaxed);
                let sr = sink.sample_rate.max(1) as u64;
                let dur_ms = engine.active_duration_ms.load(Ordering::Relaxed);
                let raw_pos_ms = pos_offset + (played_frames * 1000) / sr;
                let pos_ms = if dur_ms > 0 { raw_pos_ms.min(dur_ms) } else { raw_pos_ms };
                let decoded_ms = (engine.active_decoded_frames.load(Ordering::Relaxed) * 1000) / sr;

                let (loop_hit_a, sleep_action, periodic_flush) = {
                    let mut st = engine.state.lock().unwrap();
                    if st.snapshot.playback_gen != cur_gen {
                        continue;
                    }
                    st.snapshot.position_ms = pos_ms;
                    if dur_ms > 0 {
                        st.snapshot.duration_ms = dur_ms;
                    }
                    st.snapshot.buffered_ms = decoded_ms;

                    // Accumulate real active playback time (excludes pause & large seeks)
                    if let Some(prev) = st.active_last_tick_pos_ms
                        && pos_ms > prev && (pos_ms - prev) <= 2_000 {
                            st.active_listened_ms += pos_ms - prev;
                        }
                    st.active_last_tick_pos_ms = Some(pos_ms);
                    let flush_due = st.active_play_id.is_some()
                        && st.active_listened_ms >= st.active_last_flush_ms + 15_000;
                    let flush_payload = if flush_due {
                        st.active_last_flush_ms = st.active_listened_ms;
                        let completed = dur_ms > 0 && st.active_listened_ms * 10 >= dur_ms * 8;
                        st.active_play_id.map(|id| (id, st.active_listened_ms, completed))
                    } else {
                        None
                    };

                    // A-B Section Looper check
                    let loop_hit = match (st.snapshot.loop_a_ms, st.snapshot.loop_b_ms) {
                        (Some(a), Some(b)) if b > a && pos_ms >= b => Some(a),
                        _ => None,
                    };

                    // Sleep Timer fade-out check (smooth 5s DSP volume fade before pause)
                    let mut action: Option<u8> = None; // 1 = pause now, 2 = fade
                    if let Some(deadline) = st.sleep_deadline_unix_ms {
                        let now = chrono::Utc::now().timestamp_millis();
                        let rem = (deadline - now).max(0) as u64;
                        st.snapshot.sleep_timer_remaining_ms = Some(rem);
                        if rem == 0 {
                            st.sleep_deadline_unix_ms = None;
                            st.snapshot.sleep_timer_active = false;
                            st.snapshot.sleep_timer_remaining_ms = None;
                            action = Some(1);
                        } else if rem <= 5_000 {
                            let mult = (rem as f32 / 5_000.0).clamp(0.0, 1.0);
                            sink.send_cmd(RtDspCmd::SetFadeMultiplier(mult));
                        }
                    }
                    (loop_hit, action, flush_payload)
                };

                if let Some((row_id, listened, completed)) = periodic_flush {
                    let _ = engine.db.write(|c| {
                        state_repo::update_play_history(c, row_id, listened, completed)
                    });
                    engine.persist_queue();
                }

                if let Some(a_ms) = loop_hit_a {
                    let _ = engine.dispatch(PlayerCommand::Seek { position_ms: a_ms });
                    continue;
                }
                if sleep_action == Some(1) {
                    let _ = engine.dispatch(PlayerCommand::Pause);
                    sink.send_cmd(RtDspCmd::SetFadeMultiplier(1.0));
                    continue;
                }

                // SponsorBlock music_offtopic auto-skip check
                let sb_jump = {
                    let segs = engine.active_skip_segments.lock().unwrap();
                    next_skip_target(pos_ms, &segs)
                };
                if let Some(target_ms) = sb_jump {
                    if dur_ms > 0 && target_ms + 1_500 >= dur_ms {
                        let _ = engine.dispatch(PlayerCommand::Next);
                    } else {
                        let _ = engine.dispatch(PlayerCommand::Seek { position_ms: target_ms });
                    }
                    continue;
                }

                let _ = engine.events.send(PlayerEvent::Tick {
                    position_ms: pos_ms,
                    duration_ms: dur_ms,
                    buffered_ms: decoded_ms,
                    is_playing: true,
                    playback_gen: cur_gen,
                    track_uri: cur_uri,
                });
                engine
                    .media_controls
                    .set_playback(PlaybackStatus::Playing, pos_ms, dur_ms);

                // Check if DualDeckMixer already completed a sample-accurate gapless/crossfade handoff!
                let cur_seq = sink.telemetry.handoff_seq.load(Ordering::Acquire);
                let prev_seq = engine.last_handoff_seq.load(Ordering::Acquire);
                if cur_seq > prev_seq {
                    engine.flush_active_play_history(true);
                    engine.last_handoff_seq.store(cur_seq, Ordering::Release);
                    let _ = sink.telemetry.deck_a_finished.swap(false, Ordering::AcqRel);
                    let _ = sink.telemetry.deck_b_finished.swap(false, Ordering::AcqRel);
                    let pause_eot = {
                        let mut st = engine.state.lock().unwrap();
                        if st.sleep_end_of_track {
                            st.sleep_end_of_track = false;
                            st.snapshot.sleep_timer_active = false;
                            st.snapshot.sleep_timer_end_of_track = false;
                            true
                        } else {
                            false
                        }
                    };
                    if pause_eot {
                        let _ = engine.dispatch(PlayerCommand::Pause);
                        continue;
                    }
                    let next_track = {
                        let mut st = engine.state.lock().unwrap();
                        let next_uri = st.queue.advance();
                        st.snapshot.queue_index = st.queue.current_index;
                        st.position_offset_ms = 0;
                        next_uri.and_then(|u| engine.db.read(|c| tracks_repo::get_track(c, &u)).ok().flatten())
                    };
                    *engine.standby_track_uri.lock().unwrap() = None;
                    if let Some(nt) = next_track {
                        let epoch = engine.playback_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let nt_uri = nt.uri.clone();
                        let nt_dur = nt.duration_ms;
                        engine.active_duration_ms.store(nt_dur, Ordering::Relaxed);
                        engine.media_controls.set_metadata(&nt, None);
                        {
                            let mut st = engine.state.lock().unwrap();
                            st.snapshot.current_track = Some(nt);
                            st.snapshot.position_ms = 0;
                            st.snapshot.playback_gen = epoch;
                            st.active_last_tick_pos_ms = Some(0);
                            st.snapshot.loop_a_ms = None;
                            st.snapshot.loop_b_ms = None;
                        }
                        engine.persist_queue();
                        engine.emit_queue();
                        engine.emit_state();
                        let _ = engine.events.send(PlayerEvent::Tick {
                            position_ms: 0,
                            duration_ms: nt_dur,
                            buffered_ms: 0,
                            is_playing: true,
                            playback_gen: epoch,
                            track_uri: nt_uri,
                        });
                    }
                    continue;
                }

                // Trigger standby pre-decode / equal-power crossfade as Track N nears its end
                engine.maybe_preload_standby(&sink, pos_ms, dur_ms);

                // Fallback advance if standby wasn't armed when Track N ended
                let finished = sink.telemetry.deck_a_finished.swap(false, Ordering::AcqRel)
                    || sink.telemetry.deck_b_finished.swap(false, Ordering::AcqRel);
                if finished {
                    let (pause_eot, repeat_one, repeat_uri) = {
                        let mut st = engine.state.lock().unwrap();
                        if st.sleep_end_of_track {
                            st.sleep_end_of_track = false;
                            st.snapshot.sleep_timer_active = false;
                            st.snapshot.sleep_timer_end_of_track = false;
                            (true, false, None)
                        } else if st.queue.repeat_mode == crate::domain::RepeatMode::One {
                            (false, true, st.queue.current().map(|e| e.track_uri.clone()))
                        } else {
                            (false, false, None)
                        }
                    };
                    if pause_eot {
                        let _ = engine.dispatch(PlayerCommand::Pause);
                    } else if repeat_one && let Some(u) = repeat_uri {
                        engine.flush_active_play_history(true);
                        engine.start_track_by_uri(u, 0);
                    } else {
                        let _ = engine.dispatch(PlayerCommand::Next);
                    }
                }
            }
        });
    }

    fn persist_queue(&self) {
        let st = self.state.lock().unwrap();
        let saved = state_repo::StoredQueueState {
            context_uri: st.queue.context_uri.clone(),
            current_index: st.queue.current_index,
            position_ms: st.snapshot.position_ms,
            shuffle: st.queue.shuffle,
            repeat_mode: st.queue.repeat_mode,
            entries: st.queue.entries.clone(),
            original_order: st.queue.original_order.clone(),
        };
        drop(st);
        let _ = self.db.write(|c| state_repo::save_queue_state(c, &saved));
    }

    fn emit_state(&self) {
        let snap = self.snapshot();
        self.media_controls
            .set_playback(snap.status, snap.position_ms, snap.duration_ms);
        let _ = self.events.send(PlayerEvent::StateChanged {
            snapshot: Box::new(snap),
        });
    }

    fn emit_queue(&self) {
        let (entries, current_index) = self.queue_entries();
        let _ = self.events.send(PlayerEvent::QueueChanged {
            entries,
            current_index,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ResolvedStream;

    fn fake_stream(vid: &str) -> ResolvedStream {
        ResolvedStream {
            video_id: vid.into(),
            url: format!("https://rr1.googlevideo.com/{vid}"),
            mime_type: "audio/webm".into(),
            content_length: Some(1_000_000),
            bitrate_kbps: 128,
            itag: Some(251),
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "VISIONOS",
        }
    }

    #[tokio::test]
    async fn multi_candidate_failover_skips_dead_id_and_uses_backup() {
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls_cb = calls.clone();
        let (winner, stream, used_failover) = resolve_stream_with_failover(
            Some("K8v_DaCcORQ".into()),
            vec![],
            move |vid| {
                let c = calls_cb.clone();
                Box::pin(async move {
                    c.lock().unwrap().push(vid.clone());
                    if vid == "K8v_DaCcORQ" {
                        Err("LOGIN_REQUIRED".into())
                    } else {
                        Ok(fake_stream(&vid))
                    }
                })
            },
            |excluded| async move {
                assert!(excluded.contains(&"K8v_DaCcORQ".to_string()));
                vec!["K8v_DaCcORQ".into(), "nQC0f_kraIw".into(), "dX3k_QDnzHE".into()]
            },
        )
        .await
        .unwrap();

        assert_eq!(winner, "nQC0f_kraIw");
        assert_eq!(stream.video_id, "nQC0f_kraIw");
        assert!(used_failover);
        assert_eq!(*calls.lock().unwrap(), vec!["K8v_DaCcORQ", "nQC0f_kraIw"]);
    }

    #[test]
    fn corrupted_cache_triggers_self_heal_eviction() {
        assert!(should_self_heal_cache(false, true, true, 128, false));
        assert!(should_self_heal_cache(false, true, false, 0, false));
        assert!(!should_self_heal_cache(true, true, true, 0, false));
        assert!(!should_self_heal_cache(false, false, true, 0, false));
        assert!(!should_self_heal_cache(false, true, true, 0, true));

        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open_in_memory().unwrap();
        let cache = UnifiedCacheManager::new(db, dir.path().join("cache")).unwrap();
        let (rel, full) = cache.audio_blob_path("spotify:track:corrupt", "webm");
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, b"not-a-valid-webm").unwrap();
        cache
            .register_audio_file("spotify:track:corrupt", &rel, "audio/webm", 16, false, 10_000_000)
            .unwrap();
        assert!(cache.lookup_audio_file("spotify:track:corrupt").unwrap().is_some());

        assert!(cache.evict_audio_file("spotify:track:corrupt").unwrap());
        assert!(!full.exists());
        assert!(cache.lookup_audio_file("spotify:track:corrupt").unwrap().is_none());
    }
}
