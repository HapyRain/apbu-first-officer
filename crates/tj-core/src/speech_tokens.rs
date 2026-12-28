use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::snapshot::WeatherKind;

/// Conversion factor from native game telemetry airspeed (`m/s`) to `km/h`.
pub const MPS_TO_KMH: f32 = 3.6;

/// Canonical Chinese natural-sentence / clause clip ID used by `pro_nav` inside `tokens/*.ogg`.
///
/// Unlike single-character numeral splicing (which introduces choppy per-syllable prosody),
/// every entry in [`pro_nav_token_catalog`] is a complete natural Mandarin sentence or full
/// clause synthesized in one pass (Doubao Seed-TTS 3.0):
/// - turns, weather cells, cruise speed (`10 km/h` steps), approach speed, and approach descend
///   are **single zero-seam sentences**;
/// - mountain ridge climb and takeoff airport briefing join **exactly 2 natural clauses** with
///   a soft comma pause.
///
/// Packs that do not provide `tokens/*.ogg` (such as `meme_copilot`) automatically fall back
/// to the corresponding full-sentence [`crate::ClipId`] while the HUD displays exact live values.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpeechToken(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown SpeechToken: '{0}'")]
pub struct ParseSpeechTokenError(pub String);

impl SpeechToken {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SpeechToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SpeechToken {
    type Err = ParseSpeechTokenError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if valid_token_ids().contains(s) {
            Ok(Self(s.to_owned()))
        } else {
            Err(ParseSpeechTokenError(s.to_owned()))
        }
    }
}

/// Official in-game English airport name for `TJContract::Biome` (`0..=6`).
pub const fn airport_name_en(biome: u8) -> Option<&'static str> {
    match biome {
        0 => Some("Coconut Strip"),
        1 => Some("Dusty Gulch"),
        2 => Some("Mount Regret"),
        3 => Some("Flatville Intl"),
        4 => Some("Yeehaw Intl"),
        5 => Some("Fort Forgotten"),
        6 => Some("Goat's Ledge"),
        _ => None,
    }
}

/// Official in-game Simplified Chinese airport name for `TJContract::Biome` (`0..=6`).
///
/// Extracted directly from the game's `TJReg` airport table (`Tropics`, `Desert`, `Alps`,
/// `Plains`, `Heartland`, `Nowhere`, `High Alps`) and its `zh-Hans` localization strings.
pub const fn airport_name_zh(biome: u8) -> Option<&'static str> {
    match biome {
        0 => Some("椰子机场"),
        1 => Some("尘土峡谷"),
        2 => Some("后悔山"),
        3 => Some("平原镇国际机场"),
        4 => Some("嘿哈国际机场"),
        5 => Some("遗忘堡"),
        6 => Some("山羊崖"),
        _ => None,
    }
}

/// Converts airspeed in `m/s` to `km/h` rounded to the nearest `10 km/h` (finite-guarded).
pub fn mps_to_kmh_rounded_10(mps: f32) -> u16 {
    if !mps.is_finite() || mps <= 0.0 {
        return 0;
    }
    let kmh = (mps * MPS_TO_KMH).clamp(0.0, 9990.0);
    (((kmh / 10.0).round() as u32) * 10).min(9990) as u16
}

/// Rounds an altitude in meters to the nearest `100 m` (clamped `0..=9900`, finite-guarded).
pub fn round_100_m(alt_m: f32) -> u32 {
    if !alt_m.is_finite() || alt_m <= 0.0 {
        return 0;
    }
    let alt = alt_m.clamp(0.0, 9900.0);
    (((alt / 100.0).round() as u32) * 100).min(9900)
}

/// Rounds a lookahead distance to the nearest `0.5 km` within `0.5..=9.5` — the exact grid
/// spoken by turn and weather phrases (`1.3 -> 1.5`, `2.1 -> 2.0`, `NaN -> 0.5`).
pub fn round_half_km(km: f32) -> f32 {
    let clamped = if km.is_finite() {
        km.clamp(0.5, 9.5)
    } else {
        0.5
    };
    let halves = ((clamped * 2.0).round() as u32).clamp(1, 19);
    halves as f32 / 2.0
}

