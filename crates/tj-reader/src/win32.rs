//! Win32 process, module, memory, and window enumeration wrapper.
//!
//! This is the ONLY module in `tj-reader` permitted to contain `unsafe` code.
//! Every handle is strictly RAII-wrapped in [`SafeHandle`] and released via `CloseHandle`.
//! Only read-only query/read APIs are used.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BAD_LENGTH, ERROR_PARTIAL_COPY, FILETIME, HANDLE, HWND,
    LPARAM, RECT,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{VirtualQueryEx, MEMORY_BASIC_INFORMATION};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetForegroundWindow, GetWindow, GetWindowThreadProcessId,
    IsWindowVisible, GW_OWNER,
};
use windows::core::BOOL;

use crate::error::ReaderError;
use crate::memory::{MemRegion, MemoryAccess};

/// Strictly read-only access mask: `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` (`0x0410`).
const READ_ONLY_ACCESS: u32 = PROCESS_VM_READ.0 | PROCESS_QUERY_INFORMATION.0;

/// RAII wrapper around a Win32 kernel `HANDLE` guaranteed to close on drop.
struct SafeHandle(HANDLE);

impl SafeHandle {
    fn from_raw(h: HANDLE) -> Option<Self> {
        if h.is_invalid() || h.0.is_null() {
            None
        } else {
            Some(Self(h))
        }
    }

    #[inline]
    fn raw(&self) -> HANDLE {
        self.0
    }
}

// Kernel handles in Windows are process-wide descriptors safe to move between threads.
unsafe impl Send for SafeHandle {}

impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Basic metadata for a discovered process matching the target executable name.
#[derive(Debug, Clone)]
pub struct ProcessEntry {
    pub pid: u32,
    pub creation_time: u64,
}

/// Window visibility metadata for multi-PID ranking.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowInfo {
    pub has_visible_main_window: bool,
    pub is_foreground: bool,
    pub client_area: u64,
}

/// Query and read handle to a target Windows x64 process.
pub struct Win32Process {
    handle: SafeHandle,
    pid: u32,
    creation_time: u64,
    module_base: u64,
    module_size: usize,
}

impl Win32Process {
    /// Opens `pid` with query and memory-read access (`READ_ONLY_ACCESS`),
    /// verifies `expected_creation_time` when non-zero (fail-closed if querying creation time fails,
    /// guarding against PID reuse), and locates `target_module` via `CreateToolhelp32Snapshot`.
    pub fn open(
        pid: u32,
        expected_creation_time: u64,
        target_module: &str,
    ) -> Result<Self, ReaderError> {
        let access = windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS(READ_ONLY_ACCESS);
        let raw = unsafe { OpenProcess(access, false, pid) }.map_err(|err| {
            let code = (err.code().0 as u32) & 0xFFFF;
            if code == ERROR_ACCESS_DENIED.0 || err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                ReaderError::AccessDenied {
                    pid,
                    code: ERROR_ACCESS_DENIED.0,
                }
            } else {
                ReaderError::Win32 {
                    op: "OpenProcess",
                    code,
                }
            }
        })?;
        let handle = SafeHandle::from_raw(raw).ok_or(ReaderError::Win32 {
            op: "OpenProcess",
            code: 0,
        })?;

        let creation_time = query_creation_time(handle.raw()).unwrap_or(0);
        if expected_creation_time != 0
            && (creation_time == 0 || creation_time != expected_creation_time)
        {
            return Err(ReaderError::Win32 {
                op: "OpenProcess(creation_time mismatch)",
                code: 0,
            });
        }
        let (module_base, module_size) = find_module(pid, target_module)?;

        Ok(Self {
            handle,
            pid,
            creation_time,
            module_base,
            module_size,
        })
    }
}

impl MemoryAccess for Win32Process {
    #[inline]
    fn pid(&self) -> u32 {
        self.pid
    }

    #[inline]
    fn creation_time(&self) -> u64 {
        self.creation_time
    }

    #[inline]
    fn module_base(&self) -> u64 {
        self.module_base
    }

    #[inline]
    fn module_size(&self) -> usize {
        self.module_size
    }

