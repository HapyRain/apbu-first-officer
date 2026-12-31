//! Deterministic pure-Rust physical-modeling aviation earcon synthesizer (royalty-free).
//!
//! Tiered cockpit/cabin cues (48 kHz mono, zero leading silence, no post-voice tail cue):
//! - [`EarconKind::Chime`] (`P2`/`P3`, preset A1): ARINC 715 standard D5 (587.33 Hz) single chime.
//! - [`EarconKind::Alert`] (`P1`, preset B2): Boeing EICAS-inspired compact dual-tone caution.
//! - [`EarconKind::Alarm`] (`P0`, preset C1): Airbus A320 CRC-inspired crisp double-strike warning.
//!
//! Shared between `tj-audio` (runtime fallback when `assets/earcons/*.ogg` are missing)
//! and `tj-voicegen` (offline baking of `assets/earcons/*.ogg`).

use std::f32::consts::PI;
use tj_core::EarconKind;

use crate::pack_loader::PcmClip;

/// Canonical sample rate for synthesized earcons (48 kHz mono, matching WASAPI mix rate).
pub const EARCON_SAMPLE_RATE: u32 = 48_000;

/// Canonical filename under `assets/earcons/` for each earcon kind.
pub const fn earcon_file_name(kind: EarconKind) -> &'static str {
    match kind {
        EarconKind::Alarm => "p0_alarm.ogg",
        EarconKind::Alert => "p1_alert.ogg",
        EarconKind::Chime => "p2_chime.ogg",
    }
}

/// Delay before voice playback begins after the earcon starts; warm chime tails ring on
/// subtly underneath the opening syllable without sluggishness.
pub const fn earcon_lead_in_ms(kind: EarconKind) -> u64 {
    match kind {
        EarconKind::Alarm => 240,
        EarconKind::Alert => 190,
        EarconKind::Chime => 120,
    }
}

/// Target peak linear amplitude in dBFS per earcon.
const fn target_peak_db(kind: EarconKind) -> f32 {
    match kind {
        EarconKind::Alarm => -1.2,
        EarconKind::Alert => -1.8,
        EarconKind::Chime => -2.0,
    }
}

/// Synthesize a deterministic mono `f32` waveform in `[-1.0, 1.0]` for the requested earcon.
pub fn synthesize_earcon_pcm(kind: EarconKind, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate.max(8_000) as f32;
    let out = match kind {
        // A1: ARINC 715 Standard D5 (587.33 Hz) single clean cabin chime.
        EarconKind::Chime => arinc_chime(sr, 587.33, 0.68, 0.21, 11),
        // B2: Boeing EICAS Master Caution-inspired compact F5 -> C5 dual-tone.
        EarconKind::Alert => {
            let t1 = strike_tone(
                sr,
                &[(698.46, 1.0), (1396.9, 0.04)],
                0.092,
                0.12,
                2.0,
                10.0,
                1.0,
            );
            let t2 = strike_tone(
                sr,
                &[(523.25, 1.0), (1046.5, 0.04)],
                0.115,
                0.14,
                2.0,
                18.0,
                1.0,
            );
            let mut mixed = Vec::new();
            mix_at(&mut mixed, sr, &t1, 0.0, 1.0);
            mix_at(&mut mixed, sr, &t2, 0.098, 1.0);
            let room = add_cabin_room(sr, &mixed, 0.12);
            biquad_lp(sr, &room, 3400.0, 0.707)
        }
        // C1: Airbus A320 CRC-inspired sharp metallic double-strike cockpit chime.
        EarconKind::Alarm => {
            let mut hit = strike_tone(
                sr,
                &[
                    (1046.5, 0.72),
                    (1318.5, 0.42),
                    (2093.0, 0.09),
                    (2880.0, 0.06),
                ],
                0.115,
                0.055,
                1.2,
                16.0,
                1.18,
            );
            let mallet = mallet_transient(sr, hit.len(), 31, 2200.0, 0.08, 4.5);
            for (s, m) in hit.iter_mut().zip(mallet.iter()) {
                *s += *m;
            }
            let mut mixed = Vec::new();
            mix_at(&mut mixed, sr, &hit, 0.0, 1.0);
            mix_at(&mut mixed, sr, &hit, 0.135, 1.0);
            let room = add_cabin_room(sr, &mixed, 0.10);
            biquad_lp(sr, &room, 4200.0, 0.707)
        }
    };
    trim_head_and_normalize(sr, &out, target_peak_db(kind))
}

