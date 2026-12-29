use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

use rtrb::Producer;
use symphonia_bundle_mp3::{MpaDecoder, MpaReader};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::audio::{Audio, GenericAudioBufferRef};
use symphonia_core::codecs::audio::{well_known, AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia_core::codecs::registry::CodecRegistry;
use symphonia_core::common::Tier;
use symphonia_core::errors::Error as SymphError;
use symphonia_core::formats::probe::{Hint, Probe};
use symphonia_core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia_core::io::{MediaSource, MediaSourceStream};
use symphonia_core::meta::MetadataOptions;
use symphonia_core::units::{Time, TimeBase, Timestamp};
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

/// Shared lock-free control slot enabling instant in-place seeking without tearing down
/// `HttpRangeMediaSource`, its sparse `.part` file, or the Symphonia demuxer/Cues table.
pub struct SeekControl {
    pending: AtomicBool,
    target_ms: AtomicU64,
    abort_http: Arc<AtomicBool>,
    alive: AtomicBool,
}

impl Default for SeekControl {
    fn default() -> Self {
        Self::new()
    }
}

impl SeekControl {
    pub fn new() -> Self {
        Self {
            pending: AtomicBool::new(false),
            target_ms: AtomicU64::new(0),
            abort_http: Arc::new(AtomicBool::new(false)),
            alive: AtomicBool::new(false),
        }
    }

    pub fn request(&self, position_ms: u64) {
        self.target_ms.store(position_ms, Ordering::Release);
        self.pending.store(true, Ordering::Release);
        self.abort_http.store(true, Ordering::Release);
    }

    pub fn take(&self) -> Option<u64> {
        if self.pending.swap(false, Ordering::AcqRel) {
            let ms = self.target_ms.load(Ordering::Acquire);
            self.abort_http.store(false, Ordering::Release);
            Some(ms)
        } else {
            None
        }
    }

    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    pub fn abort_flag(&self) -> Arc<AtomicBool> {
        self.abort_http.clone()
    }

    pub fn mark_alive(&self) {
        self.alive.store(true, Ordering::Release);
    }

    pub fn mark_dead(&self) {
        self.alive.store(false, Ordering::Release);
        self.abort_http.store(false, Ordering::Release);
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
}

#[inline]
fn ts_to_ms(tb: Option<TimeBase>, ts: Timestamp) -> Option<u64> {
    let t = tb?.calc_time(ts)?;
    Some((t.as_secs_f64() * 1000.0).max(0.0) as u64)
}

fn seek_format_to_ms(
    format: &mut Box<dyn FormatReader>,
    decoder: &mut Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    target_ms: u64,
) -> Result<(u64, Option<symphonia_core::packet::Packet>), String> {
    let secs = (target_ms / 1000) as i64;
    let ns = ((target_ms % 1000) * 1_000_000) as u32;
    let time = Time::try_new(secs, ns)
        .ok_or_else(|| format!("invalid seek timestamp: {target_ms} ms"))?;

    let seek_res = match format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time,
            track_id: Some(track_id),
        },
    ) {
        Ok(s) => s,
        Err(e_acc) => {
            tracing::warn!(
                target: "spomori::seek",
                mode = "accurate",
                target_ms,
                error = ?e_acc,
                "accurate seek failed; falling back to coarse"
            );
            format
                .seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time,
                        track_id: Some(track_id),
                    },
                )
                .map_err(|e_coarse| {
                    tracing::warn!(
                        target: "spomori::seek",
                        mode = "coarse",
                        target_ms,
                        error = ?e_coarse,
                        "coarse seek failed"
                    );
                    format!("accurate={e_acc}; coarse={e_coarse}")
                })?
        }
    };

    let mut actual_ms = ts_to_ms(time_base, seek_res.actual_ts).unwrap_or(target_ms);
    let mut carryover: Option<symphonia_core::packet::Packet> = None;

    // Workaround for symphonia-format-mkv 0.6.1 bug: MkvReader::seek_track_by_ts does not clear
    // its buffered laced-frame deque `self.frames` on seek, so backward seeks can immediately stop
    // on stale future frames before reaching the seeked cluster.
    if actual_ms > target_ms.saturating_add(1_000) {
        tracing::debug!(
            target: "spomori::seek",
            target_ms,
            actual_ms,
            "draining stale demuxer frames after backward seek"
        );
        for _ in 0..64 {
            match format.next_packet() {
                Ok(Some(pkt)) => {
                    if pkt.track_id != track_id {
                        continue;
                    }
                    let pkt_ms = ts_to_ms(time_base, pkt.pts).unwrap_or(actual_ms);
                    if pkt_ms > target_ms.saturating_add(1_000) {
                        continue;
                    }
                    if pkt_ms.saturating_add(250) < target_ms {
                        if let Ok(s2) = format.seek(
                            SeekMode::Accurate,
                            SeekTo::Time {
                                time,
                                track_id: Some(track_id),
                            },
                        ) {
                            actual_ms = ts_to_ms(time_base, s2.actual_ts).unwrap_or(pkt_ms);
                        } else {
                            actual_ms = pkt_ms;
                            carryover = Some(pkt);
                        }
                    } else {
                        actual_ms = pkt_ms;
                        carryover = Some(pkt);
                    }
                    break;
                }
                Ok(None) | Err(_) => break,
            }
        }
    }

    decoder.reset();
    tracing::info!(
        target: "spomori::seek",
        target_ms,
        actual_ms,
        "seek landed"
    );
    Ok((actual_ms, carryover))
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

    fn reset(&mut self) {
        self.pos = 0.0;
        self.h0 = [0.0, 0.0];
        self.h1 = [0.0, 0.0];
        self.h2 = [0.0, 0.0];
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
    run_decode_loop_with_seek(
        source,
        params,
        pcm_tx,
        cancel,
        None,
        decoded_frames,
        duration_ms_out,
        codec_label_cb,
        |_, _, _| {},
    )
}

