use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tj_core::{ClipId, SpeechToken, VoicePackId};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const MAX_VARIANTS_PER_CLIP: usize = 5;

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("failed to read manifest `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse manifest `{path}`: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },
    #[error("unsupported manifest schema_version {found}, expected {MANIFEST_SCHEMA_VERSION}")]
    UnsupportedSchemaVersion { found: u32 },
    #[error("duplicate clip id `{0}` in manifest")]
    DuplicateClipId(String),
    #[error("clip `{0}` has no variants")]
    EmptyVariants(String),
    #[error("clip `{clip}` has {count} variants, max allowed is {MAX_VARIANTS_PER_CLIP}")]
    TooManyVariants { clip: String, count: usize },
    #[error("clip `{clip}` variant #{index} is empty after trimming")]
    EmptyVariantText { clip: String, index: usize },
    #[error("duplicate speech token `{0}` in manifest")]
    DuplicateTokenId(String),
    #[error("speech token `{0}` text is empty after trimming")]
    EmptyTokenText(String),
}

/// Top-level voicepack `manifest.toml` schema (v1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePackManifest {
    pub schema_version: u32,
    pub pack: PackMeta,
    pub doubao: DoubaoPackConfig,
    #[serde(default)]
    pub dsp: DspConfig,
    pub clips: Vec<ClipEntry>,
    /// Optional speech tokens (`tokens/*.ogg`) for dynamic GaoDe-style number splicing.
    #[serde(default)]
    pub tokens: Vec<TokenEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackMeta {
    pub id: VoicePackId,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DoubaoPackConfig {
    pub api_version: String,
    pub resource_id: String,
    #[serde(default)]
    pub cluster: String,
    pub voice_type: String,
    pub sample_rate: u32,
    pub speed_ratio: f32,
    #[serde(default)]
    pub loudness_rate: i32,
    #[serde(default)]
    pub emotion: String,
    #[serde(default)]
    pub emotion_scale: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DspConfig {
    pub target_lufs: f32,
    pub true_peak_dbtp: f32,
    pub trim_lead_threshold_db: f32,
    pub trim_trail_threshold_db: f32,
    pub lead_pad_ms: u32,
    pub trail_pad_ms: u32,
    pub codec: String,
    pub vorbis_quality: f32,
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            target_lufs: -16.0,
            true_peak_dbtp: -1.0,
            trim_lead_threshold_db: -42.0,
            trim_trail_threshold_db: -48.0,
            lead_pad_ms: 8,
            trail_pad_ms: 35,
            codec: "ogg_vorbis".to_string(),
            vorbis_quality: 3.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: ClipId,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub emotion: Option<String>,
    #[serde(default)]
    pub emotion_scale: Option<u8>,
    #[serde(default)]
    pub speed_ratio: Option<f32>,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenEntry {
    pub id: SpeechToken,
    #[serde(default)]
    pub speed_ratio: Option<f32>,
    pub text: String,
}

impl VoicePackManifest {
    /// Validate schema version, uniqueness of `ClipId`s, and variant text constraints.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchemaVersion {
                found: self.schema_version,
            });
        }

        let mut seen = HashSet::with_capacity(self.clips.len());
        for entry in &self.clips {
            let id_str = entry.id.as_str();
            if !seen.insert(entry.id) {
                return Err(ManifestError::DuplicateClipId(id_str.to_string()));
            }
            if entry.variants.is_empty() {
                return Err(ManifestError::EmptyVariants(id_str.to_string()));
            }
            if entry.variants.len() > MAX_VARIANTS_PER_CLIP {
                return Err(ManifestError::TooManyVariants {
                    clip: id_str.to_string(),
                    count: entry.variants.len(),
                });
            }
            for (index, text) in entry.variants.iter().enumerate() {
                if text.trim().is_empty() {
                    return Err(ManifestError::EmptyVariantText {
                        clip: id_str.to_string(),
                        index,
                    });
                }
            }
        }

        let mut seen_tokens = HashSet::with_capacity(self.tokens.len());
        for tok in &self.tokens {
            let tok_str = tok.id.as_str();
            if !seen_tokens.insert(&tok.id) {
                return Err(ManifestError::DuplicateTokenId(tok_str.to_string()));
            }
            if tok.text.trim().is_empty() {
                return Err(ManifestError::EmptyTokenText(tok_str.to_string()));
            }
        }
        Ok(())
    }
}

/// Read, deserialize, and validate a voicepack `manifest.toml` from disk.
pub fn load_manifest(path: impl AsRef<Path>) -> Result<VoicePackManifest, ManifestError> {
    let path_ref = path.as_ref();
    let raw = fs::read_to_string(path_ref).map_err(|source| ManifestError::Io {
        path: path_ref.to_path_buf(),
        source,
    })?;
    let manifest: VoicePackManifest =
        toml::from_str(&raw).map_err(|source| ManifestError::Toml {
            path: path_ref.to_path_buf(),
            source: Box::new(source),
        })?;
    manifest.validate()?;
    Ok(manifest)
}

/// Count effective CJK/alphanumeric characters (ignoring punctuation and whitespace).
pub fn effective_char_count(text: &str) -> usize {
    text.chars().filter(|ch| ch.is_alphanumeric()).count()
}
