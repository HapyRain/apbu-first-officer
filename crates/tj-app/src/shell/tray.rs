use std::cell::{Cell, RefCell};

use tj_core::{
    AttachStatus, FlightPhase, GuidanceTier, NavDisplayMode, RoleMode, SessionMode, UiLanguage,
    UserConfig, VoicePackId,
};
use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::mobile::MobileConnectionState;
use crate::ui::i18n::{nav_status_tag, phase_label, role_label, tr};

/// Actions emitted when the user clicks a tray menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenSettings,
    OpenModeChooser,
    ToggleHudVisible,
    ToggleDragLock,
    ResetHudPosition,
    SetVoicePack(VoicePackId),
    SetGuidanceTier(GuidanceTier),
    ToggleMute,
    ToggleMicBroadcast,
    ExportDiagnostics,
    Quit,
}

/// Owned tray icon + menu handles living exclusively on the `T5` Win32 Shell thread.
pub struct TrayController {
    tray: TrayIcon,
    lang: Cell<UiLanguage>,
    nav_mode: Cell<NavDisplayMode>,
    mobile_connection: Cell<MobileConnectionState>,
    last_status: RefCell<(AttachStatus, RoleMode, SessionMode, u8, FlightPhase, bool)>,
    status_item: MenuItem,
    open_settings_item: MenuItem,
    open_settings_id: MenuId,
    open_mode_chooser_item: MenuItem,
    open_mode_chooser_id: MenuId,
    show_hud_item: CheckMenuItem,
    unlock_drag_item: CheckMenuItem,
    reset_hud_item: MenuItem,
    reset_hud_id: MenuId,
    pack_sub: Submenu,
    pack_pro_item: CheckMenuItem,
    pack_meme_item: CheckMenuItem,
    tier_sub: Submenu,
    tier_min_item: CheckMenuItem,
    tier_std_item: CheckMenuItem,
    tier_det_item: CheckMenuItem,
    mute_item: CheckMenuItem,
    mic_broadcast_item: CheckMenuItem,
    export_diag_item: MenuItem,
    export_diag_id: MenuId,
    quit_item: MenuItem,
    quit_id: MenuId,
}

