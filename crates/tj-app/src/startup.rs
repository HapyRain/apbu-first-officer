use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use anyhow::{Context, Result};
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};

const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "APBUFirstOfficer";

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn format_command_value(exe_path: &Path) -> String {
    format!("\"{}\" --silent", exe_path.display())
}

fn current_exe_canonical() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe().context("failed to resolve current executable path")?;
    let canon = std::fs::canonicalize(&exe).unwrap_or(exe);
    Ok(strip_verbatim_prefix(&canon))
}

fn strip_verbatim_prefix(path: &Path) -> std::path::PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Reads the current `HKCU\...\Run\APBUFirstOfficer` string value if present.
pub fn read_entry() -> Option<String> {
    let subkey = to_wide_null(OsStr::new(RUN_KEY_PATH));
    let name = to_wide_null(OsStr::new(VALUE_NAME));
    let mut hkey = HKEY::default();

    unsafe {
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return None;
        }

        let mut val_type = REG_VALUE_TYPE::default();
        let mut size_bytes: u32 = 0;
        let query1 = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut size_bytes),
        );
        if query1 != ERROR_SUCCESS || val_type != REG_SZ || !(2..=32_768).contains(&size_bytes) {
            let _ = RegCloseKey(hkey);
            return None;
        }

        let word_count = (size_bytes as usize).div_ceil(2);
        let mut buf = vec![0u16; word_count];
        let query2 = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut size_bytes),
        );
        let _ = RegCloseKey(hkey);

        if query2 != ERROR_SUCCESS {
            return None;
        }

        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// Enables or disables launch-on-startup under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_enabled(enabled: bool) -> Result<()> {
    // Resolve exe path before opening the Run key so any error returns without leaking HKEY.
    let exe_cmd = if enabled {
        Some(format_command_value(&current_exe_canonical()?))
    } else {
        None
    };
    let subkey = to_wide_null(OsStr::new(RUN_KEY_PATH));
    let name = to_wide_null(OsStr::new(VALUE_NAME));
    let mut hkey = HKEY::default();

    unsafe {
        let status = if enabled {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        } else {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if !enabled && status.0 == 2 {
            tracing::info!("launch-on-startup Run key absent; nothing to remove");
            return Ok(());
        }
        if status != ERROR_SUCCESS {
            anyhow::bail!("registry open/create failed with Win32 error {}", status.0);
        }

        let res = if let Some(cmd) = exe_cmd {
            let wide = to_wide_null(OsStr::new(&cmd));
            let bytes = std::slice::from_raw_parts(
                wide.as_ptr().cast::<u8>(),
                wide.len() * std::mem::size_of::<u16>(),
            );
            let st = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes));
            if st != ERROR_SUCCESS {
                Err(anyhow::anyhow!(
                    "RegSetValueExW failed with Win32 error {}",
                    st.0
                ))
            } else {
                tracing::info!(cmd = %cmd, "launch-on-startup registered");
                Ok(())
            }
        } else {
            let st = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            // Ignore ERROR_FILE_NOT_FOUND (2) when deleting an already absent value.
            if st != ERROR_SUCCESS && st.0 != 2 {
                Err(anyhow::anyhow!(
                    "RegDeleteValueW failed with Win32 error {}",
                    st.0
                ))
            } else {
                tracing::info!("launch-on-startup removed");
                Ok(())
            }
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

/// If `launch_on_startup` is enabled in config, ensures the Run key matches the current executable path
/// (self-heals moved portable directories).
pub fn sync_path_if_enabled(enabled: bool) {
    if !enabled {
        return;
    }
    let Ok(exe) = current_exe_canonical() else {
        return;
    };
    let expected = format_command_value(&exe);
    if read_entry().as_deref() != Some(expected.as_str()) {
        if let Err(err) = set_enabled(true) {
            tracing::warn!(%err, "failed to sync launch-on-startup registry path");
        }
    }
}