    fn read_bytes(&self, addr: u64, buf: &mut [u8]) -> bool {
        if buf.is_empty() || addr == 0 {
            return false;
        }
        let mut bytes_read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                self.handle.raw(),
                addr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                Some(&mut bytes_read),
            )
        };
        ok.is_ok() && bytes_read == buf.len()
    }

    fn query_regions(&self) -> Vec<MemRegion> {
        let mut regions = Vec::new();
        let mut addr: u64 = 0;
        let mbi_size = size_of::<MEMORY_BASIC_INFORMATION>();
        while addr < 0x7FFF_FFFF_0000 {
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            let ret = unsafe {
                VirtualQueryEx(
                    self.handle.raw(),
                    Some(addr as *const c_void),
                    &mut mbi,
                    mbi_size,
                )
            };
            if ret == 0 {
                break;
            }
            let base = mbi.BaseAddress as u64;
            let size = mbi.RegionSize as u64;
            regions.push(MemRegion {
                base,
                size,
                protect: mbi.Protect.0,
                mem_type: mbi.Type.0,
                state: mbi.State.0,
            });
            let next = base.saturating_add(size);
            if next <= addr {
                break;
            }
            addr = next;
        }
        regions
    }

    fn is_process_alive(&self) -> bool {
        // Stay strictly within READ_ONLY_ACCESS (0x0410, no SYNCHRONIZE). `GetProcessTimes`
        // leaves `exit` zero while the process is running and non-zero once it has terminated.
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok = unsafe {
            GetProcessTimes(
                self.handle.raw(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        ok.is_ok() && exit.dwLowDateTime == 0 && exit.dwHighDateTime == 0
    }
}

/// Checks whether `pid` is still present in the system process snapshot, matches `target_exe`,
/// and (when creation time is non-zero) still refers to the same process instance.
pub fn is_pid_same_process(pid: u32, expected_creation_time: u64, target_exe: &str) -> bool {
    if !is_pid_running(pid, target_exe) {
        return false;
    }
    if expected_creation_time != 0 {
        // Fail closed when creation time cannot be queried so PID reuse is never ignored.
        let Some(cur) = try_query_pid_creation_time(pid) else {
            return false;
        };
        if cur == 0 || cur != expected_creation_time {
            return false;
        }
    }
    true
}

/// Checks whether a PID matching `target_exe` is still present in the system process snapshot.
/// Safe even when `OpenProcess` returned `ERROR_ACCESS_DENIED`, and guards against PID reuse
/// by unrelated processes after an elevated game exits.
fn is_pid_running(pid: u32, target_exe: &str) -> bool {
    let target_lower = target_exe.to_ascii_lowercase();
    let target_stem = target_lower.strip_suffix(".exe").unwrap_or(&target_lower);
    let Ok(snap_raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let Some(snap) = SafeHandle::from_raw(snap_raw) else {
        return false;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snap.raw(), &mut entry) }.is_ok();
    while ok {
        if entry.th32ProcessID == pid {
            let name_lower = utf16_z_to_string(&entry.szExeFile).to_ascii_lowercase();
            return exe_name_matches(&name_lower, &target_lower, target_stem);
        }
        ok = unsafe { Process32NextW(snap.raw(), &mut entry) }.is_ok();
    }
    false
}

/// Enumerates all processes whose executable name matches `target_exe` (case-insensitive).
pub fn enumerate_processes(target_exe: &str) -> Vec<ProcessEntry> {
    let target_lower = target_exe.to_ascii_lowercase();
    let target_stem = target_lower.strip_suffix(".exe").unwrap_or(&target_lower);
    let Ok(snap_raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let Some(snap) = SafeHandle::from_raw(snap_raw) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snap.raw(), &mut entry) }.is_ok();
    while ok {
        let name_lower = utf16_z_to_string(&entry.szExeFile).to_ascii_lowercase();
        if exe_name_matches(&name_lower, &target_lower, target_stem) {
            let pid = entry.th32ProcessID;
            let creation_time = try_query_pid_creation_time(pid).unwrap_or(0);
            out.push(ProcessEntry {
                pid,
                creation_time,
            });
        }
        ok = unsafe { Process32NextW(snap.raw(), &mut entry) }.is_ok();
    }
    out
}

/// Queries visible top-level main windows and foreground status for the given PIDs.
pub fn query_visible_windows(pids: &[u32]) -> HashMap<u32, WindowInfo> {
    struct EnumCtx<'a> {
        pids: &'a [u32],
        fg_hwnd: HWND,
        out: HashMap<u32, WindowInfo>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx<'_>) };
        let mut win_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        }
        if !ctx.pids.contains(&win_pid) {
            return BOOL(1);
        }
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        if !visible {
            return BOOL(1);
        }
        // Main top-level window has no owner.
        let has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
            .map(|h| !h.0.is_null())
            .unwrap_or(false);
        if has_owner {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        let area = if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
            let w = rect.right.saturating_sub(rect.left).max(0) as u64;
            let h = rect.bottom.saturating_sub(rect.top).max(0) as u64;
            w.saturating_mul(h)
        } else {
            0
        };
        let info = ctx.out.entry(win_pid).or_default();
        info.has_visible_main_window = true;
        if hwnd == ctx.fg_hwnd {
            info.is_foreground = true;
        }
        if area > info.client_area {
            info.client_area = area;
        }
        BOOL(1)
    }

    let fg_hwnd = unsafe { GetForegroundWindow() };
    let mut ctx = EnumCtx {
        pids,
        fg_hwnd,
        out: HashMap::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut ctx as *mut EnumCtx<'_> as isize),
        );
    }
    ctx.out
}

