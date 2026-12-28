use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::snapshot::WeatherKind;

/// Canonical Chinese navigation speech token used by `pro_nav` for dynamic
/// GaoDe-style spliced announcements (exact live airspeed `m/s`, altitude `m`,
/// and lookahead distance `km`).
///
/// Packs that do not provide `tokens/*.ogg` (such as `meme_copilot`) seamlessly
/// fall back to the natural full-sentence [`crate::ClipId`] while the HUD still
/// displays the exact dynamic caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum SpeechToken {
    // Numerals (15)
    #[serde(rename = "num_0")]
    Num0 = 0,
    #[serde(rename = "num_1")]
    Num1,
    #[serde(rename = "num_2")]
    Num2,
    NumLiang,
    #[serde(rename = "num_3")]
    Num3,
    #[serde(rename = "num_4")]
    Num4,
    #[serde(rename = "num_5")]
    Num5,
    #[serde(rename = "num_6")]
    Num6,
    #[serde(rename = "num_7")]
    Num7,
    #[serde(rename = "num_8")]
    Num8,
    #[serde(rename = "num_9")]
    Num9,
    NumShi,
    NumBai,
    NumQian,
    NumDian,

    // Carrier phrases (20)
    PAhead,
    PKmTurnLeft,
    PKmTurnRight,
    PKmStorm,
    PKmIce,
    PKmTurbulence,
    PKmAirPockets,
    PRidgeClimbTo,
    PCurAlt,
    PMPlanAhead,
    PMDescendAhead,
    PCurSpeed,
    PMps,
    PMpsCruiseOk,
    PSuggestCruise,
    PLowAccelTo,
    PApproachCurSpeed,
    PSuggestSlowTo,
    PApproachCurAlt,
    PUnitM,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown SpeechToken: '{0}'")]
pub struct ParseSpeechTokenError(pub String);

const TOKEN_NAMES: [&str; SpeechToken::COUNT] = [
    "num_0",
    "num_1",
    "num_2",
    "num_liang",
    "num_3",
    "num_4",
    "num_5",
    "num_6",
    "num_7",
    "num_8",
    "num_9",
    "num_shi",
    "num_bai",
    "num_qian",
    "num_dian",
    "p_ahead",
    "p_km_turn_left",
    "p_km_turn_right",
    "p_km_storm",
    "p_km_ice",
    "p_km_turbulence",
    "p_km_air_pockets",
    "p_ridge_climb_to",
    "p_cur_alt",
    "p_m_plan_ahead",
    "p_m_descend_ahead",
    "p_cur_speed",
    "p_mps",
    "p_mps_cruise_ok",
    "p_suggest_cruise",
    "p_low_accel_to",
    "p_approach_cur_speed",
    "p_suggest_slow_to",
    "p_approach_cur_alt",
    "p_unit_m",
];

impl SpeechToken {
    pub const COUNT: usize = 35;

    pub const ALL: &'static [SpeechToken] = &[
        Self::Num0,
        Self::Num1,
        Self::Num2,
        Self::NumLiang,
        Self::Num3,
        Self::Num4,
        Self::Num5,
        Self::Num6,
        Self::Num7,
        Self::Num8,
        Self::Num9,
        Self::NumShi,
        Self::NumBai,
        Self::NumQian,
        Self::NumDian,
        Self::PAhead,
        Self::PKmTurnLeft,
        Self::PKmTurnRight,
        Self::PKmStorm,
        Self::PKmIce,
        Self::PKmTurbulence,
        Self::PKmAirPockets,
        Self::PRidgeClimbTo,
        Self::PCurAlt,
        Self::PMPlanAhead,
        Self::PMDescendAhead,
        Self::PCurSpeed,
        Self::PMps,
        Self::PMpsCruiseOk,
        Self::PSuggestCruise,
        Self::PLowAccelTo,
        Self::PApproachCurSpeed,
        Self::PSuggestSlowTo,
        Self::PApproachCurAlt,
        Self::PUnitM,
    ];

    #[inline]
    pub const fn as_str(self) -> &'static str {
        TOKEN_NAMES[self as usize]
    }

    /// True if this token is a numeral/unit building block (`num_*`), which splices
    /// tighter than full clause boundaries.
    #[inline]
    pub const fn is_numeral(self) -> bool {
        (self as u8) <= (Self::NumDian as u8)
    }

    const fn digit(d: u32) -> Self {
        match d {
            0 => Self::Num0,
            1 => Self::Num1,
            2 => Self::Num2,
            3 => Self::Num3,
            4 => Self::Num4,
            5 => Self::Num5,
            6 => Self::Num6,
            7 => Self::Num7,
            8 => Self::Num8,
            _ => Self::Num9,
        }
    }
}

