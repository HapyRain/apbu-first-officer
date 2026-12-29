use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tj_audio::DspConfig;

pub const BUILD_LOCK_SCHEMA_VERSION: u32 = 1;
pub const DSP_VERSION: &str = "v2";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildLock {
    pub schema_version: u32,
    pub pack_id: String,
    pub generator_version: String,
    pub dsp_profile_hash: String,
    pub entries: BTreeMap<String, LockEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LockEntry {
    pub clip_id: String,
    pub variant_index: usize,
    pub source_hash: String,
    pub rel_path: String,
    pub output_sha256: String,
    pub text_chars: usize,
    pub duration_ms: u32,
    pub measured_lufs: f32,
    pub true_peak_dbtp: f32,
    pub file_bytes: u64,
    pub synthesized_at: String,
}

#[derive(Debug, Clone)]
pub struct SourceHashInput<'a> {
    pub provider_id: &'a str,
    pub resource_id: &'a str,
    pub voice_type: &'a str,
    pub speed_ratio: f32,
    pub emotion: &'a str,
    pub emotion_scale: Option<u8>,
    pub loudness_rate: i32,
    pub sample_rate: u32,
    pub dsp_profile_hash: &'a str,
    pub text: &'a str,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn compute_dsp_profile_hash(dsp: &DspConfig) -> String {
    let canonical = format!(
        "{}\x1f{:x}\x1f{:x}\x1f{:x}\x1f{:x}\x1f{}\x1f{}\x1f{}\x1f{:x}",
        DSP_VERSION,
        dsp.target_lufs.to_bits(),
        dsp.true_peak_dbtp.to_bits(),
        dsp.trim_lead_threshold_db.to_bits(),
        dsp.trim_trail_threshold_db.to_bits(),
        dsp.lead_pad_ms,
        dsp.trail_pad_ms,
        dsp.codec,
        dsp.vorbis_quality.to_bits(),
    );
    sha256_hex(canonical.as_bytes())
}

pub fn compute_source_hash(input: &SourceHashInput<'_>) -> String {
    let scale = input
        .emotion_scale
        .map_or_else(String::new, |v| v.to_string());
    let canonical = format!(
        "v2\x1f{}\x1f{}\x1f{}\x1f{:x}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
        input.provider_id,
        input.resource_id,
        input.voice_type,
        input.speed_ratio.to_bits(),
        input.emotion,
        scale,
        input.loudness_rate,
        input.sample_rate,
        DSP_VERSION,
        input.dsp_profile_hash,
        input.text.trim(),
    );
    sha256_hex(canonical.as_bytes())
}

pub fn lock_key(clip_id: &str, variant_index: usize) -> String {
    format!("{clip_id}#{variant_index}")
}