/// Converts an integer `0..=9999` into natural Mandarin text (`380 -> "三百八十"`, `1200 -> "一千两百"`).
pub fn chinese_int_text(n: u32, use_liang: bool) -> String {
    debug_assert!(n <= 9999, "chinese_int_text clamps values above 9999");
    let n = n.min(9999);
    if n == 0 {
        return "零".to_string();
    }
    if n == 2 && use_liang {
        return "两".to_string();
    }
    const D: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    let qian = n / 1000;
    let bai = (n % 1000) / 100;
    let shi = (n % 100) / 10;
    let ge = n % 10;

    let mut out = String::new();
    let mut need_zero = false;
    if qian > 0 {
        out.push_str(if qian == 2 { "两" } else { D[qian as usize] });
        out.push('千');
    }
    if bai > 0 {
        out.push_str(if bai == 2 { "两" } else { D[bai as usize] });
        out.push('百');
    } else if qian > 0 && (shi > 0 || ge > 0) {
        need_zero = true;
    }
    if shi > 0 {
        if need_zero {
            out.push('零');
            need_zero = false;
        }
        if shi > 1 || qian > 0 || bai > 0 {
            out.push_str(D[shi as usize]);
        }
        out.push('十');
    } else if bai > 0 && ge > 0 {
        need_zero = true;
    }
    if ge > 0 {
        if need_zero {
            out.push('零');
        }
        out.push_str(D[ge as usize]);
    }
    out
}

/// Converts a distance in km (snapped to `0.5 km`) into natural Mandarin text
/// (`1.5 -> "一点五"`, `2.0 -> "两"`, `2.5 -> "两点五"`).
pub fn chinese_km_text(km: f32) -> String {
    let halves = (round_half_km(km) * 2.0).round() as u32;
    let whole = halves / 2;
    let half = halves % 2 == 1;
    let mut out = chinese_int_text(whole, true);
    if half {
        out.push_str("点五");
    }
    out
}

fn km_suffix(km: f32) -> u32 {
    ((round_half_km(km) * 10.0).round() as u32).clamp(5, 95)
}

