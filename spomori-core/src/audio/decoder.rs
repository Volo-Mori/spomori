use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

use rtrb::Producer;
use symphonia_bundle_mp3::{MpaDecoder, MpaReader};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::audio::{Audio, GenericAudioBufferRef};
use symphonia_core::codecs::audio::{well_known, AudioCodecId, AudioDecoderOptions};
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

use super::mixer::StereoFrame;

/// Build Symphonia 0.6 codec registry explicitly wired with Opus (safe Rust),
/// AAC-LC, and MP3 decoders.
pub fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry.register_audio_decoder_at_tier::<AacDecoder>(Tier::Standard);
    registry.register_audio_decoder_at_tier::<MpaDecoder>(Tier::Standard);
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
    pub trim_silence: bool,
}

const SILENCE_RMS_THRESHOLD: f32 = 0.003_162_28; // -50 dBFS
const MAX_LEADING_SILENCE_SECS: u32 = 5;

#[inline]
pub fn chunk_rms(frames: &[StereoFrame]) -> f32 {
    if frames.is_empty() {
        return 0.0;
    }
    let mut sum_sq = 0.0_f32;
    for f in frames {
        sum_sq += f[0] * f[0] + f[1] * f[1];
    }
    (sum_sq / (frames.len() * 2) as f32).sqrt()
}

/// 4-point Catmull-Rom cubic Hermite stereo resampler for crisp, airy 44.1 kHz -> 48 kHz conversion.
struct StereoResampler {
    ratio: f64,
    pos: f64,
    h0: StereoFrame,
    h1: StereoFrame,
    h2: StereoFrame,
}

#[inline]
fn cubic_hermite(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let a = -0.5 * p0 + 1.5 * p1 - 1.5 * p2 + 0.5 * p3;
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let c = -0.5 * p0 + 0.5 * p2;
    let d = p1;
    let y = ((a * t + b) * t + c) * t + d;
    if y.is_finite() { y } else { 0.0 }
}

impl StereoResampler {
    fn new(src_rate: u32, dst_rate: u32) -> Option<Self> {
        if src_rate == 0 || dst_rate == 0 || src_rate == dst_rate {
            return None;
        }
        Some(Self {
            ratio: src_rate as f64 / dst_rate as f64,
            pos: 0.0,
            h0: [0.0, 0.0],
            h1: [0.0, 0.0],
            h2: [0.0, 0.0],
        })
    }

    fn process(&mut self, input: &[StereoFrame], out: &mut Vec<StereoFrame>) {
        if input.is_empty() {
            return;
        }
        let len = input.len();
        let at = |i: isize, h0: StereoFrame, h1: StereoFrame, h2: StereoFrame| -> StereoFrame {
            if i == -3 {
                h0
            } else if i == -2 {
                h1
            } else if i == -1 {
                h2
            } else if i < 0 {
                h0
            } else if (i as usize) < len {
                input[i as usize]
            } else {
                input[len - 1]
            }
        };
        while self.pos < len as f64 {
            let idx = self.pos.floor() as isize;
            let t = (self.pos - idx as f64) as f32;
            let p0 = at(idx - 2, self.h0, self.h1, self.h2);
            let p1 = at(idx - 1, self.h0, self.h1, self.h2);
            let p2 = at(idx, self.h0, self.h1, self.h2);
            let p3 = at(idx + 1, self.h0, self.h1, self.h2);
            out.push([
                cubic_hermite(p0[0], p1[0], p2[0], p3[0], t),
                cubic_hermite(p0[1], p1[1], p2[1], p3[1], t),
            ]);
            self.pos += self.ratio;
        }
        if len >= 3 {
            self.h0 = input[len - 3];
            self.h1 = input[len - 2];
            self.h2 = input[len - 1];
        } else if len == 2 {
            self.h0 = self.h2;
            self.h1 = input[0];
            self.h2 = input[1];
        } else {
            self.h0 = self.h1;
            self.h1 = self.h2;
            self.h2 = input[0];
        }
        self.pos -= len as f64;
    }
}

