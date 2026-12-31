//! Built-in and external mobile theme packs for the PWA (`MobileThemePack` schema v1).
//!
//! External `*.json` files live in `AppPaths::themes_dir` and are strictly validated against
//! CSS injection before being exposed to the phone UI.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::protocol::{parse_json, JsonValue};

pub const AERO_TWIN_ID: &str = "aero_twin";
pub const BUCKLE_UP_AERO_ID: &str = "buckle_up_aero";
pub const OBSIDIAN_COCKPIT_ID: &str = "obsidian_cockpit";
pub const NORDIC_ALABASTER_ID: &str = "nordic_alabaster";

pub const THEME_SCHEMA_VERSION: u32 = 1;
const MAX_EXTERNAL_FILES: usize = 32;
const MAX_THEME_FILE_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileThemePack {
    pub schema_version: u32,
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub is_dark: bool,
    pub builtin: bool,
    pub tokens: MobileThemeTokens,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileThemeTokens {
    pub bg_app: String,
    pub bg_panel: String,
    pub bg_map: String,
    pub map_grid: String,
    pub border: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub accent: String,
    pub route_line: String,
    pub route_done: String,
    pub signal_ok: String,
    pub signal_warn: String,
    pub signal_crit: String,
    pub radius_card: String,
    pub border_width: String,
    pub shadow_card: String,
}

/// Built-in default theme (`aero_twin`) followed by the other three bundled themes.
pub fn builtin_themes() -> Vec<MobileThemePack> {
    vec![
        aero_twin_theme(),
        obsidian_cockpit_theme(),
        nordic_alabaster_theme(),
        buckle_up_aero_theme(),
    ]
}

pub fn default_theme() -> MobileThemePack {
    aero_twin_theme()
}

pub fn aero_twin_theme() -> MobileThemePack {
    MobileThemePack {
        schema_version: THEME_SCHEMA_VERSION,
        id: AERO_TWIN_ID.to_string(),
        name_zh: "数字孪生".to_string(),
        name_en: "Aero Twin".to_string(),
        is_dark: true,
        builtin: true,
        tokens: MobileThemeTokens {
            bg_app: "#07111F".to_string(),
            bg_panel: "#0E1B2E".to_string(),
            bg_map: "#081526".to_string(),
            map_grid: "#17304D".to_string(),
            border: "#26466B".to_string(),
            text_primary: "#EAF4FF".to_string(),
            text_secondary: "#8AA7C7".to_string(),
            accent: "#38BDF8".to_string(),
            route_line: "#22D3EE".to_string(),
            route_done: "#476282".to_string(),
            signal_ok: "#34D399".to_string(),
            signal_warn: "#F59E0B".to_string(),
            signal_crit: "#FB7185".to_string(),
            radius_card: "14px".to_string(),
            border_width: "1px".to_string(),
            shadow_card: "0 8px 24px rgba(2, 8, 20, 0.45)".to_string(),
        },
    }
}

pub fn buckle_up_aero_theme() -> MobileThemePack {
    MobileThemePack {
        schema_version: THEME_SCHEMA_VERSION,
        id: BUCKLE_UP_AERO_ID.to_string(),
        name_zh: "胡闹航电".to_string(),
        name_en: "Buckle-Up Aero".to_string(),
        is_dark: false,
        builtin: true,
        tokens: MobileThemeTokens {
            bg_app: "#FFF7E8".to_string(),
            bg_panel: "#FFFFFF".to_string(),
            bg_map: "#DDF2FF".to_string(),
            map_grid: "#B6DFF8".to_string(),
            border: "#23324A".to_string(),
            text_primary: "#1E293B".to_string(),
            text_secondary: "#52627A".to_string(),
            accent: "#FF6B35".to_string(),
            route_line: "#0EA5E9".to_string(),
            route_done: "#94A3B8".to_string(),
            signal_ok: "#16A34A".to_string(),
            signal_warn: "#F59E0B".to_string(),
            signal_crit: "#EF4444".to_string(),
            radius_card: "16px".to_string(),
            border_width: "2.5px".to_string(),
            shadow_card: "0 4px 0 #23324A".to_string(),
        },
    }
}

pub fn obsidian_cockpit_theme() -> MobileThemePack {
    MobileThemePack {
        schema_version: THEME_SCHEMA_VERSION,
        id: OBSIDIAN_COCKPIT_ID.to_string(),
        name_zh: "黑曜驾驶舱".to_string(),
        name_en: "Obsidian Cockpit".to_string(),
        is_dark: true,
        builtin: true,
        tokens: MobileThemeTokens {
            bg_app: "#0A0E14".to_string(),
            bg_panel: "#121821".to_string(),
            bg_map: "#0D1B26".to_string(),
            map_grid: "#1E3345".to_string(),
            border: "#3B4C63".to_string(),
            text_primary: "#E6EDF7".to_string(),
            text_secondary: "#8FA3BA".to_string(),
            accent: "#FF6B35".to_string(),
            route_line: "#38BDF8".to_string(),
            route_done: "#64748B".to_string(),
            signal_ok: "#22C55E".to_string(),
            signal_warn: "#FBBF24".to_string(),
            signal_crit: "#F43F5E".to_string(),
            radius_card: "14px".to_string(),
            border_width: "1.5px".to_string(),
            shadow_card: "0 6px 18px rgba(0,0,0,0.45)".to_string(),
        },
    }
}

pub fn nordic_alabaster_theme() -> MobileThemePack {
    MobileThemePack {
        schema_version: THEME_SCHEMA_VERSION,
        id: NORDIC_ALABASTER_ID.to_string(),
        name_zh: "北欧雪花石".to_string(),
        name_en: "Nordic Alabaster".to_string(),
        is_dark: false,
        builtin: true,
        tokens: MobileThemeTokens {
            bg_app: "#F4F6F9".to_string(),
            bg_panel: "#FFFFFF".to_string(),
            bg_map: "#E8F1F8".to_string(),
            map_grid: "#C5D9E8".to_string(),
            border: "#2C3E50".to_string(),
            text_primary: "#1B2A3A".to_string(),
            text_secondary: "#5B6B7C".to_string(),
            accent: "#2563EB".to_string(),
            route_line: "#0F766E".to_string(),
            route_done: "#94A3B8".to_string(),
            signal_ok: "#15803D".to_string(),
            signal_warn: "#D97706".to_string(),
            signal_crit: "#DC2626".to_string(),
            radius_card: "12px".to_string(),
            border_width: "2px".to_string(),
            shadow_card: "0 2px 0 #2C3E50".to_string(),
        },
    }
}

/// Loads the four built-in themes plus valid external `*.json` theme packs from `themes_dir`.
/// Invalid, oversized, duplicate-id, or unsafe files are skipped with a `warn` log.
pub fn load_all_themes(themes_dir: &Path) -> Vec<MobileThemePack> {
    let mut themes = builtin_themes();
    let Ok(read_dir) = std::fs::read_dir(themes_dir) else {
        return themes;
    };
    let mut candidates: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        candidates.push((file_name, path));
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    if candidates.len() > MAX_EXTERNAL_FILES {
        tracing::warn!(
            dir = %themes_dir.display(),
            count = candidates.len(),
            "too many external theme files; only the first 32 will be considered"
        );
        candidates.truncate(MAX_EXTERNAL_FILES);
    }

    for (file_name, path) in candidates {
        let mut buf = Vec::new();
        let file = match File::open(&path) {
            Ok(f) => f,
            Err(err) => {
                tracing::warn!(file = %file_name, %err, "cannot open external theme; skipping");
                continue;
            }
        };
        if let Err(err) = file.take(MAX_THEME_FILE_BYTES + 1).read_to_end(&mut buf) {
            tracing::warn!(file = %file_name, %err, "cannot read external theme; skipping");
            continue;
        }
        if buf.len() as u64 > MAX_THEME_FILE_BYTES {
            tracing::warn!(file = %file_name, "external theme exceeds 64 KiB; skipping");
            continue;
        }
        let text = match String::from_utf8(buf) {
            Ok(t) => t,
            Err(_) => {
                tracing::warn!(file = %file_name, "external theme is not valid UTF-8; skipping");
                continue;
            }
        };
        let json = match parse_json(&text) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!(file = %file_name, error = %err, "external theme JSON parse failed; skipping");
                continue;
            }
        };
        let mut pack = match theme_from_json(&json) {
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(file = %file_name, error = %err, "invalid external theme; skipping");
                continue;
            }
        };
        pack.builtin = false;
        if let Err(err) = validate_theme_pack(&pack) {
            tracing::warn!(file = %file_name, error = %err, "unsafe external theme; skipping");
            continue;
        }
        if themes.iter().any(|existing| existing.id == pack.id) {
            tracing::warn!(file = %file_name, id = %pack.id, "duplicate theme id; skipping");
            continue;
        }
        themes.push(pack);
    }
    themes
}