/// Canonical natural-sentence & 2-clause phrase catalog required in `pro_nav/manifest.toml`.
///
/// Total: 173 items (0 single-character numeral tokens).
pub fn pro_nav_token_catalog() -> &'static Vec<(String, String)> {
    static CATALOG: OnceLock<Vec<(String, String)>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut out = Vec::with_capacity(180);

        // A. Upcoming turns (10 whole sentences: 1.0..=3.0 km step 0.5, L/R)
        for (code, dir) in [("l", "左转"), ("r", "右转")] {
            for tenths in [10u32, 15, 20, 25, 30] {
                let km = tenths as f32 / 10.0;
                out.push((
                    format!("turn_{code}_{tenths}"),
                    format!("前方{}公里后{dir}。", chinese_km_text(km)),
                ));
            }
        }

        // B. Upcoming weather cells (32 whole sentences: 4 kinds × 1.0..=4.5 km step 0.5)
        for (code, label) in [
            ("storm", "雷暴区"),
            ("ice", "结冰区"),
            ("turb", "强湍流区"),
            ("air", "气穴区"),
        ] {
            for tenths in [10u32, 15, 20, 25, 30, 35, 40, 45] {
                let km = tenths as f32 / 10.0;
                out.push((
                    format!("wx_{code}_{tenths}"),
                    format!("前方{}公里有{label}，请提前规划。", chinese_km_text(km)),
                ));
            }
        }

        // C. Cruise periodic speed readout (26 whole sentences: 250..=500 km/h step 10)
        for kmh in (250u32..=500).step_by(10) {
            out.push((
                format!("spd_ok_{kmh}"),
                format!(
                    "当前时速约{}公里每小时，巡航状态良好。",
                    chinese_int_text(kmh, false)
                ),
            ));
        }

        // D. Cruise too fast (11 whole sentences: 500..=600 km/h step 10 -> suggest 400)
        for kmh in (500u32..=600).step_by(10) {
            out.push((
                format!("spd_fast_{kmh}"),
                format!(
                    "当前时速约{}公里每小时，偏快，建议巡航四百公里每小时。",
                    chinese_int_text(kmh, false)
                ),
            ));
        }

        // E. Cruise too slow (7 whole sentences: 180..=240 km/h step 10 -> suggest 340)
        for kmh in (180u32..=240).step_by(10) {
            out.push((
                format!("spd_slow_{kmh}"),
                format!(
                    "当前时速约{}公里每小时，偏低，建议提速至三百四十公里每小时。",
                    chinese_int_text(kmh, false)
                ),
            ));
        }

        // F. Pre-approach slow down (24 whole sentences: 370..=600 km/h step 10 -> suggest 270)
        for kmh in (370u32..=600).step_by(10) {
            out.push((
                format!("app_spd_{kmh}"),
                format!(
                    "前方即将进近，当前时速约{}公里每小时，建议提前减速至二百七十公里每小时。",
                    chinese_int_text(kmh, false)
                ),
            ));
        }

        // G. Pre-approach descend (15 whole sentences: 1100..=2500 m step 100)
        for alt in (1100u32..=2500).step_by(100) {
            out.push((
                format!("app_alt_{alt}"),
                format!(
                    "前方即将进近，当前高度约{}米，请提前规划下降。",
                    chinese_int_text(alt, false)
                ),
            ));
        }

        // H. Ridge climb 2-clause pairs (16 target + 17 current = 33 clauses, 1 natural comma)
        for alt in (500u32..=2000).step_by(100) {
            out.push((
                format!("ridge_to_{alt}"),
                format!(
                    "前方山脊，建议拉升至{}米，",
                    chinese_int_text(alt, false)
                ),
            ));
        }
        for alt in (200u32..=1800).step_by(100) {
            out.push((
                format!("ridge_cur_{alt}"),
                format!(
                    "当前高度约{}米，请提前规划。",
                    chinese_int_text(alt, false)
                ),
            ));
        }

        // I. Takeoff airport briefing 2-clause pairs (7 airports + 8 difficulty tails = 15 clauses)
        for biome in 0..=6u8 {
            if let Some(name) = airport_name_zh(biome) {
                out.push((format!("apt_{biome}"), format!("本班飞往{name}，")));
            }
        }
        for (code, line) in [
            ("clear", "全程晴空，注意平稳起降。"),
            ("storm", "沿途有雷暴天气，注意防冰与稳杆。"),
            ("ice", "沿途有结冰雨雪区，留意机翼除冰。"),
            ("turb", "沿途有颠簸气流，请系好安全带。"),
            ("air_pockets", "沿途有气穴颠簸，注意高度波动。"),
            ("ridge", "航线需翻越山脊，请提前拉升高度。"),
            ("night", "本次为夜间飞行，进近请提前控速对准。"),
            ("high_danger", "本班航段危险度较高，请留足修正余量。"),
        ] {
            out.push((format!("brief_{code}"), line.to_string()));
        }

        out
    })
}

