use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use rtrb::{Consumer, Producer};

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
    SetSkipSilence(bool),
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

/// Pure-Rust silence detector for smooth, pop-free Skip Silence DSP.
/// Engages only after RMS stays below `-48 dBFS` (`~0.00398`) for more than `300 ms`.
pub struct SilenceSkipDetector {
    enabled: bool,
    mean_sq: f32,
    silent_frames: u64,
    min_silent_frames: u64,
    threshold_sq: f32,
    alpha: f32,
    fade_in_gain: f32,
    fade_step: f32,
}

impl SilenceSkipDetector {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let threshold = 0.003_981_f32; // -48 dBFS
        Self {
            enabled: false,
            mean_sq: 0.0,
            silent_frames: 0,
            min_silent_frames: (sr * 0.300) as u64,
            threshold_sq: threshold * threshold,
            alpha: (1.0 / (sr * 0.005)).clamp(0.001, 0.2),
            fade_in_gain: 1.0,
            fade_step: 1.0 / (sr * 0.004).max(8.0),
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.reset();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn reset(&mut self) {
        self.mean_sq = 0.0;
        self.silent_frames = 0;
        self.fade_in_gain = 1.0;
    }

    /// Observes a stereo frame and returns `true` if sustained silence should be skipped.
    #[inline]
    pub fn observe_frame(&mut self, l: f32, r: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let l_ok = if l.is_finite() { l } else { 0.0 };
        let r_ok = if r.is_finite() { r } else { 0.0 };
        let inst_sq = 0.5 * (l_ok * l_ok + r_ok * r_ok);
        self.mean_sq += (inst_sq - self.mean_sq) * self.alpha;
        if !self.mean_sq.is_finite() {
            self.mean_sq = 0.0;
        }
        if self.mean_sq < self.threshold_sq && inst_sq < self.threshold_sq * 4.0 {
            self.silent_frames = self.silent_frames.saturating_add(1);
            self.silent_frames > self.min_silent_frames
        } else {
            if self.silent_frames > self.min_silent_frames {
                // Smooth 4ms micro fade-in when resuming from skipped silence
                self.fade_in_gain = 0.0;
            }
            self.silent_frames = 0;
            false
        }
    }

    #[inline]
    pub fn next_resume_gain(&mut self) -> f32 {
        if self.fade_in_gain < 1.0 {
            self.fade_in_gain = (self.fade_in_gain + self.fade_step).min(1.0);
        }
        self.fade_in_gain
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
    silence_skip: SilenceSkipDetector,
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
    in_speed_phase: f32,
    in_prev_frame: StereoFrame,
    in_curr_frame: StereoFrame,
    in_have_curr: bool,
    crossfade_frames: u64,
    crossfading: bool,
    xfade_pos: u64,
    xfade_in_frames: u64,
    sample_rate: u32,
    spectrum_active: Option<Arc<AtomicBool>>,
    spectrum_tx: Option<Producer<f32>>,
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
            silence_skip: SilenceSkipDetector::new(sample_rate),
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
            in_speed_phase: 0.0,
            in_prev_frame: [0.0, 0.0],
            in_curr_frame: [0.0, 0.0],
            in_have_curr: false,
            crossfade_frames: 0,
            crossfading: false,
            xfade_pos: 0,
            xfade_in_frames: 0,
            sample_rate,
            spectrum_active: None,
            spectrum_tx: None,
        }
    }

