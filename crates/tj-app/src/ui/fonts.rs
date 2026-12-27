use std::fs;
use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontTweak};

pub const FAMILY_CJK_BOLD: &str = "cjk_bold";
pub const FAMILY_HUD_DIGITS: &str = "hud_digits";

/// Loads Windows system CJK fonts with `index = 0` for `.ttc` collections, multi-level fallback,
/// and a dedicated monospace/tabular `hud_digits` family so telemetry numbers never jitter.
pub fn configure_fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();

    // 1. Primary CJK Regular font with multi-level fallback
    let cjk_candidates: [(&str, &str, u32); 3] = [
        ("msyh_regular", r"C:\Windows\Fonts\msyh.ttc", 0),
        ("simhei", r"C:\Windows\Fonts\simhei.ttf", 0),
        ("simsun", r"C:\Windows\Fonts\simsun.ttc", 0),
    ];

    let mut installed_cjk = Vec::new();
    for (name, path, index) in cjk_candidates {
        if let Ok(bytes) = fs::read(path) {
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            data.tweak = FontTweak {
                y_offset_factor: 0.04,
                ..Default::default()
            };
            defs.font_data.insert(name.to_owned(), Arc::new(data));
            installed_cjk.push(name.to_owned());
        }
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
    if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\msyhbd.ttc") {
        let mut data = FontData::from_owned(bytes);
        data.index = 0;
        data.tweak = FontTweak {
            y_offset_factor: 0.04,
            ..Default::default()
        };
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
    for (name, path) in [
        ("consolab", r"C:\Windows\Fonts\consolab.ttf"),
        ("segoeuib", r"C:\Windows\Fonts\segoeuib.ttf"),
    ] {
        if let Ok(bytes) = fs::read(path) {
            let data = FontData::from_owned(bytes);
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