/// Canonical natural-sentence & 2-clause English phrase catalog for `pro_nav_en/manifest.toml`.
///
/// Shares the exact same 173 token IDs as [`pro_nav_token_catalog`].
pub fn pro_nav_en_token_catalog() -> &'static Vec<(String, String)> {
    static CATALOG_EN: OnceLock<Vec<(String, String)>> = OnceLock::new();
    CATALOG_EN.get_or_init(|| {
        let mut out = Vec::with_capacity(180);

        for (code, dir) in [("l", "left"), ("r", "right")] {
            for tenths in [10u32, 15, 20, 25, 30] {
                let km = tenths as f32 / 10.0;
                let km_str = if tenths % 10 == 0 {
                    format!("{}", tenths / 10)
                } else {
                    format!("{km:.1}")
                };
                let unit = if tenths == 10 { "kilometer" } else { "kilometers" };
                out.push((
                    format!("turn_{code}_{tenths}"),
                    format!("Turn {dir} in {km_str} {unit}."),
                ));
            }
        }

        for (code, label) in [
            ("storm", "Storm cell"),
            ("ice", "Icing zone"),
            ("turb", "Severe turbulence"),
            ("air", "Air pockets"),
        ] {
            for tenths in [10u32, 15, 20, 25, 30, 35, 40, 45] {
                let km = tenths as f32 / 10.0;
                let km_str = if tenths % 10 == 0 {
                    format!("{}", tenths / 10)
                } else {
                    format!("{km:.1}")
                };
                let unit = if tenths == 10 { "kilometer" } else { "kilometers" };
                out.push((
                    format!("wx_{code}_{tenths}"),
                    format!("{label} {km_str} {unit} ahead, plan ahead."),
                ));
            }
        }

        for kmh in (250u32..=500).step_by(10) {
            out.push((
                format!("spd_ok_{kmh}"),
                format!("Speed about {kmh} kilometers per hour. Cruise normal."),
            ));
        }

        for kmh in (500u32..=600).step_by(10) {
            out.push((
                format!("spd_fast_{kmh}"),
                format!("Speed about {kmh} kilometers per hour, too fast. Reduce to 400."),
            ));
        }

        for kmh in (180u32..=240).step_by(10) {
            out.push((
                format!("spd_slow_{kmh}"),
                format!("Speed about {kmh} kilometers per hour, too slow. Accelerate to 340."),
            ));
        }

        for kmh in (370u32..=600).step_by(10) {
            out.push((
                format!("app_spd_{kmh}"),
                format!("Approaching destination. Speed about {kmh}, reduce to 270 kilometers per hour."),
            ));
        }

        for alt in (1100u32..=2500).step_by(100) {
            out.push((
                format!("app_alt_{alt}"),
                format!("Approaching destination. Altitude about {alt} meters, plan descent."),
            ));
        }

        for alt in (500u32..=2000).step_by(100) {
            out.push((
                format!("ridge_to_{alt}"),
                format!("Ridge ahead. Climb to {alt} meters,"),
            ));
        }
        for alt in (200u32..=1800).step_by(100) {
            out.push((
                format!("ridge_cur_{alt}"),
                format!("current altitude about {alt} meters."),
            ));
        }

        for biome in 0..=6u8 {
            let spoken = match biome {
                0 => "Coconut Strip",
                1 => "Dusty Gulch",
                2 => "Mount Regret",
                3 => "Flatville International",
                4 => "Yeehaw International",
                5 => "Fort Forgotten",
                6 => "Goat's Ledge",
                _ => continue,
            };
            out.push((format!("apt_{biome}"), format!("Bound for {spoken},")));
        }
        for (code, line) in [
            ("clear", "clear skies along the route."),
            ("storm", "storms ahead, watch icing and attitude."),
            ("ice", "icing zone ahead, monitor de-ice."),
            ("turb", "turbulence expected, fasten seatbelts."),
            ("air_pockets", "air pockets ahead, watch altitude."),
            ("ridge", "terrain ridge ahead, climb early."),
            ("night", "night approach, stabilize speed early."),
            ("high_danger", "high risk route, keep extra margin."),
        ] {
            out.push((format!("brief_{code}"), line.to_string()));
        }

        out
    })
}

fn valid_token_ids() -> &'static HashSet<&'static str> {
    static IDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    IDS.get_or_init(|| pro_nav_token_catalog().iter().map(|(id, _)| id.as_str()).collect())
}

/// Exact set of canonical token IDs expected in `pro_nav/manifest.toml`.
pub fn pro_nav_token_ids() -> HashSet<SpeechToken> {
    pro_nav_token_catalog()
        .iter()
        .map(|(id, _)| SpeechToken(id.clone()))
        .collect()
}

/// `前方 [X] 公里后左转/右转` (single zero-seam sentence)
pub fn tokens_upcoming_turn(dist_km: f32, left: bool) -> Vec<SpeechToken> {
    let tenths = km_suffix(dist_km).clamp(10, 30);
    let code = if left { "l" } else { "r" };
    vec![SpeechToken(format!("turn_{code}_{tenths}"))]
}

/// `前方山脊，建议拉升至 [target] 米，` + `当前高度约 [cur] 米，请提前规划。` (2 clauses)
pub fn tokens_upcoming_ridge(recommended_alt_m: u32, current_alt_m: u32) -> Vec<SpeechToken> {
    let target = (recommended_alt_m.saturating_add(50) / 100).saturating_mul(100).clamp(500, 2000);
    let cur = (current_alt_m.saturating_add(50) / 100).saturating_mul(100).clamp(200, 1800);
    vec![
        SpeechToken(format!("ridge_to_{target}")),
        SpeechToken(format!("ridge_cur_{cur}")),
    ]
}

