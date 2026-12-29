use std::f32::consts::PI;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use rtrb::{Consumer, Producer, RingBuffer};

pub const FFT_SIZE: usize = 1024;
pub const SPECTRUM_BANDS: usize = 32;

/// Shared lock-free tap between the `cpal` audio callback and the UI FFT analyzer.
/// When `active` is `false` (default, or when UI is minimized/closed), the audio callback
/// skips all pushes so CPU overhead is literally a single relaxed atomic load.
pub struct SpectrumTap {
    pub active: Arc<AtomicBool>,
    pub sample_rate: u32,
    pub consumer: Mutex<Consumer<f32>>,
}

impl SpectrumTap {
    pub fn new_pair(sample_rate: u32) -> (Arc<Self>, Arc<AtomicBool>, Producer<f32>) {
        // Holds ~4 FFT frames of mono samples
        let (tx, rx) = RingBuffer::<f32>::new(FFT_SIZE * 4);
        let active = Arc::new(AtomicBool::new(false));
        let tap = Arc::new(Self {
            active: active.clone(),
            sample_rate,
            consumer: Mutex::new(rx),
        });
        (tap, active, tx)
    }

    pub fn set_active(&self, enabled: bool) {
        self.active.store(enabled, Ordering::Release);
        if !enabled
            && let Ok(mut c) = self.consumer.lock() {
                while c.pop().is_ok() {}
            }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

/// Pure-Rust, zero-dependency 32-band logarithmic FFT spectrum analyzer.
/// Uses a Hann window, in-place radix-2 Cooley-Tukey FFT, and asymmetric attack/decay smoothing.
pub struct SpectrumAnalyzer {
    sample_rate: f32,
    window: [f32; FFT_SIZE],
    re: [f32; FFT_SIZE],
    im: [f32; FFT_SIZE],
    ring: [f32; FFT_SIZE],
    ring_pos: usize,
    smoothed: [f32; SPECTRUM_BANDS],
    band_bins: [(usize, usize); SPECTRUM_BANDS],
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: u32) -> Self {
        let sr = (sample_rate.max(8_000)) as f32;
        let mut window = [0.0_f32; FFT_SIZE];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE as f32 - 1.0)).cos());
        }

        let band_bins = compute_log_bands(sr, FFT_SIZE, 40.0, (sr * 0.44).min(18_000.0));
        Self {
            sample_rate: sr,
            window,
            re: [0.0; FFT_SIZE],
            im: [0.0; FFT_SIZE],
            ring: [0.0; FFT_SIZE],
            ring_pos: 0,
            smoothed: [0.0; SPECTRUM_BANDS],
            band_bins,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Push mono PCM samples into the sliding analysis window.
    pub fn push_samples(&mut self, samples: &[f32]) {
        for &s in samples {
            self.ring[self.ring_pos] = if s.is_finite() { s } else { 0.0 };
            self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
        }
    }

    /// Drain available samples from a `SpectrumTap` and compute the latest 32-band frame.
    /// Returns `None` if no new samples arrived.
    pub fn analyze_tap(&mut self, tap: &SpectrumTap) -> Option<[u8; SPECTRUM_BANDS]> {
        if !tap.is_active() {
            return None;
        }
        let mut count = 0usize;
        if let Ok(mut cons) = tap.consumer.lock() {
            while let Ok(s) = cons.pop() {
                self.ring[self.ring_pos] = if s.is_finite() { s } else { 0.0 };
                self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
                count += 1;
                if count >= FFT_SIZE * 2 {
                    break;
                }
            }
        }
        if count == 0 {
            // Smooth decay when paused/starved
            return Some(self.decay_only());
        }
        Some(self.compute_bands())
    }

    /// Compute one smoothed 32-band logarithmic spectrum frame (`0..=255`).
    pub fn compute_bands(&mut self) -> [u8; SPECTRUM_BANDS] {
        // Copy circular buffer in chronological order with Hann window
        for i in 0..FFT_SIZE {
            let idx = (self.ring_pos + i) % FFT_SIZE;
            self.re[i] = self.ring[idx] * self.window[i];
            self.im[i] = 0.0;
        }

        fft_radix2_in_place(&mut self.re, &mut self.im);

        let inv_n = 2.0 / (FFT_SIZE as f32 * 0.5); // compensate Hann coherent gain (~0.5)
        let mut out = [0u8; SPECTRUM_BANDS];

        for (b, &(lo, hi)) in self.band_bins.iter().enumerate() {
            let mut sum_sq = 0.0_f32;
            let count = (hi - lo).max(1);
            for k in lo..hi {
                let re = self.re[k];
                let im = self.im[k];
                sum_sq += re * re + im * im;
            }
            let rms_mag = (sum_sq / count as f32).sqrt() * inv_n;
            let safe_mag = if rms_mag.is_finite() { rms_mag.max(1e-6) } else { 1e-6 };
            // Convert magnitude to perceptually pleasing dB range [-62 dB .. -4 dB]
            let db = 20.0 * safe_mag.log10();
            let tilt = (b as f32 / (SPECTRUM_BANDS as f32 - 1.0)) * 8.0; // slight high-end lift
            let raw_norm = (db + 62.0 + tilt) / 58.0;
            let norm = if raw_norm.is_finite() {
                raw_norm.clamp(0.0, 1.0)
            } else {
                0.0
            };

            let prev = self.smoothed[b];
            let next = if norm > prev {
                prev + (norm - prev) * 0.65 // fast attack
            } else {
                prev + (norm - prev) * 0.18 // smooth decay
            };
            self.smoothed[b] = next;
            out[b] = (next * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    fn decay_only(&mut self) -> [u8; SPECTRUM_BANDS] {
        let mut out = [0u8; SPECTRUM_BANDS];
        for (b, val) in self.smoothed.iter_mut().enumerate() {
            *val *= 0.82;
            if *val < 0.004 {
                *val = 0.0;
            }
            out[b] = (*val * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        out
    }
}

fn compute_log_bands(
    sample_rate: f32,
    fft_size: usize,
    min_hz: f32,
    max_hz: f32,
) -> [(usize, usize); SPECTRUM_BANDS] {
    let mut bands = [(1usize, 2usize); SPECTRUM_BANDS];
    let nyquist_bin = fft_size / 2;
    let bin_hz = sample_rate / fft_size as f32;
    let log_min = min_hz.ln();
    let log_max = max_hz.max(min_hz + 1.0).ln();

    for (i, band) in bands.iter_mut().enumerate() {
        let f0 = (log_min + (log_max - log_min) * (i as f32 / SPECTRUM_BANDS as f32)).exp();
        let f1 = (log_min + (log_max - log_min) * ((i + 1) as f32 / SPECTRUM_BANDS as f32)).exp();
        let lo = ((f0 / bin_hz).floor() as usize).clamp(1, nyquist_bin - 1);
        let hi = ((f1 / bin_hz).ceil() as usize).clamp(lo + 1, nyquist_bin);
        *band = (lo, hi);
    }
    bands
}

/// Standard iterative in-place radix-2 Cooley-Tukey FFT.
fn fft_radix2_in_place(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let n = FFT_SIZE;
    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle = -2.0 * PI / len as f32;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let t_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let t_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + t_re;
                im[i + k] = u_im + t_im;
                re[i + k + half] = u_re - t_re;
                im[i + k + half] = u_im - t_im;
                let next_w_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_w_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_produces_zero_spectrum() {
        let mut analyzer = SpectrumAnalyzer::new(48_000);
        analyzer.push_samples(&[0.0; FFT_SIZE]);
        let bands = analyzer.compute_bands();
        assert!(bands.iter().all(|&b| b == 0));
    }

    #[test]
    fn sine_wave_peaks_in_higher_band_than_bass() {
        let sr = 48_000;
        let mut bass_analyzer = SpectrumAnalyzer::new(sr);
        let mut treble_analyzer = SpectrumAnalyzer::new(sr);

        let mut bass = [0.0_f32; FFT_SIZE];
        let mut treble = [0.0_f32; FFT_SIZE];
        for i in 0..FFT_SIZE {
            let t = i as f32 / sr as f32;
            bass[i] = (2.0 * PI * 100.0 * t).sin() * 0.8;
            treble[i] = (2.0 * PI * 4_000.0 * t).sin() * 0.8;
        }
        bass_analyzer.push_samples(&bass);
        treble_analyzer.push_samples(&treble);
        let b_out = bass_analyzer.compute_bands();
        let t_out = treble_analyzer.compute_bands();

        let b_peak = b_out.iter().enumerate().max_by_key(|&(_, v)| v).unwrap().0;
        let t_peak = t_out.iter().enumerate().max_by_key(|&(_, v)| v).unwrap().0;
        assert!(b_peak < t_peak, "expected bass peak ({b_peak}) < treble peak ({t_peak})");
        assert!(b_out[b_peak] > 100 && t_out[t_peak] > 100);
    }

    #[test]
    fn inactive_tap_returns_none_and_does_not_buffer() {
        let (tap, _active, mut tx) = SpectrumTap::new_pair(48_000);
        let mut analyzer = SpectrumAnalyzer::new(48_000);
        assert!(!tap.is_active());
        tx.push(0.5).unwrap();
        assert!(analyzer.analyze_tap(&tap).is_none());
        tap.set_active(true);
        assert!(tap.is_active());
        assert!(analyzer.analyze_tap(&tap).is_some());
        tap.set_active(false);
        assert!(analyzer.analyze_tap(&tap).is_none());
    }

    #[test]
    fn spectrum_nan_and_inf_samples_stay_within_u8_bounds() {
        let mut analyzer = SpectrumAnalyzer::new(48_000);
        let samples: Vec<f32> = (0..FFT_SIZE)
            .map(|i| match i % 4 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                _ => 0.0,
            })
            .collect();
        analyzer.push_samples(&samples);
        let bands = analyzer.compute_bands();
        assert_eq!(bands.len(), SPECTRUM_BANDS);
        assert!(bands.iter().all(|&b| b == 0));
    }

    #[test]
    fn spectrum_extreme_amplitude_stays_bounded_0_to_255() {
        let mut analyzer = SpectrumAnalyzer::new(48_000);
        let samples: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (2.0 * PI * 440.0 * i as f32 / 48_000.0).sin() * 1_000.0)
            .collect();
        analyzer.push_samples(&samples);
        let mut bands = [0u8; SPECTRUM_BANDS];
        // Run a few frames so attack smoothing converges
        for _ in 0..5 {
            bands = analyzer.compute_bands();
        }
        assert_eq!(bands.len(), SPECTRUM_BANDS);
        assert!(bands.iter().any(|&b| b > 200));
    }
}
