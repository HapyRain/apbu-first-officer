//! Frozen HTTP/SSE JSON protocol helpers for the mobile navigator (no serde dependency in `tj-app`).
//!
//! Includes a small strict JSON parser used for request bodies and external theme files, plus
//! deterministic JSON serializers matching the serde representation of `tj-core` view models.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt;

use tj_audio::RemoteAudioClip;
use tj_core::{
    AlertIconKind, AttachStatus, CaptionPill, ChecklistDotStatus, FlightPhase, GuidanceTier,
    MapViewModel, MobileAudioTarget, NavAlgoSource, OffRouteSeverity, Priority,
    ReplayFormatVersion, ReplayViewStatus, RoleMode, SessionMode, ThreatKind, TurnDirection,
    UiLanguage, UiViewModel, UserConfig, WeatherKind,
};

use super::themes::MobileThemePack;

pub const PROTOCOL_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Minimal JSON value + parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError(pub String);

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsonError {}

pub fn parse_json(input: &str) -> Result<JsonValue, JsonError> {
    let mut parser = JsonParser {
        src: input,
        pos: 0,
        depth: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.src.len() {
        return Err(JsonError(format!("trailing characters at byte {}", parser.pos)));
    }
    Ok(value)
}

struct JsonParser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, JsonError> {
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => {
                self.expect_literal("true")?;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal("false")?;
                Ok(JsonValue::Bool(false))
            }
            Some(b'n') => {
                self.expect_literal("null")?;
                Ok(JsonValue::Null)
            }
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(other) => Err(JsonError(format!(
                "unexpected byte 0x{other:02x} at {}",
                self.pos
            ))),
            None => Err(JsonError("unexpected end of JSON".to_string())),
        }
    }

    fn expect_literal(&mut self, lit: &str) -> Result<(), JsonError> {
        if self.src[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(JsonError(format!("invalid literal at byte {}", self.pos)))
        }
    }

    fn enter_container(&mut self) -> Result<(), JsonError> {
        self.depth += 1;
        if self.depth > 64 {
            return Err(JsonError("JSON nesting too deep".to_string()));
        }
        Ok(())
    }

    fn parse_object(&mut self) -> Result<JsonValue, JsonError> {
        self.enter_container()?;
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(JsonError(format!("expected object key at {}", self.pos)));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(JsonError(format!("expected ':' at {}", self.pos)));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err(JsonError(format!("expected ',' or '}}' at {}", self.pos))),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, JsonError> {
        self.enter_container()?;
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(JsonError(format!("expected ',' or ']' at {}", self.pos))),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        if self.peek() != Some(b'"') {
            return Err(JsonError(format!("expected string at {}", self.pos)));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(JsonError("unterminated string".to_string()));
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(JsonError("unterminated escape".to_string()));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.peek() != Some(b'\\') {
                                    return Err(JsonError("lone high surrogate".to_string()));
                                }
                                self.pos += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(JsonError("invalid surrogate escape".to_string()));
                                }
                                self.pos += 1;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(JsonError("invalid low surrogate".to_string()));
                                }
                                let scalar =
                                    0x10000 + (((code - 0xD800) << 10) | (low - 0xDC00));
                                let ch = char::from_u32(scalar)
                                    .ok_or_else(|| JsonError("invalid code point".to_string()))?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err(JsonError("lone low surrogate".to_string()));
                            } else {
                                let ch = char::from_u32(code)
                                    .ok_or_else(|| JsonError("invalid code point".to_string()))?;
                                out.push(ch);
                            }
                        }
                        _ => return Err(JsonError("invalid escape sequence".to_string())),
                    }
                }
                0x00..=0x1F => {
                    return Err(JsonError("unescaped control character in string".to_string()));
                }
                _ => {
                    let ch = self.src[self.pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| JsonError("invalid UTF-8".to_string()))?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, JsonError> {
        let Some(slice) = self.src.as_bytes().get(self.pos..self.pos + 4) else {
            return Err(JsonError("truncated unicode escape".to_string()));
        };
        let hex = std::str::from_utf8(slice)
            .map_err(|_| JsonError("invalid unicode escape".to_string()))?;
        let value = u32::from_str_radix(hex, 16)
            .map_err(|_| JsonError("invalid unicode escape".to_string()))?;
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<JsonValue, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonError("invalid number".to_string())),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError("invalid fraction".to_string()));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError("invalid exponent".to_string()));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = &self.src[start..self.pos];
        let value: f64 = slice
            .parse()
            .map_err(|_| JsonError(format!("invalid number '{slice}'")))?;
        if !value.is_finite() {
            return Err(JsonError("non-finite number".to_string()));
        }
        Ok(JsonValue::Number(value))
    }
}

// ---------------------------------------------------------------------------
// JSON writing helpers
// ---------------------------------------------------------------------------

pub fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_f32(out: &mut String, value: f32) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    let formatted = format!("{value}");
    out.push_str(&formatted);
    if !formatted.contains('.') && !formatted.contains('e') && !formatted.contains('E') {
        out.push_str(".0");
    }
}

#[derive(Debug)]
pub struct JsonObject {
    buf: String,
    first: bool,
}