/// Looks up a theme pack by id.
pub fn find_theme<'a>(themes: &'a [MobileThemePack], id: &str) -> Option<&'a MobileThemePack> {
    themes.iter().find(|t| t.id == id)
}

pub fn validate_theme_pack(pack: &MobileThemePack) -> Result<(), String> {
    if pack.schema_version != THEME_SCHEMA_VERSION {
        return Err(format!(
            "unsupported schema_version {} (expected {THEME_SCHEMA_VERSION})",
            pack.schema_version
        ));
    }
    if !is_valid_theme_id(&pack.id) {
        return Err("invalid theme id".to_string());
    }
    validate_label(&pack.name_zh, "name_zh")?;
    validate_label(&pack.name_en, "name_en")?;

    let t = &pack.tokens;
    let colors = [
        ("bg_app", &t.bg_app),
        ("bg_panel", &t.bg_panel),
        ("bg_map", &t.bg_map),
        ("map_grid", &t.map_grid),
        ("border", &t.border),
        ("text_primary", &t.text_primary),
        ("text_secondary", &t.text_secondary),
        ("accent", &t.accent),
        ("route_line", &t.route_line),
        ("route_done", &t.route_done),
        ("signal_ok", &t.signal_ok),
        ("signal_warn", &t.signal_warn),
        ("signal_crit", &t.signal_crit),
    ];
    for (name, value) in colors {
        if !validate_color(value) {
            return Err(format!("invalid color token '{name}'"));
        }
    }
    if !validate_length(&t.radius_card) {
        return Err("invalid radius_card token".to_string());
    }
    if !validate_length(&t.border_width) {
        return Err("invalid border_width token".to_string());
    }
    if !validate_shadow(&t.shadow_card) {
        return Err("invalid shadow_card token".to_string());
    }
    Ok(())
}