impl fmt::Display for SpeechToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SpeechToken {
    type Err = ParseSpeechTokenError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        for &tok in Self::ALL {
            if tok.as_str() == s {
                return Ok(tok);
            }
        }
        Err(ParseSpeechTokenError(s.to_owned()))
    }
}

/// Converts an integer `0..=9999` into natural Mandarin speech tokens.
///
/// Examples:
/// - `2` (`use_liang = true`) -> `两`
/// - `15` -> `十五`
/// - `115` -> `一百一十五`
/// - `200` -> `两百`
/// - `950` -> `九百五十`
/// - `1050` -> `一千零五十`
/// - `1200` -> `一千两百`
pub fn chinese_int_tokens(n: u32, use_liang: bool) -> Vec<SpeechToken> {
    debug_assert!(n <= 9999, "chinese_int_tokens clamps values above 9999");
    let n = n.min(9999);
    if n == 0 {
        return vec![SpeechToken::Num0];
    }
    if n == 2 && use_liang {
        return vec![SpeechToken::NumLiang];
    }

    let qian = n / 1000;
    let bai = (n % 1000) / 100;
    let shi = (n % 100) / 10;
    let ge = n % 10;

    let mut out = Vec::with_capacity(8);
    let mut need_zero = false;

    if qian > 0 {
        out.push(if qian == 2 {
            SpeechToken::NumLiang
        } else {
            SpeechToken::digit(qian)
        });
        out.push(SpeechToken::NumQian);
    }

    if bai > 0 {
        out.push(if bai == 2 {
            SpeechToken::NumLiang
        } else {
            SpeechToken::digit(bai)
        });
        out.push(SpeechToken::NumBai);
    } else if qian > 0 && (shi > 0 || ge > 0) {
        need_zero = true;
    }

    if shi > 0 {
        if need_zero {
            out.push(SpeechToken::Num0);
            need_zero = false;
        }
        // "十五" when standalone 10..=19, but "一百一十五" / "一千零一十五" when higher places exist.
        if shi > 1 || qian > 0 || bai > 0 {
            out.push(SpeechToken::digit(shi));
        }
        out.push(SpeechToken::NumShi);
    } else if bai > 0 && ge > 0 {
        need_zero = true;
    }

    if ge > 0 {
        if need_zero {
            out.push(SpeechToken::Num0);
        }
        out.push(SpeechToken::digit(ge));
    }

    out
}

/// Rounds a lookahead distance to the nearest `0.5 km` within `0.5..=9.5` — the exact grid
/// [`chinese_km_tokens`] speaks. Callers use this for captions too, so the subtitle and the
/// spoken distance always agree (e.g. `1.3 -> 1.5`, `2.1 -> 2.0`, `NaN -> 0.5`).
pub fn round_half_km(km: f32) -> f32 {
    let clamped = if km.is_finite() {
        km.clamp(0.5, 9.5)
    } else {
        0.5
    };
    let halves = ((clamped * 2.0).round() as u32).clamp(1, 19);
    halves as f32 / 2.0
}