fn try_query_pid_creation_time(pid: u32) -> Option<u64> {
    let access = windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS(READ_ONLY_ACCESS);
    let raw = unsafe { OpenProcess(access, false, pid) }.ok()?;
    let handle = SafeHandle::from_raw(raw)?;
    query_creation_time(handle.raw())
}

fn query_creation_time(handle: HANDLE) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
}

fn find_module(pid: u32, module_name: &str) -> Result<(u64, usize), ReaderError> {
    const MAX_SNAP_ATTEMPTS: u32 = 5;
    let target_lower = module_name.to_ascii_lowercase();
    let target_stem = target_lower.strip_suffix(".exe").unwrap_or(&target_lower);

    let snap_raw = {
        let mut attempt = 0u32;
        loop {
            match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) } {
                Ok(h) => break h,
                Err(err) => {
                    let code = (err.code().0 as u32) & 0xFFFF;
                    if code == ERROR_ACCESS_DENIED.0
                        || err.code() == ERROR_ACCESS_DENIED.to_hresult()
                    {
                        return Err(ReaderError::AccessDenied {
                            pid,
                            code: ERROR_ACCESS_DENIED.0,
                        });
                    }
                    attempt += 1;
                    // ERROR_BAD_LENGTH / ERROR_PARTIAL_COPY are common while a process is still
                    // loading modules at boot; retry briefly before surfacing the failure.
                    if (code == ERROR_BAD_LENGTH.0 || code == ERROR_PARTIAL_COPY.0)
                        && attempt < MAX_SNAP_ATTEMPTS
                    {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        continue;
                    }
                    return Err(ReaderError::Win32 {
                        op: "CreateToolhelp32Snapshot(SNAPMODULE)",
                        code,
                    });
                }
            }
        }
    };
    let snap = SafeHandle::from_raw(snap_raw).ok_or(ReaderError::ModuleNotFound {
        pid,
        module: module_name.to_string(),
    })?;

    let mut me = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Module32FirstW(snap.raw(), &mut me) }.is_ok();
    while ok {
        let name_lower = utf16_z_to_string(&me.szModule).to_ascii_lowercase();
        if exe_name_matches(&name_lower, &target_lower, target_stem) {
            return Ok((me.modBaseAddr as u64, me.modBaseSize as usize));
        }
        ok = unsafe { Module32NextW(snap.raw(), &mut me) }.is_ok();
    }
    Err(ReaderError::ModuleNotFound {
        pid,
        module: module_name.to_string(),
    })
}

#[inline]
fn exe_name_matches(name_lower: &str, target_lower: &str, target_stem: &str) -> bool {
    name_lower == target_lower || name_lower.strip_suffix(".exe") == Some(target_stem)
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
