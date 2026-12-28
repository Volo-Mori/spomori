use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use rtrb::Consumer;

use super::dsp_studio::{StereoPitchShifter, StereoReverb};
use super::eq::{soft_limit, BandCoeffs, StereoGraphicEq};
use crate::domain::{DspStudioConfig, EqConfig};

pub type StereoFrame = [f32; 2];

/// Real-time DSP commands sent from control thread to the `cpal` audio callback via lock-free SPSC ring.
#[derive(Clone, Copy)]
pub enum RtDspCmd {
    SetPlaying(bool),
    SetVolume(f32),
    SetFadeMultiplier(f32),
    SetMute(bool),
    SetEq {
        enabled: bool,
        preamp_linear: f32,
        coeffs: BandCoeffs,
    },
    SetDsp {
        speed: f32,
        pitch_ratio: f32,
        reverb_wet: f32,
        reverb_room: f32,
    },
    SetCrossfadeFrames(u64),
    StartCrossfadeToOther,
    SwapActiveDeck,
    FlushActiveDeck,
    FlushStandbyDeck,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeckId {
    A = 0,
    B = 1,
}

impl DeckId {
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

pub struct RtTelemetry {
    pub active_played_frames: AtomicU64,
    pub active_deck: AtomicU64,
    pub handoff_seq: AtomicU64,
    pub deck_a_eof: AtomicBool,
    pub deck_b_eof: AtomicBool,
    pub deck_a_finished: AtomicBool,
    pub deck_b_finished: AtomicBool,
}

impl Default for RtTelemetry {
    fn default() -> Self {
        Self {
            active_played_frames: AtomicU64::new(0),
            active_deck: AtomicU64::new(0),
            handoff_seq: AtomicU64::new(0),
            deck_a_eof: AtomicBool::new(false),
            deck_b_eof: AtomicBool::new(false),
            deck_a_finished: AtomicBool::new(false),
            deck_b_finished: AtomicBool::new(false),
        }
    }
}

/// Lock-free dual-deck stereo mixer running inside the `cpal` output callback.
/// Uses atomic stereo frames (`[f32; 2]`) so L/R channel inversion is mathematically impossible.
/// Supports variable speed (0.5x..2.0x), independent pitch shift, stereo Freeverb reverb,
/// 10-band graphic EQ, equal-power crossfade, and sleep-timer fade multiplier.
pub struct DualDeckMixer {
    deck_a: Consumer<StereoFrame>,
    deck_b: Consumer<StereoFrame>,
    cmd_rx: Consumer<RtDspCmd>,
    telemetry: Arc<RtTelemetry>,
    eq: StereoGraphicEq,
    pitch: StereoPitchShifter,
    reverb: StereoReverb,
    active: DeckId,
    playing: bool,
    volume: f32,
    fade_mult: f32,
    target_fade_mult: f32,
    muted: bool,
    ramp_gain: f32,
    speed: f32,
    target_speed: f32,
    speed_phase: f32,
    prev_frame: StereoFrame,
    curr_frame: StereoFrame,
    have_curr: bool,
    crossfade_frames: u64,
    crossfading: bool,
    xfade_pos: u64,
    xfade_in_frames: u64,
    sample_rate: u32,
}

impl DualDeckMixer {
    pub fn new(
        deck_a: Consumer<StereoFrame>,
        deck_b: Consumer<StereoFrame>,
        cmd_rx: Consumer<RtDspCmd>,
        telemetry: Arc<RtTelemetry>,
        sample_rate: u32,
        initial_eq: &EqConfig,
    ) -> Self {
        Self::with_dsp(deck_a, deck_b, cmd_rx, telemetry, sample_rate, initial_eq, &DspStudioConfig::default())
    }

