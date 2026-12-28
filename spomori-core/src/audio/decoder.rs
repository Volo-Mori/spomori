use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

use rtrb::Producer;
use symphonia_bundle_mp3::MpaReader;
use symphonia_codec_aac::AacDecoder;
use symphonia_core::audio::{Audio, GenericAudioBufferRef};
use symphonia_core::codecs::audio::AudioDecoderOptions;
use symphonia_core::codecs::registry::CodecRegistry;
use symphonia_core::common::Tier;
use symphonia_core::errors::Error as SymphError;
use symphonia_core::formats::probe::{Hint, Probe};
use symphonia_core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia_core::io::{MediaSource, MediaSourceStream};
use symphonia_core::meta::MetadataOptions;
use symphonia_core::units::Time;
use symphonia_format_isomp4::IsoMp4Reader;
use symphonia_format_mkv::MkvReader;
use symphonia_format_ogg::OggReader;
use symphonia_opus::OpusDecoder;

/// Build Symphonia 0.6 codec registry explicitly wired with Opus (safe Rust),
/// AAC-LC, and MP3 decoders.
pub fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry.register_audio_decoder_at_tier::<AacDecoder>(Tier::Standard);
    registry.register_audio_decoder_at_tier::<symphonia_bundle_mp3::MpaDecoder>(Tier::Standard);
    registry
}

/// Build Symphonia 0.6 format probe supporting WebM/MKV, MP4/M4A, Ogg, and MP3.
pub fn build_probe() -> Probe {
    let mut probe = Probe::new();
    probe.register_format::<MkvReader>();
    probe.register_format::<IsoMp4Reader>();
    probe.register_format::<OggReader>();
    probe.register_format::<MpaReader>();
    probe
}

pub struct DecodeParams {
    pub hint_ext: Option<String>,
    pub output_rate: u32,
    pub start_position_ms: u64,
    pub gain_linear: f32,
}

/// Simple high-quality linear-phase/cubic stereo resampler for mismatched rates (e.g. 44.1 kHz -> 48 kHz).
/// Zero-cost bypassed when source_rate == target_rate (e.g. Opus 48 kHz on 48 kHz WASAPI).
struct StereoResampler {
    ratio: f64,
    pos: f64,
    prev_l: f32,
    prev_r: f32,
}

impl StereoResampler {
    fn new(src_rate: u32, dst_rate: u32) -> Option<Self> {
        if src_rate == 0 || dst_rate == 0 || src_rate == dst_rate {
            return None;
        }
        Some(Self {
            ratio: src_rate as f64 / dst_rate as f64,
            pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
        })
    }

    fn process(&mut self, interleaved_in: &[f32], out: &mut Vec<f32>) {
        let frames = interleaved_in.len() / 2;
        if frames == 0 {
            return;
        }
        while self.pos < frames as f64 {
            let idx = self.pos.floor() as usize;
            let frac = (self.pos - idx as f64) as f32;
            let (l0, r0) = if idx == 0 {
                (self.prev_l, self.prev_r)
            } else {
                (interleaved_in[(idx - 1) * 2], interleaved_in[(idx - 1) * 2 + 1])
            };
            let (l1, r1) = (interleaved_in[idx * 2], interleaved_in[idx * 2 + 1]);
            out.push(l0 + (l1 - l0) * frac);
            out.push(r0 + (r1 - r0) * frac);
            self.pos += self.ratio;
        }
        self.prev_l = interleaved_in[(frames - 1) * 2];
        self.prev_r = interleaved_in[(frames - 1) * 2 + 1];
        self.pos -= frames as f64;
    }
}

