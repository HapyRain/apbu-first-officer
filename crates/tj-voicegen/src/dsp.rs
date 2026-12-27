use std::collections::VecDeque;
use std::f32::consts::PI;

use ebur128::{EbuR128, Mode};
use tj_audio::DspConfig;

#[derive(Debug, Clone)]
pub struct DspResult {
    pub samples: Vec<f32>,
    pub duration_ms: u32,
    pub measured_lufs: f32,
    pub true_peak_dbtp: f32,
}

/// Process raw mono 16-bit PCM through DC high-pass, silence trim, and short-clip-safe LUFS norm.
pub fn process_pcm_i16(raw_pcm: &[i16], sample_rate: u32, cfg: &DspConfig) -> DspResult {
    let f32_samples: Vec<f32> = raw_pcm
        .iter()
        .map(|&s| s as f32 / (i16::MAX as f32 + 1.0))
        .collect();
    process_pcm_f32(&f32_samples, sample_rate, cfg)
}

/// Full pure-Rust DSP pipeline:
/// 1. 40 Hz 1-pole high-pass (DC offset & low rumble removal)
/// 2. Dual-threshold silence trim (`-42 dB` lead / `-48 dB` trail, keeping breath pads + fades)
/// 3. EBU R128 `-16 LUFS` normalization with active-RMS fallback for clips `< 1.2 s`
/// 4. `-1.0 dBTP` true-peak constraint limiter
pub fn process_pcm_f32(raw: &[f32], sample_rate: u32, cfg: &DspConfig) -> DspResult {
    let sr = sample_rate.max(8_000);
    if raw.is_empty() {
        return DspResult {
            samples: Vec::new(),
            duration_ms: 0,
            measured_lufs: -70.0,
            true_peak_dbtp: -70.0,
        };
    }

    let mut samples: Vec<f32> = raw
        .iter()
        .map(|&s| if s.is_finite() { s } else { 0.0 })
        .collect();
    apply_highpass_40hz(&mut samples, sr as f32);
    samples = trim_silence(
        &samples,
        sr,
        cfg.trim_lead_threshold_db,
        cfg.trim_trail_threshold_db,
        cfg.lead_pad_ms,
        cfg.trail_pad_ms,
    );

    let measured = measure_loudness(&samples, sr);
    let gain_db = (cfg.target_lufs - measured).clamp(-12.0, 14.0);
    let gain_lin = db_to_lin(gain_db);
    for s in &mut samples {
        *s *= gain_lin;
    }

    let target_peak_lin = db_to_lin(cfg.true_peak_dbtp);
    enforce_true_peak_limit(&mut samples, sr, target_peak_lin);

    // If peak limiting pulled integrated loudness below target, run one gentle makeup pass.
    let post_limit_lufs = measure_loudness(&samples, sr);
    let deficit_db = cfg.target_lufs - post_limit_lufs;
    if deficit_db > 0.3 {
        let makeup_lin = db_to_lin(deficit_db.min(6.0));
        for s in &mut samples {
            *s *= makeup_lin;
        }
        enforce_true_peak_limit(&mut samples, sr, target_peak_lin);
    }

    let final_lufs = measure_loudness(&samples, sr);
    let final_tp_lin = measure_true_peak_lin(&samples, sr);
    let final_tp_dbtp = lin_to_db(final_tp_lin);
    let duration_ms = ((samples.len() as f64 * 1000.0) / sr as f64).round() as u32;

    DspResult {
        samples,
        duration_ms,
        measured_lufs: final_lufs,
        true_peak_dbtp: final_tp_dbtp,
    }
}

/// Utility measuring leading silence in milliseconds above `threshold_db` (5 ms RMS window).
#[cfg(test)]
pub fn leading_silence_ms(samples: &[f32], sample_rate: u32, threshold_db: f32) -> f32 {
    let win = ((sample_rate as f32) * 0.005).round().max(1.0) as usize;
    let thresh_lin = db_to_lin(threshold_db);
    for start in (0..samples.len()).step_by(win) {
        let end = (start + win).min(samples.len());
        if window_rms(&samples[start..end]) > thresh_lin {
            return start as f32 * 1000.0 / sample_rate as f32;
        }
    }
    samples.len() as f32 * 1000.0 / sample_rate as f32
}

fn apply_highpass_40hz(samples: &mut [f32], sr: f32) {
    let dt = 1.0 / sr;
    let rc = 1.0 / (2.0 * PI * 40.0);
    let alpha = rc / (rc + dt);
    let mut prev_x = 0.0f32;
    let mut prev_y = 0.0f32;
    for s in samples.iter_mut() {
        let x = *s;
        let y = alpha * (prev_y + x - prev_x);
        prev_x = x;
        prev_y = y;
        *s = y;
    }
}