    pub fn with_dsp(
        deck_a: Consumer<StereoFrame>,
        deck_b: Consumer<StereoFrame>,
        cmd_rx: Consumer<RtDspCmd>,
        telemetry: Arc<RtTelemetry>,
        sample_rate: u32,
        initial_eq: &EqConfig,
        initial_dsp: &DspStudioConfig,
    ) -> Self {
        let mut pitch = StereoPitchShifter::new();
        pitch.set_ratio(initial_dsp.pitch_ratio());
        let mut reverb = StereoReverb::new(sample_rate);
        reverb.set_params(initial_dsp.reverb_wet, initial_dsp.reverb_room_size);
        Self {
            deck_a,
            deck_b,
            cmd_rx,
            telemetry,
            eq: StereoGraphicEq::new(sample_rate as f32, initial_eq),
            pitch,
            reverb,
            active: DeckId::A,
            playing: false,
            volume: 0.85,
            fade_mult: 1.0,
            target_fade_mult: 1.0,
            muted: false,
            ramp_gain: 0.0,
            speed: initial_dsp.speed.clamp(0.5, 2.0),
            target_speed: initial_dsp.speed.clamp(0.5, 2.0),
            speed_phase: 0.0,
            prev_frame: [0.0, 0.0],
            curr_frame: [0.0, 0.0],
            have_curr: false,
            crossfade_frames: 0,
            crossfading: false,
            xfade_pos: 0,
            xfade_in_frames: 0,
            sample_rate,
        }
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                RtDspCmd::SetPlaying(p) => self.playing = p,
                RtDspCmd::SetVolume(v) => self.volume = v.clamp(0.0, 1.0),
                RtDspCmd::SetFadeMultiplier(m) => self.target_fade_mult = m.clamp(0.0, 1.0),
                RtDspCmd::SetMute(m) => self.muted = m,
                RtDspCmd::SetEq {
                    enabled,
                    preamp_linear,
                    coeffs,
                } => self.eq.apply_update(enabled, preamp_linear, &coeffs),
                RtDspCmd::SetDsp {
                    speed,
                    pitch_ratio,
                    reverb_wet,
                    reverb_room,
                } => {
                    self.target_speed = speed.clamp(0.5, 2.0);
                    self.pitch.set_ratio(pitch_ratio);
                    self.reverb.set_params(reverb_wet, reverb_room);
                }
                RtDspCmd::SetCrossfadeFrames(f) => self.crossfade_frames = f,
                RtDspCmd::StartCrossfadeToOther => {
                    if self.crossfade_frames > 0 && !self.crossfading {
                        self.crossfading = true;
                        self.xfade_pos = 0;
                        self.xfade_in_frames = 0;
                    }
                }
                RtDspCmd::SwapActiveDeck => {
                    self.active = self.active.other();
                    self.crossfading = false;
                    self.xfade_pos = 0;
                    self.xfade_in_frames = 0;
                    self.have_curr = false;
                    self.speed_phase = 0.0;
                    self.telemetry
                        .active_deck
                        .store(self.active as u64, Ordering::Release);
                }
                RtDspCmd::FlushActiveDeck => {
                    let cons = match self.active {
                        DeckId::A => &mut self.deck_a,
                        DeckId::B => &mut self.deck_b,
                    };
                    while cons.pop().is_ok() {}
                    self.crossfading = false;
                    self.xfade_pos = 0;
                    self.xfade_in_frames = 0;
                    self.have_curr = false;
                    self.speed_phase = 0.0;
                    self.pitch.clear();
                    self.reverb.clear();
                }
                RtDspCmd::FlushStandbyDeck => {
                    let cons = match self.active.other() {
                        DeckId::A => &mut self.deck_a,
                        DeckId::B => &mut self.deck_b,
                    };
                    while cons.pop().is_ok() {}
                    self.crossfading = false;
                    self.xfade_pos = 0;
                    self.xfade_in_frames = 0;
                }
            }
        }
    }

    /// Reads the next active stereo frame with click-free variable speed (0.5x–2.0x)
    /// and returns `(frame, popped_any, consumed_source_frames)`.
    #[inline]
    fn pull_active_with_speed(&mut self) -> (StereoFrame, bool, u64) {
        self.speed += (self.target_speed - self.speed) * 0.004;

        // Exact 1.0x fast-path (zero interpolation overhead)
        if (self.speed - 1.0).abs() < 0.001 && (self.target_speed - 1.0).abs() < 0.001 {
            let (f, ok) = Self::pop_frame(self.active, &mut self.deck_a, &mut self.deck_b);
            if ok {
                self.prev_frame = self.curr_frame;
                self.curr_frame = f;
                self.have_curr = true;
                return (f, true, 1);
            }
            return ([0.0, 0.0], false, 0);
        }

        let mut consumed = 0u64;
        if !self.have_curr {
            let (f, ok) = Self::pop_frame(self.active, &mut self.deck_a, &mut self.deck_b);
            if !ok {
                return ([0.0, 0.0], false, 0);
            }
            self.prev_frame = f;
            self.curr_frame = f;
            self.have_curr = true;
            consumed += 1;
        }

        self.speed_phase += self.speed;
        while self.speed_phase >= 1.0 {
            let (next_f, ok) = Self::pop_frame(self.active, &mut self.deck_a, &mut self.deck_b);
            if !ok {
                return ([0.0, 0.0], consumed > 0, consumed);
            }
            self.prev_frame = self.curr_frame;
            self.curr_frame = next_f;
            consumed += 1;
            self.speed_phase -= 1.0;
        }

        let t = self.speed_phase.clamp(0.0, 1.0);
        let interp = [
            self.prev_frame[0] + (self.curr_frame[0] - self.prev_frame[0]) * t,
            self.prev_frame[1] + (self.curr_frame[1] - self.prev_frame[1]) * t,
        ];
        (interp, true, consumed)
    }

