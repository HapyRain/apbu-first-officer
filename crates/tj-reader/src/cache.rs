//! Persistent RVA scan cache (`scan_cache.json`).
//!
//! Stores discovered `FNamePool` and `GUObjectArray` RVAs keyed by:
//! - `by_build[build_fingerprint]` (ASLR-independent across restarts of the same build)
//! - `by_pid[pid]` guarded by `process_creation_time` + `module_base` (prevents OS PID reuse bugs)

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::ReaderError;

pub const SCAN_CACHE_SCHEMA_VERSION: u32 = 1;
const MAX_PID_ENTRIES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildCacheEntry {
    pub fname_pool_blocks_rva: u64,
    pub gobjects_rva: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PidCacheEntry {
    pub process_creation_time: u64,
    pub module_base: u64,
    pub build_fingerprint: String,
    pub fname_pool_blocks_rva: u64,
    pub gobjects_rva: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCache {
    pub schema_version: u32,
    #[serde(default)]
    pub by_build: BTreeMap<String, BuildCacheEntry>,
    #[serde(default)]
    pub by_pid: BTreeMap<u32, PidCacheEntry>,
}

impl Default for ScanCache {
    fn default() -> Self {
        Self {
            schema_version: SCAN_CACHE_SCHEMA_VERSION,
            by_build: BTreeMap::new(),
            by_pid: BTreeMap::new(),
        }
    }
}

impl ScanCache {
    /// Loads `scan_cache.json`, returning an empty cache if missing, corrupt, or schema-mismatched.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(c) if c.schema_version == SCAN_CACHE_SCHEMA_VERSION => c,
            Ok(other) => {
                tracing::info!(
                    found = other.schema_version,
                    expected = SCAN_CACHE_SCHEMA_VERSION,
                    "ignoring scan cache with mismatched schema version"
                );
                Self::default()
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "ignoring corrupt scan cache");
                Self::default()
            }
        }
    }

    /// Persists the cache atomically via sibling temp file + rename.
    pub fn save(&self, path: &Path) -> Result<(), ReaderError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        let tmp_path = path.with_extension(format!("json.{}.tmp", std::process::id()));
        {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.flush()?;
            file.sync_all()?;
        }
        if let Err(_e) = fs::rename(&tmp_path, path) {
            // Fallback for platforms where rename refuses to replace an existing file.
            let _ = fs::remove_file(path);
            if let Err(e2) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(ReaderError::CacheIo(e2));
            }
        }
        Ok(())
    }

    /// Looks up a PID cache entry strictly validating `process_creation_time` and `module_base`.
    /// Entries with `creation_time == 0` are never trusted because PID reuse cannot be ruled out.
    pub fn lookup_pid(
        &self,
        pid: u32,
        process_creation_time: u64,
        module_base: u64,
    ) -> Option<&PidCacheEntry> {
        if process_creation_time == 0 {
            return None;
        }
        let ent = self.by_pid.get(&pid)?;
        if ent.process_creation_time == process_creation_time && ent.module_base == module_base {
            Some(ent)
        } else {
            None
        }
    }

    /// Looks up an ASLR-independent build fingerprint cache entry.
    pub fn lookup_build(&self, build_fingerprint: &str) -> Option<&BuildCacheEntry> {
        self.by_build.get(build_fingerprint)
    }

    /// Records verified RVAs for both `by_build` and `by_pid`.
    pub fn record(
        &mut self,
        pid: u32,
        process_creation_time: u64,
        module_base: u64,
        build_fingerprint: String,
        fname_pool_blocks_rva: u64,
        gobjects_rva: u64,
    ) {
        self.by_build.insert(
            build_fingerprint.clone(),
            BuildCacheEntry {
                fname_pool_blocks_rva,
                gobjects_rva,
            },
        );
        if process_creation_time != 0 {
            self.by_pid.insert(
                pid,
                PidCacheEntry {
                    process_creation_time,
                    module_base,
                    build_fingerprint,
                    fname_pool_blocks_rva,
                    gobjects_rva,
                },
            );
            // Bound cache growth by keeping the newest entries by creation time.
            while self.by_pid.len() > MAX_PID_ENTRIES {
                let Some(oldest_pid) = self
                    .by_pid
                    .iter()
                    .min_by_key(|(_, e)| e.process_creation_time)
                    .map(|(p, _)| *p)
                else {
                    break;
                };
                self.by_pid.remove(&oldest_pid);
            }
        }
    }
}
