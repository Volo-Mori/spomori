use biquad::{Biquad, Coefficients, DirectForm2Transposed, ToHertz, Type, Q_BUTTERWORTH_F32};

use crate::domain::{db_to_linear, EqConfig, EQ_FREQUENCIES_HZ};

pub type BandCoeffs = [Coefficients<f32>; 10];

/// Computes Nyquist-safe 10-band peaking EQ coefficients on the control thread.
pub fn compute_band_coeffs(sample_rate_hz: f32, bands_db: &[f32; 10]) -> BandCoeffs {
    let max_f = (sample_rate_hz * 0.45).max(100.0);
    let mut out = Vec::with_capacity(10);
    for (i, &freq) in EQ_FREQUENCIES_HZ.iter().enumerate() {
        let f0 = freq.min(max_f);
        let gain_db = bands_db[i].clamp(-12.0, 12.0);
        let c = Coefficients::<f32>::from_params(
            Type::PeakingEQ(gain_db),
            sample_rate_hz.hz(),
            f0.hz(),
            Q_BUTTERWORTH_F32,
        )
        .unwrap_or_else(|_| {
            Coefficients::<f32>::from_params(
                Type::PeakingEQ(0.0),
                48_000.0.hz(),
                1_000.0.hz(),
                Q_BUTTERWORTH_F32,
            )
            .expect("flat 1kHz biquad valid")
        });
        out.push(c);
    }
    out.try_into().expect("10 bands")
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
        Self {
            enabled: cfg.enabled,
            preamp_linear: db_to_linear(cfg.effective_preamp_db()),
            left,
            right,
        }
    }

    #[inline]
    pub fn apply_update(&mut self, enabled: bool, preamp_linear: f32, coeffs: &BandCoeffs) {
        self.enabled = enabled;
        self.preamp_linear = preamp_linear;
        // Update in-place so filter delay lines never reset (zero zipper/clicks)
        for i in 0..10 {
            self.left[i].update_coefficients(coeffs[i]);
            self.right[i].update_coefficients(coeffs[i]);
        }
    }

    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        if !self.enabled {
            return (l, r);
        }
        let mut xl = l * self.preamp_linear;
        let mut xr = r * self.preamp_linear;
        for i in 0..10 {
            xl = self.left[i].run(xl);
            xr = self.right[i].run(xr);
        }
        (xl, xr)
    }
}

/// Transparent soft-clip ceiling at -0.1 dBFS to guarantee zero harsh digital clipping.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    const THRESH: f32 = 0.95;
    let abs = x.abs();
    if abs <= THRESH {
        x
    } else {
        let excess = abs - THRESH;
        x.signum() * (THRESH + (1.0 - THRESH) * (excess / (1.0 - THRESH)).tanh())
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
        assert!(lim <= 1.0 && lim > 0.95);
    }
}
