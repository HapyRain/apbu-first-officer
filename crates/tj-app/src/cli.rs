use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use tj_core::{NavDisplayMode, ReplayRoleOverride};

/// Command-line arguments for APBU First Officer.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "apbu-first-officer",
    version,
    about = "APBU First Officer — Unofficial voice & HUD first officer for ALL PASSENGERS BUCKLE UP (by Bonkworks)"
)]
pub struct CliArgs {
    /// 离线快照日志回放模式（替代真机内存读取，无需启动游戏）
    #[arg(long, value_name = "SNAP_LOG_PATH")]
    pub replay: Option<PathBuf>,

    /// 回放倍速（仅 --replay 生效，范围 0.25..=16.0）
    #[arg(long, default_value_t = 1.0, value_parser = parse_replay_speed)]
    pub speed: f32,

    /// 回放起始秒数（可选，如 --start-sec 705 直达 run5 第二局）
    #[arg(long, default_value_t = 0.0)]
    pub start_sec: f32,

    /// 回放角色覆盖（默认 auto 按日志 seat 还原；pilot/copilot 便于试听完整驾驶指引）
    #[arg(long, value_enum, default_value_t = ReplayRoleArg::Auto)]
    pub role: ReplayRoleArg,

    /// 禁用音频输出（供自动化 UI 冒烟或静音环境验证）
    #[arg(long)]
    pub no_audio: bool,

    /// 静默启动驻留托盘（开机自启注册表专用，不弹出设置/引导窗）
    #[arg(long)]
    pub silent: bool,

    /// 重置悬浮条至主屏顶部居中并锁定穿透（异常恢复逃生口）
    #[arg(long)]
    pub reset_hud: bool,

    /// 启动时直接进入的导航显示模式（hud=桌面 HUD，mobile=手机航空导航仪；省略时弹出模式选择窗）
    #[arg(long, value_enum)]
    pub mode: Option<LaunchModeArg>,
}

/// Launch-time navigation display mode shortcut (`--mode hud|mobile`).
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchModeArg {
    Hud,
    Mobile,
}

impl From<LaunchModeArg> for NavDisplayMode {
    fn from(arg: LaunchModeArg) -> Self {
        match arg {
            LaunchModeArg::Hud => NavDisplayMode::Hud,
            LaunchModeArg::Mobile => NavDisplayMode::Mobile,
        }
    }
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayRoleArg {
    Auto,
    Pilot,
    Copilot,
}

impl From<ReplayRoleArg> for ReplayRoleOverride {
    fn from(arg: ReplayRoleArg) -> Self {
        match arg {
            ReplayRoleArg::Auto => Self::Auto,
            ReplayRoleArg::Pilot => Self::Pilot,
            ReplayRoleArg::Copilot => Self::Copilot,
        }
    }
}

fn parse_replay_speed(raw: &str) -> Result<f32, String> {
    let val: f32 = raw
        .trim()
        .parse()
        .map_err(|_| format!("无效倍速 '{raw}'，请输入数字"))?;
    if !val.is_finite()
        || val < tj_core::REPLAY_MIN_SPEED
        || val > tj_core::REPLAY_MAX_SPEED
    {
        return Err(format!(
            "倍速必须在 {}..={} 之间（收到 '{raw}'）",
            tj_core::REPLAY_MIN_SPEED,
            tj_core::REPLAY_MAX_SPEED
        ));
    }
    Ok(val)
}

/// Attaches to the parent console when launched from a terminal in release (`windows` subsystem)
/// builds so `--help`, `--version`, and `--replay` logs are visible without flashing a console box
/// on double-click launch.
pub fn attach_parent_console_if_cli() {
    let has_cli_args = std::env::args_os().len() > 1;
    if !has_cli_args {
        return;
    }
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(
            windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn parses_mode_hud_and_mobile() {
        let hud = CliArgs::try_parse_from(["apbu-first-officer", "--mode", "hud"]).unwrap();
        assert_eq!(hud.mode, Some(LaunchModeArg::Hud));
        assert_eq!(NavDisplayMode::from(hud.mode.unwrap()), NavDisplayMode::Hud);

        let mobile = CliArgs::try_parse_from(["apbu-first-officer", "--mode", "mobile"]).unwrap();
        assert_eq!(mobile.mode, Some(LaunchModeArg::Mobile));
        assert_eq!(
            NavDisplayMode::from(mobile.mode.unwrap()),
            NavDisplayMode::Mobile
        );
    }

    #[test]
    fn mode_is_optional_and_rejects_unknown_values() {
        let args = CliArgs::try_parse_from(["apbu-first-officer"]).unwrap();
        assert_eq!(args.mode, None);
        assert!(CliArgs::try_parse_from(["apbu-first-officer", "--mode", "tablet"]).is_err());
    }

    #[test]
    fn existing_cli_flags_still_parse_with_mode() {
        let args = CliArgs::try_parse_from([
            "apbu-first-officer",
            "--replay",
            "logs/run3_snap.log",
            "--speed",
            "2.0",
            "--start-sec",
            "12.5",
            "--role",
            "pilot",
            "--no-audio",
            "--silent",
            "--reset-hud",
            "--mode",
            "mobile",
        ])
        .unwrap();
        assert_eq!(args.replay, Some(PathBuf::from("logs/run3_snap.log")));
        assert!((args.speed - 2.0).abs() < 1e-6);
        assert!((args.start_sec - 12.5).abs() < 1e-6);
        assert_eq!(args.role, ReplayRoleArg::Pilot);
        assert!(args.no_audio);
        assert!(args.silent);
        assert!(args.reset_hud);
        assert_eq!(args.mode, Some(LaunchModeArg::Mobile));
    }
}