/// `前方 [X] 公里有[雷暴/结冰/强湍流/气穴]区，请提前规划。` (single zero-seam sentence)
pub fn tokens_upcoming_weather(dist_km: f32, kind: WeatherKind) -> Option<Vec<SpeechToken>> {
    let code = match kind {
        WeatherKind::Storm => "storm",
        WeatherKind::Ice => "ice",
        WeatherKind::Turbulence => "turb",
        WeatherKind::AirPockets => "air",
        WeatherKind::Clear => return None,
    };
    let tenths = km_suffix(dist_km).clamp(10, 45);
    Some(vec![SpeechToken(format!("wx_{code}_{tenths}"))])
}

/// `当前时速约 [cur] 公里每小时，巡航状态良好。` (single zero-seam sentence)
pub fn tokens_cruise_speed_periodic(current_kmh: u32) -> Vec<SpeechToken> {
    let snapped = (current_kmh.saturating_add(5) / 10).saturating_mul(10).clamp(250, 500);
    vec![SpeechToken(format!("spd_ok_{snapped}"))]
}

/// `当前时速约 [cur] 公里每小时，偏快，建议巡航四百公里每小时。` (single zero-seam sentence)
pub fn tokens_cruise_speed_too_fast(current_kmh: u32) -> Vec<SpeechToken> {
    let snapped = (current_kmh.saturating_add(5) / 10).saturating_mul(10).clamp(500, 600);
    vec![SpeechToken(format!("spd_fast_{snapped}"))]
}

/// `当前时速约 [cur] 公里每小时，偏低，建议提速至三百四十公里每小时。` (single zero-seam sentence)
pub fn tokens_cruise_speed_too_slow(current_kmh: u32) -> Vec<SpeechToken> {
    let snapped = (current_kmh.saturating_add(5) / 10).saturating_mul(10).clamp(180, 240);
    vec![SpeechToken(format!("spd_slow_{snapped}"))]
}

/// `前方即将进近，当前时速约 [cur] 公里每小时，建议提前减速至二百七十公里每小时。`
pub fn tokens_pre_approach_slow_down(current_kmh: u32) -> Vec<SpeechToken> {
    let snapped = (current_kmh.saturating_add(5) / 10).saturating_mul(10).clamp(370, 600);
    vec![SpeechToken(format!("app_spd_{snapped}"))]
}

/// `前方即将进近，当前高度约 [cur] 米，请提前规划下降。`
pub fn tokens_pre_approach_descend(current_alt_m: u32) -> Vec<SpeechToken> {
    let snapped = (current_alt_m.saturating_add(50) / 100).saturating_mul(100).clamp(1100, 2500);
    vec![SpeechToken(format!("app_alt_{snapped}"))]
}

/// Selects the highest-priority takeoff difficulty tail key (`brief_<code>`) and short label.
pub fn takeoff_difficulty_code(
    dominant_weather: Option<WeatherKind>,
    has_ridge: bool,
    is_night: bool,
    danger: u8,
) -> (&'static str, &'static str) {
    match dominant_weather {
        Some(WeatherKind::Storm) => ("storm", "雷暴"),
        Some(WeatherKind::Ice) => ("ice", "结冰雨雪"),
        Some(WeatherKind::AirPockets) => ("air_pockets", "气穴颠簸"),
        Some(WeatherKind::Turbulence) => ("turb", "强颠簸"),
        _ if has_ridge => ("ridge", "山脊地形"),
        _ if is_night => ("night", "夜间飞行"),
        _ if danger >= 2 => ("high_danger", "高危航段"),
        _ => ("clear", "晴空"),
    }
}

