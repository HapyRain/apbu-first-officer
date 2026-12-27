use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, RegisterWindowMessageW, HWND_BROADCAST,
};

pub const NORMAL_MUTEX_NAME: &str = r"Local\APBUFirstOfficer_SingleInstance_v1";
pub const REPLAY_MUTEX_NAME: &str = r"Local\APBUFirstOfficer_ReplayInstance_v1";
pub const ACTIVATE_MSG_NAME: &str = "APBUFirstOfficer_ActivateSettings_v1";

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Registers the broadcast window message used by a second launch to wake the existing Settings window.
pub fn register_activate_message() -> u32 {
    let wide = to_wide_null(ACTIVATE_MSG_NAME);
    unsafe { RegisterWindowMessageW(PCWSTR(wide.as_ptr())) }
}

/// Holds the named Win32 mutex for single-instance enforcement until dropped.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire the single-instance mutex.
    /// Returns `Ok(Some(guard))` if this process is the primary instance, or `Ok(None)` if another
    /// instance already exists (after broadcasting `APBUFirstOfficer_ActivateSettings_v1` in normal mode).
    pub fn acquire(is_replay: bool) -> Option<Self> {
        let name = if is_replay {
            REPLAY_MUTEX_NAME
        } else {
            NORMAL_MUTEX_NAME
        };
        let wide = to_wide_null(name);
        unsafe {
            match CreateMutexW(None, false, PCWSTR(wide.as_ptr())) {
                Ok(handle) => {
                    if GetLastError() == ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(handle);
                        if !is_replay {
                            let msg = register_activate_message();
                            if msg != 0 {
                                let _ = PostMessageW(
                                    Some(HWND_BROADCAST),
                                    msg,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        None
                    } else {
                        Some(Self { handle })
                    }
                }
                Err(err) => {
                    tracing::warn!(%err, "CreateMutexW failed; continuing without single-instance lock");
                    Some(Self {
                        handle: HANDLE::default(),
                    })
                }
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() && !self.handle.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}
