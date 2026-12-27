//! Typed error definitions for `tj-reader`.

use thiserror::Error;

/// Errors encountered during process attach, discovery, reflection, or memory reads.
#[derive(Debug, Error)]
pub enum ReaderError {
    #[error("access denied opening process {pid} (Win32 error {code})")]
    AccessDenied { pid: u32, code: u32 },

    #[error("module '{module}' not found in process {pid}")]
    ModuleNotFound { pid: u32, module: String },

    #[error("memory read failed at 0x{addr:x} ({len} bytes)")]
    MemoryReadFailed { addr: u64, len: usize },

    #[error("invalid PE64 image header: {0}")]
    InvalidPe(String),

    #[error("FNamePool not found: {0}")]
    FNamePoolNotFound(String),

    #[error("GUObjectArray not found: {0}")]
    GObjectsNotFound(String),

    #[error("engine boot not yet ready: {reason}")]
    BootNotReady { reason: String },

    #[error("unsupported game build / reflection mismatch: {reason}")]
    UnsupportedVersion { reason: String },

    #[error("scan cache I/O error: {0}")]
    CacheIo(#[from] std::io::Error),

    #[error("scan cache JSON error: {0}")]
    CacheJson(#[from] serde_json::Error),

    #[error("Win32 call {op} failed with error code {code}")]
    Win32 { op: &'static str, code: u32 },
}
