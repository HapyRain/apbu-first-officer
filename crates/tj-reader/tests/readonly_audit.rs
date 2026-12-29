//! Static source audit verifying:
//! 1. Zero prohibited write/inject/debug Win32 APIs or access flags exist in `crates/tj-reader/src/`.
//! 2. All `unsafe` blocks/impls are strictly confined to `crates/tj-reader/src/win32.rs`
//!    (excluding the crate-root `#![deny(unsafe_code)]` and `#[allow(unsafe_code)]` attributes).
//! 3. Non-reflected `TJPassenger` offset `0x924` is never referenced in production code.

use std::fs;
use std::path::Path;

const FORBIDDEN_TOKENS: &[&str] = &[
    "PROCESS_VM_WRITE",
    "PROCESS_VM_OPERATION",
    "PROCESS_ALL_ACCESS",
    "PROCESS_CREATE_THREAD",
    "PROCESS_SUSPEND_RESUME",
    "PROCESS_DUP_HANDLE",
    "PROCESS_SET_INFORMATION",
    "WriteProcessMemory",
    "VirtualAllocEx",
    "VirtualProtectEx",
    "VirtualFreeEx",
    "CreateRemoteThread",
    "NtWriteVirtualMemory",
    "NtAllocateVirtualMemory",
    "SetWindowsHookEx",
    "QueueUserAPC",
    "DebugActiveProcess",
];

fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Preserve string literals so `"//"` or `"/*"` never swallows code after them.
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                out.push(bytes[i] as char);
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 1;
                    out.push(bytes[i] as char);
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn contains_unsafe_keyword(code: &str) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"unsafe" {
            let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let next_ok = i + 6 == bytes.len()
                || !(bytes[i + 6].is_ascii_alphanumeric() || bytes[i + 6] == b'_');
            if prev_ok && next_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

const FORBIDDEN_HEX_CONSTANTS: &[&str] = &["0x0020", "0x1f0fff", "0x1fffff"];

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = fs::read_dir(dir).expect("read source dir");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn contains_hex_constant(code_lower: &str, needle: &str) -> bool {
    let normalized = code_lower.replace('_', "");
    let bytes = normalized.as_bytes();
    let nb = needle.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = normalized[from..].find(needle) {
        let idx = from + rel;
        let end = idx + nb.len();
        let prev_ok = idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_');
        let next_ok = end == bytes.len() || !bytes[end].is_ascii_hexdigit();
        if prev_ok && next_ok {
            return true;
        }
        from = idx + 1;
    }
    false
}

#[test]
fn strictly_read_only_win32_apis_and_confined_unsafe() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");
    let examples_dir = manifest_dir.join("examples");

    let mut files = Vec::new();
    for dir in [&src_dir, &examples_dir] {
        collect_rs_files(dir, &mut files);
    }

    let mut checked = 0usize;
    let mut saw_live_probe = false;

    for path in files {
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap();
        if file_name == "live_probe.rs" {
            saw_live_probe = true;
        }
        let raw = fs::read_to_string(&path).expect("read source file");
        let code = strip_comments(&raw);
        let code_lower = code.to_ascii_lowercase();
        checked += 1;

        for token in FORBIDDEN_TOKENS {
            assert!(
                !raw.contains(token),
                "forbidden write/inject token '{token}' found in {file_name}"
            );
        }

        for hex in FORBIDDEN_HEX_CONSTANTS {
            assert!(
                !contains_hex_constant(&code_lower, hex),
                "forbidden raw access constant '{hex}' found in {file_name}"
            );
        }

        // Ban hardcoded non-reflected TJPassenger offset 0x924 in code.
        assert!(
            !code_lower.contains("0x924"),
            "banned non-reflected offset 0x924 found in {file_name}"
        );

        if file_name == "win32.rs" {
            assert!(
                code.contains("PROCESS_VM_READ.0 | PROCESS_QUERY_INFORMATION.0"),
                "expected READ_ONLY_ACCESS mask in win32.rs"
            );
        } else {
            assert!(
                !code.contains("OpenProcess("),
                "OpenProcess call must remain confined to win32.rs, found in {file_name}"
            );
        }
        if file_name == "lib.rs" {
            // Only the crate-level lint/attribute directives may mention unsafe_code.
            let stripped_attrs = code
                .replace("#![deny(unsafe_code)]", "")
                .replace("#![deny(unsafe_op_in_unsafe_fn)]", "")
                .replace("#[allow(unsafe_code)]", "");
            assert!(
                !contains_unsafe_keyword(&stripped_attrs),
                "unexpected 'unsafe' keyword found in lib.rs"
            );
        } else if file_name != "win32.rs" {
            assert!(
                !contains_unsafe_keyword(&code),
                "'unsafe' keyword is forbidden outside win32.rs, found in {file_name}"
            );
        }
    }

    assert!(saw_live_probe, "expected examples/live_probe.rs to be audited");
    assert!(checked >= 11, "expected >= 11 source files in src/+examples/, found {checked}");
}
