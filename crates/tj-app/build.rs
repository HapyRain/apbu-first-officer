//! Embeds the application icon, VERSIONINFO, and the `asInvoker` + `PerMonitorV2` manifest into
//! `apbu-first-officer.exe` using MSVC's `rc.exe` directly (zero extra crates, never breaks offline builds).
//!
//! If `rc.exe` is not on `PATH` (e.g. building outside a VS developer prompt), debug builds skip
//! embedding with a warning while release builds fail clearly so shipped binaries always carry
//! their icon, VERSIONINFO, and `asInvoker` + `PerMonitorV2` manifest.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/apbu_first_officer.ico");
    println!("cargo:rerun-if-changed=../../packaging/apbu-first-officer.exe.manifest");

    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target != "windows" || env != "msvc" {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let root = manifest_dir.join("..").join("..");
    let icon = root.join("assets").join("icons").join("apbu_first_officer.ico");
    let manifest = root.join("packaging").join("apbu-first-officer.exe.manifest");

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.1.0-dev".into());
    let mut parts: Vec<u32> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect();
    parts.resize(4, 0);
    let (a, b, c, d) = (parts[0], parts[1], parts[2], parts[3]);

    let esc = |p: &PathBuf| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.clone())
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "\\\\")
    };

    let mut rc = String::new();
    if icon.is_file() {
        rc.push_str(&format!("1 ICON \"{}\"\n", esc(&icon)));
    } else {
        println!("cargo:warning=assets/icons/apbu_first_officer.ico missing; skipping icon embed");
    }
    if manifest.is_file() {
        rc.push_str(&format!("1 24 \"{}\"\n", esc(&manifest)));
    } else {
        println!("cargo:warning=packaging/apbu-first-officer.exe.manifest missing; skipping manifest embed");
    }
    rc.push_str(&format!(
        r#"1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "HapyRain"
      VALUE "Comments", "https://github.com/HapyRain/apbu-first-officer"
      VALUE "FileDescription", "APBU First Officer - unofficial flight companion for ALL PASSENGERS BUCKLE UP (by Bonkworks)"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "apbu-first-officer"
      VALUE "LegalCopyright", "Copyright (c) 2026 HapyRain (MIT License)"
      VALUE "OriginalFilename", "apbu-first-officer.exe"
      VALUE "ProductName", "APBU First Officer"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 0x04B0
  END
END
"#
    ));

    let is_release = std::env::var("PROFILE").as_deref() == Ok("release");
    let rc_path = out_dir.join("apbu_first_officer.rc");
    let res_path = out_dir.join("apbu_first_officer.res");
    if let Err(err) = std::fs::write(&rc_path, rc) {
        if is_release {
            eprintln!("error: failed to write rc script {}: {err}", rc_path.display());
            std::process::exit(1);
        }
        println!("cargo:warning=failed to write rc script ({err}); skipping resource embed");
        return;
    }

    let status = Command::new("rc.exe")
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(s) if s.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            if is_release {
                eprintln!(
                    "error: rc.exe failed ({s}) during release build; cannot embed icon/manifest resources"
                );
                std::process::exit(1);
            }
            println!("cargo:warning=rc.exe failed ({s}); skipping resource embed");
        }
        Err(e) => {
            if is_release {
                eprintln!(
                    "error: rc.exe not found ({e}) during release build; run from a VS Developer prompt or install the Windows SDK"
                );
                std::process::exit(1);
            }
            println!("cargo:warning=rc.exe not found ({e}); skipping resource embed");
        }
    }
}