/// Converts a lookahead distance in km (clamped `0.5..=9.5`, rounded to nearest `0.5 km`)
/// into natural Mandarin tokens (e.g. `2.0 -> 两`, `1.5 -> 一点五`, `2.5 -> 两点五`, `3.0 -> 三`).
pub fn chinese_km_tokens(km: f32) -> Vec<SpeechToken> {
    let halves = (round_half_km(km) * 2.0).round() as u32;
    let whole = halves / 2;
    let half = halves % 2 == 1;
    // Integer part uses 两 for 2 (两公里 / 两点五公里).
    let mut out = chinese_int_tokens(whole, true);
    if half {
        out.push(SpeechToken::NumDian);
        out.push(SpeechToken::Num5);
    }
    out
}

/// `前方 [X] 公里后左转/右转`
pub fn tokens_upcoming_turn(dist_km: f32, left: bool) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PAhead];
    seq.extend(chinese_km_tokens(dist_km));
    seq.push(if left {
        SpeechToken::PKmTurnLeft
    } else {
        SpeechToken::PKmTurnRight
    });
    seq
}

/// `前方山脊，建议拉升至 [target] 米，当前高度 [cur] 米，请提前规划`
pub fn tokens_upcoming_ridge(recommended_alt_m: u32, current_alt_m: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PRidgeClimbTo];
    seq.extend(chinese_int_tokens(recommended_alt_m, false));
    seq.push(SpeechToken::PUnitM);
    seq.push(SpeechToken::PCurAlt);
    seq.extend(chinese_int_tokens(current_alt_m, false));
    seq.push(SpeechToken::PMPlanAhead);
    seq
}

/// `前方 [X] 公里有[雷暴/结冰/强湍流/气穴]区，请提前规划`
pub fn tokens_upcoming_weather(dist_km: f32, kind: WeatherKind) -> Option<Vec<SpeechToken>> {
    let tail = match kind {
        WeatherKind::Storm => SpeechToken::PKmStorm,
        WeatherKind::Ice => SpeechToken::PKmIce,
        WeatherKind::Turbulence => SpeechToken::PKmTurbulence,
        WeatherKind::AirPockets => SpeechToken::PKmAirPockets,
        WeatherKind::Clear => return None,
    };
    let mut seq = vec![SpeechToken::PAhead];
    seq.extend(chinese_km_tokens(dist_km));
    seq.push(tail);
    Some(seq)
}

/// `当前空速 [cur] 米每秒，巡航状态良好`
pub fn tokens_cruise_speed_periodic(current_mps: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PCurSpeed];
    seq.extend(chinese_int_tokens(current_mps, false));
    seq.push(SpeechToken::PMpsCruiseOk);
    seq
}

/// `当前空速 [cur] 米每秒，建议巡航 [suggested] 米每秒`
pub fn tokens_cruise_speed_too_fast(current_mps: u32, suggested_mps: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PCurSpeed];
    seq.extend(chinese_int_tokens(current_mps, false));
    seq.push(SpeechToken::PMps);
    seq.push(SpeechToken::PSuggestCruise);
    seq.extend(chinese_int_tokens(suggested_mps, false));
    seq.push(SpeechToken::PMps);
    seq
}

/// `当前空速 [cur] 米每秒，偏低，建议提速至 [suggested] 米每秒`
pub fn tokens_cruise_speed_too_slow(current_mps: u32, suggested_mps: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PCurSpeed];
    seq.extend(chinese_int_tokens(current_mps, false));
    seq.push(SpeechToken::PMps);
    seq.push(SpeechToken::PLowAccelTo);
    seq.extend(chinese_int_tokens(suggested_mps, false));
    seq.push(SpeechToken::PMps);
    seq
}

/// `前方即将进近，当前空速 [cur] 米每秒，建议提前减速至 [target] 米每秒`
pub fn tokens_pre_approach_slow_down(current_mps: u32, target_mps: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PApproachCurSpeed];
    seq.extend(chinese_int_tokens(current_mps, false));
    seq.push(SpeechToken::PMps);
    seq.push(SpeechToken::PSuggestSlowTo);
    seq.extend(chinese_int_tokens(target_mps, false));
    seq.push(SpeechToken::PMps);
    seq
}