impl TrayController {
    pub fn build(
        initial_cfg: &UserConfig,
        hud_locked: bool,
        nav_mode: NavDisplayMode,
        mobile_connection: MobileConnectionState,
    ) -> Result<Self, String> {
        let lang = initial_cfg.general.language;
        let menu = Menu::new();

        let status_item = MenuItem::new(tr(lang, "状态：等待游戏", "Status: Waiting for game"), false, None);
        let open_settings_item = MenuItem::new(tr(lang, "打开设置...", "Open Settings..."), true, None);
        let open_mode_chooser_item = MenuItem::new(
            tr(
                lang,
                "切换导航模式 / 查看手机二维码…",
                "Switch Mode / View Phone QR…",
            ),
            true,
            None,
        );
        let show_hud_item = CheckMenuItem::new(tr(lang, "显示悬浮条", "Show HUD"), true, initial_cfg.hud.visible, None);
        let unlock_drag_item = CheckMenuItem::new(tr(lang, "解锁悬浮条拖动", "Unlock HUD Drag"), true, !hud_locked, None);
        let reset_hud_item = MenuItem::new(tr(lang, "重置悬浮条位置", "Reset HUD Position"), true, None);

        let pack_sub = Submenu::new(tr(lang, "语音风格", "Voice Style"), true);
        let pack_pro_item = CheckMenuItem::new(
            tr(lang, "专业车机导航", "Pro Nav (EN)"),
            true,
            if lang.is_en() {
                initial_cfg.audio.voice_pack == VoicePackId::ProNavEn
            } else {
                initial_cfg.audio.voice_pack == VoicePackId::ProNav
            },
            None,
        );
        let pack_meme_item = CheckMenuItem::new(
            tr(lang, "搞怪副驾（潮流梗）", "Meme Copilot (ZH only)"),
            !lang.is_en(),
            !lang.is_en() && initial_cfg.audio.voice_pack == VoicePackId::MemeCopilot,
            None,
        );
        let _ = pack_sub.append_items(&[&pack_pro_item, &pack_meme_item]);

        let tier_sub = Submenu::new(tr(lang, "播报档位", "Guidance Tier"), true);
        let tier_min_item = CheckMenuItem::new(
            tr(lang, "极简档", "Minimal"),
            true,
            initial_cfg.audio.tier == GuidanceTier::Minimal,
            None,
        );
        let tier_std_item = CheckMenuItem::new(
            tr(lang, "标准档（推荐）", "Standard (Recommended)"),
            true,
            initial_cfg.audio.tier == GuidanceTier::Standard,
            None,
        );
        let tier_det_item = CheckMenuItem::new(
            tr(lang, "详细档", "Detailed"),
            true,
            initial_cfg.audio.tier == GuidanceTier::Detailed,
            None,
        );
        let _ = tier_sub.append_items(&[&tier_min_item, &tier_std_item, &tier_det_item]);

        let mute_item = CheckMenuItem::new(tr(lang, "静音播报", "Mute Voice"), true, initial_cfg.audio.muted, None);
        let mic_broadcast_item = CheckMenuItem::new(
            tr(lang, "公麦播报（虚拟麦）", "Mic Broadcast (Virtual Mic)"),
            true,
            false,
            None,
        );
        let export_diag_item = MenuItem::new(tr(lang, "导出诊断日志...", "Export Diagnostics..."), true, None);
        let quit_item = MenuItem::new(tr(lang, "退出 APBU First Officer", "Quit APBU First Officer"), true, None);

        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        let sep3 = PredefinedMenuItem::separator();

        let _ = menu.append_items(&[
            &status_item,
            &sep1,
            &open_settings_item,
            &open_mode_chooser_item,
            &show_hud_item,
            &unlock_drag_item,
            &reset_hud_item,
            &sep2,
            &pack_sub,
            &tier_sub,
            &mute_item,
            &mic_broadcast_item,
            &sep3,
            &export_diag_item,
            &quit_item,
        ]);

        let icon = build_tray_icon_rgba()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tr(
                lang,
                "APBU First Officer · 等待游戏",
                "APBU First Officer · Waiting",
            ))
            .with_icon(icon)
            .build()
            .map_err(|e| format!("TrayIconBuilder failed: {e}"))?;

