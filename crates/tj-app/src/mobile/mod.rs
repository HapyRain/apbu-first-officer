//! Mobile navigator LAN server, QR pairing, themes, and protocol module.
//!
//! WP-1B implementation: pure-Rust QR encoder, theme pack loader, frozen HTTP/SSE protocol
//! helpers, and the LAN server that bridges `tj-audio` clips + `UiViewModel` to phones.

#![allow(dead_code, unused_imports)]

pub mod protocol;
pub mod qr;
pub mod server;
pub mod themes;

pub use protocol::{parse_json, JsonValue, PROTOCOL_VERSION};
pub use qr::{encode_qr, QrError, QrMatrix};
pub use server::{
    MobileConnectionState, MobileDesktopEvent, MobileServerHandle, MobileServerParams,
    MobileUiSnapshot, DEFAULT_MOBILE_PORT,
};
pub use themes::{
    aero_twin_theme, builtin_themes, buckle_up_aero_theme, default_theme, find_theme,
    load_all_themes, nordic_alabaster_theme, obsidian_cockpit_theme, validate_theme_pack,
    MobileThemePack, MobileThemeTokens, AERO_TWIN_ID, BUCKLE_UP_AERO_ID, NORDIC_ALABASTER_ID,
    OBSIDIAN_COCKPIT_ID, THEME_SCHEMA_VERSION,
};
