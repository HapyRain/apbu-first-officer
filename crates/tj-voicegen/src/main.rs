//! Development-side offline voicepack & earcon generator CLI (`tj-voicegen`).
//!
//! Not shipped with `tj-app`. Supports Doubao Seed-TTS 3.0 (default, `doubao-3`),
//! legacy V3 (`doubao-v3`), V1 compat (`doubao-v1`), and `--provider stub` for
//! zero-credential offline dev/CI placeholder baking.

mod dsp;
mod encoder;
mod lock;
mod provider;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use rodio::{Decoder, OutputStreamBuilder, Sink};
use tj_audio::{
    earcon_file_name, effective_char_count, load_manifest, synthesize_earcon_pcm,
    EARCON_SAMPLE_RATE,
};
use tj_core::{ClipId, EarconKind, Priority, SpeechToken, VoicePackId};
use tokio::sync::{Mutex, Semaphore};

use crate::dsp::process_pcm_i16;
use crate::encoder::{encode_audio, extension_for, EncoderKind};
use crate::lock::{
    compute_dsp_profile_hash, compute_source_hash, lock_key, write_bytes_atomic, BuildLock,
    LockEntry, SourceHashInput,
};
use crate::provider::{
    validate_doubao_voice_resource, ActiveProvider, ProviderKind, RateLimiter, SynthParams,
};

const MAX_P0_EFFECTIVE_CHARS: usize = 16;
const MAX_P0_EFFECTIVE_WORDS_EN: usize = 8;

fn p0_word_count(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .count()
}

