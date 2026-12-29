use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::Sender;
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, Source};
use tj_core::{ClipId, EarconKind, Priority, SpeechToken, VoicePackId};

use crate::earcon_synth::{earcon_file_name, synthesize_earcon_pcm, EARCON_SAMPLE_RATE};
use crate::manifest::{load_manifest, ManifestError, VoicePackManifest};

/// Pre-decoded mono/stereo `f32` PCM clip kept in RAM for sub-10ms P0/earcon start latency.
#[derive(Debug, Clone)]
pub struct PcmClip {
    pub channels: u16,
    pub sample_rate: u32,
    pub samples: Arc<[f32]>,
}

impl PcmClip {
    pub fn to_samples_buffer(&self) -> SamplesBuffer {
        SamplesBuffer::new(self.channels, self.sample_rate, self.samples.to_vec())
    }

    pub fn byte_len(&self) -> usize {
        std::mem::size_of_val(self.samples.as_ref())
    }

    /// Exact playback duration of the decoded PCM buffer.
    pub fn duration(&self) -> Duration {
        let channels = u64::from(self.channels.max(1));
        let frames = self.samples.len() as u64 / channels;
        Duration::from_secs_f64(frames as f64 / f64::from(self.sample_rate.max(1)))
    }
}

/// Hybrid RAM representation: Earcons + P0 clips are pre-decoded PCM; P1–P3 stay compressed OGG.
#[derive(Debug, Clone)]
pub enum CachedVariant {
    Pcm(PcmClip),
    CompressedOgg(Arc<[u8]>),
}

impl CachedVariant {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Pcm(pcm) => pcm.byte_len(),
            Self::CompressedOgg(bytes) => bytes.len(),
        }
    }
}

/// Pre-loaded earcon set (disk `.ogg` if available, else procedural royalty-free synthesis).
#[derive(Debug, Clone)]
pub struct LoadedEarcons {
    pub alarm: PcmClip,
    pub alert: PcmClip,
    pub chime: PcmClip,
}

impl LoadedEarcons {
    pub fn get(&self, kind: EarconKind) -> &PcmClip {
        match kind {
            EarconKind::Alarm => &self.alarm,
            EarconKind::Alert => &self.alert,
            EarconKind::Chime => &self.chime,
        }
    }

    pub fn ram_bytes(&self) -> usize {
        self.alarm.byte_len() + self.alert.byte_len() + self.chime.byte_len()
    }
}

/// Upper bound on cached token-splice PCM buffers per loaded voicepack (FIFO eviction).
pub const MAX_TOKEN_CONCAT_CACHE: usize = 16;
const MAX_TOKEN_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound on decoded PCM samples (~30 s stereo @ 48 kHz ≈ 11.5 MB) to block OGG bombs.
const MAX_DECODED_SAMPLES: usize = 30 * 2 * 48_000;
const MAX_SAMPLE_RATE: u32 = 192_000;

/// Fully loaded single voicepack ready for atomic swap on the audio thread.
#[derive(Debug)]
pub struct LoadedVoicePack {
    pub pack_id: VoicePackId,
    pub manifest: VoicePackManifest,
    pub clips: HashMap<ClipId, Vec<CachedVariant>>,
    pub tokens: HashMap<SpeechToken, CachedVariant>,
    pub ram_bytes: usize,
    pub missing_clips_count: usize,
    /// Manifest speech tokens whose `.ogg` is missing or failed to decode.
    pub missing_tokens_count: usize,
    /// Small FIFO cache of spliced token sequences so repeated dynamic lines do not re-mix
    /// PCM on the audio thread every playback (see [`Self::concat_tokens`]).
    pub(crate) token_cache: Mutex<Vec<(Vec<SpeechToken>, PcmClip)>>,
    pub(crate) token_cache_bytes: AtomicUsize,
}

impl LoadedVoicePack {
    pub fn variant_count(&self, clip: ClipId) -> usize {
        self.clips.get(&clip).map_or(0, Vec::len)
    }

    pub fn get_variant(&self, clip: ClipId, index: usize) -> Option<&CachedVariant> {
        self.clips.get(&clip).and_then(|v| v.get(index))
    }

    /// Total cached RAM including lazily decoded token-splice PCM buffers.
    pub fn total_ram_bytes(&self) -> usize {
        self.ram_bytes + self.token_cache_bytes.load(Ordering::Relaxed)
    }

