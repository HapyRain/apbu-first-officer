use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use tj_audio::AudioStatus;
use tj_core::{AttachStatus, UiViewModel};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

use crate::paths::AppPaths;
use crate::win32::monitor::MonitorInfo;

const MAX_LOG_FILES_IN_ZIP: usize = 3;
const MAX_SINGLE_LOG_BYTES: usize = 5 * 1024 * 1024;
static EXPORT_SEQ: AtomicU64 = AtomicU64::new(0);

pub const APP_NAME: &str = "APBU First Officer";
pub const APP_ID: &str = "APBUFirstOfficer.App";
pub const APP_AUTHOR: &str = "HapyRain";
pub const APP_AUTHOR_URL: &str = "https://github.com/HapyRain";
pub const APP_REPO_URL: &str = "https://github.com/HapyRain/apbu-first-officer";
pub const APP_LICENSE: &str = "MIT License";
pub const APP_EXE_NAME: &str = "apbu-first-officer.exe";
pub const APP_TARGET_GAME: &str = "ALL PASSENGERS BUCKLE UP Demo (Bonkworks, UE 5.8)";

/// Computes and caches the lowercase hex SHA-256 fingerprint of the running executable.
/// Only caches a successful hash so transient read/antivirus errors can recover on retry.
pub fn app_exe_sha256() -> String {
    static HASH: Mutex<Option<String>> = Mutex::new(None);
    if let Ok(guard) = HASH.lock() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }
    let computed = (|| -> Option<String> {
        let exe_path = std::env::current_exe().ok()?;
        let mut file = File::open(&exe_path).ok()?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65_536];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(_) => return None,
            }
        }
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        Some(hex)
    })();
    if let Some(hex) = computed {
        if let Ok(mut guard) = HASH.lock() {
            *guard = Some(hex.clone());
        }
        hex
    } else {
        "unavailable".to_string()
    }
}

/// Holds the `tracing-appender` non-blocking guard alive for the lifetime of the process.
pub struct LogGuard {
    _guard: WorkerGuard,
}

/// Initializes daily 5-file rolling logs under `log_dir` plus a panic hook that records backtraces.
pub fn init_logging(log_dir: &Path) -> Result<LogGuard> {
    fs::create_dir_all(log_dir)
        .with_context(|| format!("failed to create log directory {}", log_dir.display()))?;

    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("apbu-first-officer")
        .filename_suffix("log")
        .max_log_files(5)
        .build(log_dir)
        .context("failed to build rolling log appender")?;

    let (non_blocking, guard) = tracing_appender::non_blocking(appender);

    // Silence verbose per-packet symphonia demuxer INFO logs during load-time OGG validation.
    let env_filter = EnvFilter::try_from_env("APBU_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new("info,symphonia_format_ogg=warn"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_ansi(false)
        .with_target(true)
        .with_thread_names(true)
        .with_writer(non_blocking)
        .try_init();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        tracing::error!(panic = %info, backtrace = %bt, "unhandled panic");
        default_hook(info);
    }));

    Ok(LogGuard { _guard: guard })
}

/// Scrubs `%USERPROFILE%`, exe directory, `USERNAME`, `COMPUTERNAME`, non-profile drive prefixes,
/// UNC shares, IPv4 addresses, and process/thread/window/handle/address values so exported
/// diagnostics carry no personal or local-machine identifiers.
pub fn sanitize_text(input: &str) -> String {
    let mut out = input.to_owned();

    // 1. Replace executable directory prefix (canonical & raw) with <APP>
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out = replace_path_variants(&out, &dir.to_string_lossy(), "<APP>");
            if let Ok(canon) = fs::canonicalize(dir) {
                let s = canon.to_string_lossy();
                let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
                out = replace_path_variants(&out, stripped, "<APP>");
            }
        }
    }

    // 2. Replace %USERPROFILE%, %LOCALAPPDATA%, %APPDATA%, %TEMP% with placeholders
    for (var, placeholder) in [
        ("USERPROFILE", "<USER>"),
        ("LOCALAPPDATA", "<LOCALAPPDATA>"),
        ("APPDATA", "<APPDATA>"),
        ("TEMP", "<TEMP>"),
    ] {
        if let Ok(val) = std::env::var(var) {
            if !val.is_empty() {
                out = replace_path_variants(&out, &val, placeholder);
            }
        }
    }

    // 3. Replace USERNAME, USERDOMAIN, and COMPUTERNAME using ASCII-alphanumeric word boundaries.
    for (var, placeholder) in [
        ("USERNAME", "<USERNAME>"),
        ("USERDOMAIN", "<DOMAIN>"),
        ("COMPUTERNAME", "<HOST>"),
    ] {
        if let Ok(val) = std::env::var(var) {
            // Skip 1-char env values for bare identifier scrubbing so single letters stay readable;
            // path variants and `\Users\<name>` segments still scrub them inside paths.
            if val.chars().count() >= 2 {
                out = replace_identifier_case_insensitive(&out, &val, placeholder);
            }
        }
    }

    // 4. Scrub remaining drive-letter prefixes, `\Users\<name>` segments, UNC shares (including
    //    escaped `\\host\share`, `\\?\UNC\host\share`, `//host/share`), process/thread/memory
    //    identifiers, IPv4/IPv6 addresses, and unkeyed hex pointers/addresses.
    let out = scrub_users_dir_segment(&out);
    let out = scrub_drive_prefixes(&out);
    let out = scrub_unc_prefixes(&out);
    let out = scrub_keyed_ids(&out);
    let out = scrub_ipv4(&out);
    let out = scrub_ipv6(&out);
    scrub_tokens_and_bare_hex(&out)
}