    #[inline]
    pub fn fill_output(&mut self, data: &mut [f32], channels: usize) {
        self.drain_commands();

        let target_gain = if self.playing && !self.muted {
            self.volume * self.volume
        } else {
            0.0
        };
        let ramp_step = 1.0 / (self.sample_rate as f32 * 0.003).max(16.0);

        let frames = data.len() / channels.max(1);
        let mut played_delta: u64 = 0;
        let mut reset_played_to: Option<u64> = None;

        for f in 0..frames {
            if (target_gain - self.ramp_gain).abs() <= ramp_step {
                self.ramp_gain = target_gain;
            } else if target_gain > self.ramp_gain {
                self.ramp_gain += ramp_step;
            } else {
                self.ramp_gain -= ramp_step;
            }
            self.fade_mult += (self.target_fade_mult - self.fade_mult) * 0.002;

            let (mut l, mut r) = (0.0_f32, 0.0_f32);
            if self.playing || self.ramp_gain > 0.0001 {
                let (act_frame, act_ok, consumed) = self.pull_active_with_speed();
                played_delta += consumed;

                if self.crossfading && self.crossfade_frames > 0 {
                    let (in_frame, in_ok) =
                        Self::pop_frame(self.active.other(), &mut self.deck_a, &mut self.deck_b);
                    if in_ok {
                        self.xfade_in_frames += 1;
                    }
                    let t = (self.xfade_pos as f32 / self.crossfade_frames as f32).clamp(0.0, 1.0);
                    let g_out = (t * std::f32::consts::FRAC_PI_2).cos();
                    let g_in = (t * std::f32::consts::FRAC_PI_2).sin();
                    l = act_frame[0] * g_out + in_frame[0] * g_in;
                    r = act_frame[1] * g_out + in_frame[1] * g_in;
                    self.xfade_pos += 1;
                    if self.xfade_pos >= self.crossfade_frames {
                        self.mark_finished(self.active);
                        self.active = self.active.other();
                        self.crossfading = false;
                        self.xfade_pos = 0;
                        self.have_curr = false;
                        self.speed_phase = 0.0;
                        played_delta = 0;
                        reset_played_to = Some(self.xfade_in_frames);
                        self.xfade_in_frames = 0;
                        self.telemetry
                            .active_deck
                            .store(self.active as u64, Ordering::Release);
                        self.telemetry.handoff_seq.fetch_add(1, Ordering::Release);
                    }
                } else if act_ok {
                    l = act_frame[0];
                    r = act_frame[1];
                } else if self.is_eof(self.active) {
                    self.mark_finished(self.active);
                    let other = self.active.other();
                    let (in_frame, in_ok) = Self::pop_frame(other, &mut self.deck_a, &mut self.deck_b);
                    if in_ok {
                        self.active = other;
                        self.have_curr = false;
                        self.speed_phase = 0.0;
                        self.telemetry
                            .active_deck
                            .store(self.active as u64, Ordering::Release);
                        self.telemetry.handoff_seq.fetch_add(1, Ordering::Release);
                        played_delta = 0;
                        reset_played_to = Some(1);
                        l = in_frame[0];
                        r = in_frame[1];
                    }
                }
            }

            // DSP Studio chain: Pitch Shift -> Stereo Reverb -> 10-Band EQ -> Soft Limiter
            let (ps_l, ps_r) = self.pitch.process_frame(l, r);
            let (rv_l, rv_r) = self.reverb.process_frame(ps_l, ps_r);
            let (eq_l, eq_r) = self.eq.process_frame(rv_l, rv_r);
            let total_gain = self.ramp_gain * self.fade_mult;
            let out_l = soft_limit(eq_l * total_gain);
            let out_r = soft_limit(eq_r * total_gain);

            let base = f * channels;
            if channels >= 2 {
                data[base] = out_l;
                data[base + 1] = out_r;
                for c in 2..channels {
                    data[base + c] = 0.0;
                }
            } else if channels == 1 {
                data[base] = (out_l + out_r) * 0.5;
            }
        }

        if let Some(new_val) = reset_played_to {
            self.telemetry
                .active_played_frames
                .store(new_val + played_delta, Ordering::Release);
        } else if played_delta > 0 {
            self.telemetry
                .active_played_frames
                .fetch_add(played_delta, Ordering::Relaxed);
        }
    }