/// Convert normalized `f32` PCM samples to signed 16-bit little-endian PCM.
pub fn f32_to_i16_pcm(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| {
            let clamped = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            (clamped * i16::MAX as f32).round() as i16
        })
        .collect()
}

/// Encode `f32` PCM samples into an in-memory 16-bit RIFF/WAVE byte buffer.
pub fn encode_wav_i16(samples: &[f32], sample_rate: u32, channels: u16) -> Vec<u8> {
    let pcm = f32_to_i16_pcm(samples);
    let data_bytes = (pcm.len() * 2) as u32;
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);

    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Build a self-contained 16-bit PCM WAV for remote (mobile navigator) playback.
///
/// The optional `earcon` is linearly resampled to `voice`'s sample rate and channel layout,
/// scaled by `earcon_gain_ratio`, and mixed at the head of the clip with `lead_in_ms` silence
/// before the voice starts (mirroring local [`earcon_lead_in_ms`] pacing). When `earcon` is
/// absent, empty, or `earcon_gain_ratio <= 0`, no lead-in padding is added. The output always
/// uses `voice.sample_rate` and `voice.channels` so it decodes natively on iOS Safari / Android
/// Chrome.
pub fn build_remote_wav(
    earcon: Option<&PcmClip>,
    earcon_gain_ratio: f32,
    lead_in_ms: u64,
    voice: &PcmClip,
) -> Vec<u8> {
    let out_channels = voice.channels.max(1);
    let out_rate = if voice.sample_rate == 0 {
        EARCON_SAMPLE_RATE
    } else {
        voice.sample_rate
    };
    let ch = out_channels as usize;
    let voice_frames = voice.samples.len() / ch;
    let gain = if earcon_gain_ratio.is_finite() {
        earcon_gain_ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let active_earcon = earcon.filter(|ec| {
        let ec_ch = ec.channels.max(1) as usize;
        ec.samples.len() / ec_ch > 0 && gain > 0.0
    });
    let lead_frames = if active_earcon.is_some() {
        ((u64::from(out_rate) * lead_in_ms) / 1000) as usize
    } else {
        0
    };
    let mut out = vec![0.0f32; (lead_frames + voice_frames) * ch];

    if let Some(earcon_pcm) = active_earcon {
        let ec_channels = earcon_pcm.channels.max(1);
        let ec_rate = if earcon_pcm.sample_rate == 0 {
            EARCON_SAMPLE_RATE
        } else {
            earcon_pcm.sample_rate
        };
        let resampled = resample_interleaved(
            &earcon_pcm.samples,
            ec_rate,
            ec_channels,
            out_rate,
            out_channels,
        );
        let ec_out_frames = resampled.len() / ch;
        if ec_out_frames * ch > out.len() {
            out.resize(ec_out_frames * ch, 0.0);
        }
        for (dst, &src) in out.iter_mut().zip(resampled.iter()) {
            *dst += src * gain;
        }
    }

    let voice_offset = lead_frames * ch;
    for (dst, &src) in out[voice_offset..].iter_mut().zip(voice.samples.iter()) {
        *dst += src;
    }
    // Gentle peak protection so mixed earcon + voice never hard-clips when quantized to i16.
    let peak = out
        .iter()
        .fold(0.0f32, |acc, &s| if s.is_finite() { acc.max(s.abs()) } else { acc });
    if peak > 0.98 {
        let scale = 0.98 / peak;
        for sample in &mut out {
            *sample *= scale;
        }
    }
    encode_wav_i16(&out, out_rate, out_channels)
}

fn resample_interleaved(
    samples: &[f32],
    src_rate: u32,
    src_channels: u16,
    dst_rate: u32,
    dst_channels: u16,
) -> Vec<f32> {
    let src_ch = src_channels.max(1) as usize;
    let dst_ch = dst_channels.max(1) as usize;
    let src_frames = samples.len() / src_ch;
    if src_frames == 0 {
        return Vec::new();
    }
    let src_rate = src_rate.max(1);
    let dst_rate = dst_rate.max(1);
    let dst_frames =
        ((src_frames as u64 * u64::from(dst_rate)) / u64::from(src_rate)).max(1) as usize;
    let step = f64::from(src_rate) / f64::from(dst_rate);
    let mut out = Vec::with_capacity(dst_frames * dst_ch);
    for frame in 0..dst_frames {
        let pos = frame as f64 * step;
        let i0 = (pos.floor() as usize).min(src_frames - 1);
        let i1 = (i0 + 1).min(src_frames - 1);
        let frac = (pos - i0 as f64) as f32;
        for out_ch in 0..dst_ch {
            let s0 = channel_sample(samples, src_ch, dst_ch, i0, out_ch);
            let s1 = channel_sample(samples, src_ch, dst_ch, i1, out_ch);
            out.push(s0 + (s1 - s0) * frac);
        }
    }
    out
}

fn channel_sample(
    samples: &[f32],
    src_ch: usize,
    dst_ch: usize,
    frame: usize,
    out_ch: usize,
) -> f32 {
    let base = frame * src_ch;
    if src_ch == dst_ch {
        samples[base + out_ch]
    } else if src_ch == 1 {
        samples[base]
    } else if dst_ch == 1 {
        let mut sum = 0.0f32;
        for c in 0..src_ch {
            sum += samples[base + c];
        }
        sum / src_ch as f32
    } else {
        samples[base + out_ch.min(src_ch - 1)]
    }
}

fn arinc_chime(sr: f32, freq_hz: f32, dur_s: f32, tau_s: f32, seed: u64) -> Vec<f32> {
    let n = (sr * dur_s).round() as usize;
    let attack = (sr * 0.0028).round().max(1.0) as usize;
    let release = (sr * 0.045).round().max(1.0) as usize;
    let mallet = mallet_transient(sr, n, seed, freq_hz * 2.8, 0.045, 6.0);
    let mut out = Vec::with_capacity(n);
    for (i, &mallet_sample) in mallet.iter().enumerate().take(n) {
        let t = i as f32 / sr;
        let pitch_mod = 1.0 + 0.0018 * (-t / 0.007).exp();
        let w = 2.0 * PI * freq_hz * pitch_mod * t;
        // ARINC 715 harmonic discipline: 2nd harmonic <= -34 dB, subtle metal bar shimmer.
        let body = w.sin()
            + 0.020 * (2.0 * w).sin() * (-t / (tau_s * 0.42)).exp()
            + 0.006 * (3.0 * w).sin() * (-t / (tau_s * 0.25)).exp()
            + 0.018 * (2.756 * w).sin() * (-t / 0.050).exp();
        let mut env = (-t / tau_s).exp();
        if i < attack {
            env *= 0.5 - 0.5 * (PI * i as f32 / attack as f32).cos();
        }
        if i + release >= n {
            let rem = n.saturating_sub(i + 1) as f32 / release as f32;
            env *= 0.5 - 0.5 * (PI * rem.clamp(0.0, 1.0)).cos();
        }
        out.push(body * env + mallet_sample);
    }
    let room = add_cabin_room(sr, &out, 0.14);
    biquad_lp(sr, &room, 3600.0, 0.707)
}

fn strike_tone(
    sr: f32,
    freqs: &[(f32, f32)],
    dur_s: f32,
    tau_s: f32,
    attack_ms: f32,
    release_ms: f32,
    sat: f32,
) -> Vec<f32> {
    let n = (sr * dur_s).round() as usize;
    let att = (sr * attack_ms / 1000.0).round().max(1.0) as usize;
    let rel = (sr * release_ms / 1000.0).round().max(1.0) as usize;
    let tanh_sat = sat.tanh();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sr;
        let mut s = 0.0f32;
        for &(f, a) in freqs {
            s += a * (2.0 * PI * f * t).sin();
        }
        if (sat - 1.0).abs() > 1e-4 {
            s = (s * sat).tanh() / tanh_sat;
        }
        let mut env = (-t / tau_s).exp();
        if i < att {
            env *= 0.5 - 0.5 * (PI * i as f32 / att as f32).cos();
        }
        if i + rel >= n {
            let rem = n.saturating_sub(i + 1) as f32 / rel as f32;
            env *= 0.5 - 0.5 * (PI * rem.clamp(0.0, 1.0)).cos();
        }
        out.push(s * env);
    }
    out
}