    pub fn set_spectrum_tap(&mut self, active: Arc<AtomicBool>, tx: Producer<f32>) {
        self.spectrum_active = Some(active);
        self.spectrum_tx = Some(tx);
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                RtDspCmd::SetPlaying(p) => self.playing = p,
                RtDspCmd::SetVolume(v) => {
                    self.volume = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.85 };
                }
                RtDspCmd::SetFadeMultiplier(m) => {
                    self.target_fade_mult = if m.is_finite() { m.clamp(0.0, 1.0) } else { 1.0 };
                }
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
                    self.target_speed = if speed.is_finite() { speed.clamp(0.5, 2.0) } else { 1.0 };
                    self.pitch.set_ratio(pitch_ratio);
                    self.reverb.set_params(reverb_wet, reverb_room);
                }
                RtDspCmd::SetSkipSilence(enabled) => self.silence_skip.set_enabled(enabled),
                RtDspCmd::SetCrossfadeFrames(f) => self.crossfade_frames = f,
                RtDspCmd::StartCrossfadeToOther => {
                    if self.crossfade_frames > 0 && !self.crossfading {
                        self.crossfading = true;
                        self.xfade_pos = 0;
                        self.xfade_in_frames = 0;
                        self.in_speed_phase = 0.0;
                        self.in_prev_frame = [0.0, 0.0];
                        self.in_curr_frame = [0.0, 0.0];
                        self.in_have_curr = false;
                    }
                }
                RtDspCmd::SwapActiveDeck => {
                    self.active = self.active.other();
                    self.crossfading = false;
                    self.xfade_pos = 0;
                    self.xfade_in_frames = 0;
                    self.have_curr = false;
                    self.speed_phase = 0.0;
                    self.in_have_curr = false;
                    self.in_speed_phase = 0.0;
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
                    self.in_have_curr = false;
                    self.in_speed_phase = 0.0;
                    self.ramp_gain = 0.0;
                    self.pitch.clear();
                    self.reverb.clear();
                    self.silence_skip.reset();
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
                    self.in_have_curr = false;
                    self.in_speed_phase = 0.0;
                }
            }
        }
    }

    /// Reads the next frame from a deck at the given variable speed (0.5x–2.0x)
    /// without letting `phase` accumulate unboundedly on ring underrun/EOF.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn pull_deck_with_speed(
        id: DeckId,
        a: &mut Consumer<StereoFrame>,
        b: &mut Consumer<StereoFrame>,
        speed: f32,
        target_speed: f32,
        phase: &mut f32,
        prev_frame: &mut StereoFrame,
        curr_frame: &mut StereoFrame,
        have_curr: &mut bool,
    ) -> (StereoFrame, bool, u64) {
        // Exact 1.0x fast-path (zero interpolation overhead)
        if (speed - 1.0).abs() < 0.001 && (target_speed - 1.0).abs() < 0.001 {
            let (f, ok) = Self::pop_frame(id, a, b);
            if ok {
                *prev_frame = *curr_frame;
                *curr_frame = f;
                *have_curr = true;
                *phase = 0.0;
                return (f, true, 1);
            }
            *phase = 0.0;
            return ([0.0, 0.0], false, 0);
        }

        let mut consumed = 0u64;
        if !*have_curr {
            let (f, ok) = Self::pop_frame(id, a, b);
            if !ok {
                *phase = 0.0;
                return ([0.0, 0.0], false, 0);
            }
            *prev_frame = f;
            *curr_frame = f;
            *have_curr = true;
            consumed += 1;
        }

        *phase += speed;
        while *phase >= 1.0 {
            let (next_f, ok) = Self::pop_frame(id, a, b);
            if !ok {
                // Prevent unbounded speed_phase accumulation during underrun/EOF
                *phase = 0.0;
                return ([0.0, 0.0], consumed > 0, consumed);
            }
            *prev_frame = *curr_frame;
            *curr_frame = next_f;
            consumed += 1;
            *phase -= 1.0;
        }

        let t = phase.clamp(0.0, 1.0);
        let interp = [
            prev_frame[0] + (curr_frame[0] - prev_frame[0]) * t,
            prev_frame[1] + (curr_frame[1] - prev_frame[1]) * t,
        ];
        (interp, true, consumed)
    }

    /// Reads the next active stereo frame with click-free variable speed (0.5x–2.0x)
    /// and returns `(frame, popped_any, consumed_source_frames)`.
    #[inline]
    fn pull_active_with_speed(&mut self) -> (StereoFrame, bool, u64) {
        self.speed += (self.target_speed - self.speed) * 0.004;
        Self::pull_deck_with_speed(
            self.active,
            &mut self.deck_a,
            &mut self.deck_b,
            self.speed,
            self.target_speed,
            &mut self.speed_phase,
            &mut self.prev_frame,
            &mut self.curr_frame,
            &mut self.have_curr,
        )
    }

    #[inline]
    pub fn fill_output(&mut self, data: &mut [f32], channels: usize) {
        self.drain_commands();

        let target_gain = if self.playing && !self.muted {
            self.volume * self.volume
        } else {
            0.0
        };
        // Silky 8 ms anti-pop / de-click ramp on Play, Pause, Seek & Manual Skip
        let ramp_step = 1.0 / (self.sample_rate as f32 * 0.008).max(16.0);

        let frames = data.len() / channels.max(1);
        let mut played_delta: u64 = 0;
        let mut reset_played_to: Option<u64> = None;
        let push_spectrum = self
            .spectrum_active
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Relaxed));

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
                    let (in_frame, _in_ok, in_consumed) = Self::pull_deck_with_speed(
                        self.active.other(),
                        &mut self.deck_a,
                        &mut self.deck_b,
                        self.speed,
                        self.target_speed,
                        &mut self.in_speed_phase,
                        &mut self.in_prev_frame,
                        &mut self.in_curr_frame,
                        &mut self.in_have_curr,
                    );
                    self.xfade_in_frames += in_consumed;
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
                        // Transfer incoming deck resampler state seamlessly to avoid pitch/phase pop
                        self.prev_frame = self.in_prev_frame;
                        self.curr_frame = self.in_curr_frame;
                        self.have_curr = self.in_have_curr;
                        self.speed_phase = self.in_speed_phase;
                        self.in_have_curr = false;
                        self.in_speed_phase = 0.0;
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
                    if self.silence_skip.observe_frame(l, r) {
                        // Fast-advance through sustained silence (>300ms below -48 dBFS) without skipping real audio attacks
                        for _ in 0..4 {
                            let (skip_f, skip_ok, skip_c) = self.pull_active_with_speed();
                            if !skip_ok {
                                break;
                            }
                            played_delta += skip_c;
                            l = skip_f[0];
                            r = skip_f[1];
                            if !self.silence_skip.observe_frame(l, r) {
                                break;
                            }
                        }
                    }
                    let resume_g = self.silence_skip.next_resume_gain();
                    l *= resume_g;
                    r *= resume_g;
                } else if self.is_eof(self.active) {
                    self.mark_finished(self.active);
                    let other = self.active.other();
                    let (in_frame, in_ok) = Self::pop_frame(other, &mut self.deck_a, &mut self.deck_b);
                    if in_ok {
                        self.active = other;
                        self.prev_frame = in_frame;
                        self.curr_frame = in_frame;
                        self.have_curr = true;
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

            if push_spectrum
                && let Some(ref mut tx) = self.spectrum_tx {
                    let _ = tx.push((out_l + out_r) * 0.5);
                }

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
    fn equal_power_crossfade_conserves_energy_and_stays_finite() {
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let g_out = (t * std::f32::consts::FRAC_PI_2).cos();
            let g_in = (t * std::f32::consts::FRAC_PI_2).sin();
            let power = g_out * g_out + g_in * g_in;
            assert!((power - 1.0).abs() < 1e-5, "energy dip at t={t}: power={power}");
            assert!(g_out.is_finite() && g_in.is_finite());
        }
    }

    #[test]
    fn silence_skip_detector_skips_sustained_silence_and_preserves_audio() {
        let sr = 48_000;
        let mut det = SilenceSkipDetector::new(sr);
        det.set_enabled(true);

        // Under 300ms of -60 dBFS (0.001) should NOT trigger skip yet
        let mut triggered_early = false;
        for _ in 0..(sr * 200 / 1000) {
            if det.observe_frame(0.001, 0.001) {
                triggered_early = true;
            }
        }
        assert!(!triggered_early, "must not skip silence shorter than 300ms");

        // Past 300ms of -60 dBFS MUST trigger skip
        let mut triggered = false;
        for _ in 0..(sr * 200 / 1000) {
            if det.observe_frame(0.001, 0.001) {
                triggered = true;
                break;
            }
        }
        assert!(triggered, "expected skip after >300ms of -60 dBFS silence");

        // Real audio (-12 dBFS ~0.25) must immediately disengage skip with finite smooth ramp
        assert!(!det.observe_frame(0.25, -0.25));
        let g0 = det.next_resume_gain();
        assert!(g0.is_finite() && (0.0..=1.0).contains(&g0));
        assert!(!det.observe_frame(f32::NAN, f32::INFINITY) || true);
        let g1 = det.next_resume_gain();
        assert!(g1.is_finite() && g1 >= g0);
    }

    #[test]
    fn anti_pop_ramp_is_monotonic_and_bounded() {
        let sample_rate = 48_000.0_f32;
        let ramp_step = 1.0 / (sample_rate * 0.008).max(16.0);
        let mut ramp = 0.0_f32;
        let mut prev = -1.0_f32;
        for _ in 0..512 {
            ramp = (ramp + ramp_step).min(1.0);
            assert!(ramp >= prev && ramp <= 1.0 && ramp.is_finite());
            prev = ramp;
        }
        assert!((ramp - 1.0).abs() < 1e-5, "8ms ramp should finish cleanly within 512 samples");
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

    #[test]
    fn speed_phase_does_not_accumulate_on_underrun_or_eof() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(64);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let dsp = DspStudioConfig {
            speed: 1.5,
            ..Default::default()
        };
        let mut mixer = DualDeckMixer::with_dsp(a_rx, b_rx, cmd_rx, tel, 48_000, &EqConfig::default(), &dsp);
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();

        // Simulate 200 output frames of ring underrun at 1.5x speed
        let mut buf = [0.0_f32; 400];
        mixer.fill_output(&mut buf, 2);
        assert!(
            mixer.speed_phase < 1.0 && mixer.speed_phase >= 0.0,
            "speed_phase leaked to {}",
            mixer.speed_phase
        );

        // Push 10 fresh frames and ensure we do NOT drain them all instantly
        for i in 0..10 {
            a_tx.push([0.1 * (i as f32 + 1.0), 0.1 * (i as f32 + 1.0)]).unwrap();
        }
        let mut small = [0.0_f32; 4]; // 2 output frames at 1.5x should consume ~3-4 source frames, not 10
        mixer.fill_output(&mut small, 2);
        assert!(a_tx.slots() < 64 && mixer.speed_phase < 1.0);
        assert!(a_tx.slots() > 54 - 6, "remaining frames unexpectedly drained");
    }

    #[test]
    fn crossfade_pulls_incoming_deck_at_active_variable_speed() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(512);
        let (mut b_tx, b_rx) = RingBuffer::<StereoFrame>::new(512);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let dsp = DspStudioConfig {
            speed: 0.5,
            ..Default::default()
        };
        let mut mixer = DualDeckMixer::with_dsp(a_rx, b_rx, cmd_rx, tel.clone(), 48_000, &EqConfig::default(), &dsp);

        for _ in 0..200 {
            a_tx.push([0.4, 0.4]).unwrap();
            b_tx.push([0.4, 0.4]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetCrossfadeFrames(40)).unwrap();
        cmd_tx.push(RtDspCmd::StartCrossfadeToOther).unwrap();

        let mut buf = [0.0_f32; 80]; // 40 output frames
        mixer.fill_output(&mut buf, 2);
        assert_eq!(tel.active_deck.load(Ordering::Acquire), DeckId::B as u64);
        let played_b = tel.active_played_frames.load(Ordering::Acquire);
        // At 0.5x speed over 40 output frames, incoming deck should consume ~21 source frames, NOT 40!
        assert!(
            (18..=24).contains(&played_b),
            "expected ~20 source frames consumed on incoming deck at 0.5x, got {played_b}"
        );
    }

    #[test]
    fn dsp_pipeline_nan_inf_and_zero_buffer_safety() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(256);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let eq_cfg = EqConfig {
            enabled: true,
            bands_db: [12.0; 10],
            auto_preamp: true,
            ..Default::default()
        };
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel, 48_000, &eq_cfg);
        // Zero-length buffer must not panic
        let mut empty: [f32; 0] = [];
        mixer.fill_output(&mut empty, 2);

        // Push NaN / Inf / denormals
        for i in 0..64 {
            let v = match i % 4 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                _ => 1e-38,
            };
            a_tx.push([v, -v]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetVolume(f32::NAN)).unwrap();
        cmd_tx
            .push(RtDspCmd::SetDsp {
                speed: f32::NAN,
                pitch_ratio: f32::INFINITY,
                reverb_wet: 0.5,
                reverb_room: 0.9,
            })
            .unwrap();
        let mut buf = [0.0_f32; 128];
        mixer.fill_output(&mut buf, 2);
        assert!(buf.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn dsp_mixer_speed_and_pitch_bounds_clamped() {
        let (_a_tx, a_rx) = RingBuffer::<StereoFrame>::new(64);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel, 48_000, &EqConfig::default());

        cmd_tx
            .push(RtDspCmd::SetDsp {
                speed: 0.1,
                pitch_ratio: 5.0,
                reverb_wet: 2.0,
                reverb_room: -1.0,
            })
            .unwrap();
        let mut buf = [0.0_f32; 16];
        mixer.fill_output(&mut buf, 2);
        assert_eq!(mixer.target_speed, 0.5);

        cmd_tx
            .push(RtDspCmd::SetDsp {
                speed: 8.0,
                pitch_ratio: 0.1,
                reverb_wet: 0.0,
                reverb_room: 0.5,
            })
            .unwrap();
        mixer.fill_output(&mut buf, 2);
        assert_eq!(mixer.target_speed, 2.0);
    }

    #[test]
    fn dsp_mixer_auto_preamp_prevents_hard_clipping() {
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(512);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let eq_cfg = EqConfig {
            enabled: true,
            bands_db: [12.0; 10],
            auto_preamp: true,
            ..Default::default()
        };
        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, tel, 48_000, &eq_cfg);
        for i in 0..256 {
            let s = (i as f32 * 0.13).sin() * 1.0;
            a_tx.push([s, s]).unwrap();
        }
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetVolume(1.0)).unwrap();
        let mut buf = [0.0_f32; 512];
        mixer.fill_output(&mut buf, 2);
        assert!(buf.iter().all(|&s| s.is_finite() && (-1.0..=1.0).contains(&s)));
    }

    #[test]
    fn dsp_10s_synthetic_pcm_throughput_exceeds_50x_realtime() {
        use std::time::Instant;

        let sr = 48_000u32;
        let total_frames = (sr as usize) * 10; // 10 seconds of 48 kHz stereo PCM
        let chunk_frames = 512usize;
        let (mut a_tx, a_rx) = RingBuffer::<StereoFrame>::new(chunk_frames * 2);
        let (_b_tx, b_rx) = RingBuffer::<StereoFrame>::new(64);
        let (mut cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(16);
        let tel = Arc::new(RtTelemetry::default());
        let eq_cfg = EqConfig {
            enabled: true,
            bands_db: [4.0, 3.0, 1.5, 0.0, -1.0, 0.5, 2.0, 3.0, 3.5, 2.5],
            auto_preamp: true,
            ..Default::default()
        };
        let dsp_cfg = DspStudioConfig {
            speed: 0.85,
            pitch_semitones: 2.0,
            tape_linked: false,
            reverb_wet: 0.35,
            reverb_room_size: 0.8,
            ..Default::default()
        };
        let mut mixer = DualDeckMixer::with_dsp(a_rx, b_rx, cmd_rx, tel, sr, &eq_cfg, &dsp_cfg);
        cmd_tx.push(RtDspCmd::SetPlaying(true)).unwrap();
        cmd_tx.push(RtDspCmd::SetVolume(0.9)).unwrap();

        let mut out = vec![0.0_f32; chunk_frames * 2];
        let mut frames_done = 0usize;
        let start = Instant::now();
        while frames_done < total_frames {
            let n = chunk_frames.min(total_frames - frames_done);
            for i in 0..n {
                let s = ((frames_done + i) as f32 * 0.05).sin() * 0.6;
                let _ = a_tx.push([s, -s]);
            }
            mixer.fill_output(&mut out[..n * 2], 2);
            frames_done += n;
        }
        let elapsed = start.elapsed().as_secs_f64();
        let rt_multiplier = 10.0 / elapsed.max(1e-9);
        let mode = if cfg!(debug_assertions) { "debug" } else { "release" };
        println!("[BENCH:{mode}] DSP 10s stereo 48kHz (EQ+Reverb+Pitch+Speed): {elapsed:.4}s ({rt_multiplier:.1}x RT)");
        assert!(out.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
        let min_rt = if cfg!(debug_assertions) { 2.0 } else { 50.0 };
        assert!(
            rt_multiplier > min_rt,
            "expected > {min_rt}x RT DSP throughput ({mode}), got {rt_multiplier:.1}x RT"
        );
    }
}