/// `前方即将进近，当前高度 [cur] 米，请提前规划下降`
pub fn tokens_pre_approach_descend(current_alt_m: u32) -> Vec<SpeechToken> {
    let mut seq = vec![SpeechToken::PApproachCurAlt];
    seq.extend(chinese_int_tokens(current_alt_m, false));
    seq.push(SpeechToken::PMDescendAhead);
    seq
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_tokens_round_trip_and_discriminants_match() {
        assert_eq!(SpeechToken::ALL.len(), SpeechToken::COUNT);
        for (i, &tok) in SpeechToken::ALL.iter().enumerate() {
            assert_eq!(tok as usize, i);
            let s = tok.as_str();
            assert_eq!(SpeechToken::from_str(s).unwrap(), tok);
            let json = serde_json::to_string(&tok).unwrap();
            assert_eq!(json, format!("\"{s}\""));
            assert_eq!(serde_json::from_str::<SpeechToken>(&json).unwrap(), tok);
        }
    }

    #[test]
    fn chinese_int_and_km_grammar_cases() {
        use SpeechToken::*;
        assert_eq!(chinese_int_tokens(0, false), vec![Num0]);
        assert_eq!(chinese_int_tokens(2, true), vec![NumLiang]);
        assert_eq!(chinese_int_tokens(2, false), vec![Num2]);
        assert_eq!(chinese_int_tokens(10, false), vec![NumShi]);
        assert_eq!(chinese_int_tokens(15, false), vec![NumShi, Num5]);
        assert_eq!(chinese_int_tokens(95, false), vec![Num9, NumShi, Num5]);
        assert_eq!(chinese_int_tokens(105, false), vec![Num1, NumBai, Num0, Num5]);
        assert_eq!(chinese_int_tokens(110, false), vec![Num1, NumBai, Num1, NumShi]);
        assert_eq!(chinese_int_tokens(115, false), vec![Num1, NumBai, Num1, NumShi, Num5]);
        assert_eq!(chinese_int_tokens(200, false), vec![NumLiang, NumBai]);
        assert_eq!(chinese_int_tokens(950, false), vec![Num9, NumBai, Num5, NumShi]);
        assert_eq!(chinese_int_tokens(1000, false), vec![Num1, NumQian]);
        assert_eq!(chinese_int_tokens(1005, false), vec![Num1, NumQian, Num0, Num5]);
        assert_eq!(chinese_int_tokens(1050, false), vec![Num1, NumQian, Num0, Num5, NumShi]);
        assert_eq!(chinese_int_tokens(1200, false), vec![Num1, NumQian, NumLiang, NumBai]);

        assert_eq!(chinese_km_tokens(2.0), vec![NumLiang]);
        assert_eq!(chinese_km_tokens(1.5), vec![Num1, NumDian, Num5]);
        assert_eq!(chinese_km_tokens(2.5), vec![NumLiang, NumDian, Num5]);
        assert_eq!(chinese_km_tokens(3.1), vec![Num3]);
        assert_eq!(chinese_km_tokens(0.4), vec![Num0, NumDian, Num5]);
        assert_eq!(chinese_km_tokens(f32::NAN), vec![Num0, NumDian, Num5]);
        assert_eq!(chinese_km_tokens(99.0), vec![Num9, NumDian, Num5]);
    }

    #[test]
    fn round_half_km_matches_spoken_grid() {
        assert_eq!(round_half_km(1.3), 1.5);
        assert_eq!(round_half_km(1.2), 1.0);
        assert_eq!(round_half_km(2.1), 2.0);
        assert_eq!(round_half_km(4.75), 5.0);
        assert_eq!(round_half_km(0.0), 0.5);
        assert_eq!(round_half_km(12.0), 9.5);
        assert_eq!(round_half_km(f32::INFINITY), 0.5);
        // Idempotent: feeding the rounded value back produces the same grid point.
        for raw in [0.5_f32, 0.9, 1.3, 2.24, 2.26, 3.7, 9.4] {
            let k = round_half_km(raw);
            assert_eq!(round_half_km(k), k);
            assert!((k * 2.0).fract().abs() < 1e-6, "not on 0.5 km grid: {k}");
        }
    }
}