/// Decodes a MediaSource into atomic stereo frames (`[f32; 2]`) pushed to a lock-free `rtrb::Producer`.
/// Strips leading codec pre-skip / encoder delay samples for sample-accurate gapless playback.
pub fn run_decode_loop(
    source: Box<dyn MediaSource>,
    params: DecodeParams,
    pcm_tx: &mut Producer<StereoFrame>,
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
    if let (Some(dur), Some(tb)) = (track.duration, track.time_base)
        && let Some(t) = tb.calc_duration(dur) {
            let ms = (t.as_secs_f64() * 1000.0) as u64;
            if ms > 0 {
                duration_ms_out.store(ms, Ordering::Relaxed);
            }
        }

    let mut decoder = build_codec_registry()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|e| format!("unsupported codec: {e}"))?;

    codec_label_cb(format_codec_label(audio_params.codec, src_rate));

    if params.start_position_ms > 0 {
        let secs = (params.start_position_ms / 1000) as i64;
        let ns = ((params.start_position_ms % 1000) * 1_000_000) as u32;
        if let Some(t) = Time::try_new(secs, ns) {
            let seek_req = SeekTo::Time {
                time: t,
                track_id: Some(track_id),
            };
            if format.seek(SeekMode::Accurate, seek_req).is_err() {
                let _ = format.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: t,
                        track_id: Some(track_id),
                    },
                );
            }
            decoder.reset();
        }
        leading_trim = 0;
        let start_out_frames = (params.start_position_ms * params.output_rate as u64) / 1000;
        decoded_frames.store(start_out_frames, Ordering::Relaxed);
    }

    let mut resampler = StereoResampler::new(src_rate, params.output_rate);
    let mut scratch_in: Vec<StereoFrame> = Vec::with_capacity(2048);
    let mut scratch_out: Vec<StereoFrame> = Vec::with_capacity(2048);
    let mut trimming_leading = params.trim_silence && params.start_position_ms == 0;
    let max_trim_frames = (src_rate * MAX_LEADING_SILENCE_SECS) as usize;
    let mut trimmed_frames = 0usize;

    loop {
        if cancel.load(Ordering::Acquire) {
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
        append_stereo_frames(&decoded, &mut scratch_in, params.gain_linear);

        if leading_trim > 0 {
            if leading_trim >= scratch_in.len() {
                leading_trim -= scratch_in.len();
                continue;
            }
            scratch_in.drain(..leading_trim);
            leading_trim = 0;
        }

        if trimming_leading {
            if let Some(first_loud) = scratch_in
                .chunks(64)
                .position(|c| chunk_rms(c) >= SILENCE_RMS_THRESHOLD)
            {
                let drop_n = first_loud * 64;
                if drop_n > 0 {
                    scratch_in.drain(..drop_n);
                }
                trimming_leading = false;
            } else if trimmed_frames + scratch_in.len() >= max_trim_frames {
                trimming_leading = false;
            } else {
                trimmed_frames += scratch_in.len();
                continue;
            }
        }

        let to_push: &[StereoFrame] = if let Some(rs) = resampler.as_mut() {
            scratch_out.clear();
            rs.process(&scratch_in, &mut scratch_out);
            &scratch_out
        } else {
            &scratch_in
        };

        let mut idx = 0;
        while idx < to_push.len() {
            if cancel.load(Ordering::Acquire) {
                return Ok(());
            }
            let slots = pcm_tx.slots();
            if slots == 0 {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            let take = slots.min(to_push.len() - idx);
            for &frame in &to_push[idx..idx + take] {
                let _ = pcm_tx.push(frame);
            }
            idx += take;
            decoded_frames.fetch_add(take as u64, Ordering::Relaxed);
        }
    }

    Ok(())
}

fn append_stereo_frames(buf: &GenericAudioBufferRef<'_>, out: &mut Vec<StereoFrame>, gain: f32) {
    match buf {
        GenericAudioBufferRef::F32(b) => {
            let frames = b.frames();
            let Some(l) = b.plane(0) else { return };
            let r = b.plane(1).unwrap_or(l);
            for i in 0..frames {
                out.push([l[i] * gain, r[i] * gain]);
            }
        }
        GenericAudioBufferRef::S16(b) => {
            let frames = b.frames();
            let scale = gain / 32768.0_f32;
            let Some(l) = b.plane(0) else { return };
            let r = b.plane(1).unwrap_or(l);
            for i in 0..frames {
                out.push([l[i] as f32 * scale, r[i] as f32 * scale]);
            }
        }
        GenericAudioBufferRef::S32(b) => {
            let frames = b.frames();
            let scale = gain / 2_147_483_648.0_f32;
            let Some(l) = b.plane(0) else { return };
            let r = b.plane(1).unwrap_or(l);
            for i in 0..frames {
                out.push([l[i] as f32 * scale, r[i] as f32 * scale]);
            }
        }
        GenericAudioBufferRef::U8(b) => {
            let frames = b.frames();
            let Some(l) = b.plane(0) else { return };
            let r = b.plane(1).unwrap_or(l);
            for i in 0..frames {
                out.push([
                    ((l[i] as f32 - 128.0) / 128.0) * gain,
                    ((r[i] as f32 - 128.0) / 128.0) * gain,
                ]);
            }
        }
        _ => {}
    }
}

/// Formats a Symphonia `AudioCodecId` and sample rate into a clean badge label
/// (e.g., `"OPUS · 48 kHz"`, `"AAC · 44.1 kHz"`).
pub fn format_codec_label(codec: AudioCodecId, sample_rate: u32) -> String {
    let name = match codec {
        well_known::CODEC_ID_OPUS => "OPUS",
        well_known::CODEC_ID_AAC => "AAC",
        well_known::CODEC_ID_FLAC => "FLAC",
        well_known::CODEC_ID_MP3 => "MP3",
        well_known::CODEC_ID_VORBIS => "VORBIS",
        well_known::CODEC_ID_PCM_S16LE
        | well_known::CODEC_ID_PCM_S16BE
        | well_known::CODEC_ID_PCM_S24LE
        | well_known::CODEC_ID_PCM_S24BE
        | well_known::CODEC_ID_PCM_S32LE
        | well_known::CODEC_ID_PCM_S32BE
        | well_known::CODEC_ID_PCM_F32LE
        | well_known::CODEC_ID_PCM_F64LE => "PCM",
        _ => "AUDIO",
    };
    if sample_rate == 0 {
        return name.to_string();
    }
    let khz = sample_rate as f32 / 1000.0;
    let rate_str = if sample_rate % 1000 == 0 {
        format!("{} kHz", sample_rate / 1000)
    } else {
        format!("{khz:.1} kHz")
    };
    format!("{name} · {rate_str}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_human_readable_codec_labels() {
        assert_eq!(format_codec_label(well_known::CODEC_ID_OPUS, 48_000), "OPUS · 48 kHz");
        assert_eq!(format_codec_label(well_known::CODEC_ID_AAC, 44_100), "AAC · 44.1 kHz");
        assert_eq!(format_codec_label(well_known::CODEC_ID_FLAC, 96_000), "FLAC · 96 kHz");
        assert_eq!(format_codec_label(well_known::CODEC_ID_MP3, 44_100), "MP3 · 44.1 kHz");
        assert_eq!(
            format_codec_label(AudioCodecId::new(symphonia_core::common::FourCc::new(*b"unkn")), 48_000),
            "AUDIO · 48 kHz"
        );
    }
}
