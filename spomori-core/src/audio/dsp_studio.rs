//! Zero-alloc pure-Rust real-time DSP Studio effects:
//! 1. Dual-tap Hann-windowed granular pitch shifter (-12..+12 semitones independent of speed).
//! 2. Stereo Schroeder/Freeverb reverb (4 parallel damped comb filters + 2 series all-pass per channel).
//! All buffers are pre-allocated once on construction — zero heap allocations on the audio callback.

const COMB_TUNINGS: [usize; 4] = [1116, 1277, 1422, 1617];
const ALLPASS_TUNINGS: [usize; 2] = [556, 341];
const STEREO_SPREAD: usize = 23;
const PITCH_BUF_LEN: usize = 4096;
const PITCH_WINDOW: f32 = 2048.0;

struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    filter_store: f32,
}

impl CombFilter {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(16)],
            idx: 0,
            filter_store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.idx];
        self.filter_store = out * (1.0 - damp) + self.filter_store * damp;
        self.buf[self.idx] = input + self.filter_store * feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.filter_store = 0.0;
    }
}

struct AllPassFilter {
    buf: Vec<f32>,
    idx: usize,
}

impl AllPassFilter {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(8)],
            idx: 0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let out = -input + buf_out;
        self.buf[self.idx] = input + buf_out * 0.5;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Lightweight Freeverb-inspired stereo reverb with click-free parameter smoothing.
pub struct StereoReverb {
    combs_l: [CombFilter; 4],
    combs_r: [CombFilter; 4],
    allpass_l: [AllPassFilter; 2],
    allpass_r: [AllPassFilter; 2],
    target_wet: f32,
    current_wet: f32,
    target_room: f32,
    current_room: f32,
}

impl StereoReverb {
    pub fn new(sample_rate: u32) -> Self {
        let scale = (sample_rate as f32 / 44_100.0).max(0.5);
        let combs_l = std::array::from_fn(|i| CombFilter::new((COMB_TUNINGS[i] as f32 * scale) as usize));
        let combs_r = std::array::from_fn(|i| {
            CombFilter::new(((COMB_TUNINGS[i] + STEREO_SPREAD) as f32 * scale) as usize)
        });
        let allpass_l =
            std::array::from_fn(|i| AllPassFilter::new((ALLPASS_TUNINGS[i] as f32 * scale) as usize));
        let allpass_r = std::array::from_fn(|i| {
            AllPassFilter::new(((ALLPASS_TUNINGS[i] + STEREO_SPREAD) as f32 * scale) as usize)
        });
        Self {
            combs_l,
            combs_r,
            allpass_l,
            allpass_r,
            target_wet: 0.0,
            current_wet: 0.0,
            target_room: 0.65,
            current_room: 0.65,
        }
    }

    #[inline]
    pub fn set_params(&mut self, wet: f32, room_size: f32) {
        self.target_wet = wet.clamp(0.0, 1.0);
        self.target_room = room_size.clamp(0.0, 1.0);
    }

    pub fn clear(&mut self) {
        for c in &mut self.combs_l {
            c.clear();
        }
        for c in &mut self.combs_r {
            c.clear();
        }
        for a in &mut self.allpass_l {
            a.clear();
        }
        for a in &mut self.allpass_r {
            a.clear();
        }
    }

    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        // One-pole smooth (~20 ms) eliminates zipper clicks on slider drags
        self.current_wet += (self.target_wet - self.current_wet) * 0.002;
        self.current_room += (self.target_room - self.current_room) * 0.002;

        if self.current_wet < 0.0005 && self.target_wet < 0.0005 {
            return (l, r);
        }

        let feedback = 0.68 + self.current_room * 0.28; // safe stability <= 0.96
        let damp = 0.35;
        let mono_in = (l + r) * 0.025;

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;
        for i in 0..4 {
            out_l += self.combs_l[i].process(mono_in, feedback, damp);
            out_r += self.combs_r[i].process(mono_in, feedback, damp);
        }
        for i in 0..2 {
            out_l = self.allpass_l[i].process(out_l);
            out_r = self.allpass_r[i].process(out_r);
        }