fn mallet_transient(
    sr: f32,
    n: usize,
    seed: u64,
    center_hz: f32,
    amp: f32,
    dur_ms: f32,
) -> Vec<f32> {
    let mut rng_state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).max(1);
    let mut next_unit = || -> f32 {
        // Deterministic xorshift64* -> [-1.0, 1.0].
        rng_state ^= rng_state >> 12;
        rng_state ^= rng_state << 25;
        rng_state ^= rng_state >> 27;
        let r = rng_state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((r >> 40) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
    };
    let burst_n = n.min((sr * dur_ms / 1000.0).round() as usize);
    let att_n = (sr * 0.0008).round().max(1.0) as usize;
    let tau_s = dur_ms / 4200.0;
    let mut raw = vec![0.0f32; n];
    for (i, sample) in raw.iter_mut().enumerate().take(burst_n) {
        let t = i as f32 / sr;
        let mut env = (-t / tau_s).exp();
        if i < att_n {
            env *= (PI * (i as f32 / att_n as f32).min(1.0)).sin();
        }
        *sample = next_unit() * env;
    }
    let filt = biquad_bp(sr, &raw, center_hz, 1.5);
    let peak = filt.iter().map(|s| s.abs()).fold(0.0f32, f32::max).max(1e-6);
    filt.into_iter().map(|s| s / peak * amp).collect()
}