impl JsonObject {
    pub fn new() -> Self {
        Self {
            buf: String::from("{"),
            first: true,
        }
    }

    fn key(&mut self, key: &str) {
        if !self.first {
            self.buf.push(',');
        }
        self.first = false;
        write_json_string(&mut self.buf, key);
        self.buf.push(':');
    }

    pub fn string(&mut self, key: &str, value: &str) -> &mut Self {
        self.key(key);
        write_json_string(&mut self.buf, value);
        self
    }

    pub fn opt_string(&mut self, key: &str, value: Option<&str>) -> &mut Self {
        match value {
            Some(v) => self.string(key, v),
            None => self.null(key),
        }
    }

    pub fn bool(&mut self, key: &str, value: bool) -> &mut Self {
        self.key(key);
        self.buf.push_str(if value { "true" } else { "false" });
        self
    }

    pub fn u64(&mut self, key: &str, value: u64) -> &mut Self {
        self.key(key);
        self.buf.push_str(&value.to_string());
        self
    }

    pub fn i64(&mut self, key: &str, value: i64) -> &mut Self {
        self.key(key);
        self.buf.push_str(&value.to_string());
        self
    }

    pub fn u32(&mut self, key: &str, value: u32) -> &mut Self {
        self.key(key);
        self.buf.push_str(&value.to_string());
        self
    }

    pub fn u8(&mut self, key: &str, value: u8) -> &mut Self {
        self.key(key);
        self.buf.push_str(&value.to_string());
        self
    }

    pub fn opt_u8(&mut self, key: &str, value: Option<u8>) -> &mut Self {
        match value {
            Some(v) => self.u8(key, v),
            None => self.null(key),
        }
    }

    pub fn f32(&mut self, key: &str, value: f32) -> &mut Self {
        self.key(key);
        write_f32(&mut self.buf, value);
        self
    }

    pub fn opt_f32(&mut self, key: &str, value: Option<f32>) -> &mut Self {
        match value {
            Some(v) => self.f32(key, v),
            None => self.null(key),
        }
    }

    pub fn opt_u32(&mut self, key: &str, value: Option<u32>) -> &mut Self {
        match value {
            Some(v) => self.u32(key, v),
            None => self.null(key),
        }
    }

    pub fn null(&mut self, key: &str) -> &mut Self {
        self.key(key);
        self.buf.push_str("null");
        self
    }

    pub fn raw(&mut self, key: &str, raw_json: &str) -> &mut Self {
        self.key(key);
        self.buf.push_str(raw_json);
        self
    }

    pub fn finish(mut self) -> String {
        self.buf.push('}');
        self.buf
    }
}

// ---------------------------------------------------------------------------
// Enum string mappings (matching serde wire format)
// ---------------------------------------------------------------------------

fn language_str(lang: UiLanguage) -> &'static str {
    match lang {
        UiLanguage::ZhCn => "zh_cn",
        UiLanguage::EnUs => "en_us",
    }
}

fn voice_pack_str(pack: tj_core::VoicePackId) -> &'static str {
    pack.as_str()
}

fn tier_str(tier: GuidanceTier) -> &'static str {
    match tier {
        GuidanceTier::Minimal => "minimal",
        GuidanceTier::Standard => "standard",
        GuidanceTier::Detailed => "detailed",
    }
}

fn audio_target_str(target: MobileAudioTarget) -> &'static str {
    match target {
        MobileAudioTarget::Phone => "phone",
        MobileAudioTarget::Pc => "pc",
    }
}

fn role_str(role: RoleMode) -> &'static str {
    match role {
        RoleMode::Pilot => "Pilot",
        RoleMode::Copilot => "Copilot",
        RoleMode::Standby => "Standby",
    }
}

fn session_str(session: SessionMode) -> &'static str {
    match session {
        SessionMode::Solo => "Solo",
        SessionMode::Multi => "Multi",
    }
}

fn phase_str(phase: FlightPhase) -> &'static str {
    match phase {
        FlightPhase::Lobby => "Lobby",
        FlightPhase::Boarding => "Boarding",
        FlightPhase::Takeoff => "Takeoff",
        FlightPhase::Cruise => "Cruise",
        FlightPhase::Approach => "Approach",
        FlightPhase::Landed => "Landed",
        FlightPhase::Results => "Results",
        FlightPhase::GameOver => "GameOver",
    }
}

fn priority_str(priority: Priority) -> &'static str {
    match priority {
        Priority::P0Critical => "P0Critical",
        Priority::P1High => "P1High",
        Priority::P2Normal => "P2Normal",
        Priority::P3Low => "P3Low",
    }
}

fn alert_icon_str(icon: AlertIconKind) -> &'static str {
    match icon {
        AlertIconKind::Fire => "Fire",
        AlertIconKind::Breach => "Breach",
        AlertIconKind::Engine => "Engine",
        AlertIconKind::Power => "Power",
        AlertIconKind::Ice => "Ice",
        AlertIconKind::Stall => "Stall",
        AlertIconKind::Gpws => "Gpws",
        AlertIconKind::BirdThreat => "BirdThreat",
        AlertIconKind::UnknownThreat => "UnknownThreat",
        AlertIconKind::Door => "Door",
        AlertIconKind::Gear => "Gear",
        AlertIconKind::Flaps => "Flaps",
        AlertIconKind::Fuel => "Fuel",
        AlertIconKind::Nav => "Nav",
        AlertIconKind::Weather => "Weather",
        AlertIconKind::CheckOk => "CheckOk",
        AlertIconKind::Info => "Info",
    }
}