        let wet = self.current_wet;
        let dry = 1.0 - wet * 0.45;
        (l * dry + out_l * wet * 1.4, r * dry + out_r * wet * 1.4)
    }
}

/// Zero-alloc dual-tap Hann-windowed granular pitch shifter (-12..+12 semitones).
/// Bypassed cleanly when pitch_ratio is ~1.0 (zero CPU overhead in normal playback).
pub struct StereoPitchShifter {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_idx: usize,
    phase: f32,
    target_ratio: f32,
    current_ratio: f32,
}

impl Default for StereoPitchShifter {
    fn default() -> Self {
        Self::new()
    }
}

impl StereoPitchShifter {
    pub fn new() -> Self {
        Self {
            buf_l: vec![0.0; PITCH_BUF_LEN],
            buf_r: vec![0.0; PITCH_BUF_LEN],
            write_idx: 0,
            phase: 0.0,
            target_ratio: 1.0,
            current_ratio: 1.0,
        }
    }

    #[inline]
    pub fn set_ratio(&mut self, ratio: f32) {
        self.target_ratio = ratio.clamp(0.5, 2.0);
    }

    pub fn clear(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.phase = 0.0;
    }

    #[inline]
    fn read_linear(buf: &[f32], pos: f32) -> f32 {
        let len = buf.len() as f32;
        let mut p = pos % len;
        if p < 0.0 {
            p += len;
        }
        let i0 = p as usize;
        let i1 = (i0 + 1) % buf.len();
        let frac = p - i0 as f32;
        buf[i0] + (buf[i1] - buf[i0]) * frac
    }

    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.current_ratio += (self.target_ratio - self.current_ratio) * 0.002;
        self.buf_l[self.write_idx] = l;
        self.buf_r[self.write_idx] = r;

        if (self.current_ratio - 1.0).abs() < 0.003 && (self.target_ratio - 1.0).abs() < 0.003 {
            self.write_idx = (self.write_idx + 1) % PITCH_BUF_LEN;
            return (l, r);
        }

        // Advance phase proportional to (1.0 - ratio) / window
        let rate = (1.0 - self.current_ratio) / PITCH_WINDOW;
        self.phase = (self.phase + rate).rem_euclid(1.0);
        let p2 = (self.phase + 0.5).rem_euclid(1.0);

        let d1 = self.phase * PITCH_WINDOW;
        let d2 = p2 * PITCH_WINDOW;
        let w1 = 0.5 * (1.0 - (self.phase * std::f32::consts::TAU).cos());
        let w2 = 0.5 * (1.0 - (p2 * std::f32::consts::TAU).cos());

        let wf = self.write_idx as f32;
        let ol = Self::read_linear(&self.buf_l, wf - d1) * w1
            + Self::read_linear(&self.buf_l, wf - d2) * w2;
        let or = Self::read_linear(&self.buf_r, wf - d1) * w1
            + Self::read_linear(&self.buf_r, wf - d2) * w2;

        self.write_idx = (self.write_idx + 1) % PITCH_BUF_LEN;
        (ol, or)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverb_stays_finite_and_colors_tail() {
        let mut rev = StereoReverb::new(48_000);
        rev.set_params(0.5, 0.85);
        // Feed a single impulse then check tail stays finite and non-zero
        let _ = rev.process_frame(1.0, 1.0);
        let mut max_tail = 0.0_f32;
        for _ in 0..8000 {
            let (l, r) = rev.process_frame(0.0, 0.0);
            assert!(l.is_finite() && r.is_finite());
            max_tail = max_tail.max(l.abs()).max(r.abs());
        }
        assert!(max_tail > 1e-4, "expected non-zero reverb tail, got {max_tail}");
    }

    #[test]
    fn pitch_shifter_stays_finite_at_extremes() {
        let mut ps = StereoPitchShifter::new();
        ps.set_ratio(2.0); // +12 semitones
        for i in 0..4096 {
            let s = (i as f32 * 0.05).sin() * 0.7;
            let (l, r) = ps.process_frame(s, -s);
            assert!(l.is_finite() && r.is_finite());
        }
    }
}