fn add_cabin_room(sr: f32, samples: &[f32], wet: f32) -> Vec<f32> {
    let tail_pad = (sr * 0.16).round() as usize;
    let mut dry = Vec::with_capacity(samples.len() + tail_pad);
    dry.extend_from_slice(samples);
    dry.resize(samples.len() + tail_pad, 0.0);
    let n = dry.len();

    let mut early = vec![0.0f32; n];
    let taps: [(f32, f32); 7] = [
        (7.3, 0.38),
        (13.1, -0.27),
        (19.7, 0.22),
        (29.3, -0.16),
        (41.9, 0.12),
        (58.4, 0.08),
        (79.1, -0.05),
    ];
    for (ms, g) in taps {
        let d = (sr * ms / 1000.0).round() as usize;
        for i in d..n {
            early[i] += dry[i - d] * g;
        }
    }

    let combs: [(usize, f32); 2] = [
        ((sr * 0.0297).round().max(1.0) as usize, 0.42),
        ((sr * 0.0371).round().max(1.0) as usize, 0.38),
    ];
    let mut comb_sum = vec![0.0f32; n];
    for (delay, fb) in combs {
        let mut buf = vec![0.0f32; n];
        let mut lp_state = 0.0f32;
        for i in 0..n {
            let prev = if i >= delay { buf[i - delay] } else { 0.0 };
            lp_state = 0.55 * prev + 0.45 * lp_state;
            buf[i] = dry[i] * 0.25 + lp_state * fb;
            comb_sum[i] += buf[i];
        }
    }

    let rev_in: Vec<f32> = (0..n)
        .map(|i| early[i] * 0.7 + comb_sum[i] * 0.35)
        .collect();
    let rev = biquad_lp(sr, &rev_in, 2900.0, 0.707);
    (0..n).map(|i| dry[i] + wet * rev[i]).collect()
}

fn biquad_lp(sr: f32, samples: &[f32], cutoff_hz: f32, q: f32) -> Vec<f32> {
    let w0 = 2.0 * PI * cutoff_hz.min(sr * 0.45) / sr;
    let cos_w0 = w0.cos();
    let alpha = w0.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let b0 = (1.0 - cos_w0) * 0.5 / a0;
    let b1 = (1.0 - cos_w0) / a0;
    let b2 = b0;
    let a1 = -2.0 * cos_w0 / a0;
    let a2 = (1.0 - alpha) / a0;
    run_biquad(samples, b0, b1, b2, a1, a2)
}