/// Same as `run_decode_loop`, with optional in-place seeking via `SeekControl`.
/// `on_seeked(target_ms, is_initial_seek, result_actual_ms)` fires after every seek attempt.
#[allow(clippy::too_many_arguments)]
pub fn run_decode_loop_with_seek(
    source: Box<dyn MediaSource>,
    params: DecodeParams,
    pcm_tx: &mut Producer<StereoFrame>,
    cancel: Arc<AtomicBool>,
    seek_ctrl: Option<Arc<SeekControl>>,
    decoded_frames: Arc<AtomicU64>,
    duration_ms_out: Arc<AtomicU64>,
    codec_label_cb: impl FnOnce(String),
    mut on_seeked: impl FnMut(u64, bool, Result<u64, String>),
) -> Result<(), String> {
    struct AliveGuard(Option<Arc<SeekControl>>);
    impl Drop for AliveGuard {
        fn drop(&mut self) {
            if let Some(c) = &self.0 {
                c.mark_dead();
            }
        }
    }
    let _alive_guard = AliveGuard(seek_ctrl.clone());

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
    let time_base = track.time_base;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|cp| cp.audio())
        .ok_or_else(|| "missing audio codec parameters".to_string())?
        .clone();

    let src_rate = audio_params.sample_rate.unwrap_or(params.output_rate);
    let mut leading_trim = track.delay.unwrap_or(0) as usize;
    if let (Some(dur), Some(tb)) = (track.duration, time_base)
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

    let mut resampler = StereoResampler::new(src_rate, params.output_rate);
    let mut scratch_in: Vec<StereoFrame> = Vec::with_capacity(2048);
    let mut scratch_out: Vec<StereoFrame> = Vec::with_capacity(2048);
    let mut trimming_leading = params.trim_silence && params.start_position_ms == 0;
    let max_trim_frames = (src_rate * MAX_LEADING_SILENCE_SECS) as usize;
    let mut trimmed_frames = 0usize;
    let mut carryover_pkt: Option<symphonia_core::packet::Packet> = None;

    if params.start_position_ms > 0 {
        match seek_format_to_ms(
            &mut format,
            &mut decoder,
            track_id,
            time_base,
            params.start_position_ms,
        ) {
            Ok((actual_ms, pkt)) => {
                carryover_pkt = pkt;
                leading_trim = 0;
                trimming_leading = false;
                let actual_out_frames = (actual_ms * params.output_rate as u64) / 1000;
                decoded_frames.store(actual_out_frames, Ordering::Relaxed);
                on_seeked(params.start_position_ms, true, Ok(actual_ms));
            }
            Err(e) => {
                decoded_frames.store(0, Ordering::Relaxed);
                on_seeked(params.start_position_ms, true, Err(e));
            }
        }
    }

    if let Some(c) = &seek_ctrl {
        c.mark_alive();
    }

    'outer: loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(target_ms) = seek_ctrl.as_ref().and_then(|c| c.take()) {
            match seek_format_to_ms(&mut format, &mut decoder, track_id, time_base, target_ms) {
                Ok((actual_ms, pkt)) => {
                    carryover_pkt = pkt;
                    leading_trim = 0;
                    trimming_leading = false;
                    if let Some(rs) = resampler.as_mut() {
                        rs.reset();
                    }
                    let actual_out_frames = (actual_ms * params.output_rate as u64) / 1000;
                    decoded_frames.store(actual_out_frames, Ordering::Relaxed);
                    on_seeked(target_ms, false, Ok(actual_ms));
                }
                Err(e) => {
                    if seek_ctrl.as_ref().is_some_and(|c| c.is_pending()) {
                        continue 'outer;
                    }
                    on_seeked(target_ms, false, Err(e));
                    return Ok(());
                }
            }
        }

        let packet = if let Some(pkt) = carryover_pkt.take() {
            pkt
        } else {
            match format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => break,
                Err(SymphError::IoError(e)) if e.kind() == std::io::ErrorKind::Interrupted => {
                    if seek_ctrl.as_ref().is_some_and(|c| c.is_pending()) {
                        continue 'outer;
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    return Err(format!("packet interrupted: {e}"));
                }
                Err(SymphError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(SymphError::ResetRequired) => {
                    decoder.reset();
                    continue;
                }
                Err(e) => return Err(format!("packet error: {e}")),
            }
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
            if seek_ctrl.as_ref().is_some_and(|c| c.is_pending()) {
                continue 'outer;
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

    fn ebml_vint_size(val: usize) -> Vec<u8> {
        let v = val as u64;
        vec![
            0x10 | ((v >> 24) & 0x0F) as u8,
            ((v >> 16) & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            (v & 0xFF) as u8,
        ]
    }

    fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(id.len() + 4 + payload.len());
        out.extend_from_slice(id);
        out.extend_from_slice(&ebml_vint_size(payload.len()));
        out.extend_from_slice(payload);
        out
    }

    fn ebml_uint(id: &[u8], val: u64) -> Vec<u8> {
        let be = val.to_be_bytes();
        let first = be.iter().position(|&b| b != 0).unwrap_or(7);
        ebml_elem(id, &be[first..])
    }

    fn build_synthetic_webm_opus(num_clusters: usize, void_pad_bytes: usize) -> Vec<u8> {
        let mut ebml_hdr_body = Vec::new();
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0x86], 1)); // EBMLVersion
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0xF7], 1)); // EBMLReadVersion
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0xF2], 4)); // EBMLMaxIDLength
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0xF3], 8)); // EBMLMaxSizeLength
        ebml_hdr_body.extend(ebml_elem(&[0x42, 0x82], b"webm")); // DocType
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0x87], 4)); // DocTypeVersion
        ebml_hdr_body.extend(ebml_uint(&[0x42, 0x85], 2)); // DocTypeReadVersion
        let ebml_hdr = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_hdr_body);

        let mut info_body = Vec::new();
        info_body.extend(ebml_uint(&[0x2A, 0xD7, 0xB1], 1_000_000)); // TimestampScale = 1ms
        info_body.extend(ebml_elem(&[0x4D, 0x80], b"spomori")); // MuxingApp
        info_body.extend(ebml_elem(&[0x57, 0x41], b"spomori")); // WritingApp
        let dur_ms = (num_clusters * 1000) as f64;
        info_body.extend(ebml_elem(&[0x44, 0x89], &dur_ms.to_be_bytes()));
        let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

        let mut opus_head = Vec::with_capacity(19);
        opus_head.extend_from_slice(b"OpusHead");
        opus_head.push(1); // version
        opus_head.push(2); // channels
        opus_head.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
        opus_head.extend_from_slice(&48_000u32.to_le_bytes()); // input rate
        opus_head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        opus_head.push(0); // mapping family

        let mut audio_body = Vec::new();
        audio_body.extend(ebml_elem(&[0xB5], &48_000.0_f64.to_be_bytes()));
        audio_body.extend(ebml_uint(&[0x9F], 2));
        let audio = ebml_elem(&[0xE1], &audio_body);

        let mut track_entry_body = Vec::new();
        track_entry_body.extend(ebml_uint(&[0xD7], 1)); // TrackNumber
        track_entry_body.extend(ebml_uint(&[0x73, 0xC5], 1)); // TrackUID
        track_entry_body.extend(ebml_uint(&[0x83], 2)); // TrackType = Audio
        track_entry_body.extend(ebml_elem(&[0x86], b"A_OPUS"));
        track_entry_body.extend(ebml_elem(&[0x63, 0xA2], &opus_head));
        track_entry_body.extend(ebml_uint(&[0x56, 0xAA], 6_500_000)); // CodecDelay
        track_entry_body.extend(ebml_uint(&[0x56, 0xBB], 80_000_000)); // SeekPreRoll
        track_entry_body.extend(audio);
        let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &ebml_elem(&[0xAE], &track_entry_body));

        let build_seek_head = |cues_pos: u64| -> Vec<u8> {
            let mut sh_body = Vec::new();
            let mut s_body = Vec::new();
            s_body.extend(ebml_elem(&[0x53, 0xAB], &[0x1C, 0x53, 0xBB, 0x6B]));
            // Fixed 4-byte SeekPosition keeps SeekHead size constant across 2-pass layout.
            s_body.extend(ebml_elem(&[0x53, 0xAC], &(cues_pos as u32).to_be_bytes()));
            sh_body.extend(ebml_elem(&[0x4D, 0xBB], &s_body));
            ebml_elem(&[0x11, 0x4D, 0x9B, 0x74], &sh_body)
        };

        let sh_placeholder = build_seek_head(0);
        let mut seg_body = Vec::new();
        seg_body.extend_from_slice(&sh_placeholder);
        seg_body.extend_from_slice(&info);
        seg_body.extend_from_slice(&tracks);

        let void_pad = if void_pad_bytes > 0 {
            ebml_elem(&[0xEC], &vec![0u8; void_pad_bytes])
        } else {
            Vec::new()
        };

        let mut cue_points = Vec::new();
        for c in 0..num_clusters {
            let cluster_pos = seg_body.len() as u64;
            let base_ms = (c * 1000) as u64;

            let mut cluster_body = Vec::new();
            cluster_body.extend(ebml_uint(&[0xE7], base_ms));
            for i in 0..50u16 {
                let rel_ms = (i * 20) as i16;
                let mut block = Vec::with_capacity(7);
                block.push(0x81); // track 1 VINT
                block.extend_from_slice(&rel_ms.to_be_bytes());
                block.push(0x80); // keyframe flag
                // Valid RFC 6716 20ms stereo CELT FB silence packet
                block.extend_from_slice(&[0xFC, 0xFF, 0xFE]);
                cluster_body.extend(ebml_elem(&[0xA3], &block));
            }
            seg_body.extend(ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body));
            if !void_pad.is_empty() {
                seg_body.extend_from_slice(&void_pad);
            }

            let mut ctp = Vec::new();
            ctp.extend(ebml_uint(&[0xF7], 1));
            ctp.extend(ebml_uint(&[0xF1], cluster_pos));
            let mut cp = Vec::new();
            cp.extend(ebml_uint(&[0xB3], base_ms));
            cp.extend(ebml_elem(&[0xB7], &ctp));
            cue_points.extend(ebml_elem(&[0xBB], &cp));
        }

        // Place Cues at the end of Segment (matches real YouTube/ffmpeg WebM layout).
        let cues_pos = seg_body.len() as u64;
        let cues = ebml_elem(&[0x1C, 0x53, 0xBB, 0x6B], &cue_points);
        seg_body.extend_from_slice(&cues);

        let sh_final = build_seek_head(cues_pos);
        assert_eq!(sh_final.len(), sh_placeholder.len());
        seg_body[..sh_final.len()].copy_from_slice(&sh_final);

        let segment = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body);
        let mut file = Vec::with_capacity(ebml_hdr.len() + segment.len());
        file.extend_from_slice(&ebml_hdr);
        file.extend_from_slice(&segment);
        file
    }

    #[test]
    fn symphonia_mid_stream_seek_forward_and_backward_on_uncached_http_source() {
        use std::sync::Mutex;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // 10-second WebM/Opus with 80 KiB Void padding between clusters (~810 KiB, > 12 sparse chunks)
        let webm = Arc::new(build_synthetic_webm_opus(10, 80_000));
        let total = webm.len() as u64;
        assert!(total > 750_000, "expected >750 KiB sparse WebM, got {total}");

        let rt = tokio::runtime::Runtime::new().unwrap();
        let req_ranges = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
        let rec_srv = req_ranges.clone();
        let w_srv = webm.clone();
        let url = rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = Vec::with_capacity(1024);
                    let mut tmp = [0u8; 512];
                    while let Ok(n) = sock.read(&mut tmp).await {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let txt = String::from_utf8_lossy(&buf);
                    let rng = txt.split("\r\n").find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("range") {
                            let spec = v.trim().strip_prefix("bytes=")?;
                            let (s, e) = spec.split_once('-')?;
                            Some((s.parse::<u64>().ok()?, e.parse::<u64>().ok()?))
                        } else {
                            None
                        }
                    });
                    let Some((s, e)) = rng else {
                        let _ = sock.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        continue;
                    };
                    if s >= total {
                        let hdr = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        continue;
                    }
                    let e = e.min(total - 1);
                    rec_srv.lock().unwrap().push((s, e));
                    let body = &w_srv[s as usize..=e as usize];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {s}-{e}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                    let _ = sock.flush().await;
                }
            });
            format!("http://{addr}/audio.webm")
        });

        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open_in_memory().unwrap();
        let cache = crate::cache::UnifiedCacheManager::new(db, dir.path().join("cache")).unwrap();
        let resolver = Arc::new(crate::ytm::YtmAudioResolver::new(dir.path().join("rp"), None));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let initial = crate::domain::ResolvedStream {
            video_id: "seekvid".into(),
            url,
            mime_type: "audio/webm".into(),
            content_length: Some(total),
            bitrate_kbps: 64,
            itag: Some(251),
            loudness_db: None,
            expires_at_unix_ms: i64::MAX,
            source_backend: "VISIONOS",
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let seek_ctrl = Arc::new(SeekControl::new());
        let (src, _buf) = crate::audio::http_source::HttpRangeMediaSource::open_remote_with_opts(
            "spotify:track:seek".into(),
            initial,
            true,
            100 * 1024 * 1024,
            false,
            cache,
            resolver,
            http,
            rt.handle().clone(),
            cancel.clone(),
            true,
            Some(seek_ctrl.abort_flag()),
        )
        .unwrap();
        assert!(src.is_seekable());

        // Small ring buffer forces decode thread to wait promptly at pcm_tx.slots() == 0 between seeks.
        let (mut pcm_tx, mut pcm_rx) = rtrb::RingBuffer::<StereoFrame>::new(2048);
        let decoded_frames = Arc::new(AtomicU64::new(0));
        let dur_ms_out = Arc::new(AtomicU64::new(0));
        let seek_events = Arc::new(Mutex::new(Vec::<(u64, Result<u64, String>)>::new()));
        let se_cb = seek_events.clone();
        let sc_thr = seek_ctrl.clone();
        let cancel_thr = cancel.clone();
        let df_thr = decoded_frames.clone();

        let handle = std::thread::spawn(move || {
            run_decode_loop_with_seek(
                Box::new(src),
                DecodeParams {
                    hint_ext: Some("webm".into()),
                    output_rate: 48_000,
                    start_position_ms: 0,
                    gain_linear: 1.0,
                    trim_silence: false,
                },
                &mut pcm_tx,
                cancel_thr,
                Some(sc_thr),
                df_thr,
                dur_ms_out,
                |_| {},
                move |target, _init, res| {
                    se_cb.lock().unwrap().push((target, res));
                },
            )
        });

        let dl = std::time::Instant::now() + Duration::from_secs(5);
        while !seek_ctrl.is_alive() && !handle.is_finished() && std::time::Instant::now() < dl {
            std::thread::sleep(Duration::from_millis(5));
        }
        if !seek_ctrl.is_alive() {
            let err = if handle.is_finished() {
                format!("{:?}", handle.join().unwrap())
            } else {
                "still running".into()
            };
            panic!("decode loop never became alive: {err}");
        }
        let mut drain_valid_pcm = |min_frames: usize| -> usize {
            let mut got = 0usize;
            let dl = std::time::Instant::now() + Duration::from_secs(5);
            while got < min_frames && std::time::Instant::now() < dl {
                match pcm_rx.pop() {
                    Ok(f) => {
                        assert!(f[0].is_finite() && f[1].is_finite(), "non-finite PCM frame");
                        got += 1;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            got
        };
        let wait_seek_count = |n: usize| {
            let dl = std::time::Instant::now() + Duration::from_secs(5);
            while seek_events.lock().unwrap().len() < n && std::time::Instant::now() < dl {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                seek_events.lock().unwrap().len() >= n,
                "timed out waiting for seek #{n}; got {:?}",
                *seek_events.lock().unwrap()
            );
        };

        assert!(drain_valid_pcm(960) >= 960, "expected initial PCM frames at 0:00");

        // Forward 50% (5_000 ms)
        seek_ctrl.request(5_000);
        wait_seek_count(1);
        let _ = drain_valid_pcm(960);
        // Forward 80% (8_000 ms)
        seek_ctrl.request(8_000);
        wait_seek_count(2);
        let _ = drain_valid_pcm(960);
        // Backward 20% (2_000 ms) — exercises Symphonia MkvReader stale `self.frames` workaround
        seek_ctrl.request(2_000);
        wait_seek_count(3);
        assert!(drain_valid_pcm(960) >= 960, "expected valid PCM frames after backward seek");

        cancel.store(true, Ordering::Release);
        let res = handle.join().unwrap();
        assert!(res.is_ok(), "decode loop errored: {res:?}");

        let evs = seek_events.lock().unwrap().clone();
        for (target, outcome) in &evs {
            let actual = outcome
                .as_ref()
                .unwrap_or_else(|e| panic!("seek to {target}ms failed: {e}"));
            assert!(
                target.abs_diff(*actual) <= 1_000,
                "seek target {target}ms landed far away at {actual}ms"
            );
        }
    }
}
