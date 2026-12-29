use tj_core::HudAnchor;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

/// Physical virtual-desktop pixel rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PhysRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn area(&self) -> i64 {
        (self.width() as i64) * (self.height() as i64)
    }

    pub fn intersection_area(&self, other: &Self) -> i64 {
        let l = self.left.max(other.left);
        let t = self.top.max(other.top);
        let r = self.right.min(other.right);
        let b = self.bottom.min(other.bottom);
        if r <= l || b <= t {
            0
        } else {
            ((r - l) as i64) * ((b - t) as i64)
        }
    }

}

/// Active display monitor metadata in physical virtual-desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorInfo {
    pub work: PhysRect,
    pub bounds: PhysRect,
    pub dpi: u32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn fallback_primary() -> Self {
        Self {
            work: PhysRect::new(0, 0, 1920, 1040),
            bounds: PhysRect::new(0, 0, 1920, 1080),
            dpi: 96,
            is_primary: true,
        }
    }
}

unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmonitor, &mut mi).as_bool() {
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        if dpi_x == 0 {
            dpi_x = 96;
        }
        out.push(MonitorInfo {
            work: PhysRect::new(
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            ),
            bounds: PhysRect::new(
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right,
                mi.rcMonitor.bottom,
            ),
            dpi: dpi_x,
            is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    BOOL(1)
}

/// Enumerates all active monitors using `EnumDisplayMonitors` + `GetMonitorInfoW`.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_enum_proc),
            LPARAM((&mut monitors as *mut Vec<MonitorInfo>) as isize),
        );
    }
    if monitors.is_empty() {
        monitors.push(MonitorInfo::fallback_primary());
    }
    monitors
}

pub fn primary_monitor(monitors: &[MonitorInfo]) -> MonitorInfo {
    monitors
        .iter()
        .copied()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first().copied())
        .unwrap_or_else(MonitorInfo::fallback_primary)
}

/// How far below the monitor top the HUD window's top edge sits, in logical pixels.
/// The HUD bar itself starts `HUD_MARGIN` (10 px) below the window top, so 86 lands the bar
/// top at 96 px: just ~18 px under the game's own top-center notice ("自动驾驶：关闭",
/// bottom ≈ 78 px) instead of leaving a wide 50 px gap, while keeping the trailing caption
/// pill (with its full rounded corners) inside the 116 px canvas.
const HUD_TOP_OFFSET_LOGICAL: f32 = 86.0;

/// Computes the physical top-center HUD position on the given monitor work area.
pub fn top_center_pos(w_phys: i32, work: PhysRect, dpi: u32) -> (i32, i32) {
    let top_offset = ((HUD_TOP_OFFSET_LOGICAL * dpi as f32) / 96.0).round() as i32;
    let x = (work.left + (work.width() - w_phys) / 2).max(work.left);
    let y = work.top + top_offset;
    (x, y)
}

/// Validates a persisted physical HUD rectangle against active monitors.
///
/// - If any monitor's work area intersects >= 50% of the HUD, lightly clamps into that monitor with
///   an 8px margin and returns `(clamped_x, clamped_y, false)`.
/// - Otherwise (e.g., monitor unplugged or resolution changed), resets to primary top-center and
///   returns `(x, y, true)`.
pub fn clamp_or_reset_hud_pos(
    x: i32,
    y: i32,
    w_phys: i32,
    h_phys: i32,
    monitors: &[MonitorInfo],
) -> (i32, i32, bool) {
    let hud_rect = PhysRect::new(x, y, x + w_phys, y + h_phys);
    let hud_area = hud_rect.area().max(1);

    let mut best: Option<(i64, MonitorInfo)> = None;
    for m in monitors {
        let overlap = hud_rect.intersection_area(&m.work);
        if overlap > best.map_or(0, |(a, _)| a) {
            best = Some((overlap, *m));
        }
    }

    if let Some((overlap, mon)) = best {
        if overlap * 2 >= hud_area {
            let margin = 8;
            let min_x = mon.work.left + margin;
            let max_x = (mon.work.right - margin - w_phys).max(min_x);
            let min_y = mon.work.top + 4;
            let max_y = (mon.work.bottom - margin - h_phys).max(min_y);
            let cx = x.clamp(min_x, max_x);
            let cy = y.clamp(min_y, max_y);
            return (cx, cy, false);
        }
    }

    let primary = primary_monitor(monitors);
    let (rx, ry) = top_center_pos(w_phys, primary.work, primary.dpi);
    (rx, ry, true)
}

/// Computes the new top-left corner after the HUD window is resized (scale / DPI change).
///
/// - `TopCenter`: re-centers on the primary monitor so scaling expands symmetrically instead of
///   keeping the left edge fixed and drifting right.
/// - `Custom`: keeps the current corner but clamps it back into the visible work area so a larger
///   HUD cannot spill off-screen.
pub fn reposition_after_resize(
    anchor: HudAnchor,
    cur_left: i32,
    cur_top: i32,
    w_phys: i32,
    h_phys: i32,
    monitors: &[MonitorInfo],
) -> (i32, i32) {
    match anchor {
        HudAnchor::TopCenter => {
            let primary = primary_monitor(monitors);
            top_center_pos(w_phys, primary.work, primary.dpi)
        }
        HudAnchor::Custom => {
            let (x, y, _reset) =
                clamp_or_reset_hud_pos(cur_left, cur_top, w_phys, h_phys, monitors);
            (x, y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_keeps_visible_monitor_and_resets_unplugged() {
        let primary = MonitorInfo {
            work: PhysRect::new(0, 0, 1920, 1040),
            bounds: PhysRect::new(0, 0, 1920, 1080),
            dpi: 96,
            is_primary: true,
        };
        let monitors = [primary];

        let (x, y, reset) = clamp_or_reset_hud_pos(1500, -10, 540, 116, &monitors);
        assert!(!reset);
        assert_eq!(x, 1920 - 8 - 540);
        assert_eq!(y, 4);

        let (rx, ry, reset2) = clamp_or_reset_hud_pos(-2000, 100, 540, 116, &monitors);
        assert!(reset2);
        assert_eq!(rx, (1920 - 540) / 2);
        // 窗口顶 86 + 上边距 10 = 主条顶 96，紧贴游戏顶部“自动驾驶：关闭”（底≈78）下方约 18 px
        assert_eq!(ry, 86);
    }

    #[test]
    fn resize_keeps_top_center_centered_and_clamps_custom() {
        let primary = MonitorInfo {
            work: PhysRect::new(0, 0, 1920, 1040),
            bounds: PhysRect::new(0, 0, 1920, 1080),
            dpi: 96,
            is_primary: true,
        };
        let monitors = [primary];

        // 1.0x (540 wide) was centered at x=690; scaling to 1.4x (756 wide) must stay centered.
        let (x, y) = reposition_after_resize(HudAnchor::TopCenter, 690, 86, 756, 162, &monitors);
        assert_eq!(x, (1920 - 756) / 2);
        assert_eq!(x + 756 / 2, 1920 / 2);
        assert_eq!(y, 86);

        // Custom near the right edge: enlarging must clamp inside the work area.
        let (cx, cy) =
            reposition_after_resize(HudAnchor::Custom, 1500, 100, 756, 162, &monitors);
        assert_eq!(cx, 1920 - 8 - 756);
        assert_eq!(cy, 100);
    }
}
