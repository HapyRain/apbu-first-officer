use tj_core::{
    AttachStatus, FlightPhase, GuidanceTier, RoleMode, SessionMode, UserConfig, VoicePackId,
};
use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Actions emitted when the user clicks a tray menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenSettings,
    ToggleHudVisible,
    ToggleDragLock,
    ResetHudPosition,
    SetVoicePack(VoicePackId),
    SetGuidanceTier(GuidanceTier),
    ToggleMute,
    ExportDiagnostics,
    Quit,
}

/// Owned tray icon + menu handles living exclusively on the `T5` Win32 Shell thread.
pub struct TrayController {
    tray: TrayIcon,
    status_item: MenuItem,
    open_settings_id: MenuId,
    show_hud_item: CheckMenuItem,
    unlock_drag_item: CheckMenuItem,
    reset_hud_id: MenuId,
    pack_pro_item: CheckMenuItem,
    pack_meme_item: CheckMenuItem,
    tier_min_item: CheckMenuItem,
    tier_std_item: CheckMenuItem,
    tier_det_item: CheckMenuItem,
    mute_item: CheckMenuItem,
    export_diag_id: MenuId,
    quit_id: MenuId,
}

impl TrayController {
    pub fn build(initial_cfg: &UserConfig, hud_locked: bool) -> Result<Self, String> {
        let menu = Menu::new();

        let status_item = MenuItem::new("状态：等待游戏", false, None);
        let open_settings_item = MenuItem::new("打开设置...", true, None);
        let show_hud_item = CheckMenuItem::new("显示悬浮条", true, initial_cfg.hud.visible, None);
        let unlock_drag_item = CheckMenuItem::new("解锁悬浮条拖动", true, !hud_locked, None);
        let reset_hud_item = MenuItem::new("重置悬浮条位置", true, None);

        let pack_sub = Submenu::new("语音风格", true);
        let pack_pro_item = CheckMenuItem::new(
            "专业车机导航",
            true,
            initial_cfg.audio.voice_pack == VoicePackId::ProNav,
            None,
        );
        let pack_meme_item = CheckMenuItem::new(
            "搞怪副驾（潮流梗）",
            true,
            initial_cfg.audio.voice_pack == VoicePackId::MemeCopilot,
            None,
        );
        let _ = pack_sub.append_items(&[&pack_pro_item, &pack_meme_item]);

        let tier_sub = Submenu::new("播报档位", true);
        let tier_min_item = CheckMenuItem::new(
            "极简档",
            true,
            initial_cfg.audio.tier == GuidanceTier::Minimal,
            None,
        );
        let tier_std_item = CheckMenuItem::new(
            "标准档（推荐）",
            true,
            initial_cfg.audio.tier == GuidanceTier::Standard,
            None,
        );
        let tier_det_item = CheckMenuItem::new(
            "详细档",
            true,
            initial_cfg.audio.tier == GuidanceTier::Detailed,
            None,
        );
        let _ = tier_sub.append_items(&[&tier_min_item, &tier_std_item, &tier_det_item]);

        let mute_item = CheckMenuItem::new("静音播报", true, initial_cfg.audio.muted, None);
        let export_diag_item = MenuItem::new("导出诊断日志...", true, None);
        let quit_item = MenuItem::new("退出 APBU First Officer", true, None);

        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        let sep3 = PredefinedMenuItem::separator();

        let _ = menu.append_items(&[
            &status_item,
            &sep1,
            &open_settings_item,
            &show_hud_item,
            &unlock_drag_item,
            &reset_hud_item,
            &sep2,
            &pack_sub,
            &tier_sub,
            &mute_item,
            &sep3,
            &export_diag_item,
            &quit_item,
        ]);

        let icon = build_tray_icon_rgba()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("APBU First Officer · 等待游戏")
            .with_icon(icon)
            .build()
            .map_err(|e| format!("TrayIconBuilder failed: {e}"))?;

        Ok(Self {
            tray,
            status_item,
            open_settings_id: open_settings_item.id().clone(),
            show_hud_item,
            unlock_drag_item,
            reset_hud_id: reset_hud_item.id().clone(),
            pack_pro_item,
            pack_meme_item,
            tier_min_item,
            tier_std_item,
            tier_det_item,
            mute_item,
            export_diag_id: export_diag_item.id().clone(),
            quit_id: quit_item.id().clone(),
        })
    }