fn biquad_bp(sr: f32, samples: &[f32], center_hz: f32, q: f32) -> Vec<f32> {
    let w0 = 2.0 * PI * center_hz.min(sr * 0.45) / sr;
    let cos_w0 = w0.cos();
    let alpha = w0.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let b0 = alpha / a0;
    let b1 = 0.0;
    let b2 = -alpha / a0;
    let a1 = -2.0 * cos_w0 / a0;
    let a2 = (1.0 - alpha) / a0;
    run_biquad(samples, b0, b1, b2, a1, a2)
}

fn run_biquad(samples: &[f32], b0: f32, b1: f32, b2: f32, a1: f32, a2: f32) -> Vec<f32> {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut out = Vec::with_capacity(samples.len());
    for &x0 in samples {
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x0;
        y2 = y1;
        y1 = y0;
        out.push(y0);
    }
    out
}

fn mix_at(dst: &mut Vec<f32>, sr: f32, src: &[f32], offset_s: f32, gain: f32) {
    let start = (sr * offset_s).round() as usize;
    let end = start + src.len();
    if end > dst.len() {
        dst.resize(end, 0.0);
    }
    for (i, &s) in src.iter().enumerate() {
        dst[start + i] += s * gain;
    }
}

fn trim_head_and_normalize(sr: f32, samples: &[f32], target_db: f32) -> Vec<f32> {
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    if peak < 1e-6 {
        return samples.to_vec();
    }
    let head_thresh = peak * 10.0f32.powf(-50.0 / 20.0);
    let head_pad = (sr * 0.0005).round() as usize;
    let first = samples
        .iter()
        .position(|s| s.abs() >= head_thresh)
        .map_or(0, |i| i.saturating_sub(head_pad));

    let tail_thresh = peak * 10.0f32.powf(-60.0 / 20.0);
    let tail_pad = (sr * 0.005).round() as usize;
    let trimmed = &samples[first..];
    let last = trimmed
        .iter()
        .rposition(|s| s.abs() >= tail_thresh)
        .map_or(trimmed.len(), |i| (i + tail_pad).min(trimmed.len()));

    let target = 10.0f32.powf(target_db / 20.0);
    let slice = &trimmed[..last];
    let cur_peak = slice.iter().map(|s| s.abs()).fold(0.0f32, f32::max).max(1e-6);
    let gain = target / cur_peak;
    slice
        .iter()
        .map(|&s| (s * gain).clamp(-0.99, 0.99))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earcons_are_zero_latency_bounded_and_distinct() {
        let cases = [
            (EarconKind::Chime, 600.0..760.0, 120, "p2_chime.ogg"),
            (EarconKind::Alert, 220.0..360.0, 190, "p1_alert.ogg"),
            (EarconKind::Alarm, 260.0..400.0, 240, "p0_alarm.ogg"),
        ];
        for (kind, dur_range, lead_ms, file_name) in cases {
            assert_eq!(earcon_lead_in_ms(kind), lead_ms);
            assert_eq!(earcon_file_name(kind), file_name);

            let pcm = synthesize_earcon_pcm(kind, EARCON_SAMPLE_RATE);
            assert!(!pcm.is_empty());
            assert!(pcm.iter().all(|s| s.is_finite()));

            let dur_ms = pcm.len() as f32 * 1000.0 / EARCON_SAMPLE_RATE as f32;
            assert!(
                dur_range.contains(&dur_ms),
                "{kind:?}: duration {dur_ms:.1} ms outside {dur_range:?}"
            );

            let peak = pcm.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
            assert!(peak > 0.7 && peak <= 0.90, "{kind:?}: peak {peak}");

            let first_audible_ms = pcm
                .iter()
                .position(|s| s.abs() > 0.02)
                .unwrap_or(pcm.len()) as f32
                * 1000.0
                / EARCON_SAMPLE_RATE as f32;
            assert!(
                first_audible_ms < 2.0,
                "{kind:?}: leading silence {first_audible_ms:.2} ms too high"
            );

            let wav = encode_wav_i16(&pcm, EARCON_SAMPLE_RATE, 1);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(wav.len(), 44 + pcm.len() * 2);
        }
    }

    #[test]
    fn earcon_priority_mapping_matches_tiered_design() {
        use tj_core::Priority;
        assert_eq!(EarconKind::for_priority(Priority::P0Critical), EarconKind::Alarm);
        assert_eq!(EarconKind::for_priority(Priority::P1High), EarconKind::Alert);
        assert_eq!(EarconKind::for_priority(Priority::P2Normal), EarconKind::Chime);
        assert_eq!(EarconKind::for_priority(Priority::P3Low), EarconKind::Chime);
    }

    fn wav_u16(wav: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes([wav[offset], wav[offset + 1]])
    }

    fn wav_u32(wav: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            wav[offset],
            wav[offset + 1],
            wav[offset + 2],
            wav[offset + 3],
        ])
    }

    #[test]
    fn build_remote_wav_without_earcon_has_valid_pcm_header_and_exact_samples() {
        let voice = PcmClip {
            channels: 2,
            sample_rate: 24_000,
            samples: std::sync::Arc::from(vec![0.25f32; 200]),
        };
        let wav = build_remote_wav(None, 0.42, earcon_lead_in_ms(EarconKind::Chime), &voice);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(wav_u32(&wav, 4) as usize, wav.len() - 8);
        assert_eq!(wav_u16(&wav, 20), 1, "PCM format tag");
        assert_eq!(wav_u16(&wav, 22), 2, "channels");
        assert_eq!(wav_u32(&wav, 24), 24_000, "sample rate");
        assert_eq!(wav_u32(&wav, 28), 24_000 * 2 * 2, "byte rate");
        assert_eq!(wav_u16(&wav, 32), 4, "block align");
        assert_eq!(wav_u16(&wav, 34), 16, "bits per sample");
        assert_eq!(&wav[36..40], b"data");
        // 200 interleaved samples -> 100 stereo frames -> 400 bytes of PCM.
        assert_eq!(wav_u32(&wav, 40) as usize, 400);
        assert_eq!(wav.len(), 44 + 400);
    }

    #[test]
    fn build_remote_wav_resamples_mixes_earcon_with_lead_in() {
        // 48 kHz mono earcon of 50 ms (2400 frames) -> resampled to 24 kHz (1200 frames).
        let earcon = PcmClip {
            channels: 1,
            sample_rate: EARCON_SAMPLE_RATE,
            samples: std::sync::Arc::from(vec![1.0f32; 2400]),
        };
        // 24 kHz stereo voice of 100 ms (2400 frames -> 4800 interleaved samples).
        let voice = PcmClip {
            channels: 2,
            sample_rate: 24_000,
            samples: std::sync::Arc::from(vec![0.0f32; 4800]),
        };
        let wav = build_remote_wav(Some(&earcon), 0.5, earcon_lead_in_ms(EarconKind::Chime), &voice);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav_u16(&wav, 22), 2);
        assert_eq!(wav_u32(&wav, 24), 24_000);
        assert_eq!(wav_u16(&wav, 34), 16);

        // 120 ms lead-in at 24 kHz = 2880 frames; + 2400 voice frames = 5280 frames.
        // Earcon is only 1200 frames, so it fits entirely inside the lead-in.
        let expected_frames = 2880 + 2400;
        let data_bytes = wav_u32(&wav, 40) as usize;
        assert_eq!(data_bytes, expected_frames * 2 * 2);
        assert_eq!(wav.len(), 44 + data_bytes);

        let (chunks, _) = wav[44..].as_chunks::<2>();
        let samples: Vec<i16> = chunks.iter().map(|b| i16::from_le_bytes(*b)).collect();
        // First frame is earcon * 0.5 = 0.5 -> ~16384 on both channels.
        assert!((i32::from(samples[0]) - 16_384).abs() <= 2);
        assert!((i32::from(samples[1]) - 16_384).abs() <= 2);
        // Gap between earcon end (frame 1200) and voice start (frame 2880) is silent.
        let gap_idx = 2000 * 2;
        assert_eq!(samples[gap_idx], 0);
        assert_eq!(samples[gap_idx + 1], 0);
        // Voice starts at frame 2880 and is silent in this fixture.
        assert_eq!(samples[2880 * 2], 0);
    }

    #[test]
    fn build_remote_wav_mixes_non_zero_voice_under_long_earcon() {
        // 8 kHz mono earcon (longer than leadin+voice) vs 16 kHz stereo voice.
        let earcon = PcmClip {
            channels: 1,
            sample_rate: 8_000,
            samples: std::sync::Arc::from(vec![0.5f32; 1300]), // 162.5 ms
        };
        let voice = PcmClip {
            channels: 2,
            sample_rate: 16_000,
            samples: std::sync::Arc::from(vec![0.25f32; 20]), // 10 frames -> 5 ms stereo
        };
        let wav = build_remote_wav(Some(&earcon), 0.5, earcon_lead_in_ms(EarconKind::Chime), &voice);
        let data_bytes = wav_u32(&wav, 40) as usize;
        // Earcon resampled to 16 kHz = 2600 frames > leadin (1920) + 10 voice frames.
        let expected_frames = 2600;
        assert_eq!(data_bytes, expected_frames * 2 * 2);
        let (chunks, _) = wav[44..].as_chunks::<2>();
        let samples: Vec<i16> = chunks.iter().map(|b| i16::from_le_bytes(*b)).collect();
        // During lead-in: earcon 0.5 * gain 0.5 = 0.25.
        assert!((i32::from(samples[0]) - 8192).abs() <= 2);
        // At voice start: earcon(0.25) + voice(0.25) = 0.5 -> ~16384.
        let voice_idx = 1920 * 2;
        assert!((i32::from(samples[voice_idx]) - 16_384).abs() <= 2);
    }

    #[test]
    fn build_remote_wav_uses_priority_lead_in_and_skips_for_empty_or_zero_gain() {
        assert_eq!(earcon_lead_in_ms(EarconKind::Alarm), 240);
        assert_eq!(earcon_lead_in_ms(EarconKind::Alert), 190);
        assert_eq!(earcon_lead_in_ms(EarconKind::Chime), 120);

        let earcon = PcmClip {
            channels: 1,
            sample_rate: 10_000,
            samples: std::sync::Arc::from(vec![0.5f32; 100]), // 10 ms
        };
        let voice = PcmClip {
            channels: 1,
            sample_rate: 10_000,
            samples: std::sync::Arc::from(vec![0.25f32; 500]), // 50 ms
        };

        for (kind, ms) in [
            (EarconKind::Alarm, 240u64),
            (EarconKind::Alert, 190u64),
            (EarconKind::Chime, 120u64),
        ] {
            let wav = build_remote_wav(Some(&earcon), 0.5, earcon_lead_in_ms(kind), &voice);
            let frames = wav_u32(&wav, 40) as usize / 2;
            let expected = (10_000 * ms / 1000) as usize + 500;
            assert_eq!(frames, expected, "unexpected lead-in frames for {kind:?}");
        }

        let zero_gain = build_remote_wav(Some(&earcon), 0.0, 240, &voice);
        assert_eq!(wav_u32(&zero_gain, 40) as usize / 2, 500);

        let empty_earcon = PcmClip {
            channels: 1,
            sample_rate: 10_000,
            samples: std::sync::Arc::from(Vec::new()),
        };
        let empty = build_remote_wav(Some(&empty_earcon), 0.5, 240, &voice);
        assert_eq!(wav_u32(&empty, 40) as usize / 2, 500);
    }

    #[test]
    fn build_remote_wav_limits_peak_above_098() {
        let loud_earcon = PcmClip {
            channels: 1,
            sample_rate: 10_000,
            samples: std::sync::Arc::from(vec![1.0f32; 200]),
        };
        let loud_voice = PcmClip {
            channels: 1,
            sample_rate: 10_000,
            samples: std::sync::Arc::from(vec![1.0f32; 200]),
        };
        let wav = build_remote_wav(Some(&loud_earcon), 1.0, 0, &loud_voice);
        let data_len = wav_u32(&wav, 40) as usize;
        let max_abs = wav[44..44 + data_len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        // Scaled down to ~0.98 * 32767 = 32112 (strictly below full-scale clipping).
        assert!(max_abs <= 32_150, "expected limited peak <= 32150, got {max_abs}");
        assert!(max_abs >= 31_800, "expected limited peak near 0.98, got {max_abs}");
    }
}
