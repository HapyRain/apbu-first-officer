#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

//! UE 5.8 telemetry reader, dynamic reflection validator,
//! dual-layer anti-corruption filter, and layered polling scheduler for APBU First Officer.
//!
//! All `unsafe` code and Win32 FFI calls are strictly confined to `mod win32;`.

pub mod cache;
pub mod error;
pub mod fname;
pub mod gobjects;
pub mod memory;
pub mod offsets;
pub mod pe;
pub mod process_select;
pub mod reflect;
pub mod sampler;
pub mod validator;

#[allow(unsafe_code)]
#[cfg(windows)]
pub(crate) mod win32;

pub use error::ReaderError;
pub use memory::{MemRegion, MemoryAccess, ReadableMap};
pub use offsets::{BoolFieldOffset, ExpectedClassPtrs, ResolvedOffsets, WayLayout};
pub use pe::PeInfo;
pub use sampler::{LayeredSampler, LiveMemorySource, ReaderConfig, SampleStep};
