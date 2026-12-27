use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use tj_audio::encode_wav_i16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EncoderKind {
    /// Embedded `vorbis_rs` OGG Vorbis encoder (requires default `vorbis-native` feature).
    Native,
    /// External `ffmpeg` CLI fallback (`-c:a libvorbis`).
    Ffmpeg,
    /// Uncompressed 16-bit PCM WAV (debug/inspection only).
    Wav,
}

pub const fn extension_for(kind: EncoderKind) -> &'static str {
    match kind {
        EncoderKind::Native | EncoderKind::Ffmpeg => "ogg",
        EncoderKind::Wav => "wav",
    }
}

pub fn encode_audio(
    samples: &[f32],
    sample_rate: u32,
    vorbis_quality: f32,
    kind: EncoderKind,
) -> Result<Vec<u8>> {
    match kind {
        EncoderKind::Native => encode_vorbis_native(samples, sample_rate, vorbis_quality),
        EncoderKind::Ffmpeg => encode_vorbis_ffmpeg(samples, sample_rate, vorbis_quality),
        EncoderKind::Wav => Ok(encode_wav_i16(samples, sample_rate, 1)),
    }
}

#[cfg(feature = "vorbis-native")]
fn encode_vorbis_native(samples: &[f32], sample_rate: u32, vorbis_quality: f32) -> Result<Vec<u8>> {
    use std::num::{NonZeroU32, NonZeroU8};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

    let sr = NonZeroU32::new(sample_rate).context("sample_rate must be non-zero")?;
    let ch = NonZeroU8::new(1).expect("mono channel count is non-zero");
    // `manifest.toml` uses ffmpeg/libvorbis scale [0..10]; `vorbis_rs` expects [-0.1..1.0].
    let target_quality = (vorbis_quality / 10.0).clamp(-0.1, 1.0);

    let mut out = Vec::new();
    let mut encoder = VorbisEncoderBuilder::new(sr, ch, &mut out)
        .context("failed to initialize VorbisEncoderBuilder")?
        .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality })
        .build()
        .context("failed to build Vorbis encoder")?;

    // Feed audio in modest planar blocks for clean encoder framing.
    const BLOCK_SIZE: usize = 1024;
    for chunk in samples.chunks(BLOCK_SIZE) {
        encoder
            .encode_audio_block([chunk])
            .context("failed to encode Vorbis audio block")?;
    }
    encoder.finish().context("failed to finalize Vorbis stream")?;
    Ok(out)
}

#[cfg(not(feature = "vorbis-native"))]
fn encode_vorbis_native(
    _samples: &[f32],
    _sample_rate: u32,
    _vorbis_quality: f32,
) -> Result<Vec<u8>> {
    bail!("binary was built without `vorbis-native` feature; re-run with `--encoder ffmpeg`")
}

fn encode_vorbis_ffmpeg(samples: &[f32], sample_rate: u32, vorbis_quality: f32) -> Result<Vec<u8>> {
    let wav_bytes = encode_wav_i16(samples, sample_rate, 1);
    let q_arg = format!("{:.1}", vorbis_quality.clamp(0.0, 10.0));

    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "wav",
            "-i",
            "pipe:0",
            "-ac",
            "1",
            "-c:a",
            "libvorbis",
            "-q:a",
            &q_arg,
            "-f",
            "ogg",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to spawn `ffmpeg`; ensure ffmpeg is installed on PATH")?;

    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            bail!("failed to capture ffmpeg stdin");
        }
    };
    let mut stdout = match child.stdout.take() {
        Some(s) => s,
        None => {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            bail!("failed to capture ffmpeg stdout");
        }
    };
    let mut stderr = match child.stderr.take() {
        Some(s) => s,
        None => {
            drop(stdin);
            drop(stdout);
            let _ = child.kill();
            let _ = child.wait();
            bail!("failed to capture ffmpeg stderr");
        }
    };

    let writer = std::thread::spawn(move || stdin.write_all(&wav_bytes));
    let out_reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        stdout.read_to_end(&mut buf).map(|_| buf)
    });
    let err_reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        stderr.read_to_end(&mut buf).map(|_| buf)
    });

    let status = match child.wait() {
        Ok(s) => s,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = writer.join();
            let _ = out_reader.join();
            let _ = err_reader.join();
            return Err(e).context("failed waiting for ffmpeg");
        }
    };
    let write_res = writer
        .join()
        .map_err(|_| anyhow::anyhow!("ffmpeg stdin writer thread panicked"))?;
    let stdout_bytes = out_reader
        .join()
        .map_err(|_| anyhow::anyhow!("ffmpeg stdout reader thread panicked"))?
        .context("failed reading ffmpeg stdout")?;
    let stderr_bytes = err_reader
        .join()
        .map_err(|_| anyhow::anyhow!("ffmpeg stderr reader thread panicked"))?
        .context("failed reading ffmpeg stderr")?;

    if !status.success() {
        let stderr_str = String::from_utf8_lossy(&stderr_bytes);
        bail!("ffmpeg failed ({status}): {stderr_str}");
    }
    write_res.context("failed to write WAV bytes to ffmpeg stdin")?;
    Ok(stdout_bytes)
}