fn checklist_status_str(status: ChecklistDotStatus) -> &'static str {
    match status {
        ChecklistDotStatus::Ok => "Ok",
        ChecklistDotStatus::Warning => "Warning",
        ChecklistDotStatus::Critical => "Critical",
        ChecklistDotStatus::NotApplicable => "NotApplicable",
    }
}

fn turn_direction_str(direction: TurnDirection) -> &'static str {
    match direction {
        TurnDirection::Left => "Left",
        TurnDirection::Right => "Right",
        TurnDirection::Unknown => "Unknown",
    }
}

fn severity_str(severity: OffRouteSeverity) -> &'static str {
    match severity {
        OffRouteSeverity::OnCourse => "OnCourse",
        OffRouteSeverity::Slight => "Slight",
        OffRouteSeverity::Moderate => "Moderate",
        OffRouteSeverity::Severe => "Severe",
    }
}

fn nav_source_str(source: NavAlgoSource) -> &'static str {
    match source {
        NavAlgoSource::Waypoints => "Waypoints",
        NavAlgoSource::StraightLineFallback => "StraightLineFallback",
        NavAlgoSource::CurveInvarianceFallback => "CurveInvarianceFallback",
        NavAlgoSource::Unavailable => "Unavailable",
    }
}

fn weather_kind_str(kind: WeatherKind) -> &'static str {
    match kind {
        WeatherKind::Clear => "Clear",
        WeatherKind::Turbulence => "Turbulence",
        WeatherKind::Storm => "Storm",
        WeatherKind::Ice => "Ice",
        WeatherKind::AirPockets => "AirPockets",
    }
}

fn replay_format_str(version: ReplayFormatVersion) -> &'static str {
    match version {
        ReplayFormatVersion::V1Legacy => "V1Legacy",
        ReplayFormatVersion::V1Full => "V1Full",
        ReplayFormatVersion::V2Multi => "V2Multi",
    }
}

fn threat_kind_json(kind: ThreatKind) -> String {
    match kind {
        ThreatKind::FastType1 => "\"FastType1\"".to_string(),
        ThreatKind::SlowType2 => "\"SlowType2\"".to_string(),
        ThreatKind::Birds => "\"Birds\"".to_string(),
        ThreatKind::FastType5 => "\"FastType5\"".to_string(),
        ThreatKind::Unknown(v) => format!("{{\"Unknown\":{v}}}"),
    }
}

// ---------------------------------------------------------------------------
// View model / protocol serializers
// ---------------------------------------------------------------------------

fn attach_status_json(status: &AttachStatus) -> String {
    match status {
        AttachStatus::Searching => "\"Searching\"".to_string(),
        AttachStatus::Attaching { pid } => {
            let mut inner = JsonObject::new();
            inner.u32("pid", *pid);
            let mut outer = JsonObject::new();
            outer.raw("Attaching", &inner.finish());
            outer.finish()
        }
        AttachStatus::Ready {
            pid,
            build_fingerprint,
            has_waypoints,
            way_probe_status,
        } => {
            let mut inner = JsonObject::new();
            inner
                .u32("pid", *pid)
                .string("build_fingerprint", build_fingerprint)
                .bool("has_waypoints", *has_waypoints)
                .string("way_probe_status", way_probe_status);
            let mut outer = JsonObject::new();
            outer.raw("Ready", &inner.finish());
            outer.finish()
        }
        AttachStatus::AccessDenied { pid, reason } => {
            let mut inner = JsonObject::new();
            inner.u32("pid", *pid).string("reason", reason);
            let mut outer = JsonObject::new();
            outer.raw("AccessDenied", &inner.finish());
            outer.finish()
        }
        AttachStatus::UnsupportedVersion {
            pid,
            build_fingerprint,
            reason,
        } => {
            let mut inner = JsonObject::new();
            inner
                .u32("pid", *pid)
                .opt_string("build_fingerprint", build_fingerprint.as_deref())
                .string("reason", reason);
            let mut outer = JsonObject::new();
            outer.raw("UnsupportedVersion", &inner.finish());
            outer.finish()
        }
        AttachStatus::Disconnected { reason } => {
            let mut inner = JsonObject::new();
            inner.string("reason", reason);
            let mut outer = JsonObject::new();
            outer.raw("Disconnected", &inner.finish());
            outer.finish()
        }
        AttachStatus::Replay {
            file_name,
            format_version,
            speed_multiplier,
        } => {
            let mut inner = JsonObject::new();
            inner
                .string("file_name", file_name)
                .string("format_version", replay_format_str(*format_version))
                .f32("speed_multiplier", *speed_multiplier);
            let mut outer = JsonObject::new();
            outer.raw("Replay", &inner.finish());
            outer.finish()
        }
    }
}