/// Structured identifier keys (`pid=41572`, `tid=23852`, `base=0x7ff6…`, `chosen_addr=0x…`,
/// `parent_pid=12`). Matching is on the whole token or a `*_<key>` suffix.
const SENSITIVE_ID_KEYS: &[&str] = &[
    "pid",
    "tid",
    "thread_id",
    "process_id",
    "hwnd",
    "handle",
    "process",
    "thread",
    "base",
    "addr",
    "ptr",
];
/// Keys that also appear in prose as `<key> <digits>` (e.g. `process 41572 exited`).
const SPACE_SEPARATED_ID_KEYS: &[&str] = &["pid", "tid", "process", "thread"];

fn is_sensitive_id_key(token_lower: &str) -> bool {
    SENSITIVE_ID_KEYS.iter().any(|key| {
        token_lower == *key
            || token_lower
                .strip_suffix(key)
                .is_some_and(|prefix| prefix.ends_with('_'))
    })
}

fn is_space_separated_id_key(token_lower: &str) -> bool {
    SPACE_SEPARATED_ID_KEYS.iter().any(|key| {
        token_lower == *key
            || token_lower
                .strip_suffix(key)
                .is_some_and(|prefix| prefix.ends_with('_'))
    })
}

/// If a numeric (`123`) or hex (`0x7ff6…`) value starts at `start`, returns its end offset and
/// replacement placeholder.
fn scan_id_value(bytes: &[u8], start: usize) -> Option<(usize, &'static str)> {
    let first = *bytes.get(start)?;
    if first == b'0' && matches!(bytes.get(start + 1), Some(b'x' | b'X')) {
        let mut j = start + 2;
        while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
            j += 1;
        }
        if j > start + 2 {
            return Some((j, "<HEX>"));
        }
        return None;
    }
    if first.is_ascii_digit() {
        let mut j = start;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        return Some((j, "<N>"));
    }
    None
}

fn scrub_keyed_ids(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphabetic() || b == b'_' {
            let prev_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let token_end = i;
            let token_lower = input[start..token_end].to_ascii_lowercase();
            if prev_ok && is_sensitive_id_key(&token_lower) {
                let mut j = token_end;
                // Allow optional closing quote for JSON keys like `"pid": 123`.
                if bytes.get(j) == Some(&b'"') {
                    j += 1;
                }
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                let sep_eq = j < bytes.len() && matches!(bytes[j], b'=' | b':');
                let value_start = if sep_eq {
                    j += 1;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                        j += 1;
                    }
                    Some(j)
                } else if j > token_end && is_space_separated_id_key(&token_lower) {
                    Some(j)
                } else {
                    None
                };
                if let Some(vs) = value_start {
                    // Allow optional quote wrapping the value (`pid="123"`, `"pid": "123"`).
                    let quoted_val = matches!(bytes.get(vs), Some(b'"' | b'\''));
                    let inner_vs = if quoted_val { vs + 1 } else { vs };
                    if let Some((val_end, replacement)) = scan_id_value(bytes, inner_vs) {
                        out.push_str(&input[start..token_end]);
                        out.push_str(&input[token_end..inner_vs]);
                        out.push_str(replacement);
                        i = val_end;
                        continue;
                    }
                }
            }
            out.push_str(&input[start..token_end]);
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn replace_path_variants(haystack: &str, path: &str, replacement: &str) -> String {
    let trimmed = path.strip_prefix(r"\\?\").unwrap_or(path);
    if trimmed.is_empty() {
        return haystack.to_owned();
    }
    let mut out = replace_case_insensitive(haystack, &format!(r"\\?\{trimmed}"), replacement);
    out = replace_case_insensitive(&out, trimmed, replacement);
    let doubled = trimmed.replace('\\', r"\\");
    if doubled != trimmed {
        out = replace_case_insensitive(&out, &doubled, replacement);
    }
    let slash = trimmed.replace('\\', "/");
    if slash != trimmed {
        out = replace_case_insensitive(&out, &slash, replacement);
    }
    out
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let h_lower = haystack.to_ascii_lowercase();
    let n_lower = needle.to_ascii_lowercase();
    if !h_lower.contains(&n_lower) {
        return haystack.to_owned();
    }
    let mut result = String::with_capacity(haystack.len());
    let mut cursor = 0usize;
    while let Some(rel) = h_lower[cursor..].find(&n_lower) {
        let start = cursor + rel;
        result.push_str(&haystack[cursor..start]);
        result.push_str(replacement);
        cursor = start + needle.len();
    }
    result.push_str(&haystack[cursor..]);
    result
}

fn replace_identifier_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let h_lower = haystack.to_ascii_lowercase();
    let n_lower = needle.to_ascii_lowercase();
    if !h_lower.contains(&n_lower) {
        return haystack.to_owned();
    }
    let bytes = haystack.as_bytes();
    let mut result = String::with_capacity(haystack.len());
    let mut cursor = 0usize;
    let mut search_from = 0usize;
    while let Some(rel) = h_lower[search_from..].find(&n_lower) {
        let start = search_from + rel;
        let end = start + needle.len();
        let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let next_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            result.push_str(&haystack[cursor..start]);
            result.push_str(replacement);
            cursor = end;
            search_from = end;
        } else {
            search_from = end;
        }
    }
    result.push_str(&haystack[cursor..]);
    result
}

