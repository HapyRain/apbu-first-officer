//! Runtime zero-network local audio engine, voicepack loader, and royalty-free earcon synth
//! for APBU First Officer.

pub mod earcon_synth;
pub mod engine;
pub mod manifest;
pub mod null;
pub mod pack_loader;
pub mod queue;
pub mod types;
pub mod wasapi_watch;

pub use earcon_synth::{
    earcon_file_name, earcon_lead_in_ms, encode_wav_i16, f32_to_i16_pcm, synthesize_earcon_pcm,
    EARCON_SAMPLE_RATE,
};
pub use engine::{
    enumerate_output_devices, is_virtual_device_name, matches_default_device, should_route_audio,
    RodioVoiceOutput,
};
pub use manifest::{
    effective_char_count, load_manifest, ClipEntry, DoubaoPackConfig, DspConfig, ManifestError,
    PackMeta, TokenEntry, VoicePackManifest, MANIFEST_SCHEMA_VERSION,
};
pub use null::{NullVoiceOutput, RecordingVoiceOutput};
pub use pack_loader::{
    decode_audio_bytes_to_pcm, load_earcons, CachedVariant, LoadedEarcons, LoadedVoicePack,
    PcmClip, VoicePackLoader,
};
pub use queue::{
    should_preempt, PreemptAction, PriorityAudioQueue, VariantSelector, MAX_QUEUE_LEN,
};
pub use types::{
    perceptual_gain, AudioCommand, AudioConfig, AudioDeviceState, AudioStatus, NowPlaying,
    OutputDeviceInfo, RemoteAudioClip, RemoteAudioEvent, VoiceOutput,
};
pub use wasapi_watch::{DeviceEvent, WasapiWatcher};
