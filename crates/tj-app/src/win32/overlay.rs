use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, MessageBoxW, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, ShowWindowAsync, GWL_EXSTYLE, HWND_TOPMOST, MB_ICONERROR, MB_OK,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT,
};

/// Thread-safe handle wrapper for the Root transparent HUD `HWND`.
#[derive(Debug, Default)]
pub struct HudHwnd(AtomicIsize);

impl HudHwnd {
    pub const fn new() -> Self {
        Self(AtomicIsize::new(0))
    }

    pub fn set(&self, hwnd: isize) {
        self.0.store(hwnd, Ordering::Release);
    }

    pub fn get(&self) -> Option<HWND> {
        let raw = self.0.load(Ordering::Acquire);
        if raw == 0 {
            None
        } else {
            Some(HWND(raw as *mut core::ffi::c_void))
        }
    }
}

/// 计算 HUD 窗口应有的扩展样式：从任务栏隐藏（去 APPWINDOW）、工具窗、置顶、不激活、
/// 分层（配合 GL 透明），并在 `locked` 时带 `WS_EX_TRANSPARENT`（点击穿透）。
fn hud_exstyle(current: isize, locked: bool) -> isize {
    let base = (current & !(WS_EX_APPWINDOW.0 as isize))
        | (WS_EX_LAYERED.0 as isize)
        | (WS_EX_TOPMOST.0 as isize)
        | (WS_EX_TOOLWINDOW.0 as isize)
        | (WS_EX_NOACTIVATE.0 as isize);
    if locked {
        base | (WS_EX_TRANSPARENT.0 as isize)
    } else {
        base & !(WS_EX_TRANSPARENT.0 as isize)
    }
}

/// 应用加固后的悬浮条扩展样式（初始默认锁定/穿透）。
pub fn apply_initial_styles(hwnd: HWND) {
    let _ = ensure_hud_styles(hwnd, true);
}

/// 幂等地校验并修复 HUD 扩展样式，返回本次是否真的写入了样式。
///
/// winit 在应用 viewport 属性时会用它自己维护的 flags **整体重写 `GWL_EXSTYLE`**，
/// 把这里设置的 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT` 覆盖掉
/// （真机实测启动后 exstyle 会退回 `APPWINDOW|WINDOWEDGE|TOPMOST`，导致悬浮条拦截点击、
/// 出现在任务栏）。每帧调用一次即可：样式没漂移时只有一次 `GetWindowLongPtrW`。
pub fn ensure_hud_styles(hwnd: HWND, locked: bool) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let desired = hud_exstyle(ex, locked);
        if desired == ex {
            return false;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        true
    }
}

/// Reveals the HUD without activating it or stealing foreground focus from the game.
/// Must only be called on `T4` (the window's owning thread).
pub fn show_no_activate(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Reveals the HUD asynchronously without blocking on `T4`'s window procedure (safe from `T2`/`T5`
/// and prevents cross-thread shutdown deadlock when `T4` joins worker threads).
pub fn show_no_activate_async(hwnd: HWND) {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Hides the HUD so DWM restores Independent Flip with zero composition overhead.
pub fn hide_hud(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Moves the HUD to exact physical virtual-desktop pixel coordinates without activating it.
pub fn set_position_phys(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Moves and resizes the HUD in physical virtual-desktop pixels without activating it.
pub fn set_bounds_phys(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE,
        );
    }
}

/// Reads the HUD's physical virtual-desktop rectangle `(left, top, right, bottom)`.
pub fn get_rect_phys(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            Some((rect.left, rect.top, rect.right, rect.bottom))
        } else {
            None
        }
    }
}

/// Reads the cursor position in physical virtual-desktop pixels.
pub fn get_cursor_pos_phys() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

/// True while either Windows key (Win) is held down.
///
/// egui/winit on Windows drops the `Super` modifier from `Modifiers`, so the hotkey recorder
/// cannot detect Win+Key chords from egui events alone; polling the async key state closes that gap.
pub fn is_win_key_down() -> bool {
    unsafe {
        let lwin = GetAsyncKeyState(VK_LWIN.0 as i32);
        let rwin = GetAsyncKeyState(VK_RWIN.0 as i32);
        (lwin as u16 & 0x8000) != 0 || (rwin as u16 & 0x8000) != 0
    }
}

/// Returns the effective DPI for the given window (defaults to 96 if unavailable).
pub fn get_window_dpi(hwnd: HWND) -> u32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            96
        } else {
            dpi
        }
    }
}

/// Shows a native Win32 error message box (used only for catastrophic GL init failure).
pub fn show_error_message_box(title: &str, body: &str) {
    let wide_title: Vec<u16> = OsStr::new(title)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let wide_body: Vec<u16> = OsStr::new(body)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(wide_body.as_ptr()),
            PCWSTR(wide_title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Custom physical-pixel delta drag state that replaces `ViewportCommand::StartDrag`
/// to prevent Win11 top-edge Snap/Maximize and cross-DPI jitter.
#[derive(Debug, Default, Clone, Copy)]
pub struct HudDragState {
    active: bool,
    start_cursor_x: i32,
    start_cursor_y: i32,
    start_win_x: i32,
    start_win_y: i32,
}

impl HudDragState {
    pub fn is_dragging(&self) -> bool {
        self.active
    }

    pub fn begin(&mut self, hwnd: HWND) {
        if let (Some((cx, cy)), Some((wx, wy, _, _))) =
            (get_cursor_pos_phys(), get_rect_phys(hwnd))
        {
            self.active = true;
            self.start_cursor_x = cx;
            self.start_cursor_y = cy;
            self.start_win_x = wx;
            self.start_win_y = wy;
        }
    }

    pub fn update(&self, hwnd: HWND) -> Option<(i32, i32)> {
        if !self.active {
            return None;
        }
        let (cx, cy) = get_cursor_pos_phys()?;
        let new_x = self.start_win_x + (cx - self.start_cursor_x);
        let new_y = self.start_win_y + (cy - self.start_cursor_y);
        set_position_phys(hwnd, new_x, new_y);
        Some((new_x, new_y))
    }

    pub fn end(&mut self, hwnd: HWND) -> Option<(i32, i32)> {
        if !self.active {
            return None;
        }
        self.active = false;
        get_rect_phys(hwnd).map(|(x, y, _, _)| (x, y))
    }

    pub fn cancel(&mut self) {
        self.active = false;
    }
}