fn is_valid_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_label(value: &str, field: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return Err(format!("{field} must be 1..=80 characters"));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(format!("{field} contains control characters"));
    }
    Ok(())
}

/// Allows strictly: `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(r,g,b)`, `rgba(r,g,b,a)`.
pub fn validate_color(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 64 {
        return false;
    }
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let (inner, is_rgba) = if let Some(rest) = value.strip_prefix("rgba(") {
        (rest.strip_suffix(')'), true)
    } else if let Some(rest) = value.strip_prefix("rgb(") {
        (rest.strip_suffix(')'), false)
    } else {
        return false;
    };
    let Some(inner) = inner else {
        return false;
    };
    let parts: Vec<&str> = inner.split(',').collect();
    if is_rgba {
        if parts.len() != 4 {
            return false;
        }
    } else if parts.len() != 3 {
        return false;
    }
    for (idx, part) in parts.iter().enumerate() {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        if !part
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'%')
        {
            return false;
        }
        let is_alpha = is_rgba && idx == 3;
        if let Some(pct) = part.strip_suffix('%') {
            if !is_alpha {
                return false;
            }
            let Ok(v) = pct.parse::<f64>() else {
                return false;
            };
            if !v.is_finite() || !(0.0..=100.0).contains(&v) {
                return false;
            }
        } else if is_alpha {
            let Ok(v) = part.parse::<f64>() else {
                return false;
            };
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                return false;
            }
        } else {
            if part.contains('.') {
                return false;
            }
            let Ok(v) = part.parse::<u32>() else {
                return false;
            };
            if v > 255 {
                return false;
            }
        }
    }
    true
}

/// Allows non-negative CSS lengths: number + optional unit (`px`/`rem`/`em`/`%`); unitless only 0.
pub fn validate_length(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 16 {
        return false;
    }
    let (num, unit) = split_number_and_unit(value);
    if num.is_empty() || num.starts_with('-') || num.starts_with('+') {
        return false;
    }
    let Ok(n) = num.parse::<f64>() else {
        return false;
    };
    if !n.is_finite() || !(0.0..=999.0).contains(&n) {
        return false;
    }
    match unit {
        "px" | "rem" | "em" | "%" => true,
        "" => n == 0.0,
        _ => false,
    }
}

fn split_number_and_unit(value: &str) -> (&str, &str) {
    let mut end = 0usize;
    let mut seen_dot = false;
    for (i, b) in value.bytes().enumerate() {
        if b.is_ascii_digit() {
            end = i + 1;
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            end = i + 1;
        } else {
            break;
        }
    }
    (&value[..end], &value[end..])
}

