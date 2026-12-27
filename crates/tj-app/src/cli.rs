use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use tj_core::ReplayRoleOverride;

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