fn replay_status_json(status: &ReplayViewStatus) -> String {
    let mut obj = JsonObject::new();
    obj.f32("current_sec", status.current_sec)
        .f32("total_sec", status.total_sec)
        .f32("speed", status.speed)
        .bool("paused", status.paused)
        .bool("finished", status.finished);
    obj.finish()
}

fn nav_json(nav: &tj_core::NavViewModel) -> String {
    let mut obj = JsonObject::new();
    match nav.rem_km {
        Some(v) => {
            obj.f32("rem_km", v);
        }
        None => {
            obj.null("rem_km");
        }
    }
    obj.opt_u32("eta_sec", nav.eta_sec);
    obj.f32("off_route_m", nav.off_route_m);
    match nav.turn_direction {
        Some(d) => {
            obj.string("turn_direction", turn_direction_str(d));
        }
        None => {
            obj.null("turn_direction");
        }
    }
    obj.string("turn_severity", severity_str(nav.turn_severity));
    match nav.nav_source {
        Some(s) => {
            obj.string("nav_source", nav_source_str(s));
        }
        None => {
            obj.null("nav_source");
        }
    }
    match nav.heading_deg {
        Some(v) => {
            obj.f32("heading_deg", v);
        }
        None => {
            obj.null("heading_deg");
        }
    }
    match nav.weather {
        Some(w) => {
            obj.string("weather", weather_kind_str(w));
        }
        None => {
            obj.null("weather");
        }
    }
    match &nav.threat {
        Some(t) => {
            let mut threat = JsonObject::new();
            threat.raw("kind", &threat_kind_json(t.kind));
            threat
                .f32("dist_m", t.dist_m)
                .f32("rel_bearing_deg", t.rel_bearing_deg)
                .f32("delta_alt_m", t.delta_alt_m)
                .f32("closing_mps", t.closing_mps);
            obj.raw("threat", &threat.finish());
        }
        None => {
            obj.null("threat");
        }
    }
    obj.finish()
}

fn telemetry_json(t: &tj_core::TelemetryStrip) -> String {
    let mut obj = JsonObject::new();
    obj.f32("alt_m", t.alt_m)
        .f32("speed_mps", t.speed_mps)
        .f32("vs_mps", t.vs_mps)
        .u8("fuel_pct", t.fuel_pct)
        .u8("hull_pct", t.hull_pct)
        .bool("hull_dropping", t.hull_dropping)
        .u8("throttle_pct", t.throttle_pct)
        .bool("ap_on", t.ap_on)
        .bool("gear_down", t.gear_down)
        .bool("flaps_down", t.flaps_down)
        .bool("belt_on", t.belt_on)
        .opt_u32("endurance_sec", t.endurance_sec)
        .opt_u8("pax_seated", t.pax_seated)
        .opt_u8("pax_unbuckled", t.pax_unbuckled)
        .f32("pitch_deg", t.pitch_deg)
        .f32("roll_deg", t.roll_deg)
        .opt_f32("ap_heading", t.ap_heading)
        .opt_f32("ap_altitude", t.ap_altitude)
        .f32("ice_l", t.ice_l)
        .f32("ice_r", t.ice_r);
    obj.finish()
}

fn checklist_json(c: &tj_core::ChecklistDots) -> String {
    let mut obj = JsonObject::new();
    obj.string("doors", checklist_status_str(c.doors))
        .string("belts", checklist_status_str(c.belts))
        .string("gear", checklist_status_str(c.gear))
        .string("flaps", checklist_status_str(c.flaps))
        .string("ap", checklist_status_str(c.ap));
    obj.finish()
}

fn alert_lamps_json(alerts: &[tj_core::ActiveAlertLamp]) -> String {
    let mut out = String::from("[");
    for (i, alert) in alerts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let mut obj = JsonObject::new();
        obj.string("key", &alert.key)
            .string("label", &alert.label)
            .string("severity", priority_str(alert.severity))
            .string("icon", alert_icon_str(alert.icon));
        out.push_str(&obj.finish());
    }
    out.push(']');
    out
}

fn caption_pill_json(pill: &CaptionPill) -> String {
    let mut obj = JsonObject::new();
    obj.string("text", &pill.text)
        .string("priority", priority_str(pill.priority))
        .string("icon", alert_icon_str(pill.icon))
        .string("clip_id", pill.clip_id.as_str())
        .u8("extra_active_count", pill.extra_active_count)
        .u64("shown_at_ms", pill.shown_at_ms)
        .u64("expires_at_ms", pill.expires_at_ms);
    obj.finish()
}