/// Decodes a MediaSource (local file or HTTP range stream) into interleaved stereo `f32`
/// frames pushed directly to a deck's lock-free `rtrb::Producer<f32>`.
/// Strips leading codec pre-skip / encoder delay samples for sample-accurate gapless playback.
pub fn run_decode_loop(
    source: Box<dyn MediaSource>,
    params: DecodeParams,
    mut pcm_tx: Producer<f32>,
    cancel: Arc<AtomicBool>,
    decoded_frames: Arc<AtomicU64>,
    duration_ms_out: Arc<AtomicU64>,
    codec_label_cb: impl FnOnce(String),
) -> Result<(), String> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = params.hint_ext.as_deref() {
        hint.with_extension(ext);
    }

    let mut format = build_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("probe failed: {e}"))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "no audio track found".to_string())?;
    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|cp| cp.audio())
        .ok_or_else(|| "missing audio codec parameters".to_string())?
        .clone();

    let src_rate = audio_params.sample_rate.unwrap_or(params.output_rate);
    let mut leading_trim = track.delay.unwrap_or(0) as usize;
    if let (Some(dur), Some(tb)) = (track.duration, track.time_base) {
        if let Some(t) = tb.calc_duration(dur) {
            let ms = (t.as_secs_f64() * 1000.0) as u64;
            if ms > 0 {
                duration_ms_out.store(ms, Ordering::Relaxed);
            }
        }
    }

    let mut decoder = build_codec_registry()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|e| format!("unsupported codec: {e}"))?;

    let codec_name = format!(
        "{:?} {}Hz",
        audio_params.codec,
        src_rate
    );
    codec_label_cb(codec_name);

    if params.start_position_ms > 0 {
        let secs = (params.start_position_ms / 1000) as i64;
        let ns = ((params.start_position_ms % 1000) * 1_000_000) as u32;
        if let Some(t) = Time::try_new(secs, ns) {
            let _ = format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: t,
                    track_id: Some(track_id),
                },
            );
        }
        leading_trim = 0;
        let start_out_frames = (params.start_position_ms * params.output_rate as u64) / 1000;
        decoded_frames.store(start_out_frames, Ordering::Relaxed);
    }

    let mut resampler = StereoResampler::new(src_rate, params.output_rate);
    let mut scratch_in: Vec<f32> = Vec::with_capacity(4096);
    let mut scratch_out: Vec<f32> = Vec::with_capacity(4096);

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("packet error: {e}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphError::DecodeError(_)) => continue,
            Err(SymphError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("decode error: {e}")),
        };

        scratch_in.clear();
        append_interleaved_stereo(&decoded, &mut scratch_in, params.gain_linear);

        // Trim leading encoder delay / Opus PreSkip samples for zero-gap transitions
        let frames_in = scratch_in.len() / 2;
        if leading_trim > 0 {
            if leading_trim >= frames_in {
                leading_trim -= frames_in;
                continue;
            }
            scratch_in.drain(..leading_trim * 2);
            leading_trim = 0;
        }

        let to_push: &[f32] = if let Some(rs) = resampler.as_mut() {
            scratch_out.clear();
            rs.process(&scratch_in, &mut scratch_out);
            &scratch_out
        } else {
            &scratch_in
        };

        // Push stereo samples into lock-free ring buffer with backpressure
        let mut idx = 0;
        while idx < to_push.len() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let slots = pcm_tx.slots();
            let avail = slots & !1; // Keep L/R frame alignment
            if avail == 0 {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            let take = avail.min(to_push.len() - idx);
            for &s in &to_push[idx..idx + take] {
                let _ = pcm_tx.push(s);
            }
            idx += take;
            decoded_frames.fetch_add((take / 2) as u64, Ordering::Relaxed);
        }
    }

    Ok(())
}

fn append_interleaved_stereo(buf: &GenericAudioBufferRef<'_>, out: &mut Vec<f32>, gain: f32) {
    match buf {
        GenericAudioBufferRef::F32(b) => {
            let frames = b.frames();
            let Some(l_plane) = b.plane(0) else { return };
            let r_plane = b.plane(1).unwrap_or(l_plane);
            for i in 0..frames {
                out.push(l_plane[i] * gain);
                out.push(r_plane[i] * gain);
            }
        }
        GenericAudioBufferRef::S16(b) => {
            let frames = b.frames();
            let scale = gain / 32768.0_f32;
            let Some(l_plane) = b.plane(0) else { return };
            let r_plane = b.plane(1).unwrap_or(l_plane);
            for i in 0..frames {
                out.push(l_plane[i] as f32 * scale);
                out.push(r_plane[i] as f32 * scale);
            }
        }
        GenericAudioBufferRef::S32(b) => {
            let frames = b.frames();
            let scale = gain / 2_147_483_648.0_f32;
            let Some(l_plane) = b.plane(0) else { return };
            let r_plane = b.plane(1).unwrap_or(l_plane);
            for i in 0..frames {
                out.push(l_plane[i] as f32 * scale);
                out.push(r_plane[i] as f32 * scale);
            }
        }
        GenericAudioBufferRef::U8(b) => {
            let frames = b.frames();
            let Some(l_plane) = b.plane(0) else { return };
            let r_plane = b.plane(1).unwrap_or(l_plane);
            for i in 0..frames {
                out.push(((l_plane[i] as f32 - 128.0) / 128.0) * gain);
                out.push(((r_plane[i] as f32 - 128.0) / 128.0) * gain);
            }
        }
        _ => {}
    }
}