/// Short English difficulty badge matching [`takeoff_difficulty_code`].
pub const fn takeoff_difficulty_label_en(code: &str) -> &'static str {
    if eq_bytes(code.as_bytes(), b"storm") {
        "STORM"
    } else if eq_bytes(code.as_bytes(), b"ice") {
        "ICE"
    } else if eq_bytes(code.as_bytes(), b"air_pockets") {
        "AIR PKT"
    } else if eq_bytes(code.as_bytes(), b"turb") {
        "TURB"
    } else if eq_bytes(code.as_bytes(), b"ridge") {
        "RIDGE"
    } else if eq_bytes(code.as_bytes(), b"night") {
        "NIGHT"
    } else if eq_bytes(code.as_bytes(), b"high_danger") {
        "HIGH RISK"
    } else {
        "CLEAR"
    }
}

const fn eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// `本班飞往 [机场名]，` + `[难点短句]。` (2 natural clauses; empty if unknown future `biome`).
pub fn tokens_takeoff_briefing(
    biome: u8,
    dominant_weather: Option<WeatherKind>,
    has_ridge: bool,
    is_night: bool,
    danger: u8,
) -> Vec<SpeechToken> {
    if airport_name_zh(biome).is_none() {
        return Vec::new();
    }
    let (code, _) = takeoff_difficulty_code(dominant_weather, has_ridge, is_night, danger);
    vec![
        SpeechToken(format!("apt_{biome}")),
        SpeechToken(format!("brief_{code}")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_count_unique_and_round_trips() {
        let cat = pro_nav_token_catalog();
        assert_eq!(cat.len(), 173);
        let ids: HashSet<&str> = cat.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids.len(), cat.len(), "duplicate token IDs in catalog");

        for (id, text) in cat {
            assert!(!text.trim().is_empty(), "empty text for {id}");
            let parsed = SpeechToken::from_str(id).unwrap();
            assert_eq!(parsed.as_str(), id);
            let json = serde_json::to_string(&parsed).unwrap();
            assert_eq!(json, format!("\"{id}\""));
            assert_eq!(serde_json::from_str::<SpeechToken>(&json).unwrap(), parsed);
        }
        assert!(SpeechToken::from_str("num_5").is_err());
        assert!(SpeechToken::from_str("nonexistent").is_err());
    }

    #[test]
    fn kmh_rounding_and_phrase_builders_resolve_in_catalog() {
        assert_eq!(mps_to_kmh_rounded_10(100.0), 360);
        assert_eq!(mps_to_kmh_rounded_10(111.0), 400);
        assert_eq!(mps_to_kmh_rounded_10(75.0), 270);
        assert_eq!(mps_to_kmh_rounded_10(f32::NAN), 0);
        assert_eq!(mps_to_kmh_rounded_10(f32::MAX), 9990);
        assert_eq!(round_100_m(f32::MAX), 9900);
        assert_eq!(tokens_upcoming_ridge(u32::MAX, u32::MAX)[0].as_str(), "ridge_to_2000");

        assert_eq!(chinese_int_text(380, false), "三百八十");
        assert_eq!(chinese_int_text(1200, false), "一千两百");
        assert_eq!(chinese_km_text(2.0), "两");
        assert_eq!(chinese_km_text(2.5), "两点五");
        assert_eq!(chinese_km_text(1.3), "一点五");

        for seq in [
            tokens_upcoming_turn(2.1, true),
            tokens_upcoming_turn(1.4, false),
            tokens_upcoming_ridge(1180, 660),
            tokens_upcoming_weather(2.6, WeatherKind::Storm).unwrap(),
            tokens_cruise_speed_periodic(382),
            tokens_cruise_speed_too_fast(518),
            tokens_cruise_speed_too_slow(213),
            tokens_pre_approach_slow_down(426),
            tokens_pre_approach_descend(1340),
            tokens_takeoff_briefing(4, None, false, false, 1),
            tokens_takeoff_briefing(1, Some(WeatherKind::AirPockets), false, true, 2),
        ] {
            for tok in seq {
                assert!(
                    SpeechToken::from_str(tok.as_str()).is_ok(),
                    "builder emitted unknown token `{tok}`"
                );
            }
        }
        assert!(tokens_takeoff_briefing(99, None, false, false, 0).is_empty());

        let en_ids: HashSet<&str> = pro_nav_en_token_catalog()
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        let zh_ids: HashSet<&str> = pro_nav_token_catalog()
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(en_ids, zh_ids, "pro_nav_en catalog IDs must match pro_nav 1:1");
    }
}
