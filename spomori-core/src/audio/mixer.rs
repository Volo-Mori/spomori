use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use rtrb::Consumer;

use super::eq::{soft_limit, BandCoeffs, StereoGraphicEq};
use crate::domain::EqConfig;

/// Real-time DSP commands sent from control thread to the `cpal` audio callback via lock-free SPSC ring.
#[derive(Clone, Copy)]
pub enum RtDspCmd {
    SetPlaying(bool),
    SetVolume(f32),
    SetMute(bool),
    SetEq {
        enabled: bool,
        preamp_linear: f32,
        coeffs: BandCoeffs,
    },
    SetCrossfadeFrames(u64),
    StartCrossfadeToOther,
    SwapActiveDeck,
    FlushActiveDeck,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeckId {
    A = 0,
    B = 1,
}

impl DeckId {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

pub struct RtTelemetry {
    pub active_played_frames: AtomicU64,
    pub active_deck: AtomicU64,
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
            deck_a_eof: AtomicBool::new(false),
            deck_b_eof: AtomicBool::new(false),
            deck_a_finished: AtomicBool::new(false),
            deck_b_finished: AtomicBool::new(false),
        }
    }
}

/// Lock-free dual-deck stereo mixer running inside the `cpal` output callback.
/// Zero heap allocations, zero locks, zero syscalls.
pub struct DualDeckMixer {
    deck_a: Consumer<f32>,
    deck_b: Consumer<f32>,
    cmd_rx: Consumer<RtDspCmd>,
    telemetry: Arc<RtTelemetry>,
    eq: StereoGraphicEq,
    active: DeckId,
    playing: bool,
    volume: f32,
    muted: bool,
    ramp_gain: f32,
    crossfade_frames: u64,
    crossfading: bool,
    xfade_pos: u64,
    sample_rate: u32,
}

impl DualDeckMixer {
    pub fn new(
        deck_a: Consumer<f32>,
        deck_b: Consumer<f32>,
        cmd_rx: Consumer<RtDspCmd>,
        telemetry: Arc<RtTelemetry>,
        sample_rate: u32,
        initial_eq: &EqConfig,
    ) -> Self {
        Self {
            deck_a,
            deck_b,
            cmd_rx,
            telemetry,
            eq: StereoGraphicEq::new(sample_rate as f32, initial_eq),
            active: DeckId::A,
            playing: false,
            volume: 0.85,
            muted: false,
            ramp_gain: 0.0,
            crossfade_frames: 0,
            crossfading: false,
            xfade_pos: 0,
            sample_rate,
        }
    }

