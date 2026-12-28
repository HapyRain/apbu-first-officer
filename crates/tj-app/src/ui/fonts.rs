use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontTweak};

pub const FAMILY_CJK_BOLD: &str = "cjk_bold";
pub const FAMILY_HUD_DIGITS: &str = "hud_digits";

/// Windows fonts directory (`%WINDIR%\Fonts`, falling back to `C:\Windows\Fonts`).
fn system_fonts_dir() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

/// Baseline tweak used for CJK fonts only (matches v0.1.0, which applied it to msyh/simhei/
/// simsun/msyhbd but NOT to the tabular digits fonts — those must keep the default 0.0 offset
/// or HUD numbers shift vertically relative to the rest of the HUD).
const CJK_Y_OFFSET_FACTOR: f32 = 0.04;

fn read_font(path: &Path, index: u32, y_offset_factor: f32) -> Option<FontData> {
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    if y_offset_factor != 0.0 {
        data.tweak = FontTweak {
            y_offset_factor,
            ..Default::default()
        };
    }
    Some(data)
}

/// Loads Windows system CJK fonts with `index = 0` for `.ttc` collections, multi-level fallback,
/// and a dedicated monospace/tabular `hud_digits` family so telemetry numbers never jitter.
///
/// Only the first readable CJK regular font is loaded (Microsoft YaHei → SimHei → SimSun);
/// loading every candidate cost ~62 MB of resident font bytes for fallbacks that are almost
/// never hit. `simhei`/`simsun` are only read when `msyh.ttc` is unavailable.
pub fn configure_fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let fonts_dir = system_fonts_dir();

    // 1. Primary CJK Regular font: first readable candidate wins.
    let cjk_candidates: [(&str, &str, u32); 3] = [
        ("msyh_regular", "msyh.ttc", 0),
        ("simhei", "simhei.ttf", 0),
        ("simsun", "simsun.ttc", 0),
    ];

    let mut installed_cjk = Vec::new();
    for (name, file, index) in cjk_candidates {
        if let Some(data) = read_font(&fonts_dir.join(file), index, CJK_Y_OFFSET_FACTOR) {
            defs.font_data.insert(name.to_owned(), Arc::new(data));
            installed_cjk.push(name.to_owned());
            break;
        }
    }

    if installed_cjk.is_empty() {
        tracing::warn!(
            fonts_dir = %fonts_dir.display(),
            "no CJK system font found (msyh.ttc / simhei.ttf / simsun.ttc); Chinese text may not render"
        );
    }

    if let Some(prop) = defs.families.get_mut(&FontFamily::Proportional) {
        for name in installed_cjk.iter().rev() {
            prop.insert(0, name.clone());
        }
    }
    if let Some(mono) = defs.families.get_mut(&FontFamily::Monospace) {
        for name in &installed_cjk {
            mono.push(name.clone());
        }
    }

    // 2. Bold CJK font family for big distance numbers and P0 headlines
    let mut bold_chain = Vec::new();
    if let Some(data) = read_font(&fonts_dir.join("msyhbd.ttc"), 0, CJK_Y_OFFSET_FACTOR) {
        defs.font_data.insert("msyh_bold".to_owned(), Arc::new(data));
        bold_chain.push("msyh_bold".to_owned());
    }
    for name in &installed_cjk {
        bold_chain.push(name.clone());
    }
    if bold_chain.is_empty() {
        if let Some(prop) = defs.families.get(&FontFamily::Proportional) {
            bold_chain = prop.clone();
        }
    }
    defs.families
        .insert(FontFamily::Name(FAMILY_CJK_BOLD.into()), bold_chain);

    // 3. Dedicated tabular digits family (`consolab.ttf` -> `segoeuib.ttf` -> built-in Hack)
    let mut digits_chain = Vec::new();
    for (name, file) in [("consolab", "consolab.ttf"), ("segoeuib", "segoeuib.ttf")] {
        // Digits keep the default FontTweak (no baseline shift), exactly as in v0.1.0.
        if let Some(data) = read_font(&fonts_dir.join(file), 0, 0.0) {
            defs.font_data.insert(name.to_owned(), Arc::new(data));
            digits_chain.push(name.to_owned());
            break;
        }
    }
    if digits_chain.is_empty() {
        if let Some(mono) = defs.families.get(&FontFamily::Monospace) {
            digits_chain.extend(mono.iter().cloned());
        }
    }
    for name in &installed_cjk {
        digits_chain.push(name.clone());
    }
    defs.families
        .insert(FontFamily::Name(FAMILY_HUD_DIGITS.into()), digits_chain);

    ctx.set_fonts(defs);
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name(FAMILY_CJK_BOLD.into())
}

pub fn digits_family() -> FontFamily {
    FontFamily::Name(FAMILY_HUD_DIGITS.into())
}