    /// Resolves a single zero-seam sentence clip or joins 2+ natural clauses with a soft
    /// comma pause (~`80 ms` silence).
    ///
    /// Tokens are kept compressed as OGG in RAM (~5 MB vs ~65 MB uncompressed PCM) and decoded
    /// lazily into the bounded FIFO [`Self::token_cache`] on playback.
    ///
    /// Returns `None` if `seq` is empty, any clause is absent (e.g. `meme_copilot`), fails to
    /// decode, or sample rate / channel count mismatches — allowing the caller to fall back
    /// cleanly to the full-sentence `ClipId`.
    pub fn concat_tokens(&self, seq: &[SpeechToken]) -> Option<PcmClip> {
        if seq.is_empty() || self.tokens.is_empty() {
            return None;
        }
        {
            let cache = self.token_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, pcm)) = cache.iter().find(|(key, _)| key.as_slice() == seq) {
                return Some(pcm.clone());
            }
        }
        let spliced = if seq.len() == 1 {
            let pcm = self.decode_token(&seq[0])?;
            if pcm.channels == 0 || pcm.sample_rate == 0 || pcm.samples.is_empty() {
                return None;
            }
            pcm
        } else {
            self.concat_tokens_uncached(seq)?
        };
        {
            let mut cache = self.token_cache.lock().unwrap_or_else(|e| e.into_inner());
            let new_bytes = spliced.byte_len();
            if new_bytes <= MAX_TOKEN_CACHE_BYTES
                && !cache.iter().any(|(key, _)| key.as_slice() == seq)
            {
                let mut cur_bytes: usize = cache.iter().map(|(_, p)| p.byte_len()).sum();
                while !cache.is_empty()
                    && (cache.len() >= MAX_TOKEN_CONCAT_CACHE
                        || cur_bytes.saturating_add(new_bytes) > MAX_TOKEN_CACHE_BYTES)
                {
                    let (_, removed) = cache.remove(0);
                    cur_bytes = cur_bytes.saturating_sub(removed.byte_len());
                }
                cache.push((seq.to_vec(), spliced.clone()));
                cur_bytes = cur_bytes.saturating_add(new_bytes);
                self.token_cache_bytes.store(cur_bytes, Ordering::Relaxed);
            }
        }
        Some(spliced)
    }

    fn decode_token(&self, tok: &SpeechToken) -> Option<PcmClip> {
        match self.tokens.get(tok)? {
            CachedVariant::Pcm(pcm) => {
                (!pcm.samples.is_empty() && pcm.channels > 0 && pcm.sample_rate > 0)
                    .then(|| pcm.clone())
            }
            CachedVariant::CompressedOgg(bytes) => match decode_audio_bytes_to_pcm(bytes) {
                Ok(pcm)
                    if pcm.channels > 0
                        && pcm.sample_rate > 0
                        && pcm.samples.len() >= pcm.channels as usize =>
                {
                    Some(pcm)
                }
                Ok(_) => {
                    tracing::warn!(token = tok.as_str(), "speech token decoded to zero frames");
                    None
                }
                Err(err) => {
                    tracing::warn!(
                        token = tok.as_str(),
                        %err,
                        "failed to decode speech token; falling back to clip"
                    );
                    None
                }
            },
        }
    }

    fn concat_tokens_uncached(&self, seq: &[SpeechToken]) -> Option<PcmClip> {
        const CLAUSE_PAUSE_MS: usize = 80;

        let mut parts: Vec<PcmClip> = Vec::with_capacity(seq.len());
        let mut channels = 0u16;
        let mut sample_rate = 0u32;
        let mut total_samples = 0usize;
        for (idx, tok) in seq.iter().enumerate() {
            let clip = self.decode_token(tok)?;
            if idx == 0 {
                channels = clip.channels;
                sample_rate = clip.sample_rate;
            } else if clip.channels != channels || clip.sample_rate != sample_rate {
                return None;
            }
            total_samples += clip.samples.len();
            parts.push(clip);
        }
        let gap_samples = ((sample_rate as usize * CLAUSE_PAUSE_MS) / 1000) * channels as usize;
        total_samples += gap_samples * parts.len().saturating_sub(1);

        let mut out: Vec<f32> = Vec::with_capacity(total_samples);
        for (idx, clip) in parts.iter().enumerate() {
            if idx > 0 && gap_samples > 0 {
                out.resize(out.len() + gap_samples, 0.0);
            }
            out.extend_from_slice(&clip.samples);
        }

        Some(PcmClip {
            channels,
            sample_rate,
            samples: Arc::from(out),
        })
    }
}

