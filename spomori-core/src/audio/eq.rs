use biquad::{Biquad, Coefficients, DirectForm2Transposed, ToHertz, Type, Q_BUTTERWORTH_F32};

use crate::domain::{db_to_linear, EqConfig, EQ_FREQUENCIES_HZ};

pub type BandCoeffs = [Coefficients<f32>; 10];

/// Flushes NaN, Inf, and subnormal/denormal samples to 0.0.
#[inline]
pub fn sanitize_sample(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// Computes Nyquist-safe 10-band peaking EQ coefficients on the control thread.
pub fn compute_band_coeffs(sample_rate_hz: f32, bands_db: &[f32; 10]) -> BandCoeffs {
    let sr = if sample_rate_hz.is_finite() && sample_rate_hz > 0.0 {
        sample_rate_hz
    } else {
        48_000.0
    };
    let max_f = (sr * 0.45).max(100.0);
    let identity = Coefficients::<f32> {
        a1: 0.0,
        a2: 0.0,
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
    };
    std::array::from_fn(|i| {
        let freq = EQ_FREQUENCIES_HZ[i];
        let f0 = freq.min(max_f);
        let raw_gain = bands_db[i];
        let gain_db = if raw_gain.is_finite() {
            raw_gain.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        Coefficients::<f32>::from_params(
            Type::PeakingEQ(gain_db),
            sr.hz(),
            f0.hz(),
            Q_BUTTERWORTH_F32,
        )
        .unwrap_or(identity)
    })
}

/// Zero-alloc stereo 10-band graphic EQ cascade safe for the real-time cpal callback.
pub struct StereoGraphicEq {
    enabled: bool,
    preamp_linear: f32,
    left: [DirectForm2Transposed<f32>; 10],
    right: [DirectForm2Transposed<f32>; 10],
}

impl StereoGraphicEq {
    pub fn new(sample_rate_hz: f32, cfg: &EqConfig) -> Self {
        let coeffs = compute_band_coeffs(sample_rate_hz, &cfg.bands_db);
        let left = std::array::from_fn(|i| DirectForm2Transposed::<f32>::new(coeffs[i]));
        let right = std::array::from_fn(|i| DirectForm2Transposed::<f32>::new(coeffs[i]));
        let preamp = db_to_linear(cfg.effective_preamp_db());
        Self {
            enabled: cfg.enabled,
            preamp_linear: if preamp.is_finite() { preamp } else { 1.0 },
            left,
            right,
        }
    }

    #[inline]
    pub fn apply_update(&mut self, enabled: bool, preamp_linear: f32, coeffs: &BandCoeffs) {
        self.enabled = enabled;
        self.preamp_linear = if preamp_linear.is_finite() {
            preamp_linear
        } else {
            1.0
        };
        // Update in-place so filter delay lines never reset (zero zipper/clicks)
        for i in 0..10 {
            self.left[i].update_coefficients(coeffs[i]);
            self.right[i].update_coefficients(coeffs[i]);
        }
    }

    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        let sl = sanitize_sample(l);
        let sr = sanitize_sample(r);
        if !self.enabled {
            return (sl, sr);
        }
        let mut xl = sl * self.preamp_linear;
        let mut xr = sr * self.preamp_linear;
        for i in 0..10 {
            xl = self.left[i].run(xl);
            xr = self.right[i].run(xr);
        }
        (sanitize_sample(xl), sanitize_sample(xr))
    }
}

/// Transparent soft-knee tanh true-peak limiter with -0.8 dBTP ceiling (0.912).
/// Keeps bass punchy without harsh clipping; flushes NaN/Inf/denormals to 0.0.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const THRESH: f32 = 0.80;
    const CEILING: f32 = 0.912; // -0.8 dBTP
    let abs = x.abs();
    if abs <= THRESH {
        if abs < 1e-20 { 0.0 } else { x }
    } else {
        let span = CEILING - THRESH;
        let excess = abs - THRESH;
        (x.signum() * (THRESH + span * (excess / span).tanh())).clamp(-CEILING, CEILING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::EqPreset;

    #[test]
    fn eq_stays_finite_on_low_sample_rate() {
        // Bluetooth HFP 16kHz / 32kHz must not panic on 16kHz band
        let cfg = EqConfig {
            enabled: true,
            preset: EqPreset::BassBoost,
            bands_db: EqPreset::BassBoost.gains_db(),
            auto_preamp: true,
            manual_preamp_db: 0.0,
        };
        let mut eq = StereoGraphicEq::new(16_000.0, &cfg);
        for n in 0..512 {
            let s = (n as f32 * 0.1).sin() * 0.8;
            let (l, r) = eq.process_frame(s, -s);
            assert!(l.is_finite() && r.is_finite());
        }
    }

    #[test]
    fn auto_preamp_prevents_clipping() {
        let cfg = EqConfig {
            enabled: true,
            preset: EqPreset::BassBoost,
            bands_db: [12.0; 10],
            auto_preamp: true,
            manual_preamp_db: 0.0,
        };
        assert_eq!(cfg.effective_preamp_db(), -12.0);
        let lim = soft_limit(2.5);
        assert!(lim <= 0.913 && lim > 0.90);
    }

    #[test]
    fn eq_extreme_minus_12_to_plus_12_db_stability() {
        let configs = [
            [-12.0; 10],
            [12.0; 10],
            [-12.0, 12.0, -12.0, 12.0, -12.0, 12.0, -12.0, 12.0, -12.0, 12.0],
        ];
        for sr in [16_000.0, 44_100.0, 48_000.0, 96_000.0] {
            for bands in &configs {
                let cfg = EqConfig {
                    enabled: true,
                    preset: EqPreset::Custom,
                    bands_db: *bands,
                    auto_preamp: true,
                    manual_preamp_db: 0.0,
                };
                let mut eq = StereoGraphicEq::new(sr, &cfg);
                for n in 0..1024 {
                    let s = (n as f32 * 0.17).sin() * 0.9;
                    let (l, r) = eq.process_frame(s, -s);
                    assert!(l.is_finite() && r.is_finite(), "non-finite EQ output at sr={sr}");
                }
            }
        }
    }

    #[test]
    fn eq_handles_nan_inf_and_denormals_safely() {
        let cfg = EqConfig {
            enabled: true,
            preset: EqPreset::BassBoost,
            bands_db: EqPreset::BassBoost.gains_db(),
            auto_preamp: true,
            manual_preamp_db: 0.0,
        };
        let mut eq = StereoGraphicEq::new(48_000.0, &cfg);
        let nasty = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e-38,
            -1e-38,
            0.0,
            1.0,
            -1.0,
        ];
        for &s in &nasty {
            let (l, r) = eq.process_frame(s, -s);
            assert!(l.is_finite() && r.is_finite());
        }
    }

    #[test]
    fn soft_limit_clamps_and_flushes_non_finite() {
        assert_eq!(soft_limit(f32::NAN), 0.0);
        assert_eq!(soft_limit(f32::INFINITY), 0.0);
        assert_eq!(soft_limit(f32::NEG_INFINITY), 0.0);
        assert_eq!(soft_limit(1e-30), 0.0);
        assert_eq!(soft_limit(0.0), 0.0);
        assert!(soft_limit(100.0) <= 0.913 && soft_limit(100.0) > 0.90);
        assert!(soft_limit(-100.0) >= -0.913 && soft_limit(-100.0) < -0.90);
    }

    #[test]
    fn compute_band_coeffs_handles_nan_sample_rate_and_gains() {
        let bands = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 20.0, -20.0, 0.0, 3.0, -3.0, 6.0, -6.0];
        let coeffs = compute_band_coeffs(f32::NAN, &bands);
        for c in &coeffs {
            assert!(c.a1.is_finite() && c.a2.is_finite() && c.b0.is_finite() && c.b1.is_finite() && c.b2.is_finite());
        }
        let cfg = EqConfig {
            enabled: true,
            preset: EqPreset::Custom,
            bands_db: bands,
            auto_preamp: true,
            manual_preamp_db: 0.0,
        };
        let mut eq = StereoGraphicEq::new(0.0, &cfg);
        eq.apply_update(true, f32::NAN, &coeffs);
        let (l, r) = eq.process_frame(0.5, -0.5);
        assert!(l.is_finite() && r.is_finite());
    }
}