    #[inline]
    fn pop_frame(
        id: DeckId,
        a: &mut Consumer<StereoFrame>,
        b: &mut Consumer<StereoFrame>,
    ) -> (StereoFrame, bool) {
        let cons = match id {
            DeckId::A => a,
            DeckId::B => b,
        };
        match cons.pop() {
            Ok(frame) => (frame, true),
            Err(_) => ([0.0, 0.0], false),
        }
    }

    #[inline]
    fn is_eof(&self, id: DeckId) -> bool {
        match id {
            DeckId::A => self.telemetry.deck_a_eof.load(Ordering::Acquire),
            DeckId::B => self.telemetry.deck_b_eof.load(Ordering::Acquire),
        }
    }

    #[inline]
    fn mark_finished(&self, id: DeckId) {
        match id {
            DeckId::A => self.telemetry.deck_a_finished.store(true, Ordering::Release),
            DeckId::B => self.telemetry.deck_b_finished.store(true, Ordering::Release),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    #[test]
    fn crossfade_resets_played_frames_and_swaps_deck() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(256);
        let (mut b_tx, b_rx) = RingBuffer::<StereoFrame>::new(256);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel.clone(), 48_000, &EqConfig::default());

        for _ in 0..100 {
            a_tx.push([0.5, 0.5]).unwrap();
            b_tx.push([0.2, 0.2]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetCrossfadeFrames(20)).unwrap();

        let mut buf = [0.0_f32; 40];
        mixer.fill_output(&mut buf, 2);
        assert_eq!(tel.active_played_frames.load(Ordering::Acquire), 20);

        cmd_tx.push(RtDspCmd::StartCrossfadeToOther).unwrap();
        mixer.fill_output(&mut buf, 2);
        assert_eq!(tel.active_deck.load(Ordering::Acquire), DeckId::B as u64);
        assert_eq!(tel.active_played_frames.load(Ordering::Acquire), 20);
        assert!(tel.deck_a_finished.load(Ordering::Acquire));
    }

    #[test]
    fn flush_cancels_crossfade_and_keeps_atomic_stereo_alignment() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel.clone(), 48_000, &EqConfig::default());

        for _ in 0..10 {
            a_tx.push([1.0, -1.0]).unwrap();
            b_tx.push([0.0, 0.0]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetCrossfadeFrames(32)).unwrap();
        cmd_tx.push(RtDspCmd::StartCrossfadeToOther).unwrap();
        cmd_tx.push(RtDspCmd::FlushActiveDeck).unwrap();

        let mut buf = [0.0_f32; 20];
        mixer.fill_output(&mut buf, 2);
        assert_eq!(tel.active_deck.load(Ordering::Acquire), DeckId::A as u64);
    }

    #[test]
    fn gapless_handoff_has_zero_silent_frames() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel.clone(), 48_000, &EqConfig::default());

        for _ in 0..10 {
            a_tx.push([0.6, 0.6]).unwrap();
            b_tx.push([0.6, 0.6]).unwrap();
        }
        tel.deck_a_eof.store(true, Ordering::Release);
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetVolume(1.0)).unwrap();

        let mut buf = [0.0_f32; 40];
        mixer.fill_output(&mut buf, 2);
        assert_eq!(tel.active_deck.load(Ordering::Acquire), DeckId::B as u64);
        assert_eq!(tel.handoff_seq.load(Ordering::Acquire), 1);
        assert!(buf[18].abs() > 0.01 && buf[20].abs() > 0.01, "expected zero silent gap at frame 10");
    }

    #[test]
    fn dsp_speed_and_reverb_stay_finite() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(1024);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel, 48_000, &EqConfig::default());
        for i in 0..512 {
            let v = (i as f32 * 0.08).sin() * 0.5;
            a_tx.push([v, -v]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx
            .push(RtDspCmd::SetDsp {
                speed: 0.85,
                pitch_ratio: 1.0,
                reverb_wet: 0.4,
                reverb_room: 0.85,
            })
            .unwrap();
        let mut buf = [0.0_f32; 256];
        mixer.fill_output(&mut buf, 2);
        assert!(buf.iter().all(|s| s.is_finite()));
    }
}