fn validate_shadow_length(token: &str) -> bool {
    if token.is_empty() || token.len() > 16 {
        return false;
    }
    let body = token.strip_prefix('-').unwrap_or(token);
    let (num, unit) = split_number_and_unit(body);
    if num.is_empty() {
        return false;
    }
    let Ok(n) = num.parse::<f64>() else {
        return false;
    };
    if !n.is_finite() || n > 999.0 {
        return false;
    }
    match unit {
        "px" => true,
        "" => n == 0.0,
        _ => false,
    }
}

/// Strictly validates a `box-shadow`-style token: `none`, or 1-4 comma-separated shadows each
/// made of optional `inset`, 2-4 lengths (px/0, optional negative sign), and optional const color.
pub fn validate_shadow(value: &str) -> bool {
    let value = value.trim();
    if value == "none" {
        return true;
    }
    if value.is_empty() || value.len() > 128 || value.chars().any(|c| c.is_control()) {
        return false;
    }
    let layers = match split_top_level(value, ',') {
        Some(v) => v,
        None => return false,
    };
    if layers.is_empty() || layers.len() > 4 {
        return false;
    }
    for layer in layers {
        let tokens = match split_whitespace_top_level(layer.trim()) {
            Some(v) => v,
            None => return false,
        };
        if tokens.is_empty() {
            return false;
        }
        let mut idx = 0usize;
        if tokens[idx] == "inset" {
            idx += 1;
        }
        let mut length_count = 0usize;
        while idx < tokens.len() && length_count < 4 && validate_shadow_length(tokens[idx]) {
            length_count += 1;
            idx += 1;
        }
        if !(2..=4).contains(&length_count) {
            return false;
        }
        if idx < tokens.len() && idx + 1 == tokens.len() && validate_color(tokens[idx]) {
            idx += 1;
        }
        if idx != tokens.len() {
            return false;
        }
    }
    true
}