    #[inline]
    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                RtDspCmd::SetPlaying(p) => self.playing = p,
                RtDspCmd::SetVolume(v) => self.volume = v.clamp(0.0, 1.0),
                RtDspCmd::SetMute(m) => self.muted = m,
                RtDspCmd::SetEq {
                    enabled,
                    preamp_linear,
                    coeffs,
                } => self.eq.apply_update(enabled, preamp_linear, &coeffs),
                RtDspCmd::SetCrossfadeFrames(f) => self.crossfade_frames = f,
                RtDspCmd::StartCrossfadeToOther => {
                    if self.crossfade_frames > 0 && !self.crossfading {
                        self.crossfading = true;
                        self.xfade_pos = 0;
                    }
                }
                RtDspCmd::SwapActiveDeck => {
                    self.active = self.active.other();
                    self.crossfading = false;
                    self.xfade_pos = 0;
                    self.telemetry
                        .active_deck
                        .store(self.active as u64, Ordering::Relaxed);
                }
                RtDspCmd::FlushActiveDeck => {
                    let cons = match self.active {
                        DeckId::A => &mut self.deck_a,
                        DeckId::B => &mut self.deck_b,
                    };
                    while cons.pop().is_ok() {}
                    self.ramp_gain = 0.0;
                }
            }
        }
    }

    #[inline]
    pub fn fill_output(&mut self, data: &mut [f32], channels: usize) {
        self.drain_commands();

        let target_gain = if self.playing && !self.muted {
            // Perceptual volume curve (quadratic feels natural like Spotify)
            self.volume * self.volume
        } else {
            0.0
        };
        // 3 ms raised-cosine-like slew to prevent audible clicks on pause/seek/mute
        let ramp_step = 1.0 / (self.sample_rate as f32 * 0.003).max(16.0);

        let frames = data.len() / channels.max(1);
        for f in 0..frames {
            if (target_gain - self.ramp_gain).abs() <= ramp_step {
                self.ramp_gain = target_gain;
            } else if target_gain > self.ramp_gain {
                self.ramp_gain += ramp_step;
            } else {
                self.ramp_gain -= ramp_step;
            }

            let (mut l, mut r) = (0.0_f32, 0.0_f32);
            if self.playing || self.ramp_gain > 0.0001 {
                let (act_l, act_r, act_ok) = Self::pop_frame(self.active, &mut self.deck_a, &mut self.deck_b);
                if act_ok {
                    self.telemetry
                        .active_played_frames
                        .fetch_add(1, Ordering::Relaxed);
                }

                if self.crossfading && self.crossfade_frames > 0 {
                    let (in_l, in_r, _in_ok) =
                        Self::pop_frame(self.active.other(), &mut self.deck_a, &mut self.deck_b);
                    let t = (self.xfade_pos as f32 / self.crossfade_frames as f32).clamp(0.0, 1.0);
                    let g_out = (t * std::f32::consts::FRAC_PI_2).cos();
                    let g_in = (t * std::f32::consts::FRAC_PI_2).sin();
                    l = act_l * g_out + in_l * g_in;
                    r = act_r * g_out + in_r * g_in;
                    self.xfade_pos += 1;
                    if self.xfade_pos >= self.crossfade_frames {
                        self.mark_finished(self.active);
                        self.active = self.active.other();
                        self.crossfading = false;
                        self.xfade_pos = 0;
                        self.telemetry
                            .active_deck
                            .store(self.active as u64, Ordering::Relaxed);
                    }
                } else if act_ok {
                    l = act_l;
                    r = act_r;
                } else if self.is_eof(self.active) {
                    // Sample-accurate gapless handoff within the exact same callback buffer
                    self.mark_finished(self.active);
                    let other = self.active.other();
                    let (in_l, in_r, in_ok) = Self::pop_frame(other, &mut self.deck_a, &mut self.deck_b);
                    if in_ok {
                        self.active = other;
                        self.telemetry
                            .active_deck
                            .store(self.active as u64, Ordering::Relaxed);
                        self.telemetry
                            .active_played_frames
                            .store(1, Ordering::Relaxed);
                        l = in_l;
                        r = in_r;
                    }
                }
            }

            let (eq_l, eq_r) = self.eq.process_frame(l, r);
            let out_l = soft_limit(eq_l * self.ramp_gain);
            let out_r = soft_limit(eq_r * self.ramp_gain);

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
    }

    #[inline]
    fn pop_frame(
        id: DeckId,
        a: &mut Consumer<f32>,
        b: &mut Consumer<f32>,
    ) -> (f32, f32, bool) {
        let cons = match id {
            DeckId::A => a,
            DeckId::B => b,
        };
        if let (Ok(l), Ok(r)) = (cons.pop(), cons.pop()) {
            (l, r, true)
        } else {
            (0.0, 0.0, false)
        }
    }

    #[inline]
    fn is_eof(&self, id: DeckId) -> bool {
        match id {
            DeckId::A => self.telemetry.deck_a_eof.load(Ordering::Relaxed),
            DeckId::B => self.telemetry.deck_b_eof.load(Ordering::Relaxed),
        }
    }

    #[inline]
    fn mark_finished(&self, id: DeckId) {
        match id {
            DeckId::A => self.telemetry.deck_a_finished.store(true, Ordering::Relaxed),
            DeckId::B => self.telemetry.deck_b_finished.store(true, Ordering::Relaxed),
        }
    }
}
