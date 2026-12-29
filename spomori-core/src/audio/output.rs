use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use rtrb::{Producer, RingBuffer};

use super::mixer::{DualDeckMixer, RtDspCmd, RtTelemetry, StereoFrame};
use super::spectrum::SpectrumTap;
use crate::domain::{DspStudioConfig, EqConfig};
use crate::error::CoreError;

/// Persistent `cpal 0.18.2` audio sink keeping the OS output device open continuously.
/// Deck producers live inside `Arc<Mutex<Producer<StereoFrame>>>` so they can NEVER be
/// orphaned, dropped, or duplicated across track changes or rapid skips!
pub struct AudioSink {
    pub sample_rate: u32,
    pub channels: u16,
    _stream: Option<Stream>,
    pub cmd_tx: Mutex<Producer<RtDspCmd>>,
    pub deck_a_tx: Arc<Mutex<Producer<StereoFrame>>>,
    pub deck_b_tx: Arc<Mutex<Producer<StereoFrame>>>,
    pub telemetry: Arc<RtTelemetry>,
    pub spectrum_tap: Arc<SpectrumTap>,
    pub device_failed: Arc<AtomicBool>,
}

unsafe impl Send for AudioSink {}
unsafe impl Sync for AudioSink {}

impl AudioSink {
    pub fn open_default(initial_eq: &EqConfig, initial_dsp: &DspStudioConfig) -> Result<Self, CoreError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| CoreError::AudioDevice("no default audio output device".into()))?;
        let supported = device
            .default_output_config()
            .map_err(|e| CoreError::AudioDevice(format!("default_output_config: {e}")))?;

        let sample_rate = supported.sample_rate();
        let channels = supported.channels();
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();

        // 3.0-second lock-free stereo frame ring buffer per deck (BT A2DP + mobile network safe)
        let ring_cap = (sample_rate as usize) * 3;
        let (a_tx, a_rx) = RingBuffer::<StereoFrame>::new(ring_cap);
        let (b_tx, b_rx) = RingBuffer::<StereoFrame>::new(ring_cap);
        let (cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(128);

        let telemetry = Arc::new(RtTelemetry::default());
        let device_failed = Arc::new(AtomicBool::new(false));
        let failed_flag = device_failed.clone();

        let (spectrum_tap, spec_active, spec_tx) = SpectrumTap::new_pair(sample_rate);
        let mut mixer =
            DualDeckMixer::with_dsp(a_rx, b_rx, cmd_rx, telemetry.clone(), sample_rate, initial_eq, initial_dsp);
        mixer.set_spectrum_tap(spec_active, spec_tx);
        let ch_count = channels as usize;

        let err_fn = move |err| {
            tracing::error!("cpal output stream error: {err}");
            failed_flag.store(true, Ordering::Release);
        };

        // Support F32, I16, and I32 output devices cleanly (Windows WASAPI + Android Oboe + BT HFP)
        let stream = match sample_format {
            SampleFormat::F32 => device.build_output_stream(
                config,
                move |data: &mut [f32], _| mixer.fill_output(data, ch_count),
                err_fn,
                None,
            ),
            SampleFormat::I16 => {
                let mut tmp: Vec<f32> = Vec::with_capacity(4096);
                device.build_output_stream(
                    config,
                    move |data: &mut [i16], _| {
                        tmp.resize(data.len(), 0.0);
                        mixer.fill_output(&mut tmp, ch_count);
                        for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                            *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::I32 => {
                let mut tmp: Vec<f32> = Vec::with_capacity(4096);
                device.build_output_stream(
                    config,
                    move |data: &mut [i32], _| {
                        tmp.resize(data.len(), 0.0);
                        mixer.fill_output(&mut tmp, ch_count);
                        for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                            *dst = (src.clamp(-1.0, 1.0) * i32::MAX as f32) as i32;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(CoreError::AudioDevice(format!(
                    "unsupported sample format: {other:?}"
                )));
            }
        }
        .map_err(|e| CoreError::AudioDevice(format!("build_output_stream: {e}")))?;

        stream
            .play()
            .map_err(|e| CoreError::AudioDevice(format!("stream.play: {e}")))?;

        Ok(Self {
            sample_rate,
            channels,
            _stream: Some(stream),
            cmd_tx: Mutex::new(cmd_tx),
            deck_a_tx: Arc::new(Mutex::new(a_tx)),
            deck_b_tx: Arc::new(Mutex::new(b_tx)),
            telemetry,
            spectrum_tap,
            device_failed,
        })
    }

    pub fn send_cmd(&self, cmd: RtDspCmd) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(cmd);
        }
    }

    pub fn deck_producer(&self, deck: usize) -> Arc<Mutex<Producer<StereoFrame>>> {
        if deck == 0 {
            self.deck_a_tx.clone()
        } else {
            self.deck_b_tx.clone()
        }
    }
}
