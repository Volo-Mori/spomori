use serde::{Deserialize, Serialize};

pub const EQ_FREQUENCIES_HZ: [f32; 10] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqPreset {
    Flat,
    BassBoost,
    Vocal,
    Electronic,
    Rock,
    Treble,
    LateNight,
    Custom,
}

impl EqPreset {
    pub fn gains_db(self) -> [f32; 10] {
        match self {
            Self::Flat => [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Self::BassBoost => [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0],
            Self::Vocal => [-2.0, -1.5, -0.5, 1.5, 3.5, 4.0, 3.0, 1.5, 0.0, -1.0],
            Self::Electronic => [4.5, 3.5, 1.5, 0.0, -1.5, 0.5, 2.0, 3.5, 4.0, 3.5],
            Self::Rock => [4.0, 3.0, 1.5, -1.0, -2.0, 0.5, 2.5, 3.5, 3.5, 3.0],
            Self::Treble => [-1.0, -0.5, 0.0, 0.0, 0.5, 1.5, 3.0, 4.5, 5.5, 6.0],
            Self::LateNight => [2.5, 2.0, 1.0, 0.5, 0.0, -0.5, -1.0, -2.0, -3.5, -4.5],
            Self::Custom => [0.0; 10],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqConfig {
    pub enabled: bool,
    pub preset: EqPreset,
    pub bands_db: [f32; 10],
    pub auto_preamp: bool,
    pub manual_preamp_db: f32,
}

impl Default for EqConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqPreset::Flat,
            bands_db: [0.0; 10],
            auto_preamp: true,
            manual_preamp_db: 0.0,
        }
    }
}

impl EqConfig {
    pub fn sanitized(mut self) -> Self {
        for g in &mut self.bands_db {
            *g = if g.is_finite() {
                g.clamp(-12.0, 12.0)
            } else {
                0.0
            };
        }
        self.manual_preamp_db = if self.manual_preamp_db.is_finite() {
            self.manual_preamp_db.clamp(-12.0, 6.0)
        } else {
            0.0
        };
        self
    }

    pub fn effective_preamp_db(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        if self.auto_preamp {
            let max_boost = self
                .bands_db
                .iter()
                .copied()
                .fold(0.0_f32, f32::max);
            -max_boost
        } else {
            self.manual_preamp_db
        }
    }
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}