/// Validates that encoded audio bytes are non-empty, expose a valid header, and decode at least
/// one sample (catches truncated-after-header `.ogg` files during pack load).
pub fn validate_audio_bytes_header(bytes: &Arc<[u8]>) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("audio file is empty".to_string());
    }
    let mut decoder =
        Decoder::new(Cursor::new(Arc::clone(bytes))).map_err(|e| format!("decode failed: {e}"))?;
    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();
    if channels == 0 || sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return Err(format!(
            "invalid audio format: channels={channels}, sample_rate={sample_rate}"
        ));
    }
    if decoder.next().is_none() {
        return Err("audio file decoded zero samples".to_string());
    }
    Ok(())
}

/// Decode encoded audio bytes (`.ogg` Vorbis) into a [`PcmClip`].
pub fn decode_audio_bytes_to_pcm(bytes: &[u8]) -> Result<PcmClip, String> {
    decode_audio_arc_to_pcm(Arc::from(bytes))
}

/// Decode shared encoded audio bytes (`.ogg` Vorbis) without copying the compressed buffer.
pub fn decode_audio_arc_to_pcm(bytes: Arc<[u8]>) -> Result<PcmClip, String> {
    let cursor = Cursor::new(bytes);
    let decoder = Decoder::new(cursor).map_err(|e| format!("decode failed: {e}"))?;
    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();
    if channels == 0 || sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return Err(format!(
            "invalid audio format: channels={channels}, sample_rate={sample_rate}"
        ));
    }
    let samples: Vec<f32> = decoder.take(MAX_DECODED_SAMPLES + 1).collect();
    if samples.is_empty() {
        return Err("decoded audio buffer is empty".to_string());
    }
    if samples.len() > MAX_DECODED_SAMPLES {
        return Err("decoded audio exceeded safety sample limit".to_string());
    }
    if !samples.len().is_multiple_of(channels as usize) {
        return Err("decoded audio sample count not aligned to channel count".to_string());
    }
    Ok(PcmClip {
        channels,
        sample_rate,
        samples: Arc::from(samples),
    })
}

/// Load `assets/earcons/*.ogg`, falling back to deterministic procedural synthesis if absent.
pub fn load_earcons(assets_root: &Path) -> LoadedEarcons {
    let load_one = |kind: EarconKind| -> PcmClip {
        let path = assets_root.join("earcons").join(earcon_file_name(kind));
        if let Ok(bytes) = fs::read(&path) {
            match decode_audio_bytes_to_pcm(&bytes) {
                Ok(pcm) => return pcm,
                Err(err) => tracing::warn!(
                    path = %path.display(),
                    %err,
                    "failed to decode earcon asset; falling back to procedural synth"
                ),
            }
        }
        PcmClip {
            channels: 1,
            sample_rate: EARCON_SAMPLE_RATE,
            samples: Arc::from(synthesize_earcon_pcm(kind, EARCON_SAMPLE_RATE)),
        }
    };

    LoadedEarcons {
        alarm: load_one(EarconKind::Alarm),
        alert: load_one(EarconKind::Alert),
        chime: load_one(EarconKind::Chime),
    }
}

/// Loads voicepack manifests and audio assets from disk with hybrid RAM caching.
#[derive(Debug, Clone)]
pub struct VoicePackLoader {
    assets_root: PathBuf,
}

impl VoicePackLoader {
    pub fn new(assets_root: impl Into<PathBuf>) -> Self {
        Self {
            assets_root: assets_root.into(),
        }
    }

    pub fn assets_root(&self) -> &Path {
        &self.assets_root
    }

    pub fn pack_dir(&self, pack: VoicePackId) -> PathBuf {
        self.assets_root.join("voicepacks").join(pack.as_str())
    }

    pub fn pack_manifest_path(&self, pack: VoicePackId) -> PathBuf {
        self.pack_dir(pack).join("manifest.toml")
    }

    pub fn clip_path(&self, pack: VoicePackId, clip: ClipId, variant_idx: usize) -> PathBuf {
        self.pack_dir(pack)
            .join("clips")
            .join(format!("{}_v{variant_idx}.ogg", clip.as_str()))
    }

    pub fn token_path(&self, pack: VoicePackId, token: &SpeechToken) -> PathBuf {
        self.pack_dir(pack)
            .join("tokens")
            .join(format!("{}.ogg", token.as_str()))
    }

