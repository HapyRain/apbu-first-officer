use tj_core::{FlightPhase, GuidanceTier, NavDisplayMode, RoleMode, UiLanguage, VoicePackId};

use crate::mobile::MobileConnectionState;

#[inline]
pub const fn tr<'a>(lang: UiLanguage, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        UiLanguage::ZhCn => zh,
        UiLanguage::EnUs => en,
    }
}

pub const fn phase_label(phase: FlightPhase, lang: UiLanguage) -> &'static str {
    match (phase, lang) {
        (FlightPhase::Lobby, UiLanguage::ZhCn) => "大厅",
        (FlightPhase::Boarding, UiLanguage::ZhCn) => "登机",
        (FlightPhase::Takeoff, UiLanguage::ZhCn) => "起飞",
        (FlightPhase::Cruise, UiLanguage::ZhCn) => "巡航",
        (FlightPhase::Approach, UiLanguage::ZhCn) => "进近",
        (FlightPhase::Landed, UiLanguage::ZhCn) => "着陆",
        (FlightPhase::Results, UiLanguage::ZhCn) => "结算",
        (FlightPhase::GameOver, UiLanguage::ZhCn) => "结束",
        (FlightPhase::Lobby, UiLanguage::EnUs) => "LOBBY",
        (FlightPhase::Boarding, UiLanguage::EnUs) => "BOARD",
        (FlightPhase::Takeoff, UiLanguage::EnUs) => "TKOF",
        (FlightPhase::Cruise, UiLanguage::EnUs) => "CRZ",
        (FlightPhase::Approach, UiLanguage::EnUs) => "APP",
        (FlightPhase::Landed, UiLanguage::EnUs) => "LND",
        (FlightPhase::Results, UiLanguage::EnUs) => "DONE",
        (FlightPhase::GameOver, UiLanguage::EnUs) => "END",
    }
}

pub const fn role_label(role: RoleMode, lang: UiLanguage) -> &'static str {
    match (role, lang) {
        (RoleMode::Pilot, UiLanguage::ZhCn) => "主驾",
        (RoleMode::Copilot, UiLanguage::ZhCn) => "副驾",
        (RoleMode::Standby, UiLanguage::ZhCn) => "待机",
        (RoleMode::Pilot, UiLanguage::EnUs) => "PILOT",
        (RoleMode::Copilot, UiLanguage::EnUs) => "COPILOT",
        (RoleMode::Standby, UiLanguage::EnUs) => "STBY",
    }
}

pub const fn pack_label(pack: VoicePackId, lang: UiLanguage) -> &'static str {
    match (pack, lang) {
        (VoicePackId::ProNav, UiLanguage::ZhCn) => "专业车机导航",
        (VoicePackId::MemeCopilot, UiLanguage::ZhCn) => "搞怪副驾",
        (VoicePackId::ProNavEn, UiLanguage::ZhCn) => "专业英文导航",
        (VoicePackId::ProNav, UiLanguage::EnUs) => "Pro Nav (ZH)",
        (VoicePackId::MemeCopilot, UiLanguage::EnUs) => "Meme Copilot (ZH)",
        (VoicePackId::ProNavEn, UiLanguage::EnUs) => "Pro Nav (EN)",
    }
}

pub const fn tier_label(tier: GuidanceTier, lang: UiLanguage) -> &'static str {
    match (tier, lang) {
        (GuidanceTier::Minimal, UiLanguage::ZhCn) => "极简档",
        (GuidanceTier::Standard, UiLanguage::ZhCn) => "标准档",
        (GuidanceTier::Detailed, UiLanguage::ZhCn) => "详细档",
        (GuidanceTier::Minimal, UiLanguage::EnUs) => "Minimal",
        (GuidanceTier::Standard, UiLanguage::EnUs) => "Standard",
        (GuidanceTier::Detailed, UiLanguage::EnUs) => "Detailed",
    }
}

pub const fn tier_short(tier: GuidanceTier, lang: UiLanguage) -> &'static str {
    match (tier, lang) {
        (GuidanceTier::Minimal, UiLanguage::ZhCn) => "极简",
        (GuidanceTier::Standard, UiLanguage::ZhCn) => "标准",
        (GuidanceTier::Detailed, UiLanguage::ZhCn) => "详细",
        (GuidanceTier::Minimal, UiLanguage::EnUs) => "MIN",
        (GuidanceTier::Standard, UiLanguage::EnUs) => "STD",
        (GuidanceTier::Detailed, UiLanguage::EnUs) => "DET",
    }
}

pub const fn nav_mode_label(mode: NavDisplayMode, lang: UiLanguage) -> &'static str {
    match (mode, lang) {
        (NavDisplayMode::Choosing, UiLanguage::ZhCn) => "尚未选择导航模式",
        (NavDisplayMode::Choosing, UiLanguage::EnUs) => "No mode selected",
        (NavDisplayMode::Hud, UiLanguage::ZhCn) => "桌面 HUD 模式",
        (NavDisplayMode::Hud, UiLanguage::EnUs) => "Desktop HUD",
        (NavDisplayMode::Mobile, UiLanguage::ZhCn) => "手机航空导航仪",
        (NavDisplayMode::Mobile, UiLanguage::EnUs) => "Mobile Navigator",
    }
}

pub const fn mobile_connection_label(state: MobileConnectionState, lang: UiLanguage) -> &'static str {
    match (state, lang) {
        (MobileConnectionState::Waiting, UiLanguage::ZhCn) => "等待手机连接",
        (MobileConnectionState::Waiting, UiLanguage::EnUs) => "Waiting for phone",
        (MobileConnectionState::Connected, UiLanguage::ZhCn) => "已连接",
        (MobileConnectionState::Connected, UiLanguage::EnUs) => "Connected",
        (MobileConnectionState::Fallback, UiLanguage::ZhCn) => "断连回退",
        (MobileConnectionState::Fallback, UiLanguage::EnUs) => "Fallback to PC",
    }
}

/// Compact status tag shown in the tray menu/tooltip for the current navigation mode.
pub const fn nav_status_tag(
    mode: NavDisplayMode,
    connection: MobileConnectionState,
    lang: UiLanguage,
) -> &'static str {
    match (mode, lang) {
        (NavDisplayMode::Choosing, UiLanguage::ZhCn) => "未选择模式",
        (NavDisplayMode::Choosing, UiLanguage::EnUs) => "No Mode",
        (NavDisplayMode::Hud, _) => "HUD",
        (NavDisplayMode::Mobile, UiLanguage::ZhCn) => match connection {
            MobileConnectionState::Waiting => "手机导航·待连接",
            MobileConnectionState::Connected => "手机导航·已连接",
            MobileConnectionState::Fallback => "手机导航·断连回退",
        },
        (NavDisplayMode::Mobile, UiLanguage::EnUs) => match connection {
            MobileConnectionState::Waiting => "Mobile · Waiting",
            MobileConnectionState::Connected => "Mobile · Connected",
            MobileConnectionState::Fallback => "Mobile · Fallback",
        },
    }
}

pub const fn access_denied_guidance(lang: UiLanguage) -> &'static str {
    match lang {
        UiLanguage::ZhCn => "游戏以管理员身份运行，而本程序以普通权限（asInvoker）启动。请优先以普通权限重启游戏/Steam；若无法重启，也可右键以管理员身份运行 APBU First Officer。",
        UiLanguage::EnUs => "The game is running as Administrator while this app runs normally (asInvoker). Restart the game/Steam without admin rights, or run APBU First Officer as Administrator.",
    }
}