fn trim_silence(
    samples: &[f32],
    sample_rate: u32,
    lead_db: f32,
    trail_db: f32,
    lead_pad_ms: u32,
    trail_pad_ms: u32,
) -> Vec<f32> {
    let sr = sample_rate as f32;
    let win = (sr * 0.005).round().max(1.0) as usize;
    let lead_lin = db_to_lin(lead_db);
    let trail_lin = db_to_lin(trail_db);

    let first_active = (0..samples.len())
        .step_by(win)
        .find(|&start| window_rms(&samples[start..(start + win).min(samples.len())]) > lead_lin);

    let Some(first_idx) = first_active else {
        // Extremely quiet signal: keep original waveform safely rather than emitting empty audio.
        return samples.to_vec();
    };

    let last_active_end = (0..samples.len())
        .step_by(win)
        .rev()
        .find_map(|start| {
            let end = (start + win).min(samples.len());
            (window_rms(&samples[start..end]) > trail_lin).then_some(end)
        })
        .unwrap_or(samples.len());

    let lead_pad = ((sr * lead_pad_ms as f32) / 1000.0).round() as usize;
    let trail_pad = ((sr * trail_pad_ms as f32) / 1000.0).round() as usize;
    let start = first_idx.saturating_sub(lead_pad);
    let end = (last_active_end + trail_pad).min(samples.len());
    if end <= start {
        return samples.to_vec();
    }

    let mut out = samples[start..end].to_vec();
    let fade_in = ((sr * 0.004).round() as usize).min(out.len());
    let fade_out = ((sr * 0.015).round() as usize).min(out.len());

    for (i, s) in out.iter_mut().take(fade_in).enumerate() {
        let env = 0.5 - 0.5 * (PI * i as f32 / fade_in.max(1) as f32).cos();
        *s *= env;
    }
    let len = out.len();
    for i in 0..fade_out {
        let env = 0.5 - 0.5 * (PI * i as f32 / fade_out.max(1) as f32).cos();
        out[len - 1 - i] *= env;
    }
    out
}

fn measure_loudness(samples: &[f32], sample_rate: u32) -> f32 {
    let duration_s = samples.len() as f32 / sample_rate as f32;
    if duration_s >= 1.2 {
        if let Ok(mut meter) = EbuR128::new(1, sample_rate, Mode::I | Mode::S) {
            if meter.add_frames_f32(samples).is_ok() {
                if let Ok(lufs) = meter.loudness_global() {
                    if lufs.is_finite() && (-40.0..=-5.0).contains(&lufs) {
                        return lufs as f32;
                    }
                }
            }
        }
    }
    active_rms_lufs_fallback(samples, sample_rate)
}

fn active_rms_lufs_fallback(samples: &[f32], sample_rate: u32) -> f32 {
    let win = ((sample_rate as f32) * 0.010).round().max(1.0) as usize;
    let gate_lin = db_to_lin(-40.0);
    let mut sum_sq = 0.0f64;
    let mut count = 0usize;
    for chunk in samples.chunks(win) {
        let rms = window_rms(chunk);
        if rms > gate_lin {
            for &s in chunk {
                sum_sq += (s as f64) * (s as f64);
                count += 1;
            }
        }
    }
    if count == 0 {
        let total_rms = window_rms(samples);
        return lin_to_db(total_rms).max(-40.0);
    }
    let rms = (sum_sq / count as f64).sqrt() as f32;
    // Approximate LUFS offset for speech-like mono signals.
    lin_to_db(rms).clamp(-40.0, -5.0)
}

fn measure_true_peak_lin(samples: &[f32], sample_rate: u32) -> f32 {
    if let Ok(mut meter) = EbuR128::new(1, sample_rate, Mode::TRUE_PEAK) {
        if meter.add_frames_f32(samples).is_ok() {
            if let Ok(tp) = meter.true_peak(0) {
                if tp.is_finite() && tp >= 0.0 {
                    return tp as f32;
                }
            }
        }
    }
    samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max)
}

fn soft_clip_ceiling(x: f32, ceiling: f32) -> f32 {
    let abs_x = x.abs();
    let knee = ceiling * 0.85;
    if abs_x <= knee {
        return x;
    }
    let headroom = (ceiling - knee).max(1e-6);
    let shaped = knee + headroom * ((abs_x - knee) / headroom).tanh();
    shaped.copysign(x)
}