    /// Synchronously load one voicepack (`manifest.toml` + hybrid PCM/OGG RAM cache).
    pub fn load_pack(&self, pack: VoicePackId) -> Result<Arc<LoadedVoicePack>, ManifestError> {
        let manifest_path = self.pack_manifest_path(pack);
        let manifest = load_manifest(&manifest_path)?;
        let mut clips = HashMap::with_capacity(manifest.clips.len());
        let mut ram_bytes = 0usize;
        let mut missing_clips_count = 0usize;

        for entry in &manifest.clips {
            let is_p0 = entry.id.policy().priority == Priority::P0Critical;
            let mut loaded_variants = Vec::with_capacity(entry.variants.len());

            for variant_idx in 0..entry.variants.len() {
                let path = self.clip_path(pack, entry.id, variant_idx);
                let bytes = match fs::read(&path) {
                    Ok(b) => b,
                    Err(_) => {
                        tracing::debug!(path = %path.display(), "voice clip file missing");
                        continue;
                    }
                };
                let variant = if is_p0 {
                    match decode_audio_bytes_to_pcm(&bytes) {
                        Ok(pcm) => CachedVariant::Pcm(pcm),
                        Err(err) => {
                            tracing::warn!(
                                path = %path.display(),
                                %err,
                                "failed to pre-decode P0 clip; skipping corrupt variant"
                            );
                            continue;
                        }
                    }
                } else {
                    let shared: Arc<[u8]> = Arc::from(bytes);
                    if let Err(err) = validate_audio_bytes_header(&shared) {
                        tracing::warn!(
                            path = %path.display(),
                            %err,
                            "corrupt or empty voice clip; skipping variant"
                        );
                        continue;
                    }
                    CachedVariant::CompressedOgg(shared)
                };
                ram_bytes += variant.byte_len();
                loaded_variants.push(variant);
            }

            if loaded_variants.is_empty() {
                missing_clips_count += 1;
            }
            clips.insert(entry.id, loaded_variants);
        }

        let mut tokens = HashMap::with_capacity(manifest.tokens.len());
        let mut missing_tokens_count = 0usize;
        for tok in &manifest.tokens {
            let path = self.token_path(pack, &tok.id);
            let Ok(bytes) = fs::read(&path) else {
                tracing::debug!(path = %path.display(), "speech token file missing");
                missing_tokens_count += 1;
                continue;
            };
            let shared: Arc<[u8]> = Arc::from(bytes);
            if let Err(err) = validate_audio_bytes_header(&shared) {
                tracing::warn!(path = %path.display(), %err, "speech token file is empty or corrupt");
                missing_tokens_count += 1;
                continue;
            }
            ram_bytes += shared.len();
            tokens.insert(tok.id.clone(), CachedVariant::CompressedOgg(shared));
        }

        tracing::info!(
            pack = pack.as_str(),
            loaded_clips = clips.len().saturating_sub(missing_clips_count),
            loaded_tokens = tokens.len(),
            missing_clips_count,
            missing_tokens_count,
            ram_bytes,
            "voicepack loaded"
        );

        Ok(Arc::new(LoadedVoicePack {
            pack_id: pack,
            manifest,
            clips,
            tokens,
            ram_bytes,
            missing_clips_count,
            missing_tokens_count,
            token_cache: Mutex::new(Vec::new()),
            token_cache_bytes: AtomicUsize::new(0),
        }))
    }

    /// Load a single clip variant from disk (used for cross-pack `AuditionClip`).
    pub fn load_single_clip_variant(
        &self,
        pack: VoicePackId,
        clip: ClipId,
        variant_idx: usize,
    ) -> Option<CachedVariant> {
        let path = self.clip_path(pack, clip, variant_idx);
        let bytes = fs::read(&path).ok()?;
        Some(CachedVariant::CompressedOgg(Arc::from(bytes)))
    }