        let controller = Self {
            tray,
            lang: Cell::new(lang),
            nav_mode: Cell::new(nav_mode),
            mobile_connection: Cell::new(mobile_connection),
            last_status: RefCell::new((
                AttachStatus::Searching,
                RoleMode::Standby,
                SessionMode::Solo,
                1,
                FlightPhase::Lobby,
                initial_cfg.audio.muted,
            )),
            status_item,
            open_settings_id: open_settings_item.id().clone(),
            open_settings_item,
            open_mode_chooser_id: open_mode_chooser_item.id().clone(),
            open_mode_chooser_item,
            show_hud_item,
            unlock_drag_item,
            reset_hud_id: reset_hud_item.id().clone(),
            reset_hud_item,
            pack_sub,
            pack_pro_item,
            pack_meme_item,
            tier_sub,
            tier_min_item,
            tier_std_item,
            tier_det_item,
            mute_item,
            mic_broadcast_item,
            export_diag_id: export_diag_item.id().clone(),
            export_diag_item,
            quit_id: quit_item.id().clone(),
            quit_item,
        };
        controller.sync_status(
            &AttachStatus::Searching,
            RoleMode::Standby,
            SessionMode::Solo,
            1,
            FlightPhase::Lobby,
            initial_cfg.audio.muted,
        );
        Ok(controller)
    }

    pub fn map_menu_id(&self, id: &MenuId) -> Option<TrayAction> {
        let lang = self.lang.get();
        if *id == self.open_settings_id {
            Some(TrayAction::OpenSettings)
        } else if *id == self.open_mode_chooser_id {
            Some(TrayAction::OpenModeChooser)
        } else if id == self.show_hud_item.id() {
            Some(TrayAction::ToggleHudVisible)
        } else if id == self.unlock_drag_item.id() {
            Some(TrayAction::ToggleDragLock)
        } else if *id == self.reset_hud_id {
            Some(TrayAction::ResetHudPosition)
        } else if id == self.pack_pro_item.id() {
            Some(TrayAction::SetVoicePack(if lang.is_en() {
                VoicePackId::ProNavEn
            } else {
                VoicePackId::ProNav
            }))
        } else if id == self.pack_meme_item.id() {
            if lang.is_en() {
                None
            } else {
                Some(TrayAction::SetVoicePack(VoicePackId::MemeCopilot))
            }
        } else if id == self.tier_min_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Minimal))
        } else if id == self.tier_std_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Standard))
        } else if id == self.tier_det_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Detailed))
        } else if id == self.mute_item.id() {
            Some(TrayAction::ToggleMute)
        } else if id == self.mic_broadcast_item.id() {
            Some(TrayAction::ToggleMicBroadcast)
        } else if *id == self.export_diag_id {
            Some(TrayAction::ExportDiagnostics)
        } else if *id == self.quit_id {
            Some(TrayAction::Quit)
        } else {
            None
        }
    }

    pub fn sync_config(&self, cfg: &UserConfig, hud_locked: bool, mic_broadcast: bool) {
        let lang = cfg.general.language;
        let lang_changed = self.lang.get() != lang;
        if lang_changed {
            self.lang.set(lang);
            self.open_settings_item
                .set_text(tr(lang, "打开设置...", "Open Settings..."));
            self.open_mode_chooser_item.set_text(tr(
                lang,
                "切换导航模式 / 查看手机二维码…",
                "Switch Mode / View Phone QR…",
            ));
            self.show_hud_item
                .set_text(tr(lang, "显示悬浮条", "Show HUD"));
            self.unlock_drag_item
                .set_text(tr(lang, "解锁悬浮条拖动", "Unlock HUD Drag"));
            self.reset_hud_item
                .set_text(tr(lang, "重置悬浮条位置", "Reset HUD Position"));
            self.pack_sub
                .set_text(tr(lang, "语音风格", "Voice Style"));
            self.pack_pro_item
                .set_text(tr(lang, "专业车机导航", "Pro Nav (EN)"));
            self.pack_meme_item
                .set_text(tr(lang, "搞怪副驾（潮流梗）", "Meme Copilot (ZH only)"));
            self.tier_sub
                .set_text(tr(lang, "播报档位", "Guidance Tier"));
            self.tier_min_item
                .set_text(tr(lang, "极简档", "Minimal"));
            self.tier_std_item
                .set_text(tr(lang, "标准档（推荐）", "Standard (Recommended)"));
            self.tier_det_item
                .set_text(tr(lang, "详细档", "Detailed"));
            self.mute_item
                .set_text(tr(lang, "静音播报", "Mute Voice"));
            self.mic_broadcast_item
                .set_text(tr(lang, "公麦播报（虚拟麦）", "Mic Broadcast (Virtual Mic)"));
            self.export_diag_item
                .set_text(tr(lang, "导出诊断日志...", "Export Diagnostics..."));
            self.quit_item
                .set_text(tr(lang, "退出 APBU First Officer", "Quit APBU First Officer"));
        }

        let is_mobile = self.nav_mode.get() == NavDisplayMode::Mobile;
        self.show_hud_item.set_text(if is_mobile {
            tr(lang, "显示灵动岛简易 HUD", "Show Lite Island HUD")
        } else {
            tr(lang, "显示悬浮条", "Show HUD")
        });
        self.show_hud_item.set_checked(if is_mobile {
            cfg.mobile.lite_hud_enabled
        } else {
            cfg.hud.visible
        });
        self.unlock_drag_item.set_checked(!hud_locked);
        self.pack_pro_item.set_checked(if lang.is_en() {
            cfg.audio.voice_pack == VoicePackId::ProNavEn
        } else {
            cfg.audio.voice_pack == VoicePackId::ProNav
        });
        self.pack_meme_item.set_enabled(!lang.is_en());
        self.pack_meme_item
            .set_checked(!lang.is_en() && cfg.audio.voice_pack == VoicePackId::MemeCopilot);
        self.tier_min_item
            .set_checked(cfg.audio.tier == GuidanceTier::Minimal);
        self.tier_std_item
            .set_checked(cfg.audio.tier == GuidanceTier::Standard);
        self.tier_det_item
            .set_checked(cfg.audio.tier == GuidanceTier::Detailed);
        self.mute_item.set_checked(cfg.audio.muted);
        self.mic_broadcast_item.set_checked(mic_broadcast);
        if lang_changed {
            let (attach, role, session, crew_count, phase, muted) =
                self.last_status.borrow().clone();
            self.sync_status(&attach, role, session, crew_count, phase, muted);
        }
    }

    /// Updates the tray mode tag (`HUD` / mobile connected / mobile fallback) and refreshes the
    /// status line/tooltip immediately when either value changes.
    pub fn sync_mobile_state(
        &self,
        mode: NavDisplayMode,
        connection: MobileConnectionState,
        lite_hud_enabled: bool,
        hud_visible: bool,
    ) {
        let lang = self.lang.get();
        let is_mobile = mode == NavDisplayMode::Mobile;
        self.show_hud_item.set_checked(if is_mobile {
            lite_hud_enabled
        } else {
            hud_visible
        });
        if self.nav_mode.get() == mode && self.mobile_connection.get() == connection {
            return;
        }
        self.nav_mode.set(mode);
        self.mobile_connection.set(connection);
        self.show_hud_item.set_text(if is_mobile {
            tr(lang, "显示灵动岛简易 HUD", "Show Lite Island HUD")
        } else {
            tr(lang, "显示悬浮条", "Show HUD")
        });
        let snapshot = {
            let status = self.last_status.borrow();
            status.clone()
        };
        self.sync_status(
            &snapshot.0,
            snapshot.1,
            snapshot.2,
            snapshot.3,
            snapshot.4,
            snapshot.5,
        );
    }

    pub fn sync_status(
        &self,
        attach: &AttachStatus,
        role: RoleMode,
        session: SessionMode,
        crew_count: u8,
        phase: FlightPhase,
        muted: bool,
    ) {
        *self.last_status.borrow_mut() = (
            attach.clone(),
            role,
            session,
            crew_count,
            phase,
            muted,
        );
        let lang = self.lang.get();
        let phase_txt = phase_label(phase, lang);
        let role_txt = role_label(role, lang);
        let sess_txt = match (session, lang) {
            (SessionMode::Solo, UiLanguage::ZhCn) => "单人".to_string(),
            (SessionMode::Multi, UiLanguage::ZhCn) => format!("多人 {crew_count}人"),
            (SessionMode::Solo, UiLanguage::EnUs) => "Solo".to_string(),
            (SessionMode::Multi, UiLanguage::EnUs) => format!("Multi {crew_count}"),
        };

        let (menu_line, tooltip) = match (attach, lang) {
            (AttachStatus::Searching, UiLanguage::ZhCn) => {
                ("状态：等待游戏".to_string(), "APBU First Officer · 等待游戏".to_string())
            }
            (AttachStatus::Searching, UiLanguage::EnUs) => (
                "Status: Waiting for game".to_string(),
                "APBU First Officer · Waiting".to_string(),
            ),
            (AttachStatus::Attaching { .. }, UiLanguage::ZhCn) => (
                "状态：正在连接游戏…".to_string(),
                "APBU First Officer · 正在连接".to_string(),
            ),
            (AttachStatus::Attaching { .. }, UiLanguage::EnUs) => (
                "Status: Connecting…".to_string(),
                "APBU First Officer · Connecting".to_string(),
            ),
            (AttachStatus::AccessDenied { .. }, UiLanguage::ZhCn) => (
                "状态：权限不足（请以普通权限重启游戏）".to_string(),
                "APBU First Officer · 权限不足".to_string(),
            ),
            (AttachStatus::AccessDenied { .. }, UiLanguage::EnUs) => (
                "Status: Access denied — restart game normally".to_string(),
                "APBU First Officer · Access denied".to_string(),
            ),
            (AttachStatus::UnsupportedVersion { .. }, UiLanguage::ZhCn) => (
                "状态：游戏版本暂未适配".to_string(),
                "APBU First Officer · 游戏版本未适配".to_string(),
            ),
            (AttachStatus::UnsupportedVersion { .. }, UiLanguage::EnUs) => (
                "Status: Unsupported game build".to_string(),
                "APBU First Officer · Unsupported build".to_string(),
            ),
            (AttachStatus::Disconnected { .. }, UiLanguage::ZhCn) => (
                "状态：游戏已断开".to_string(),
                "APBU First Officer · 等待重新连接".to_string(),
            ),
            (AttachStatus::Disconnected { .. }, UiLanguage::EnUs) => (
                "Status: Disconnected".to_string(),
                "APBU First Officer · Disconnected".to_string(),
            ),
            (AttachStatus::Replay { .. }, UiLanguage::ZhCn) => (
                format!("状态：回放中 · {role_txt} · {phase_txt}"),
                "APBU First Officer · 离线回放中".to_string(),
            ),
            (AttachStatus::Replay { .. }, UiLanguage::EnUs) => (
                format!("Status: Replay · {role_txt} · {phase_txt}"),
                "APBU First Officer · Replay".to_string(),
            ),
            (AttachStatus::Ready { .. }, UiLanguage::ZhCn) => (
                format!("状态：{role_txt} · {phase_txt} ({sess_txt})"),
                if muted {
                    "APBU First Officer · 已静音".to_string()
                } else {
                    format!("APBU First Officer · {role_txt}")
                },
            ),
            (AttachStatus::Ready { .. }, UiLanguage::EnUs) => (
                format!("Status: {role_txt} · {phase_txt} ({sess_txt})"),
                if muted {
                    "APBU First Officer · Muted".to_string()
                } else {
                    format!("APBU First Officer · {role_txt}")
                },
            ),
        };

        let mode_tag = nav_status_tag(self.nav_mode.get(), self.mobile_connection.get(), lang);
        let menu_line = if let Some(rest) = menu_line.strip_prefix("状态：") {
            format!("状态：{mode_tag} · {rest}")
        } else if let Some(rest) = menu_line.strip_prefix("Status: ") {
            format!("Status: {mode_tag} · {rest}")
        } else {
            format!("{mode_tag} · {menu_line}")
        };
        let tooltip = match tooltip.strip_prefix("APBU First Officer · ") {
            Some(rest) => format!("APBU First Officer · {mode_tag} · {rest}"),
            None => format!("{mode_tag} · {tooltip}"),
        };
        let truncated_tip: String = tooltip.chars().take(62).collect();
        self.status_item.set_text(menu_line);
        let _ = self.tray.set_tooltip(Some(truncated_tip));
    }
}

/// Generates a crisp 32x32 RGBA aviation compass/wing tray icon programmatically so the app
/// never crashes even if external `.ico` assets are absent in dev builds.
fn build_tray_icon_rgba() -> Result<Icon, String> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let center = 15.5_f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * SIZE + x) * 4) as usize;
            if dist <= 14.5 {
                let (r, g, b, a) = if dist >= 12.2 {
                    (56, 189, 248, 255)
                } else {
                    let is_wing = (dy > -9.0 && dy < 7.0)
                        && ((dx.abs() - (dy + 8.0) * 0.72).abs() < 2.2
                            || (dx.abs() < 1.6 && dy > -8.0 && dy < 9.0));
                    if is_wing {
                        (248, 250, 252, 255)
                    } else {
                        (15, 23, 42, 255)
                    }
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = a;
            }
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).map_err(|e| format!("tray Icon::from_rgba failed: {e}"))
}