    pub fn map_menu_id(&self, id: &MenuId) -> Option<TrayAction> {
        if *id == self.open_settings_id {
            Some(TrayAction::OpenSettings)
        } else if id == self.show_hud_item.id() {
            Some(TrayAction::ToggleHudVisible)
        } else if id == self.unlock_drag_item.id() {
            Some(TrayAction::ToggleDragLock)
        } else if *id == self.reset_hud_id {
            Some(TrayAction::ResetHudPosition)
        } else if id == self.pack_pro_item.id() {
            Some(TrayAction::SetVoicePack(VoicePackId::ProNav))
        } else if id == self.pack_meme_item.id() {
            Some(TrayAction::SetVoicePack(VoicePackId::MemeCopilot))
        } else if id == self.tier_min_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Minimal))
        } else if id == self.tier_std_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Standard))
        } else if id == self.tier_det_item.id() {
            Some(TrayAction::SetGuidanceTier(GuidanceTier::Detailed))
        } else if id == self.mute_item.id() {
            Some(TrayAction::ToggleMute)
        } else if *id == self.export_diag_id {
            Some(TrayAction::ExportDiagnostics)
        } else if *id == self.quit_id {
            Some(TrayAction::Quit)
        } else {
            None
        }
    }

    pub fn sync_config(&self, cfg: &UserConfig, hud_locked: bool) {
        self.show_hud_item.set_checked(cfg.hud.visible);
        self.unlock_drag_item.set_checked(!hud_locked);
        self.pack_pro_item
            .set_checked(cfg.audio.voice_pack == VoicePackId::ProNav);
        self.pack_meme_item
            .set_checked(cfg.audio.voice_pack == VoicePackId::MemeCopilot);
        self.tier_min_item
            .set_checked(cfg.audio.tier == GuidanceTier::Minimal);
        self.tier_std_item
            .set_checked(cfg.audio.tier == GuidanceTier::Standard);
        self.tier_det_item
            .set_checked(cfg.audio.tier == GuidanceTier::Detailed);
        self.mute_item.set_checked(cfg.audio.muted);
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
        let phase_cn = match phase {
            FlightPhase::Lobby => "大厅",
            FlightPhase::Boarding => "登机",
            FlightPhase::Takeoff => "起飞",
            FlightPhase::Cruise => "巡航",
            FlightPhase::Approach => "进近",
            FlightPhase::Landed => "着陆",
            FlightPhase::Results => "结算",
            FlightPhase::GameOver => "结束",
        };
        let role_cn = match role {
            RoleMode::Pilot => "主驾",
            RoleMode::Copilot => "副驾",
            RoleMode::Standby => "待机",
        };
        let sess_cn = match session {
            SessionMode::Solo => "单人".to_string(),
            SessionMode::Multi => format!("多人 {crew_count}人"),
        };

        let (menu_line, tooltip) = match attach {
            AttachStatus::Searching => ("状态：等待游戏".to_string(), "APBU First Officer · 等待游戏"),
            AttachStatus::Attaching { .. } => {
                ("状态：正在连接游戏…".to_string(), "APBU First Officer · 正在连接")
            }
            AttachStatus::AccessDenied { .. } => (
                "状态：权限不足（请以普通权限重启游戏）".to_string(),
                "APBU First Officer · 权限不足(请普通权限重启游戏)",
            ),
            AttachStatus::UnsupportedVersion { .. } => (
                "状态：游戏版本暂未适配".to_string(),
                "APBU First Officer · 游戏版本未适配",
            ),
            AttachStatus::Disconnected { .. } => {
                ("状态：游戏已断开".to_string(), "APBU First Officer · 等待重新连接")
            }
            AttachStatus::Replay { .. } => (
                format!("状态：回放中 · {role_cn} · {phase_cn}"),
                "APBU First Officer · 离线回放中",
            ),
            AttachStatus::Ready { .. } => (
                format!("状态：{role_cn} · {phase_cn} ({sess_cn})"),
                if muted {
                    "APBU First Officer · 已静音"
                } else if role == RoleMode::Pilot {
                    "APBU First Officer · 主驾"
                } else if role == RoleMode::Copilot {
                    "APBU First Officer · 副驾"
                } else {
                    "APBU First Officer · 待机"
                },
            ),
        };

        let mut tip = tooltip.to_string();
        if muted && matches!(attach, AttachStatus::Ready { .. }) {
            tip = "APBU First Officer · 已静音".to_string();
        }
        // Keep tooltip safely <= 63 chars for Windows tray API limits.
        let truncated_tip: String = tip.chars().take(62).collect();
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
                // Dark car-nav disc with sky-blue ring & crisp white upward chevron/wing.
                let (r, g, b, a) = if dist >= 12.2 {
                    (56, 189, 248, 255) // #38BDF8 ring
                } else {
                    let is_wing = (dy > -9.0 && dy < 7.0)
                        && ((dx.abs() - (dy + 8.0) * 0.72).abs() < 2.2
                            || (dx.abs() < 1.6 && dy > -8.0 && dy < 9.0));
                    if is_wing {
                        (248, 250, 252, 255) // #F8FAFC aircraft wing
                    } else {
                        (15, 23, 42, 255) // #0F172A slate background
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
