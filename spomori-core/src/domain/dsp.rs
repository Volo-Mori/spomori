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
    HiFiClarity,
    DeepPunch,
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
            Self::HiFiClarity => [1.5, 1.0, 0.0, -0.5, 0.0, 0.5, 1.5, 2.5, 3.0, 3.5],
            Self::DeepPunch => [5.5, 4.5, 2.5, 0.0, -1.0, 0.0, 1.0, 2.0, 2.5, 2.0],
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
            let max_boost = self.bands_db.iter().copied().fold(0.0_f32, f32::max);
            -max_boost
        } else {
            self.manual_preamp_db
        }
    }
}

/// Real-time pure-Rust DSP Studio presets combining speed, pitch, stereo reverb, and EQ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspPreset {
    Normal,
    SlowedReverb,
    Nightcore,
    DeepBass,
    StudioClean,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspStudioConfig {
    pub preset: DspPreset,
    pub speed: f32,            // 0.5..=2.0
    pub pitch_semitones: f32,  // -12.0..=+12.0 (ignored when tape_linked == true)
    pub tape_linked: bool,     // authentic vinyl/tape speed+pitch linkage
    pub reverb_wet: f32,       // 0.0..=1.0
    pub reverb_room_size: f32, // 0.0..=1.0
}

impl Default for DspStudioConfig {
    fn default() -> Self {
        Self {
            preset: DspPreset::Normal,
            speed: 1.0,
            pitch_semitones: 0.0,
            tape_linked: true,
            reverb_wet: 0.0,
            reverb_room_size: 0.65,
        }
    }
}

impl DspStudioConfig {
    pub fn from_preset(preset: DspPreset) -> (Self, Option<EqConfig>) {
        match preset {
            DspPreset::Normal => (
                Self::default(),
                Some(EqConfig {
                    enabled: false,
                    preset: EqPreset::Flat,
                    bands_db: EqPreset::Flat.gains_db(),
                    ..Default::default()
                }),
            ),
            DspPreset::SlowedReverb => (
                Self {
                    preset,
                    speed: 0.85,
                    pitch_semitones: 0.0,
                    tape_linked: true,
                    reverb_wet: 0.36,
                    reverb_room_size: 0.82,
                },
                Some(EqConfig {
                    enabled: true,
                    preset: EqPreset::Custom,
                    bands_db: [3.0, 2.5, 1.5, 0.5, 0.0, -0.5, -1.0, -1.5, -2.0, -2.5],
                    auto_preamp: true,
                    manual_preamp_db: 0.0,
                }),
            ),
            DspPreset::Nightcore => (
                Self {
                    preset,
                    speed: 1.25,
                    pitch_semitones: 0.0,
                    tape_linked: true,
                    reverb_wet: 0.06,
                    reverb_room_size: 0.45,
                },
                Some(EqConfig {
                    enabled: true,
                    preset: EqPreset::Custom,
                    bands_db: [2.0, 1.5, 0.0, 0.0, 0.5, 1.0, 2.0, 3.0, 3.5, 2.5],
                    auto_preamp: true,
                    manual_preamp_db: 0.0,
                }),
            ),
            DspPreset::DeepBass => (
                Self {
                    preset,
                    speed: 1.0,
                    pitch_semitones: 0.0,
                    tape_linked: true,
                    reverb_wet: 0.0,
                    reverb_room_size: 0.5,
                },
                Some(EqConfig {
                    enabled: true,
                    preset: EqPreset::Custom,
                    bands_db: [8.5, 7.0, 4.5, 1.5, 0.0, 0.0, 0.5, 1.0, 1.0, 0.5],
                    auto_preamp: true,
                    manual_preamp_db: 0.0,
                }),
            ),
            DspPreset::StudioClean => (
                Self {
                    preset,
                    speed: 1.0,
                    pitch_semitones: 0.0,
                    tape_linked: true,
                    reverb_wet: 0.0,
                    reverb_room_size: 0.4,
                },
                Some(EqConfig {
                    enabled: true,
                    preset: EqPreset::Custom,
                    bands_db: [1.0, 0.5, -0.5, -1.0, 0.0, 0.5, 1.5, 2.0, 2.5, 1.5],
                    auto_preamp: true,
                    manual_preamp_db: 0.0,
                }),
            ),
            DspPreset::Custom => (Self { preset, ..Self::default() }, None),
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.speed = if self.speed.is_finite() {
            self.speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        self.pitch_semitones = if self.pitch_semitones.is_finite() {
            self.pitch_semitones.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        self.reverb_wet = if self.reverb_wet.is_finite() {
            self.reverb_wet.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.reverb_room_size = if self.reverb_room_size.is_finite() {
            self.reverb_room_size.clamp(0.0, 1.0)
        } else {
            0.65
        };
        self
    }

    /// Returns the pitch multiplier ratio from semitones when not tape-linked.
    pub fn pitch_ratio(&self) -> f32 {
        if self.tape_linked || self.pitch_semitones.abs() < 0.01 {
            1.0
        } else {
            2.0_f32.powf(self.pitch_semitones / 12.0)
        }
    }
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}