fn map_json(map: &MapViewModel) -> String {
    let mut obj = JsonObject::new();
    match map.aircraft_x {
        Some(v) => {
            obj.f32("aircraft_x", v);
        }
        None => {
            obj.null("aircraft_x");
        }
    }
    match map.aircraft_y {
        Some(v) => {
            obj.f32("aircraft_y", v);
        }
        None => {
            obj.null("aircraft_y");
        }
    }
    obj.f32("dest_x", map.dest_x)
        .f32("distance_km", map.distance_km)
        .bool("has_contract", map.has_contract)
        .u8("biome", map.biome)
        .u8("danger", map.danger)
        .bool("is_night", map.is_night);
    match map.ridge_x {
        Some(v) => {
            obj.f32("ridge_x", v);
        }
        None => {
            obj.null("ridge_x");
        }
    }
    match map.ridge_alt {
        Some(v) => {
            obj.f32("ridge_alt", v);
        }
        None => {
            obj.null("ridge_alt");
        }
    }
    let mut waypoints = String::from("[");
    for (i, wp) in map.waypoints.iter().enumerate() {
        if i > 0 {
            waypoints.push(',');
        }
        let mut w = JsonObject::new();
        w.f32("x", wp.x).f32("y", wp.y);
        match wp.alt {
            Some(v) => {
                w.f32("alt", v);
            }
            None => {
                w.null("alt");
            }
        }
        waypoints.push_str(&w.finish());
    }
    waypoints.push(']');
    obj.raw("waypoints", &waypoints);

    let mut cells = String::from("[");
    for (i, cell) in map.weather_cells.iter().enumerate() {
        if i > 0 {
            cells.push(',');
        }
        let mut c = JsonObject::new();
        c.f32("x", cell.x)
            .f32("y", cell.y)
            .f32("radius", cell.radius)
            .string("kind", weather_kind_str(cell.kind))
            .f32("power", cell.power);
        cells.push_str(&c.finish());
    }
    cells.push(']');
    obj.raw("weather_cells", &cells);
    obj.finish()
}

fn diagnostics_json(d: &tj_core::EngineDiagnostics) -> String {
    let mut obj = JsonObject::new();
    obj.u64("snapshots_processed", d.snapshots_processed)
        .u64("world_epoch", d.world_epoch)
        .u64("flight_epoch", d.flight_epoch)
        .u64("garbage_hazards_filtered", d.garbage_hazards_filtered)
        .u64("garbage_stations_filtered", d.garbage_stations_filtered)
        .u64("voice_requests_emitted", d.voice_requests_emitted);
    obj.finish()
}

/// Serializes the complete `UiViewModel` to JSON (all fields, serde-compatible enum shapes).
pub fn ui_view_model_json(vm: &UiViewModel) -> String {
    let mut obj = JsonObject::new();
    obj.u64("updated_at_ms", vm.updated_at_ms)
        .raw("attach_status", &attach_status_json(&vm.attach_status));
    match &vm.replay {
        Some(status) => {
            obj.raw("replay", &replay_status_json(status));
        }
        None => {
            obj.null("replay");
        }
    }
    obj.string("role", role_str(vm.role))
        .string("session", session_str(vm.session))
        .u8("crew_count", vm.crew_count)
        .string("phase", phase_str(vm.phase))
        .string("guidance_tier", tier_str(vm.guidance_tier))
        .string("active_voice_pack", voice_pack_str(vm.active_voice_pack))
        .bool("muted", vm.muted)
        .raw("nav", &nav_json(&vm.nav));
    match &vm.telemetry {
        Some(t) => {
            obj.raw("telemetry", &telemetry_json(t));
        }
        None => {
            obj.null("telemetry");
        }
    }
    obj.raw("checklist", &checklist_json(&vm.checklist))
        .raw("active_alerts", &alert_lamps_json(&vm.active_alerts));
    match &vm.caption_pill {
        Some(pill) => {
            obj.raw("caption_pill", &caption_pill_json(pill));
        }
        None => {
            obj.null("caption_pill");
        }
    }
    match &vm.map {
        Some(map) => {
            obj.raw("map", &map_json(map));
        }
        None => {
            obj.null("map");
        }
    }
    obj.bool("standby_p0_wakeup", vm.standby_p0_wakeup)
        .raw("diagnostics", &diagnostics_json(&vm.diagnostics));
    obj.finish()
}

/// Shared config subset returned by `/api/pair`, SSE `state`, and `/api/settings`.
pub fn config_subset_json(
    cfg: &UserConfig,
    audio_target: MobileAudioTarget,
    include_language: bool,
) -> String {
    let mut obj = JsonObject::new();
    if include_language {
        obj.string("language", language_str(cfg.general.language));
    }
    obj.string("voice_pack", voice_pack_str(cfg.audio.voice_pack))
        .string("tier", tier_str(cfg.audio.tier))
        .f32("volume", cfg.audio.volume)
        .bool("muted", cfg.audio.muted)
        .string("audio_target", audio_target_str(audio_target))
        .bool("lite_hud_enabled", cfg.mobile.lite_hud_enabled)
        .string("theme_id", &cfg.mobile.theme_id)
        .opt_string("custom_accent", cfg.mobile.custom_accent.as_deref())
        .opt_string("custom_route_color", cfg.mobile.custom_route_color.as_deref())
        .string("aircraft_icon", &cfg.mobile.aircraft_icon);
    obj.finish()
}

