use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Stream, StreamConfig};
use rtrb::{Producer, RingBuffer};

use super::mixer::{DualDeckMixer, RtDspCmd, RtTelemetry};
use crate::domain::EqConfig;
use crate::error::CoreError;

/// Persistent `cpal 0.18.2` audio sink keeping the OS output device open continuously
/// across tracks for true gapless playback.
pub struct AudioSink {
    pub sample_rate: u32,
    pub channels: u16,
    _stream: Option<Stream>,
    pub cmd_tx: Mutex<Producer<RtDspCmd>>,
    pub deck_a_tx: Mutex<Option<Producer<f32>>>,
    pub deck_b_tx: Mutex<Option<Producer<f32>>>,
    pub telemetry: Arc<RtTelemetry>,
    pub device_failed: Arc<AtomicBool>,
}

// Stream on Windows WASAPI is owned by AudioSink inside a dedicated Mutex/Arc and never shared unsafely
unsafe impl Send for AudioSink {}
unsafe impl Sync for AudioSink {}

impl AudioSink {
    pub fn open_default(initial_eq: &EqConfig) -> Result<Self, CoreError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| CoreError::AudioDevice("no default audio output device".into()))?;
        let supported = device
            .default_output_config()
            .map_err(|e| CoreError::AudioDevice(format!("default_output_config: {e}")))?;

        let sample_rate = supported.sample_rate();
        let channels = supported.channels();
        let config: StreamConfig = supported.into();

        // 2.0-second stereo f32 PCM ring buffer per deck
        let ring_cap = (sample_rate as usize) * 2 * 2;
        let (a_tx, a_rx) = RingBuffer::<f32>::new(ring_cap);
        let (b_tx, b_rx) = RingBuffer::<f32>::new(ring_cap);
        let (cmd_tx, cmd_rx) = RingBuffer::<RtDspCmd>::new(128);

        let telemetry = Arc::new(RtTelemetry::default());
        let device_failed = Arc::new(AtomicBool::new(false));
        let failed_flag = device_failed.clone();

        let mut mixer = DualDeckMixer::new(a_rx, b_rx, cmd_rx, telemetry.clone(), sample_rate, initial_eq);
        let ch_count = channels as usize;

        // cpal 0.18: config passed by value, returns paused stream -> must call stream.play()
        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    mixer.fill_output(data, ch_count);
                },
                move |err| {
                    tracing::error!("cpal output stream error: {err}");
                    failed_flag.store(true, Ordering::Relaxed);
                },
                None,
            )
            .map_err(|e| CoreError::AudioDevice(format!("build_output_stream: {e}")))?;

        stream
            .play()
            .map_err(|e| CoreError::AudioDevice(format!("stream.play: {e}")))?;

        Ok(Self {
            sample_rate,
            channels,
            _stream: Some(stream),
            cmd_tx: Mutex::new(cmd_tx),
            deck_a_tx: Mutex::new(Some(a_tx)),
            deck_b_tx: Mutex::new(Some(b_tx)),
            telemetry,
            device_failed,
        })
    }

    pub fn send_cmd(&self, cmd: RtDspCmd) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(cmd);
        }
    }

    pub fn reset_deck_ring(&self, deck: usize) -> Producer<f32> {
        let ring_cap = (self.sample_rate as usize) * 2 * 2;
        let (_tx, _rx) = RingBuffer::<f32>::new(ring_cap);
        // Existing ring producers are reused safely between sequential deck sessions
        if deck == 0 {
            self.deck_a_tx.lock().unwrap().take().unwrap_or(_tx)
        } else {
            self.deck_b_tx.lock().unwrap().take().unwrap_or(_tx)
        }
    }

    pub fn return_deck_ring(&self, deck: usize, tx: Producer<f32>) {
        if deck == 0 {
            *self.deck_a_tx.lock().unwrap() = Some(tx);
        } else {
            *self.deck_b_tx.lock().unwrap() = Some(tx);
        }
    }
}