/// Atomically write bytes to `path` via a sibling `.tmp` file + rename (crash-safe resume).
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    let pid = std::process::id();
    let tmp = path.with_extension(
        path.extension()
            .and_then(|e| e.to_str())
            .map_or_else(|| format!("{pid}.tmp"), |e| format!("{e}.{pid}.tmp")),
    );
    let write_result = (|| -> Result<()> {
        let mut file = fs::File::create(&tmp)
            .with_context(|| format!("failed to create temp file {}", tmp.display()))?;
        file.write_all(bytes)
            .with_context(|| format!("failed to write temp file {}", tmp.display()))?;
        file.sync_all()
            .with_context(|| format!("failed to sync temp file {}", tmp.display()))?;
        drop(file);
        fs::rename(&tmp, path).with_context(|| {
            format!("failed to rename {} -> {}", tmp.display(), path.display())
        })?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_result
}

impl BuildLock {
    pub fn empty(pack_id: &str, dsp_profile_hash: String) -> Self {
        Self {
            schema_version: BUILD_LOCK_SCHEMA_VERSION,
            pack_id: pack_id.to_string(),
            generator_version: env!("CARGO_PKG_VERSION").to_string(),
            dsp_profile_hash,
            entries: BTreeMap::new(),
        }
    }

    pub fn load_or_empty(path: &Path, pack_id: &str, dsp_profile_hash: &str) -> Self {
        match fs::read_to_string(path) {
            Ok(raw) => match serde_json::from_str::<Self>(&raw) {
                Ok(mut lock)
                    if lock.schema_version == BUILD_LOCK_SCHEMA_VERSION
                        && lock.pack_id == pack_id =>
                {
                    // Keep the header in sync with the active DSP profile and generator version.
                    lock.dsp_profile_hash = dsp_profile_hash.to_string();
                    lock.generator_version = env!("CARGO_PKG_VERSION").to_string();
                    return lock;
                }
                Ok(lock) => {
                    tracing::warn!(
                        path = %path.display(),
                        found_schema = lock.schema_version,
                        expected_schema = BUILD_LOCK_SCHEMA_VERSION,
                        "build lock schema mismatch; starting fresh"
                    );
                }
                Err(err) => {
                    tracing::warn!(
                        path = %path.display(),
                        %err,
                        "build lock file is corrupt; starting fresh"
                    );
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    %err,
                    "failed to read build lock file; starting fresh"
                );
            }
        }
        Self::empty(pack_id, dsp_profile_hash.to_string())
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_vec_pretty(self).context("failed to serialize build_lock.json")?;
        write_bytes_atomic(path, &json)
    }

    /// Returns `true` only when lock entry matches `source_hash` AND on-disk file matches SHA-256.
    pub fn is_fresh(&self, key: &str, source_hash: &str, file_path: &Path) -> bool {
        let Some(entry) = self.entries.get(key) else {
            return false;
        };
        if entry.source_hash != source_hash {
            return false;
        }
        let Ok(disk_bytes) = fs::read(file_path) else {
            return false;
        };
        sha256_hex(&disk_bytes) == entry.output_sha256
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input<'a>(provider_id: &'a str, text: &'a str) -> SourceHashInput<'a> {
        SourceHashInput {
            provider_id,
            resource_id: "seed-tts-2.0",
            voice_type: "zh_female_vv_uranus_bigtts",
            speed_ratio: 1.15,
            emotion: "angry",
            emotion_scale: Some(5),
            loudness_rate: 0,
            sample_rate: 24_000,
            dsp_profile_hash: "abc123",
            text,
        }
    }

    #[test]
    fn source_hash_is_deterministic_and_differentiates_provider_and_text() {
        let h1 = compute_source_hash(&sample_input("stub", "高度太低，快拉起！"));
        let h2 = compute_source_hash(&sample_input("stub", "  高度太低，快拉起！  "));
        let h3 = compute_source_hash(&sample_input("doubao-v3", "高度太低，快拉起！"));
        let h4 = compute_source_hash(&sample_input("stub", "高度过低，立即拉起！"));

        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h1, h4);
        assert_eq!(h1.len(), 64);
    }

    #[test]
    fn build_lock_atomic_roundtrip_and_freshness_check() {
        let dir = std::env::temp_dir().join(format!("tj_voicegen_lock_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let lock_path = dir.join("build_lock.json");
        let clip_path = dir.join("clips").join("gpws_pull_up_v0.ogg");
        let content = b"fake-ogg-bytes";
        write_bytes_atomic(&clip_path, content).unwrap();

        let mut lock = BuildLock::empty("pro_nav", "dsp_hash".to_string());
        let key = lock_key("gpws_pull_up", 0);
        lock.entries.insert(
            key.clone(),
            LockEntry {
                clip_id: "gpws_pull_up".to_string(),
                variant_index: 0,
                source_hash: "src_hash".to_string(),
                rel_path: "clips/gpws_pull_up_v0.ogg".to_string(),
                output_sha256: sha256_hex(content),
                text_chars: 8,
                duration_ms: 1000,
                measured_lufs: -16.0,
                true_peak_dbtp: -1.0,
                file_bytes: content.len() as u64,
                synthesized_at: "2026-12-27T08:00:00Z".to_string(),
            },
        );
        lock.save_atomic(&lock_path).unwrap();

        let loaded = BuildLock::load_or_empty(&lock_path, "pro_nav", "dsp_hash");
        assert!(loaded.is_fresh(&key, "src_hash", &clip_path));
        assert!(!loaded.is_fresh(&key, "other_src_hash", &clip_path));

        let refreshed = BuildLock::load_or_empty(&lock_path, "pro_nav", "new_dsp_hash");
        assert_eq!(refreshed.dsp_profile_hash, "new_dsp_hash");
        assert!(refreshed.is_fresh(&key, "src_hash", &clip_path));

        // Tampering with disk bytes invalidates freshness.
        write_bytes_atomic(&clip_path, b"corrupted").unwrap();
        assert!(!loaded.is_fresh(&key, "src_hash", &clip_path));

        let _ = fs::remove_dir_all(&dir);
    }
}