fn enforce_true_peak_limit(samples: &mut [f32], sample_rate: u32, max_peak_lin: f32) {
    if samples.is_empty() {
        return;
    }
    let ceiling = (max_peak_lin * 0.98).max(1e-6);
    let n = samples.len();
    let sr = sample_rate.max(8_000) as f32;
    let lookahead = ((sr * 0.002).round() as usize).clamp(1, n);
    // Fast attack settles within the 2 ms lookahead; 30 ms release avoids audible pumping.
    let attack_coeff = (-1.0 / (sr * 0.0005)).exp();
    let release_coeff = (-1.0 / (sr * 0.030)).exp();

    // Monotonic decreasing deque of `(index, abs_value)` over `[i, i + lookahead)`.
    let mut deque: VecDeque<(usize, f32)> = VecDeque::with_capacity(lookahead + 1);
    let mut fill_end = 0usize;
    let mut gain = 1.0f32;

    for i in 0..n {
        let win_end = (i + lookahead).min(n);
        while fill_end < win_end {
            let v = samples[fill_end].abs();
            while let Some(&(_, back_v)) = deque.back() {
                if back_v <= v {
                    deque.pop_back();
                } else {
                    break;
                }
            }
            deque.push_back((fill_end, v));
            fill_end += 1;
        }
        while let Some(&(front_idx, _)) = deque.front() {
            if front_idx < i {
                deque.pop_front();
            } else {
                break;
            }
        }

        let peak = deque.front().map_or(0.0, |&(_, v)| v);
        let target_gain = if peak > ceiling { ceiling / peak } else { 1.0 };
        let coeff = if target_gain < gain {
            attack_coeff
        } else {
            release_coeff
        };
        gain = coeff * gain + (1.0 - coeff) * target_gain;
        samples[i] = soft_clip_ceiling(samples[i] * gain, ceiling);
    }

    // Final safety scale in case 4x-oversampled true peak slightly exceeds the ceiling.
    let tp = measure_true_peak_lin(samples, sample_rate);
    if tp > max_peak_lin && tp > 1e-6 {
        let scale = max_peak_lin / tp;
        for s in samples.iter_mut() {
            *s = (*s * scale).clamp(-max_peak_lin, max_peak_lin);
        }
    }
}

fn window_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

fn db_to_lin(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

fn lin_to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-6).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsp_trims_leading_silence_and_normalizes_within_bounds() {
        let sr = 24_000u32;
        let mut raw = vec![0.0f32; (sr as f32 * 0.25) as usize]; // 250 ms dead air
        let tone_len = (sr as f32 * 1.5) as usize;
        for i in 0..tone_len {
            let t = i as f32 / sr as f32;
            raw.push(0.25 * (2.0 * PI * 440.0 * t).sin());
        }
        raw.extend(std::iter::repeat_n(0.0, (sr as f32 * 0.20) as usize));

        let cfg = DspConfig::default();
        let res = process_pcm_f32(&raw, sr, &cfg);
        let lead_ms = leading_silence_ms(&res.samples, sr, cfg.trim_lead_threshold_db);

        assert!(lead_ms <= 12.0, "leading silence too long: {lead_ms} ms");
        assert!(
            (res.measured_lufs - cfg.target_lufs).abs() <= 1.0,
            "measured LUFS {} far from {}",
            res.measured_lufs,
            cfg.target_lufs
        );
        assert!(
            res.true_peak_dbtp <= cfg.true_peak_dbtp + 0.05,
            "true peak exceeded: {}",
            res.true_peak_dbtp
        );
    }

    #[test]
    fn dsp_handles_short_alert_clip_without_clipping() {
        let sr = 24_000u32;
        let len = (sr as f32 * 0.5) as usize;
        let raw: Vec<f32> = (0..len)
            .map(|i| 0.05 * (2.0 * PI * 660.0 * i as f32 / sr as f32).sin())
            .collect();
        let cfg = DspConfig::default();
        let res = process_pcm_f32(&raw, sr, &cfg);
        assert!(!res.samples.is_empty());
        assert!(res.samples.iter().all(|s| s.is_finite()));
        assert!(res.true_peak_dbtp <= cfg.true_peak_dbtp + 0.05);
    }

    #[test]
    fn dsp_lookahead_limiter_preserves_loudness_on_spiky_speech() {
        let sr = 24_000u32;
        let len = (sr as f32 * 1.5) as usize;
        let mut raw: Vec<f32> = (0..len)
            .map(|i| 0.05 * (2.0 * PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let spike_len = (sr as f32 * 0.005) as usize;
        for start in [sr as usize / 3, sr as usize] {
            for (k, sample) in raw.iter_mut().skip(start).take(spike_len).enumerate() {
                *sample += 0.50 * (PI * k as f32 / spike_len as f32).sin();
            }
        }
        let cfg = DspConfig::default();
        let res = process_pcm_f32(&raw, sr, &cfg);
        assert!(
            res.measured_lufs >= cfg.target_lufs - 1.0,
            "spiky clip attenuated too heavily: {} LUFS",
            res.measured_lufs
        );
        assert!(
            res.true_peak_dbtp <= cfg.true_peak_dbtp + 0.05,
            "true peak exceeded: {}",
            res.true_peak_dbtp
        );
    }
}