fn theme_tokens_json(tokens: &super::themes::MobileThemeTokens) -> String {
    let mut obj = JsonObject::new();
    obj.string("bg_app", &tokens.bg_app)
        .string("bg_panel", &tokens.bg_panel)
        .string("bg_map", &tokens.bg_map)
        .string("map_grid", &tokens.map_grid)
        .string("border", &tokens.border)
        .string("text_primary", &tokens.text_primary)
        .string("text_secondary", &tokens.text_secondary)
        .string("accent", &tokens.accent)
        .string("route_line", &tokens.route_line)
        .string("route_done", &tokens.route_done)
        .string("signal_ok", &tokens.signal_ok)
        .string("signal_warn", &tokens.signal_warn)
        .string("signal_crit", &tokens.signal_crit)
        .string("radius_card", &tokens.radius_card)
        .string("border_width", &tokens.border_width)
        .string("shadow_card", &tokens.shadow_card);
    obj.finish()
}

fn theme_pack_json(pack: &MobileThemePack) -> String {
    let mut obj = JsonObject::new();
    obj.u32("schema_version", pack.schema_version)
        .string("id", &pack.id)
        .string("name_zh", &pack.name_zh)
        .string("name_en", &pack.name_en)
        .bool("is_dark", pack.is_dark)
        .bool("builtin", pack.builtin)
        .raw("tokens", &theme_tokens_json(&pack.tokens));
    obj.finish()
}

pub fn themes_json(themes: &[MobileThemePack]) -> String {
    let mut out = String::from("[");
    for (i, pack) in themes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&theme_pack_json(pack));
    }
    out.push(']');
    out
}

/// `/api/pair` 200 response body.
pub fn pair_response_json(
    session: &str,
    cfg: &UserConfig,
    audio_target: MobileAudioTarget,
    themes: &[MobileThemePack],
    is_replay: bool,
) -> String {
    let mut obj = JsonObject::new();
    obj.string("session", session)
        .u32("protocol_version", PROTOCOL_VERSION)
        .string("language", language_str(cfg.general.language))
        .raw("config", &config_subset_json(cfg, audio_target, false))
        .raw("themes", &themes_json(themes))
        .bool("is_replay", is_replay);
    obj.finish()
}

fn now_playing_json(clip: &RemoteAudioClip) -> String {
    let mut obj = JsonObject::new();
    obj.u64("seq", clip.seq)
        .string("clip_id", clip.clip_id.as_str())
        .string("caption", &clip.caption)
        .string("priority", priority_str(clip.priority))
        .u64("duration_ms", clip.duration_ms);
    obj.finish()
}

/// SSE `state` event payload (the JSON after `data:`).
#[allow(clippy::too_many_arguments)]
pub fn state_json(
    vm: &UiViewModel,
    cfg: &UserConfig,
    connection: &str,
    audio_target: MobileAudioTarget,
    effective_audio_target: MobileAudioTarget,
    audio_unlocked: bool,
    now_playing: Option<&RemoteAudioClip>,
) -> String {
    let mut mobile = JsonObject::new();
    mobile
        .string("connection", connection)
        .string("audio_target", audio_target_str(audio_target))
        .string(
            "effective_audio_target",
            audio_target_str(effective_audio_target),
        )
        .bool("audio_unlocked", audio_unlocked);

    let mut obj = JsonObject::new();
    obj.raw("vm", &ui_view_model_json(vm))
        .raw("config", &config_subset_json(cfg, audio_target, true))
        .raw("mobile", &mobile.finish());
    match now_playing {
        Some(clip) => {
            obj.raw("now_playing", &now_playing_json(clip));
        }
        None => {
            obj.null("now_playing");
        }
    }
    obj.finish()
}

/// SSE `audio` event payload.
pub fn audio_event_json(clip: &RemoteAudioClip, session_key: &str) -> String {
    let url = format!("/api/audio/{}.wav?s={}", clip.seq, session_key);
    let mut obj = JsonObject::new();
    obj.u64("seq", clip.seq)
        .string("clip_id", clip.clip_id.as_str())
        .string("priority", priority_str(clip.priority))
        .string("caption", &clip.caption)
        .u64("duration_ms", clip.duration_ms)
        .bool("interrupt", clip.interrupt)
        .string("url", &url);
    obj.finish()
}

pub fn error_json(code: &str) -> String {
    let mut obj = JsonObject::new();
    obj.string("error", code);
    obj.finish()
}

pub fn ok_json() -> String {
    let mut obj = JsonObject::new();
    obj.bool("ok", true);
    obj.finish()
}