#[derive(Debug, Parser)]
#[command(name = "tj-voicegen", about = "APBU First Officer offline voicepack & earcon builder")]
struct Cli {
    /// Root path to `assets/` directory.
    #[arg(long, default_value = "assets")]
    assets: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum PackSelection {
    All,
    ProNav,
    MemeCopilot,
    ProNavEn,
}

impl PackSelection {
    fn resolve(self) -> Vec<VoicePackId> {
        match self {
            Self::All => vec![
                VoicePackId::ProNav,
                VoicePackId::MemeCopilot,
                VoicePackId::ProNavEn,
            ],
            Self::ProNav => vec![VoicePackId::ProNav],
            Self::MemeCopilot => vec![VoicePackId::MemeCopilot],
            Self::ProNavEn => vec![VoicePackId::ProNavEn],
        }
    }
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Validate manifest coverage, P0 character limits, and Doubao voice/resource compatibility.
    Check {
        #[arg(long, value_enum, default_value = "all")]
        pack: PackSelection,
        #[arg(long)]
        strict: bool,
        /// Also fail when any synthesized clip/token `.ogg` is missing or empty on disk
        /// (e.g. packaging from a fresh clone before running `build`).
        #[arg(long)]
        require_clips: bool,
    },
    /// Deterministically generate royalty-free procedural earcons into `assets/earcons/`.
    Earcons {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "native")]
        encoder: EncoderKind,
    },
    /// Incrementally synthesize, DSP-normalize, and encode voicepack clips.
    Build {
        #[arg(long, value_enum, default_value = "all")]
        pack: PackSelection,
        #[arg(long, value_enum, default_value = "doubao-3")]
        provider: ProviderKind,
        #[arg(long, value_enum, default_value = "native")]
        encoder: EncoderKind,
        #[arg(long, default_value_t = 2)]
        concurrency: usize,
        #[arg(long, default_value_t = 2.5)]
        qps: f32,
        /// Optional single `ClipId` snake_case filter.
        #[arg(long)]
        clip: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        prune: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Locally audition a synthesized voicepack clip through the default audio device.
    Audition {
        #[arg(long, value_enum)]
        pack: PackArg,
        #[arg(long)]
        clip: String,
        #[arg(long, default_value_t = 0)]
        variant: usize,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PackArg {
    ProNav,
    MemeCopilot,
    ProNavEn,
}

impl From<PackArg> for VoicePackId {
    fn from(value: PackArg) -> Self {
        match value {
            PackArg::ProNav => Self::ProNav,
            PackArg::MemeCopilot => Self::MemeCopilot,
            PackArg::ProNavEn => Self::ProNavEn,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Check {
            pack,
            strict,
            require_clips,
        } => cmd_check(&cli.assets, pack, strict, require_clips),
        Commands::Earcons { out, encoder } => {
            let dir = out.unwrap_or_else(|| cli.assets.join("earcons"));
            cmd_earcons(&dir, encoder)
        }
        Commands::Build {
            pack,
            provider,
            encoder,
            concurrency,
            qps,
            clip,
            force,
            prune,
            dry_run,
        } => {
            cmd_build(
                &cli.assets,
                pack,
                provider,
                encoder,
                concurrency.max(1),
                qps,
                clip.as_deref(),
                force,
                prune,
                dry_run,
            )
            .await
        }
        Commands::Audition {
            pack,
            clip,
            variant,
        } => cmd_audition(&cli.assets, pack.into(), &clip, variant),
    }
}

fn cmd_check(
    assets: &Path,
    selection: PackSelection,
    strict: bool,
    require_clips: bool,
) -> Result<()> {
    let expected: HashSet<ClipId> = ClipId::ALL.iter().copied().collect();
    let mut errors = Vec::new();

    for pack_id in selection.resolve() {
        let pack_dir = assets.join("voicepacks").join(pack_id.as_str());
        let manifest_path = pack_dir.join("manifest.toml");
        let manifest = load_manifest(&manifest_path)?;
        if manifest.pack.id != pack_id {
            errors.push(format!(
                "{}: pack.id `{}` does not match folder `{}`",
                pack_id.as_str(),
                manifest.pack.id.as_str(),
                pack_id.as_str()
            ));
        }
        let seen: HashSet<ClipId> = manifest.clips.iter().map(|c| c.id).collect();
        for missing in expected.difference(&seen) {
            errors.push(format!("{}: missing ClipId `{}`", pack_id.as_str(), missing.as_str()));
        }
        if matches!(pack_id, VoicePackId::ProNav | VoicePackId::ProNavEn) {
            let expected_toks = tj_core::pro_nav_token_ids();
            let seen_toks: HashSet<SpeechToken> =
                manifest.tokens.iter().map(|t| t.id.clone()).collect();
            for missing in expected_toks.difference(&seen_toks) {
                errors.push(format!(
                    "{}: missing SpeechToken `{}`",
                    pack_id.as_str(),
                    missing.as_str()
                ));
            }
            for extra in seen_toks.difference(&expected_toks) {
                errors.push(format!(
                    "{}: unexpected extra SpeechToken `{}`",
                    pack_id.as_str(),
                    extra.as_str()
                ));
            }
            let catalog = if pack_id == VoicePackId::ProNavEn {
                tj_core::pro_nav_en_token_catalog()
            } else {
                tj_core::pro_nav_token_catalog()
            };
            let expected_text: std::collections::HashMap<&str, &str> = catalog
                .iter()
                .map(|(id, text)| (id.as_str(), text.as_str()))
                .collect();
            for tok in &manifest.tokens {
                if let Some(&want) = expected_text.get(tok.id.as_str()) {
                    if tok.text != want {
                        errors.push(format!(
                            "{}: token `{}` text drifted (manifest=`{}`, catalog=`{want}`)",
                            pack_id.as_str(),
                            tok.id.as_str(),
                            tok.text
                        ));
                    }
                }
            }
        } else if !manifest.tokens.is_empty() {
            errors.push(format!(
                "{}: must not declare speech tokens (found {})",
                pack_id.as_str(),
                manifest.tokens.len()
            ));
        }
        if let Err(err) =
            validate_doubao_voice_resource(&manifest.doubao.resource_id, &manifest.doubao.voice_type)
        {
            errors.push(format!("{}: {err}", pack_id.as_str()));
        }

        let mut total_variants = 0usize;
        let mut total_chars = 0usize;
        for entry in &manifest.clips {
            let want_prio = entry.id.policy().priority;
            if let Some(prio_str) = entry.priority.as_deref() {
                let expected_prio = match want_prio {
                    Priority::P0Critical => "p0",
                    Priority::P1High => "p1",
                    Priority::P2Normal => "p2",
                    Priority::P3Low => "p3",
                };
                if prio_str != expected_prio {
                    errors.push(format!(
                        "{}: clip `{}` priority mismatch (manifest={prio_str}, policy={expected_prio})",
                        pack_id.as_str(),
                        entry.id.as_str()
                    ));
                }
            }
            let is_p0 = want_prio == Priority::P0Critical;
            for (idx, text) in entry.variants.iter().enumerate() {
                total_variants += 1;
                total_chars += text.chars().count();
                if is_p0 {
                    if pack_id == VoicePackId::ProNavEn {
                        let words = p0_word_count(text);
                        if words > MAX_P0_EFFECTIVE_WORDS_EN {
                            errors.push(format!(
                                "{}: P0 clip `{}` v{idx} has {words} words (max {MAX_P0_EFFECTIVE_WORDS_EN})",
                                pack_id.as_str(),
                                entry.id.as_str()
                            ));
                        }
                    } else {
                        let eff = effective_char_count(text);
                        if eff > MAX_P0_EFFECTIVE_CHARS {
                            errors.push(format!(
                                "{}: P0 clip `{}` v{idx} has {eff} effective chars (max {MAX_P0_EFFECTIVE_CHARS})",
                                pack_id.as_str(),
                                entry.id.as_str()
                            ));
                        }
                    }
                }
            }
        }
        for tok in &manifest.tokens {
            total_chars += tok.text.chars().count();
        }

        // Verify the synthesized `.ogg` files that packaging copies into the release zip.
        let is_present = |rel: &str| -> bool {
            std::fs::metadata(pack_dir.join(rel))
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false)
        };
        let mut missing_audio = Vec::new();
        let mut audio_expected = 0usize;
        for entry in &manifest.clips {
            for variant_idx in 0..entry.variants.len() {
                let rel = format!("clips/{}_v{variant_idx}.ogg", entry.id.as_str());
                audio_expected += 1;
                if !is_present(&rel) {
                    missing_audio.push(rel);
                }
            }
        }
        for tok in &manifest.tokens {
            let rel = format!("tokens/{}.ogg", tok.id.as_str());
            audio_expected += 1;
            if !is_present(&rel) {
                missing_audio.push(rel);
            }
        }
        if require_clips && !missing_audio.is_empty() {
            errors.push(format!(
                "{}: {} of {} synthesized audio file(s) missing or empty under `{}` (first: {})",
                pack_id.as_str(),
                missing_audio.len(),
                audio_expected,
                pack_dir.join("clips").display(),
                missing_audio[0]
            ));
        }
        println!(
            "[check] {} | clips={}/{} | tokens={} | variants={} | audio_on_disk={}/{} | raw_chars={} | est_cost=CNY {:.2}-{:.2}",
            pack_id.as_str(),
            manifest.clips.len(),
            ClipId::COUNT,
            manifest.tokens.len(),
            total_variants,
            audio_expected - missing_audio.len(),
            audio_expected,
            total_chars,
            total_chars as f32 * 0.00013,
            total_chars as f32 * 0.00028,
        );
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("[check][ERR] {err}");
        }
        if strict || require_clips {
            bail!("manifest/audio check failed with {} error(s)", errors.len());
        }
    }
    Ok(())
}

fn cmd_earcons(out_dir: &Path, encoder: EncoderKind) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let ext = extension_for(encoder);
    for kind in [EarconKind::Alarm, EarconKind::Alert, EarconKind::Chime] {
        let pcm = synthesize_earcon_pcm(kind, EARCON_SAMPLE_RATE);
        let bytes = encode_audio(&pcm, EARCON_SAMPLE_RATE, 3.0, encoder)?;
        let stem = earcon_file_name(kind)
            .strip_suffix(".ogg")
            .unwrap_or("earcon");
        let target = out_dir.join(format!("{stem}.{ext}"));
        write_bytes_atomic(&target, &bytes)?;
        println!(
            "[earcons] wrote {} ({} bytes, {} samples)",
            target.display(),
            bytes.len(),
            pcm.len()
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_build(
    assets: &Path,
    selection: PackSelection,
    provider_kind: ProviderKind,
    encoder: EncoderKind,
    concurrency: usize,
    qps: f32,
    clip_filter: Option<&str>,
    force: bool,
    prune: bool,
    dry_run: bool,
) -> Result<()> {
    let limiter = RateLimiter::new(qps);
    let ext = extension_for(encoder);
    let resource_id_override = matches!(provider_kind, ProviderKind::DoubaoV3)
        .then(|| {
            std::env::var("DOUBAO_RESOURCE_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .flatten();

    if prune && ext != "ogg" {
        bail!("--prune only supports OGG encoders (`native`/`ffmpeg`) to avoid deleting runtime .ogg assets");
    }
    if prune && clip_filter.is_some() {
        eprintln!("[prune] skipped because --clip filter is set");
    }

    // Pre-flight check provider vs resource compatibility for every selected pack BEFORE checking
    // API credentials or spending any calls so `--pack all` never fails halfway through.
    let packs = selection.resolve();
    for &pack_id in &packs {
        if matches!(provider_kind, ProviderKind::DoubaoV1) {
            bail!("doubao-v1 is legacy/deprecated; use `--provider doubao-3` for Chinese packs or `--pack pro-nav-en --provider doubao-v3` for English");
        }
        if pack_id == VoicePackId::ProNavEn && matches!(provider_kind, ProviderKind::Doubao3) {
            bail!("pro_nav_en uses Seed-TTS 2.0; run Chinese packs with `--provider doubao-3` and English with `--pack pro-nav-en --provider doubao-v3`");
        }
        if matches!(pack_id, VoicePackId::ProNav | VoicePackId::MemeCopilot)
            && matches!(provider_kind, ProviderKind::DoubaoV3)
        {
            bail!("{} uses Seed-TTS 3.0; run Chinese packs with `--provider doubao-3` and English with `--pack pro-nav-en --provider doubao-v3`", pack_id.as_str());
        }
        let manifest = load_manifest(assets.join("voicepacks").join(pack_id.as_str()).join("manifest.toml"))?;
        let effective_res = resource_id_override
            .as_deref()
            .unwrap_or(&manifest.doubao.resource_id);
        validate_doubao_voice_resource(effective_res, &manifest.doubao.voice_type)
            .map_err(|err| anyhow::anyhow!("{}: {err}", pack_id.as_str()))?;
    }

    let provider = if dry_run {
        None
    } else {
        Some(Arc::new(
            ActiveProvider::from_env(provider_kind).map_err(|e| anyhow::anyhow!(e))?,
        ))
    };

    for pack_id in packs {
        let pack_dir = assets.join("voicepacks").join(pack_id.as_str());
        let manifest_path = pack_dir.join("manifest.toml");
        let lock_path = pack_dir.join("build_lock.json");
        let clips_dir = pack_dir.join("clips");
        let manifest = load_manifest(&manifest_path)?;
        let dsp_hash = compute_dsp_profile_hash(&manifest.dsp);
        let lock = Arc::new(Mutex::new(BuildLock::load_or_empty(
            &lock_path,
            pack_id.as_str(),
            &dsp_hash,
        )));

        let mut valid_files = HashSet::new();
        let mut valid_token_files = HashSet::new();
        let mut valid_lock_keys = HashSet::new();
        let mut jobs = Vec::new();
        let effective_provider_id = provider
            .as_ref()
            .map_or_else(|| provider_kind.id_str(), |p| p.id_str());

        let mut matched_filter = false;
        for entry in &manifest.clips {
            if let Some(filter) = clip_filter {
                if entry.id.as_str() != filter {
                    continue;
                }
                matched_filter = true;
            }
            for (variant_index, text) in entry.variants.iter().enumerate() {
                let rel_path = format!("clips/{}_v{variant_index}.{ext}", entry.id.as_str());
                valid_files.insert(rel_path.clone());
                let out_path = pack_dir.join(&rel_path);
                let speed_ratio = entry.speed_ratio.unwrap_or(manifest.doubao.speed_ratio);
                let emotion = entry
                    .emotion
                    .as_deref()
                    .unwrap_or(manifest.doubao.emotion.as_str())
                    .to_string();
                let emotion_scale = entry.emotion_scale.or(manifest.doubao.emotion_scale);
                let key = lock_key(entry.id.as_str(), variant_index);
                valid_lock_keys.insert(key.clone());
                let effective_resource_id = resource_id_override
                    .as_deref()
                    .unwrap_or(&manifest.doubao.resource_id);
                let source_hash = compute_source_hash(&SourceHashInput {
                    provider_id: effective_provider_id,
                    resource_id: effective_resource_id,
                    voice_type: &manifest.doubao.voice_type,
                    speed_ratio,
                    emotion: &emotion,
                    emotion_scale,
                    loudness_rate: manifest.doubao.loudness_rate,
                    sample_rate: manifest.doubao.sample_rate,
                    dsp_profile_hash: &dsp_hash,
                    text,
                });

                if !force && lock.lock().await.is_fresh(&key, &source_hash, &out_path) {
                    continue;
                }

                jobs.push((
                    key,
                    rel_path,
                    out_path,
                    source_hash,
                    manifest.dsp.clone(),
                    SynthParams {
                        pack_id: pack_id.as_str().to_string(),
                        clip_id: entry.id.as_str().to_string(),
                        variant_index,
                        text: text.trim().to_string(),
                        voice_type: manifest.doubao.voice_type.clone(),
                        resource_id: effective_resource_id.to_string(),
                        cluster: manifest.doubao.cluster.clone(),
                        speed_ratio,
                        loudness_rate: manifest.doubao.loudness_rate,
                        emotion: (!emotion.is_empty()).then_some(emotion),
                        emotion_scale,
                        sample_rate: manifest.doubao.sample_rate,
                    },
                ));
            }
        }

        for tok in &manifest.tokens {
            if let Some(filter) = clip_filter {
                if tok.id.as_str() != filter {
                    continue;
                }
                matched_filter = true;
            }
            let rel_path = format!("tokens/{}.{ext}", tok.id.as_str());
            valid_token_files.insert(rel_path.clone());
            let out_path = pack_dir.join(&rel_path);
            let speed_ratio = tok.speed_ratio.unwrap_or(manifest.doubao.speed_ratio);
            let emotion = manifest.doubao.emotion.clone();
            let emotion_scale = manifest.doubao.emotion_scale;
            let key = format!("tok:{}", tok.id.as_str());
            valid_lock_keys.insert(key.clone());
            let effective_resource_id = resource_id_override
                .as_deref()
                .unwrap_or(&manifest.doubao.resource_id);
            let source_hash = compute_source_hash(&SourceHashInput {
                provider_id: effective_provider_id,
                resource_id: effective_resource_id,
                voice_type: &manifest.doubao.voice_type,
                speed_ratio,
                emotion: &emotion,
                emotion_scale,
                loudness_rate: manifest.doubao.loudness_rate,
                sample_rate: manifest.doubao.sample_rate,
                dsp_profile_hash: &dsp_hash,
                text: &tok.text,
            });

            if !force && lock.lock().await.is_fresh(&key, &source_hash, &out_path) {
                continue;
            }

            jobs.push((
                key,
                rel_path,
                out_path,
                source_hash,
                manifest.dsp.clone(),
                SynthParams {
                    pack_id: pack_id.as_str().to_string(),
                    clip_id: tok.id.as_str().to_string(),
                    variant_index: 0,
                    text: tok.text.trim().to_string(),
                    voice_type: manifest.doubao.voice_type.clone(),
                    resource_id: effective_resource_id.to_string(),
                    cluster: manifest.doubao.cluster.clone(),
                    speed_ratio,
                    loudness_rate: manifest.doubao.loudness_rate,
                    emotion: (!emotion.is_empty()).then_some(emotion),
                    emotion_scale,
                    sample_rate: manifest.doubao.sample_rate,
                },
            ));
        }

        if let Some(filter) = clip_filter {
            if !matched_filter {
                bail!("--clip `{filter}` did not match any clip or token in {}", pack_id.as_str());
            }
        }

        println!(
            "[build] {} | provider={} | encoder={} | pending={} | dry_run={}",
            pack_id.as_str(),
            provider_kind.id_str(),
            ext,
            jobs.len(),
            dry_run
        );

        if dry_run {
            continue;
        }

        let provider = provider.as_ref().expect("provider initialized when not dry_run");
        let sem = Arc::new(Semaphore::new(concurrency));
        let mut handles = Vec::with_capacity(jobs.len());

        for (key, rel_path, out_path, source_hash, dsp_cfg, params) in jobs {
            let sem = Arc::clone(&sem);
            let provider = Arc::clone(provider);
            let limiter = limiter.clone();
            let lock = Arc::clone(&lock);
            let lock_path = lock_path.clone();
            let pack_name = pack_id.as_str().to_string();

            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.context("semaphore closed")?;
                let raw_pcm = provider
                    .synthesize_with_retry(&params, &limiter)
                    .await
                    .map_err(|e| anyhow::anyhow!("{pack_name}/{key}: {e}"))?;

                let dsp = process_pcm_i16(&raw_pcm, params.sample_rate, &dsp_cfg);
                let encoded = encode_audio(
                    &dsp.samples,
                    params.sample_rate,
                    dsp_cfg.vorbis_quality,
                    encoder,
                )?;
                let output_sha256 = crate::lock::sha256_hex(&encoded);
                let file_bytes = encoded.len() as u64;
                write_bytes_atomic(&out_path, &encoded)?;

                let entry = LockEntry {
                    clip_id: params.clip_id,
                    variant_index: params.variant_index,
                    source_hash,
                    rel_path,
                    output_sha256,
                    text_chars: params.text.chars().count(),
                    duration_ms: dsp.duration_ms,
                    measured_lufs: dsp.measured_lufs,
                    true_peak_dbtp: dsp.true_peak_dbtp,
                    file_bytes,
                    synthesized_at: unix_timestamp_iso(),
                };

                let mut guard = lock.lock().await;
                guard.entries.insert(key, entry);
                guard.save_atomic(&lock_path)?;
                Ok::<(), anyhow::Error>(())
            }));
        }

        for h in handles {
            h.await??;
        }

        if prune && clip_filter.is_none() {
            if clips_dir.exists() {
                for item in fs::read_dir(&clips_dir)? {
                    let item = item?;
                    let name = item.file_name();
                    let rel = format!("clips/{}", name.to_string_lossy());
                    if !valid_files.contains(&rel) {
                        match fs::remove_file(item.path()) {
                            Ok(()) => println!("[prune] removed {}", item.path().display()),
                            Err(err) => eprintln!(
                                "[prune][ERR] failed to remove {}: {err}",
                                item.path().display()
                            ),
                        }
                    }
                }
            }
            let tokens_dir = pack_dir.join("tokens");
            if tokens_dir.exists() {
                for item in fs::read_dir(&tokens_dir)? {
                    let item = item?;
                    let name = item.file_name();
                    let rel = format!("tokens/{}", name.to_string_lossy());
                    if !valid_token_files.contains(&rel) {
                        match fs::remove_file(item.path()) {
                            Ok(()) => println!("[prune] removed {}", item.path().display()),
                            Err(err) => eprintln!(
                                "[prune][ERR] failed to remove {}: {err}",
                                item.path().display()
                            ),
                        }
                    }
                }
            }
            // Drop stale lock entries matching pruned clips/tokens so build_lock.json stays clean.
            let mut guard = lock.lock().await;
            let before = guard.entries.len();
            guard.entries.retain(|k, _| valid_lock_keys.contains(k));
            let removed = before.saturating_sub(guard.entries.len());
            if removed > 0 {
                guard.save_atomic(&lock_path)?;
                println!("[prune] removed {removed} stale lock entr(y/ies) from {}", lock_path.display());
            }
        }
    }

    Ok(())
}

fn cmd_audition(assets: &Path, pack: VoicePackId, clip: &str, variant: usize) -> Result<()> {
    let clip_id: ClipId = clip
        .parse()
        .with_context(|| format!("invalid ClipId `{clip}` (expected canonical snake_case id)"))?;
    let path = assets
        .join("voicepacks")
        .join(pack.as_str())
        .join("clips")
        .join(format!("{}_v{variant}.ogg", clip_id.as_str()));
    let file = fs::File::open(&path)
        .with_context(|| format!("failed to open clip for audition: {}", path.display()))?;
    let decoder = Decoder::new(std::io::BufReader::new(file))
        .with_context(|| format!("failed to decode {}", path.display()))?;
    let mut stream = OutputStreamBuilder::open_default_stream()
        .context("failed to open default audio output device")?;
    stream.log_on_drop(false);
    let sink = Sink::connect_new(stream.mixer());
    sink.append(decoder);
    sink.sleep_until_end();
    Ok(())
}

fn unix_timestamp_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_unix_iso8601(secs)
}

fn format_unix_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;

    // Howard Hinnant's civil_from_days (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_unix_iso8601_handles_epoch_and_leap_day() {
        assert_eq!(format_unix_iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_iso8601(1_709_164_800), "2024-02-29T00:00:00Z");
    }
}