    /// Spawn a short-lived background OS thread to load `pack` without blocking audio playback.
    pub fn spawn_pack_load(
        &self,
        pack: VoicePackId,
        generation: u64,
        tx: Sender<(u64, Result<Arc<LoadedVoicePack>, String>)>,
    ) {
        let loader = self.clone();
        let tx_bg = tx.clone();
        let spawn_res = std::thread::Builder::new()
            .name(format!("tj-pack-load-{}", pack.as_str()))
            .spawn(move || {
                let result = loader.load_pack(pack).map_err(|e| e.to_string());
                let _ = tx_bg.send((generation, result));
            });
        if let Err(err) = spawn_res {
            let _ = tx.send((
                generation,
                Err(format!("failed to spawn pack loader thread: {err}")),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{DoubaoPackConfig, DspConfig, PackMeta};

    fn dummy_pack(tokens: HashMap<SpeechToken, CachedVariant>) -> LoadedVoicePack {
        LoadedVoicePack {
            pack_id: VoicePackId::ProNav,
            manifest: VoicePackManifest {
                schema_version: 1,
                pack: PackMeta {
                    id: VoicePackId::ProNav,
                    name: "test".to_string(),
                    description: String::new(),
                    version: 1,
                    language: "zh-CN".to_string(),
                },
                doubao: DoubaoPackConfig {
                    api_version: "v3.0".to_string(),
                    resource_id: "seed-tts-3.0".to_string(),
                    cluster: "volcano_tts".to_string(),
                    voice_type: "test".to_string(),
                    sample_rate: 24_000,
                    speed_ratio: 1.0,
                    loudness_rate: 0,
                    emotion: String::new(),
                    emotion_scale: None,
                },
                dsp: DspConfig::default(),
                clips: Vec::new(),
                tokens: Vec::new(),
            },
            clips: HashMap::new(),
            tokens,
            ram_bytes: 0,
            missing_clips_count: 0,
            missing_tokens_count: 0,
            token_cache: Mutex::new(Vec::new()),
            token_cache_bytes: AtomicUsize::new(0),
        }
    }

    #[test]
    fn concat_tokens_joins_clauses_with_pause_and_falls_back_on_missing() {
        let sr = 24_000u32;
        let tok_len = 2_400usize; // 100 ms per synthetic clause
        let make_clip = |val: f32| {
            CachedVariant::Pcm(PcmClip {
                channels: 1,
                sample_rate: sr,
                samples: Arc::from(vec![val; tok_len]),
            })
        };

        let apt4 = SpeechToken::new("apt_4");
        let clear = SpeechToken::new("brief_clear");
        let spd = SpeechToken::new("spd_ok_400");
        let missing = SpeechToken::new("brief_storm");

        let mut tokens = HashMap::new();
        tokens.insert(apt4.clone(), make_clip(0.4));
        tokens.insert(clear.clone(), make_clip(-0.3));
        tokens.insert(spd.clone(), make_clip(0.5));
        let pack = dummy_pack(tokens);

        // Single zero-seam sentence caches decoded PCM and returns same Arc on repeat
        let single = pack.concat_tokens(std::slice::from_ref(&spd)).expect("single sentence");
        assert_eq!(single.samples.len(), tok_len);
        let single_cached = pack.concat_tokens(std::slice::from_ref(&spd)).expect("cached single");
        assert!(Arc::ptr_eq(&single.samples, &single_cached.samples));
        assert_eq!(pack.token_cache.lock().unwrap().len(), 1);

        // Two-clause briefing inserts an 80 ms silence pause (1920 samples @ 24 kHz mono)
        let seq = [apt4.clone(), clear.clone()];
        let merged = pack.concat_tokens(&seq).expect("both clauses present");
        let gap = (sr as usize * 80) / 1000;
        assert_eq!(merged.channels, 1);
        assert_eq!(merged.sample_rate, sr);
        assert_eq!(merged.samples.len(), tok_len * 2 + gap);
        assert!(merged.samples[tok_len..tok_len + gap].iter().all(|&s| s == 0.0));

        // Second request for the same 2-clause sequence hits the bounded splice cache
        let cached = pack.concat_tokens(&seq).expect("cached splice");
        assert!(Arc::ptr_eq(&merged.samples, &cached.samples));
        assert_eq!(pack.token_cache.lock().unwrap().len(), 2);
        for n in 2..=24usize {
            let repeated = vec![apt4.clone(); n];
            assert!(pack.concat_tokens(&repeated).is_some());
        }
        assert!(pack.token_cache.lock().unwrap().len() <= MAX_TOKEN_CONCAT_CACHE);

        // Missing clause returns None -> caller cleanly falls back to ClipId
        assert!(pack.concat_tokens(&[apt4, missing]).is_none());
        assert!(pack.concat_tokens(&[]).is_none());

        // Empty token map (e.g. meme_copilot) returns None
        let empty = dummy_pack(HashMap::new());
        assert!(empty.concat_tokens(&seq).is_none());
    }
}