pub fn language_wire_str(lang: UiLanguage) -> &'static str {
    language_str(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_parser_round_trips_strings_numbers_and_escapes() {
        let value = parse_json(r#"{"a":1,"b":[true,null,"x\n\u4f60\u597d"],"c":-2.5e1}"#).unwrap();
        assert_eq!(value.get("a").and_then(JsonValue::as_f64), Some(1.0));
        let arr = value.get("b").and_then(JsonValue::as_array).unwrap();
        assert_eq!(arr[0], JsonValue::Bool(true));
        assert_eq!(arr[1], JsonValue::Null);
        assert_eq!(arr[2].as_str(), Some("x\n你好"));
        assert_eq!(value.get("c").and_then(JsonValue::as_f64), Some(-25.0));
    }

    #[test]
    fn json_parser_rejects_malformed_and_deep_input() {
        assert!(parse_json("").is_err());
        assert!(parse_json("{").is_err());
        assert!(parse_json("{\"a\":1,}").is_err());
        assert!(parse_json("[1 2]").is_err());
        assert!(parse_json("\"unterminated").is_err());
        assert!(parse_json("01").is_err());
        let deep = "[".repeat(80) + &"]".repeat(80);
        assert!(parse_json(&deep).is_err());
    }

    #[test]
    fn json_string_escaper_handles_quotes_and_controls() {
        let mut out = String::new();
        write_json_string(&mut out, "a\"b\\c\n\u{0001}");
        assert_eq!(out, "\"a\\\"b\\\\c\\n\\u0001\"");
    }

    #[test]
    fn audio_event_matches_frozen_protocol() {
        use std::sync::Arc;
        let clip = RemoteAudioClip {
            seq: 12,
            clip_id: tj_core::ClipId::NavRem10km,
            priority: Priority::P2Normal,
            caption: Arc::from("剩余10公里"),
            duration_ms: 2100,
            interrupt: false,
            wav_bytes: Arc::from(&b"RIFF"[..]),
        };
        let json = audio_event_json(&clip, "sess123");
        let value = parse_json(&json).unwrap();
        assert_eq!(value.get("seq").and_then(JsonValue::as_f64), Some(12.0));
        assert_eq!(value.get("clip_id").and_then(JsonValue::as_str), Some("nav_rem_10km"));
        assert_eq!(value.get("priority").and_then(JsonValue::as_str), Some("P2Normal"));
        assert_eq!(value.get("caption").and_then(JsonValue::as_str), Some("剩余10公里"));
        assert_eq!(value.get("duration_ms").and_then(JsonValue::as_f64), Some(2100.0));
        assert_eq!(value.get("interrupt"), Some(&JsonValue::Bool(false)));
        assert_eq!(
            value.get("url").and_then(JsonValue::as_str),
            Some("/api/audio/12.wav?s=sess123")
        );
    }

    #[test]
    fn full_view_model_state_and_pair_payloads_are_valid_json() {
        use tj_core::{
            ActiveAlertLamp, AlertIconKind, ChecklistDotStatus, ChecklistDots, EngineDiagnostics,
            FlightPhase, GuidanceTier, MapViewModel, MobileAudioTarget, NavAlgoSource, NavViewModel,
            OffRouteSeverity, ReplayViewStatus, RoleMode, SessionMode, TelemetryStrip,
            ThreatHudIndicator, TurnDirection, VoicePackId, WeatherCell, WeatherKind, Waypoint,
        };
        let vm = UiViewModel {
            updated_at_ms: 123,
            attach_status: AttachStatus::Ready {
                pid: 42,
                build_fingerprint: "fp".to_string(),
                has_waypoints: true,
                way_probe_status: "ok".to_string(),
            },
            replay: Some(ReplayViewStatus {
                current_sec: 1.5,
                total_sec: 10.0,
                speed: 2.0,
                paused: false,
                finished: false,
            }),
            role: RoleMode::Pilot,
            session: SessionMode::Multi,
            crew_count: 2,
            phase: FlightPhase::Cruise,
            guidance_tier: GuidanceTier::Detailed,
            active_voice_pack: VoicePackId::MemeCopilot,
            muted: false,
            nav: NavViewModel {
                rem_km: Some(12.5),
                eta_sec: Some(600),
                off_route_m: 3.0,
                turn_direction: Some(TurnDirection::Left),
                turn_severity: OffRouteSeverity::Slight,
                nav_source: Some(NavAlgoSource::Waypoints),
                heading_deg: Some(45.0),
                weather: Some(WeatherKind::Storm),
                threat: Some(ThreatHudIndicator {
                    kind: tj_core::ThreatKind::Birds,
                    dist_m: 500.0,
                    rel_bearing_deg: -10.0,
                    delta_alt_m: 5.0,
                    closing_mps: 8.0,
                }),
            },
            telemetry: Some(TelemetryStrip {
                alt_m: 1200.0,
                speed_mps: 80.0,
                vs_mps: 2.0,
                fuel_pct: 77,
                hull_pct: 99,
                hull_dropping: false,
                throttle_pct: 60,
                ap_on: true,
                gear_down: false,
                flaps_down: false,
                belt_on: true,
                endurance_sec: Some(420),
                pax_seated: Some(9),
                pax_unbuckled: None,
                pitch_deg: -1.5,
                roll_deg: 6.25,
                ap_heading: Some(120.0),
                ap_altitude: None,
                ice_l: 0.25,
                ice_r: 0.0,
            }),
            checklist: ChecklistDots {
                doors: ChecklistDotStatus::Ok,
                belts: ChecklistDotStatus::Warning,
                gear: ChecklistDotStatus::Ok,
                flaps: ChecklistDotStatus::NotApplicable,
                ap: ChecklistDotStatus::Critical,
            },
            active_alerts: vec![ActiveAlertLamp {
                key: "fire".to_string(),
                label: "Fire".to_string(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Fire,
            }],
            caption_pill: Some(CaptionPill {
                text: "剩余10公里".to_string(),
                priority: Priority::P2Normal,
                icon: AlertIconKind::Nav,
                clip_id: tj_core::ClipId::NavRem10km,
                extra_active_count: 2,
                shown_at_ms: 1000,
                expires_at_ms: 4000,
            }),
            map: Some(MapViewModel {
                aircraft_x: Some(10.0),
                aircraft_y: Some(-5.0),
                dest_x: 1000.0,
                distance_km: 12.5,
                has_contract: true,
                biome: 3,
                danger: 2,
                is_night: true,
                ridge_x: Some(500.0),
                ridge_alt: Some(900.0),
                waypoints: vec![Waypoint {
                    x: 100.0,
                    y: 50.0,
                    alt: Some(800.0),
                }],
                weather_cells: vec![WeatherCell {
                    x: 300.0,
                    y: 200.0,
                    radius: 100.0,
                    kind: WeatherKind::Storm,
                    power: 0.7,
                }],
            }),
            standby_p0_wakeup: true,
            diagnostics: EngineDiagnostics {
                snapshots_processed: 10,
                world_epoch: 2,
                flight_epoch: 1,
                garbage_hazards_filtered: 0,
                garbage_stations_filtered: 0,
                voice_requests_emitted: 4,
            },
        };

        let vm_json = ui_view_model_json(&vm);
        let value = parse_json(&vm_json).expect("full UiViewModel JSON must parse");
        assert_eq!(value.get("updated_at_ms").and_then(JsonValue::as_f64), Some(123.0));
        assert_eq!(
            value
                .get("attach_status")
                .and_then(|v| v.get("Ready"))
                .and_then(|v| v.get("pid"))
                .and_then(JsonValue::as_f64),
            Some(42.0)
        );
        let telemetry = value.get("telemetry").unwrap();
        assert_eq!(telemetry.get("fuel_pct").and_then(JsonValue::as_f64), Some(77.0));
        assert_eq!(telemetry.get("pax_seated").and_then(JsonValue::as_f64), Some(9.0));
        assert_eq!(telemetry.get("pax_unbuckled"), Some(&JsonValue::Null));
        assert_eq!(telemetry.get("pitch_deg").and_then(JsonValue::as_f64), Some(-1.5));
        assert_eq!(telemetry.get("roll_deg").and_then(JsonValue::as_f64), Some(6.25));
        assert_eq!(telemetry.get("ap_heading").and_then(JsonValue::as_f64), Some(120.0));
        assert_eq!(telemetry.get("ap_altitude"), Some(&JsonValue::Null));
        assert_eq!(telemetry.get("ice_l").and_then(JsonValue::as_f64), Some(0.25));
        assert_eq!(telemetry.get("ice_r").and_then(JsonValue::as_f64), Some(0.0));
        let map = value.get("map").unwrap();
        assert_eq!(map.get("has_contract"), Some(&JsonValue::Bool(true)));
        assert_eq!(map.get("biome").and_then(JsonValue::as_f64), Some(3.0));
        assert_eq!(
            map.get("waypoints")
                .and_then(JsonValue::as_array)
                .map(|a| a.len()),
            Some(1)
        );
        assert_eq!(
            map.get("weather_cells")
                .and_then(JsonValue::as_array)
                .map(|a| a.len()),
            Some(1)
        );
        assert_eq!(
            value
                .get("caption_pill")
                .and_then(|v| v.get("clip_id"))
                .and_then(JsonValue::as_str),
            Some("nav_rem_10km")
        );
        assert_eq!(
            value
                .get("nav")
                .and_then(|v| v.get("threat"))
                .and_then(|v| v.get("kind"))
                .and_then(JsonValue::as_str),
            Some("Birds")
        );

        let cfg = UserConfig::default();
        let themes = crate::mobile::themes::builtin_themes();
        let state = state_json(
            &vm,
            &cfg,
            "connected",
            MobileAudioTarget::Phone,
            MobileAudioTarget::Phone,
            true,
            None,
        );
        let state_value = parse_json(&state).expect("state JSON must parse");
        assert_eq!(
            state_value
                .get("config")
                .and_then(|c| c.get("language"))
                .and_then(JsonValue::as_str),
            Some("zh_cn")
        );
        assert_eq!(
            state_value
                .get("mobile")
                .and_then(|m| m.get("effective_audio_target"))
                .and_then(JsonValue::as_str),
            Some("phone")
        );
        assert_eq!(state_value.get("now_playing"), Some(&JsonValue::Null));

        let pair = pair_response_json(
            "sess",
            &cfg,
            MobileAudioTarget::Phone,
            &themes,
            true,
        );
        let pair_value = parse_json(&pair).expect("pair JSON must parse");
        assert_eq!(pair_value.get("is_replay"), Some(&JsonValue::Bool(true)));
        assert_eq!(
            pair_value
                .get("themes")
                .and_then(JsonValue::as_array)
                .map(|a| a.len()),
            Some(4)
        );
        let themes_value =
            parse_json(&themes_json(&themes)).expect("themes JSON must parse");
        assert_eq!(
            themes_value
                .as_array()
                .map(|a| a.len()),
            Some(4)
        );
    }

    #[test]
    fn json_parser_rejects_multibyte_utf8_in_unicode_escape_without_panicking() {
        assert!(parse_json(r#""\u中😀""#).is_err());
        assert!(parse_json(r#""\u12中""#).is_err());
        assert!(parse_json(r#""\u004""#).is_err());
    }
}