fn scrub_drive_prefixes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prefix_len = if bytes[i..].starts_with(br"\\?\") {
            4
        } else {
            0
        };
        let drive_idx = i + prefix_len;
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_ok
            && drive_idx + 2 < bytes.len()
            && bytes[drive_idx].is_ascii_alphabetic()
            && bytes[drive_idx + 1] == b':'
            && (bytes[drive_idx + 2] == b'\\' || bytes[drive_idx + 2] == b'/')
        {
            out.push_str("<PATH>");
            out.push(bytes[drive_idx + 2] as char);
            i = drive_idx + 3;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_users_dir_segment(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &bytes[i..];
        let matched = if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(br"\\users\\") {
            Some((9, b'\\'))
        } else if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(br"\users\") {
            Some((7, b'\\'))
        } else if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(br"/users/") {
            Some((7, b'/'))
        } else if (i == 0
            || matches!(
                bytes[i - 1],
                b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'=' | b',' | b'(' | b':'
            ))
            && rest.len() >= 7
            && rest[..7].eq_ignore_ascii_case(br"users\\")
        {
            Some((7, b'\\'))
        } else if (i == 0
            || matches!(
                bytes[i - 1],
                b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'=' | b',' | b'(' | b':'
            ))
            && rest.len() >= 6
            && rest[..6].eq_ignore_ascii_case(br"users\")
        {
            Some((6, b'\\'))
        } else {
            None
        };
        if let Some((prefix_len, sep)) = matched {
            let mut j = i + prefix_len;
            while j < bytes.len()
                && !matches!(bytes[j], b'\\' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
            {
                j += 1;
            }
            if j > i + prefix_len {
                out.push_str(&input[i..i + prefix_len]);
                out.push_str("<USER>");
                if j < bytes.len() && bytes[j] == sep {
                    i = j;
                    continue;
                }
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_unc_prefixes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let host_start = if prev_ok && bytes[i..].len() >= 8 && bytes[i..i + 8].eq_ignore_ascii_case(br"\\?\UNC\") {
            Some(i + 8)
        } else if prev_ok && bytes[i..].starts_with(br"\\\\") {
            Some(i + 4)
        } else if prev_ok
            && ((i + 3 < bytes.len()
                && bytes[i] == b'\\'
                && bytes[i + 1] == b'\\'
                && !matches!(bytes[i + 2], b'?' | b'.' | b'\\'))
                || (i + 3 < bytes.len()
                    && bytes[i] == b'/'
                    && bytes[i + 1] == b'/'
                    && bytes[i + 2] != b'/'
                    && !(i > 0 && bytes[i - 1] == b':')))
        {
            Some(i + 2)
        } else {
            None
        };
        if let Some(hs) = host_start {
            let mut j = hs;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'.' | b'_'))
            {
                j += 1;
            }
            let sep_len = if j + 1 < bytes.len() && bytes[j] == b'\\' && bytes[j + 1] == b'\\' {
                2
            } else if j < bytes.len() && matches!(bytes[j], b'\\' | b'/') {
                1
            } else {
                0
            };
            if j > hs && sep_len > 0 {
                let mut k = j + sep_len;
                while k < bytes.len()
                    && !matches!(bytes[k], b'\\' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
                {
                    k += 1;
                }
                if k > j + sep_len {
                    out.push_str("<UNC>");
                    i = k;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_ipv6(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b':');
        if prev_ok && (bytes[i].is_ascii_hexdigit() || bytes[i] == b':') {
            let mut j = i;
            let mut colons = 0usize;
            while j < bytes.len() && (bytes[j].is_ascii_hexdigit() || bytes[j] == b':') {
                if bytes[j] == b':' {
                    colons += 1;
                }
                j += 1;
            }
            let tok = &input[i..j];
            if colons >= 2 && tok.parse::<std::net::Ipv6Addr>().is_ok() {
                out.push_str("<IP>");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_ipv4(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.');
        if prev_ok && bytes[i].is_ascii_digit() {
            let mut j = i;
            let mut octets = 0u8;
            let mut valid = true;
            for part in 0..4 {
                let start = j;
                let mut val = 0u32;
                while j < bytes.len() && bytes[j].is_ascii_digit() && j - start < 3 {
                    val = val * 10 + (bytes[j] - b'0') as u32;
                    j += 1;
                }
                if j == start || val > 255 {
                    valid = false;
                    break;
                }
                octets += 1;
                if part < 3 {
                    if j < bytes.len() && bytes[j] == b'.' {
                        j += 1;
                    } else {
                        valid = false;
                        break;
                    }
                }
            }
            let next_ok = j == bytes.len() || !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'.');
            if valid && octets == 4 && next_ok {
                out.push_str("<IP>");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
fn scrub_tokens_and_bare_hex(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        // Query-string pairing/session secrets: ?t=<hex> / &t=<hex> / ?s=<hex> / &s=<hex>.
        if matches!(bytes[i], b'?' | b'&')
            && matches!(bytes.get(i + 1), Some(b't' | b's'))
            && bytes.get(i + 2) == Some(&b'=')
        {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j > i + 3 {
                out.push(bytes[i] as char);
                out.push(bytes[i + 1] as char);
                out.push_str("=<TOKEN>");
                i = j;
                continue;
            }
        }
        // Prefixed hex addresses: 0x... (>= 6 hex digits).
        if bytes[i] == b'0' && matches!(bytes.get(i + 1), Some(b'x' | b'X')) {
            let prev_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            let hex_len = j - (i + 2);
            let next_ok =
                j == bytes.len() || !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_');
            if prev_ok && next_ok && hex_len >= 6 {
                out.push_str("<HEX>");
                i = j;
                continue;
            }
        }
        // Bare 32- or 64-char hex tokens (pairing token / session key).
        if bytes[i].is_ascii_hexdigit() {
            let prev_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if prev_ok {
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                    j += 1;
                }
                let hex_len = j - i;
                let next_ok =
                    j == bytes.len() || !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_');
                if next_ok && matches!(hex_len, 32 | 64) {
                    let is_exe_sha256 = hex_len == 64
                        && input[..i]
                            .strip_suffix("ExeSHA256: ")
                            .is_some_and(|before| before.is_empty() || before.ends_with('\n'));
                    if is_exe_sha256 {
                        out.push_str(&input[i..j]);
                    } else {
                        out.push_str("<TOKEN>");
                    }
                    i = j;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strips the `by_pid` table from `scan_cache.json` so PIDs and process creation timestamps
/// are never exported in diagnostics ZIPs.
fn strip_by_pid_from_json(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i).copied() != Some(b'{') {
        return None;
    }
    i = skip_ws(bytes, i + 1);
    let mut fields: Vec<(&str, &str)> = Vec::new();
    if bytes.get(i).copied() != Some(b'}') {
        loop {
            let key_start = i;
            let key_end = skip_json_string(bytes, i)?;
            i = skip_ws(bytes, key_end);
            if bytes.get(i).copied() != Some(b':') {
                return None;
            }
            let val_start = skip_ws(bytes, i + 1);
            let val_end = skip_json_value(bytes, val_start)?;
            let key = &raw[key_start..key_end];
            if key != "\"by_pid\"" {
                fields.push((key, &raw[val_start..val_end]));
            }
            i = skip_ws(bytes, val_end);
            match bytes.get(i).copied() {
                Some(b',') => {
                    i = skip_ws(bytes, i + 1);
                    if bytes.get(i).copied() == Some(b'}') {
                        break;
                    }
                }
                Some(b'}') => break,
                _ => return None,
            }
        }
    }
    let mut out = String::from("{\n");
    for (idx, (k, v)) in fields.iter().enumerate() {
        out.push_str("  ");
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        if idx + 1 < fields.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    Some(out)
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_json_string(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn skip_json_value(bytes: &[u8], start: usize) -> Option<usize> {
    match bytes.get(start).copied()? {
        b'"' => skip_json_string(bytes, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = start;
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => i = skip_json_string(bytes, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            let mut i = start;
            while i < bytes.len()
                && !matches!(bytes[i], b',' | b'}' | b']')
                && !bytes[i].is_ascii_whitespace()
            {
                i += 1;
            }
            (i > start).then_some(i)
        }
    }
}

fn format_attach_status_sanitized(status: &AttachStatus) -> String {
    match status {
        AttachStatus::Searching => "Searching".to_string(),
        AttachStatus::Attaching { .. } => "Attaching".to_string(),
        AttachStatus::Ready {
            build_fingerprint,
            has_waypoints,
            way_probe_status,
            ..
        } => format!(
            "Ready(build={build_fingerprint}, has_waypoints={has_waypoints}, way_probe={way_probe_status})"
        ),
        AttachStatus::AccessDenied { reason, .. } => format!("AccessDenied(reason={reason})"),
        AttachStatus::UnsupportedVersion {
            build_fingerprint,
            reason,
            ..
        } => format!(
            "UnsupportedVersion(build={}, reason={reason})",
            build_fingerprint.as_deref().unwrap_or("unknown")
        ),
        AttachStatus::Disconnected { reason } => format!("Disconnected(reason={reason})"),
        AttachStatus::Replay {
            file_name,
            format_version,
            speed_multiplier,
        } => format!(
            "Replay(file={file_name}, fmt={format_version:?}, speed={speed_multiplier:.2})"
        ),
    }
}

/// Builds a concise sanitized system/environment summary string.
pub fn build_env_summary(
    paths: &AppPaths,
    gl_renderer: &str,
    monitors: &[MonitorInfo],
    vm: &UiViewModel,
    audio: &AudioStatus,
) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "{APP_NAME} v{} by {APP_AUTHOR} ({APP_LICENSE})\n",
        env!("CARGO_PKG_VERSION")
    ));
    s.push_str(&format!("AppID: {APP_ID}\n"));
    s.push_str(&format!("Repo: {APP_REPO_URL}\n"));
    s.push_str(&format!("ExeSHA256: {}\n", app_exe_sha256()));
    s.push_str(&format!("Portable mode: {}\n", paths.portable));
    s.push_str(&format!("OS: {} {}\n", std::env::consts::OS, std::env::consts::ARCH));
    s.push_str(&format!("OpenGL: {gl_renderer}\n"));
    s.push_str(&format!(
        "AttachStatus: {}\n",
        format_attach_status_sanitized(&vm.attach_status)
    ));
    s.push_str(&format!(
        "Role={:?} Session={:?} Crew={} Phase={:?} Tier={:?} Pack={:?} Muted={}\n",
        vm.role,
        vm.session,
        vm.crew_count,
        vm.phase,
        vm.guidance_tier,
        vm.active_voice_pack,
        vm.muted
    ));
    s.push_str(&format!(
        "Diagnostics: snaps={} world_epoch={} flight_epoch={} filtered_hazards={} filtered_stations={} voices_emitted={}\n",
        vm.diagnostics.snapshots_processed,
        vm.diagnostics.world_epoch,
        vm.diagnostics.flight_epoch,
        vm.diagnostics.garbage_hazards_filtered,
        vm.diagnostics.garbage_stations_filtered,
        vm.diagnostics.voice_requests_emitted
    ));
    s.push_str(&format!(
        "Audio: device={:?} pack={:?} loading={} pack_error={:?} vol={:.2} muted={} earcon={} mic_enabled={} mic_device={:?} queued={} dropped_ttl={} dropped_overflow={} preempted={} ram_kb={} missing={} missing_tokens={}\n",
        audio.device_state,
        audio.active_pack,
        audio.pack_loading,
        audio.pack_error,
        audio.volume,
        audio.muted,
        audio.earcon_enabled,
        audio.mic_broadcast_enabled,
        audio.mic_device_state,
        audio.queued_count,
        audio.dropped_ttl_total,
        audio.dropped_overflow_total,
        audio.preempted_total,
        audio.cache_ram_bytes / 1024,
        audio.missing_clips_count,
        audio.missing_tokens_count
    ));
    s.push_str("Monitors:\n");
    for (idx, m) in monitors.iter().enumerate() {
        s.push_str(&format!(
            "  #{}: primary={} work=({}, {}, {}x{}) dpi={}\n",
            idx + 1,
            m.is_primary,
            m.work.left,
            m.work.top,
            m.work.width(),
            m.work.height(),
            m.dpi
        ));
    }
    if let AttachStatus::Ready {
        build_fingerprint,
        has_waypoints,
        way_probe_status,
        ..
    } = &vm.attach_status
    {
        s.push_str(&format!(
            "GameReady: build={build_fingerprint} has_waypoints={has_waypoints} way_probe={way_probe_status}\n"
        ));
    }
    sanitize_text(&s)
}

static EXPORT_GEN: AtomicU64 = AtomicU64::new(0);

/// Allocates a shared monotonic generation id for concurrent tray/settings diagnostics exports.
pub fn begin_diagnostics_export() -> u64 {
    EXPORT_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
}

/// Returns `true` when `gen` is still the most recently initiated diagnostics export.
pub fn is_latest_diagnostics_export(gen: u64) -> bool {
    EXPORT_GEN.load(Ordering::Acquire) == gen
}

struct TempFileGuard {
    path: Option<PathBuf>,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = fs::remove_file(p);
        }
    }
}

/// Exports a sanitized diagnostics ZIP to Desktop (falling back to `%LOCALAPPDATA%\APBUFirstOfficer\exports`).
pub fn export_diagnostics_zip(
    paths: &AppPaths,
    gl_renderer: &str,
    monitors: &[MonitorInfo],
    vm: &UiViewModel,
    audio: &AudioStatus,
) -> Result<PathBuf> {
    let export_dir = desktop_dir()
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| paths.local_data_dir.join("exports"));
    fs::create_dir_all(&export_dir)
        .map_err(|err| anyhow::anyhow!("failed to create export directory: {}", sanitize_text(&err.to_string())))?;

    let (file, zip_path, file_name) = create_unique_export_file(&export_dir)?;
    let tmp_path = zip_path.with_extension("zip.tmp");
    drop(file);
    let tmp_file = File::create(&tmp_path).map_err(|err| {
        let _ = fs::remove_file(&zip_path);
        anyhow::anyhow!(
            "failed to create temp diagnostics archive: {}",
            sanitize_text(&err.to_string())
        )
    })?;
    let mut final_guard = TempFileGuard {
        path: Some(zip_path.clone()),
    };
    let mut tmp_guard = TempFileGuard {
        path: Some(tmp_path.clone()),
    };
    let mut zip = zip::ZipWriter::new(tmp_file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // 1. system_info.txt
    let summary = build_env_summary(paths, gl_renderer, monitors, vm, audio);
    zip.start_file("system_info.txt", opts)?;
    zip.write_all(summary.as_bytes())?;

    // 2. config.toml (sanitized)
    if paths.config_file.is_file() {
        if let Ok(cfg_text) = fs::read_to_string(&paths.config_file) {
            zip.start_file("config.toml", opts)?;
            zip.write_all(sanitize_text(&cfg_text).as_bytes())?;
        }
    }

    // 3. scan_cache.json (strip `by_pid` and sanitize paths)
    let scan_cache = paths.scan_cache_file();
    if scan_cache.is_file() {
        if let Ok(cache_text) = fs::read_to_string(&scan_cache) {
            match strip_by_pid_from_json(&cache_text) {
                Some(stripped) => {
                    zip.start_file("scan_cache.json", opts)?;
                    zip.write_all(sanitize_text(&stripped).as_bytes())?;
                }
                None => {
                    tracing::warn!("omitted unparseable scan_cache.json from diagnostics zip");
                }
            }
        }
    }

    // 4. Recent `.log` files strictly filtered (up to 3, max 5 MB tail each, sanitized)
    let mut log_files: Vec<(SystemTime, PathBuf)> = fs::read_dir(&paths.log_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
        })
        .filter_map(|p| {
            let mtime = fs::metadata(&p).ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    log_files.sort_by_key(|entry| std::cmp::Reverse(entry.0));

    for (_, log_path) in log_files.into_iter().take(MAX_LOG_FILES_IN_ZIP) {
        let Some(name) = log_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Ok(content) = read_tail_utf8_lossy(&log_path, MAX_SINGLE_LOG_BYTES) {
            let entry_name = format!("logs/{name}");
            zip.start_file(entry_name, opts)?;
            zip.write_all(sanitize_text(&content).as_bytes())?;
        }
    }

    let finished = zip.finish().context("failed to finalize diagnostics zip")?;
    drop(finished);
    fs::rename(&tmp_path, &zip_path).context("failed to move completed diagnostics zip into place")?;
    tmp_guard.path = None;
    final_guard.path = None;
    tracing::info!(file = %file_name, "exported diagnostics zip");
    Ok(zip_path)
}

fn create_unique_export_file(export_dir: &Path) -> Result<(File, PathBuf, String)> {
    let stamp = timestamp_compact_ms();
    for attempt in 0..32u64 {
        let file_name = if attempt == 0 {
            format!("APBU-First-Officer_Diagnostics_{stamp}.zip")
        } else {
            let seq = EXPORT_SEQ.fetch_add(1, Ordering::Relaxed);
            format!("APBU-First-Officer_Diagnostics_{stamp}_{seq}.zip")
        };
        let path = export_dir.join(&file_name);
        match File::create_new(&path) {
            Ok(file) => return Ok((file, path, file_name)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(anyhow::anyhow!(
                    "failed to create diagnostics archive: {}",
                    sanitize_text(&err.to_string())
                ));
            }
        }
    }
    Err(anyhow::anyhow!(
        "failed to allocate unique diagnostics archive filename"
    ))
}

/// Reveals a file in Windows Explorer (`explorer.exe /select,"<path>"`) preserving quotes
/// so paths containing spaces (e.g. `%USERPROFILE%`) work reliably.
pub fn reveal_in_explorer(path: &Path) {
    let raw = format!("/select,\"{}\"", path.display());
    if let Err(err) = Command::new("explorer.exe").raw_arg(raw).spawn() {
        tracing::warn!(%err, path = %path.display(), "failed to reveal file in explorer");
    }
}

/// Opens a folder in Windows Explorer.
pub fn open_folder(path: &Path) {
    let _ = fs::create_dir_all(path);
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

fn desktop_dir() -> Option<PathBuf> {
    directories::UserDirs::new().and_then(|u| u.desktop_dir().map(Path::to_path_buf))
}

fn read_tail_utf8_lossy(path: &Path, max_bytes: usize) -> Result<String> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len() as usize;
    if len <= max_bytes {
        let mut buf = Vec::with_capacity(len);
        f.read_to_end(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    } else {
        use std::io::{Seek, SeekFrom};
        let skip = (len - max_bytes) as u64;
        f.seek(SeekFrom::Start(skip))?;
        let mut buf = Vec::with_capacity(max_bytes);
        f.read_to_end(&mut buf)?;
        let mut out = format!("[... truncated first {skip} bytes ...]\n");
        out.push_str(&String::from_utf8_lossy(&buf));
        Ok(out)
    }
}

/// Pure-Rust UTC-like compact timestamp `YYYYMMDD_HHMMSS_mmm` without adding `chrono`.
fn timestamp_compact_ms() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let ms = dur.subsec_millis();
    // Howard Hinnant civil-from-days algorithm
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}_{hh:02}{mm:02}{ss:02}_{ms:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_keyed_ids_removes_pids_tids_handles_and_addresses() {
        let cases = [
            (
                "failed to open target process pid=41572 error=Win32 call CreateToolhelp32Snapshot(SNAPMODULE) failed with error code 299",
                "failed to open target process pid=<N> error=Win32 call CreateToolhelp32Snapshot(SNAPMODULE) failed with error code 299",
            ),
            (
                "T5 Win32 shell thread started tid=23852",
                "T5 Win32 shell thread started tid=<N>",
            ),
            (
                "process 41572 exited during attach; elevated process 6376 exited or was reused",
                "process <N> exited during attach; elevated process <N> exited or was reused",
            ),
            (
                "LocalPlayer=0x7ff612345678 chosen_addr=0x7ff600001000 parent_pid=12 module_base=0x7FF600000000",
                "LocalPlayer=0x7ff612345678 chosen_addr=<HEX> parent_pid=<N> module_base=<HEX>",
            ),
            (
                "database=42 pid: 99 (unrelated keys stay intact)",
                "database=42 pid: <N> (unrelated keys stay intact)",
            ),
            ("pid= not-a-number", "pid= not-a-number"),
        ];
        for (input, expected) in cases {
            assert_eq!(scrub_keyed_ids(input), expected, "input: {input}");
        }
    }

    #[test]
    fn sanitize_text_scrubs_ips_unc_drives_and_ids_in_one_pass() {
        let raw = "connect \\\\fileserver\\share\\logs from 192.168.10.25:8080 pid=4321 base=0x7ff6aabbccdd";
        let out = sanitize_text(raw);
        assert!(!out.contains("fileserver"), "UNC leaked: {out}");
        assert!(!out.contains("192.168.10.25"), "IPv4 leaked: {out}");
        assert!(!out.contains("4321"), "pid leaked: {out}");
        assert!(!out.contains("7ff6aabbccdd"), "base leaked: {out}");
        assert!(out.contains("<UNC>"), "{out}");
        assert!(out.contains("<IP>"), "{out}");
        assert!(out.contains("pid=<N>"), "{out}");
        assert!(out.contains("base=<HEX>"), "{out}");

        let drive = scrub_drive_prefixes(r"open E:\SteamLibrary\game\Saved\Logs\x.log failed");
        assert_eq!(drive, r"open <PATH>\SteamLibrary\game\Saved\Logs\x.log failed");
    }

    #[test]
    fn identifier_replacement_respects_word_boundaries() {
        let out = replace_identifier_case_insensitive(
            "alice alicex malice ALICE (alice)",
            "alice",
            "<USERNAME>",
        );
        assert_eq!(out, "<USERNAME> alicex malice <USERNAME> (<USERNAME>)");
    }

    #[test]
    fn sanitize_text_scrubs_bare_hex_addresses_and_unique_export_files_do_not_collide() {
        let bt = "0: 0x00007ff61234abcd at 0x7FF600001000 (short 0x10 stays)";
        let out = sanitize_text(bt);
        assert!(!out.contains("7ff61234abcd"), "{out}");
        assert!(!out.contains("7FF600001000"), "{out}");
        assert!(out.contains("0: <HEX> at <HEX>"), "{out}");
        assert!(out.contains("0x10"), "{out}");

        let token32 = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let sess64 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let urls = format!(
            "url=http://192.168.1.5:48620/?t={token32}&s=deadbeef bare={token32} sess={sess64}"
        );
        let scrubbed = sanitize_text(&urls);
        assert!(!scrubbed.contains(token32), "32-hex leaked: {scrubbed}");
        assert!(!scrubbed.contains(sess64), "64-hex leaked: {scrubbed}");
        assert!(!scrubbed.contains("deadbeef"), "query s leaked: {scrubbed}");
        assert!(scrubbed.contains("?t=<TOKEN>"), "{scrubbed}");
        assert!(scrubbed.contains("&s=<TOKEN>"), "{scrubbed}");

        let tmp = std::env::temp_dir().join(format!("apbu_diag_unique_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let (_, p1, n1) = create_unique_export_file(&tmp).expect("first file");
        let (_, p2, n2) = create_unique_export_file(&tmp).expect("second file");
        assert_ne!(p1, p2);
        assert_ne!(n1, n2);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn strip_by_pid_removes_scan_cache_pid_table_and_keeps_build_entries() {
        let raw = r#"{
  "schema_version": 1,
  "by_build": {"pe:abc": {"fname_pool_blocks_rva": 123, "gobjects_rva": 456}},
  "by_pid": {"1234": {"process_creation_time": 99, "module_base": 7, "build_fingerprint": "pe:abc", "fname_pool_blocks_rva": 123, "gobjects_rva": 456}}
}"#;
        let stripped = strip_by_pid_from_json(raw).expect("valid object");
        assert!(!stripped.contains("by_pid"), "{stripped}");
        assert!(!stripped.contains("process_creation_time"), "{stripped}");
        assert!(stripped.contains("\"by_build\""), "{stripped}");
        assert!(stripped.contains("\"schema_version\": 1"), "{stripped}");
        assert!(stripped.contains("\"gobjects_rva\": 456"), "{stripped}");

        assert!(strip_by_pid_from_json("not json").is_none());
        assert!(strip_by_pid_from_json("{\"by_build\": {} }").is_some());
    }

    #[test]
    fn scrub_users_dir_handles_json_escaped_no_drive_segment() {
        let out = scrub_users_dir_segment(r#"path="Users\\Alice\\AppData\\Roaming""#);
        assert!(!out.contains("Alice"), "{out}");
        assert!(out.contains(r"Users\\<USER>"), "{out}");
    }

    #[test]
    fn sanitize_text_preserves_exe_sha256_and_scrubs_other_hex_tokens() {
        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let other64 = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
        let tok32 = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let input = format!(
            "Repo: https://example.com\nExeSHA256: {sha}\nfooExeSHA256: {other64}\nExeSHA256: {tok32}\nbare={other64} tok={tok32}\n"
        );
        let out = sanitize_text(&input);
        assert!(out.contains(&format!("ExeSHA256: {sha}")), "ExeSHA256 scrubbed: {out}");
        assert!(!out.contains(other64), "other 64-hex leaked: {out}");
        assert!(!out.contains(tok32), "32-hex leaked: {out}");
        assert!(out.contains("fooExeSHA256: <TOKEN>"), "{out}");
        assert!(out.contains("ExeSHA256: <TOKEN>"), "{out}");
        assert!(out.contains("bare=<TOKEN> tok=<TOKEN>"), "{out}");

        // Standalone start-of-string ExeSHA256 is also preserved.
        assert_eq!(
            sanitize_text(&format!("ExeSHA256: {sha}")),
            format!("ExeSHA256: {sha}")
        );

        let paths = AppPaths::resolve();
        let vm = UiViewModel {
            updated_at_ms: 0,
            attach_status: AttachStatus::Searching,
            replay: None,
            role: tj_core::RoleMode::Standby,
            session: tj_core::SessionMode::Solo,
            crew_count: 1,
            phase: tj_core::FlightPhase::Lobby,
            guidance_tier: tj_core::GuidanceTier::Standard,
            active_voice_pack: tj_core::VoicePackId::ProNav,
            muted: false,
            nav: tj_core::NavViewModel::default(),
            telemetry: None,
            checklist: tj_core::ChecklistDots::default(),
            active_alerts: Vec::new(),
            caption_pill: None,
            map: None,
            standby_p0_wakeup: false,
            diagnostics: tj_core::EngineDiagnostics::default(),
        };
        let audio = AudioStatus::default();
        let summary = build_env_summary(&paths, "OpenGL test", &[], &vm, &audio);
        let exe_line = summary
            .lines()
            .find(|l| l.starts_with("ExeSHA256: "))
            .expect("ExeSHA256 line present");
        let expected_sha = app_exe_sha256();
        assert_eq!(exe_line, format!("ExeSHA256: {expected_sha}"));
        assert!(!exe_line.contains("<TOKEN>"), "{exe_line}");
    }
}