fn split_top_level(input: &str, delim: char) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            c if c == delim && depth == 0 => {
                parts.push(&input[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(&input[start..]);
    Some(parts)
}

fn split_whitespace_top_level(input: &str) -> Option<Vec<&str>> {
    let mut tokens = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, ch) in input.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                if depth > 1 {
                    return None;
                }
                if start.is_none() {
                    start = Some(i);
                }
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            c if c.is_whitespace() && depth == 0 => {
                if let Some(s) = start.take() {
                    tokens.push(&input[s..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if depth != 0 {
        return None;
    }
    if let Some(s) = start {
        tokens.push(&input[s..]);
    }
    Some(tokens)
}

// ---------------------------------------------------------------------------
// JSON -> MobileThemePack
// ---------------------------------------------------------------------------

fn theme_from_json(value: &JsonValue) -> Result<MobileThemePack, String> {
    let map = value
        .as_object()
        .ok_or_else(|| "theme root must be a JSON object".to_string())?;
    let schema_version = req_u32(map, "schema_version")?;
    let id = req_string(map, "id")?.to_string();
    let name_zh = req_string(map, "name_zh")?.to_string();
    let name_en = req_string(map, "name_en")?.to_string();
    let is_dark = req_bool(map, "is_dark")?;
    let builtin = match map.get("builtin") {
        Some(JsonValue::Bool(b)) => *b,
        _ => false,
    };
    let tokens_value = map
        .get("tokens")
        .ok_or_else(|| "missing field 'tokens'".to_string())?;
    let tokens_map = tokens_value
        .as_object()
        .ok_or_else(|| "field 'tokens' must be an object".to_string())?;
    let tokens = MobileThemeTokens {
        bg_app: req_string(tokens_map, "bg_app")?.to_string(),
        bg_panel: req_string(tokens_map, "bg_panel")?.to_string(),
        bg_map: req_string(tokens_map, "bg_map")?.to_string(),
        map_grid: req_string(tokens_map, "map_grid")?.to_string(),
        border: req_string(tokens_map, "border")?.to_string(),
        text_primary: req_string(tokens_map, "text_primary")?.to_string(),
        text_secondary: req_string(tokens_map, "text_secondary")?.to_string(),
        accent: req_string(tokens_map, "accent")?.to_string(),
        route_line: req_string(tokens_map, "route_line")?.to_string(),
        route_done: req_string(tokens_map, "route_done")?.to_string(),
        signal_ok: req_string(tokens_map, "signal_ok")?.to_string(),
        signal_warn: req_string(tokens_map, "signal_warn")?.to_string(),
        signal_crit: req_string(tokens_map, "signal_crit")?.to_string(),
        radius_card: req_string(tokens_map, "radius_card")?.to_string(),
        border_width: req_string(tokens_map, "border_width")?.to_string(),
        shadow_card: req_string(tokens_map, "shadow_card")?.to_string(),
    };
    Ok(MobileThemePack {
        schema_version,
        id,
        name_zh,
        name_en,
        is_dark,
        builtin,
        tokens,
    })
}

fn req_string<'a>(map: &'a BTreeMap<String, JsonValue>, key: &str) -> Result<&'a str, String> {
    map.get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| format!("missing or non-string field '{key}'"))
}

fn req_bool(map: &BTreeMap<String, JsonValue>, key: &str) -> Result<bool, String> {
    map.get(key)
        .and_then(JsonValue::as_bool)
        .ok_or_else(|| format!("missing or non-boolean field '{key}'"))
}

fn req_u32(map: &BTreeMap<String, JsonValue>, key: &str) -> Result<u32, String> {
    let n = map
        .get(key)
        .and_then(JsonValue::as_f64)
        .ok_or_else(|| format!("missing or non-numeric field '{key}'"))?;
    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
        return Err(format!("field '{key}' must be an unsigned integer"));
    }
    Ok(n as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tj_mobile_themes_{tag}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn valid_theme_json(id: &str) -> String {
        format!(
            r##"{{
              "schema_version": 1,
              "id": "{id}",
              "name_zh": "测试主题",
              "name_en": "Test Theme",
              "is_dark": true,
              "builtin": false,
              "tokens": {{
                "bg_app": "#101010",
                "bg_panel": "rgba(20, 30, 40, 0.9)",
                "bg_map": "#123",
                "map_grid": "#33445566",
                "border": "rgb(1,2,3)",
                "text_primary": "#FFFFFF",
                "text_secondary": "#AAAAAA",
                "accent": "rgba(255, 107, 53, 0.8)",
                "route_line": "#0EA5E9",
                "route_done": "#94A3B8",
                "signal_ok": "#16A34A",
                "signal_warn": "#F59E0B",
                "signal_crit": "#EF4444",
                "radius_card": "18px",
                "border_width": "2px",
                "shadow_card": "0 4px 0 #23324A, inset 0 1px 2px rgba(0,0,0,0.5)"
              }}
            }}"##
        )
    }

    #[test]
    fn builtin_themes_have_expected_ids_and_exact_default_tokens() {
        let themes = builtin_themes();
        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "aero_twin",
                "obsidian_cockpit",
                "nordic_alabaster",
                "buckle_up_aero"
            ]
        );
        assert!(themes.iter().all(|t| t.builtin && t.schema_version == 1));
        for theme in &themes {
            validate_theme_pack(theme).unwrap_or_else(|e| panic!("{}: {e}", theme.id));
        }
        let default = &themes[0];
        assert_eq!(default.id, "aero_twin");
        assert_eq!(default.name_zh, "数字孪生");
        assert_eq!(default.name_en, "Aero Twin");
        assert!(default.is_dark);
        let t = &default.tokens;
        assert_eq!(t.bg_app, "#07111F");
        assert_eq!(t.bg_panel, "#0E1B2E");
        assert_eq!(t.bg_map, "#081526");
        assert_eq!(t.map_grid, "#17304D");
        assert_eq!(t.border, "#26466B");
        assert_eq!(t.text_primary, "#EAF4FF");
        assert_eq!(t.text_secondary, "#8AA7C7");
        assert_eq!(t.accent, "#38BDF8");
        assert_eq!(t.route_line, "#22D3EE");
        assert_eq!(t.route_done, "#476282");
        assert_eq!(t.signal_ok, "#34D399");
        assert_eq!(t.signal_warn, "#F59E0B");
        assert_eq!(t.signal_crit, "#FB7185");
        assert_eq!(t.radius_card, "14px");
        assert_eq!(t.border_width, "1px");
        assert_eq!(t.shadow_card, "0 8px 24px rgba(2, 8, 20, 0.45)");
    }

    #[test]
    fn color_length_and_shadow_validation_rejects_injection() {
        for good in [
            "#abc",
            "#AABBCC",
            "#aabbccdd",
            "rgb(0, 0, 0)",
            "rgba(255,107,53,0.85)",
            "rgba(255, 0, 0, 50%)",
        ] {
            assert!(validate_color(good), "{good} should be valid");
        }
        for bad in [
            "red",
            "#gggggg",
            "#12345",
            "rgba(1,2,3)",
            "rgba(999,0,0,1)",
            "rgba(0,0,0,2)",
            "rgba(100%, 0%, 0%, 50%)",
            "rgb(12.5, 0, 0)",
            "#fff;background:url(x)",
            "rgb(0,0,0) ; color: red",
            "url(javascript:alert(1))",
            "expression(alert(1))",
        ] {
            assert!(!validate_color(bad), "{bad} must be rejected");
        }
        for good in ["16px", "2.5px", "1rem", "50%", "0", "0px"] {
            assert!(validate_length(good), "{good} should be valid");
        }
        for bad in [
            "16px; color: red",
            "-2px",
            "16",
            "calc(100% - 2px)",
            "16pt",
            "999999999999px",
        ] {
            assert!(!validate_length(bad), "{bad} must be rejected");
        }
        for good in [
            "none",
            "0 4px 0 #23324A",
            "0 6px 18px rgba(0,0,0,0.45)",
            "inset 0 1px 2px rgba(0, 0, 0, 0.5), 0 4px 0 #000",
            "-2px 4px 8px #111",
        ] {
            assert!(validate_shadow(good), "{good} should be valid");
        }
        for bad in [
            "0 4px 0 #23324A; } body { background: red }",
            "url(javascript:alert(1))",
            "4px",
            "0 4px 0 0 0 #fff",
            "0 4px 0 0 0 0 #fff",
            "0 4px 0 #fff, 0 4px 0 #fff, 0 4px 0 #fff, 0 4px 0 #fff, 0 4px 0 #fff",
            "0 4px 0 red",
            "rgba(0,0,0,1",
        ] {
            assert!(!validate_shadow(bad), "{bad} must be rejected");
        }
    }

    #[test]
    fn load_all_themes_keeps_valid_external_and_skips_malicious_files() {
        let dir = temp_dir("mixed");
        fs::write(dir.join("01_good.json"), valid_theme_json("custom_night")).unwrap();

        let mut malicious = valid_theme_json("evil");
        malicious = malicious.replace("#0EA5E9", "#0EA5E9; } body { display:none }");
        fs::write(dir.join("02_malicious.json"), malicious).unwrap();

        let mut bad_schema = valid_theme_json("bad_schema");
        bad_schema = bad_schema.replace("\"schema_version\": 1", "\"schema_version\": 2");
        fs::write(dir.join("03_bad_schema.json"), bad_schema).unwrap();

        // Duplicate of a built-in id must be skipped.
        fs::write(dir.join("04_dup.json"), valid_theme_json("buckle_up_aero")).unwrap();

        // Oversized file (> 64 KiB) must be skipped.
        let mut huge = valid_theme_json("huge");
        huge.push_str(&" ".repeat(70 * 1024));
        fs::write(dir.join("05_huge.json"), huge).unwrap();

        // Malformed JSON must be skipped.
        fs::write(dir.join("06_broken.json"), "{ not json").unwrap();

        // Non-JSON extension ignored.
        fs::write(dir.join("07_note.txt"), valid_theme_json("ignored")).unwrap();

        let themes = load_all_themes(&dir);
        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "aero_twin",
                "obsidian_cockpit",
                "nordic_alabaster",
                "buckle_up_aero",
                "custom_night"
            ]
        );
        let custom = find_theme(&themes, "custom_night").unwrap();
        assert!(!custom.builtin);
        assert!(custom.is_dark);
        assert_eq!(custom.tokens.accent, "rgba(255, 107, 53, 0.8)");
        assert!(find_theme(&themes, "evil").is_none());
        assert!(find_theme(&themes, "bad_schema").is_none());
        assert!(find_theme(&themes, "huge").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_all_themes_enforces_max_32_files() {
        let dir = temp_dir("limit");
        for i in 0..40 {
            let id = format!("theme_{i:02}");
            fs::write(dir.join(format!("{i:02}.json")), valid_theme_json(&id)).unwrap();
        }
        let themes = load_all_themes(&dir);
        assert_eq!(themes.len(), 4 + 32);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_directory_returns_builtins() {
        let dir = temp_dir("missing").join("does_not_exist");
        let themes = load_all_themes(&dir);
        assert_eq!(themes.len(), 4);
    }
}
