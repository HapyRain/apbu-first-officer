use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

/// Resolved runtime filesystem locations (portable mode or standard AppData mode).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub portable: bool,
    pub portable_fallback_warning: Option<String>,
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub local_data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub themes_dir: PathBuf,
    pub assets_root: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let (portable, portable_fallback_warning) = detect_portable_mode(&exe_dir);
        let (config_dir, local_data_dir) = if portable {
            let data_dir = exe_dir.join("data");
            (data_dir.clone(), data_dir)
        } else if let Some(proj) = ProjectDirs::from("", "", "APBUFirstOfficer") {
            (
                proj.config_dir().to_path_buf(),
                proj.data_local_dir().to_path_buf(),
            )
        } else {
            let fallback = exe_dir.join("data");
            (fallback.clone(), fallback)
        };

        let config_file = config_dir.join("config.toml");
        let log_dir = local_data_dir.join("logs");
        let cache_dir = local_data_dir.join("cache");
        let themes_dir = local_data_dir.join("themes");
        let assets_root = resolve_assets_root(&exe_dir);

        Self {
            portable,
            portable_fallback_warning,
            config_dir,
            config_file,
            local_data_dir,
            log_dir,
            cache_dir,
            themes_dir,
            assets_root,
        }
    }

    /// Best-effort creation of config, log, cache, and themes directories.
    pub fn ensure_dirs(&self) {
        let _ = fs::create_dir_all(&self.config_dir);
        let _ = fs::create_dir_all(&self.log_dir);
        let _ = fs::create_dir_all(&self.cache_dir);
        let _ = fs::create_dir_all(&self.themes_dir);
    }

    pub fn scan_cache_file(&self) -> PathBuf {
        self.cache_dir.join("scan_cache.json")
    }
}

fn detect_portable_mode(exe_dir: &Path) -> (bool, Option<String>) {
    let local_data = exe_dir.join("data");
    if exe_dir.join("portable.flag").exists() {
        let writable = if local_data.is_dir() {
            is_dir_writable(&local_data)
        } else if local_data.exists() {
            false
        } else {
            is_dir_writable(exe_dir)
        };
        if writable {
            return (true, None);
        }
        return (
            false,
            Some(format!(
                "portable.flag found, but directory is read-only ({}); falling back to AppData",
                exe_dir.display()
            )),
        );
    }
    (local_data.is_dir() && is_dir_writable(&local_data), None)
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".apbu_write_probe_{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_assets_root(exe_dir: &Path) -> PathBuf {
    let beside_exe = exe_dir.join("assets");
    if beside_exe.is_dir() {
        return beside_exe;
    }
    #[cfg(debug_assertions)]
    {
        let dev_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets");
        if dev_assets.is_dir() {
            return dev_assets;
        }
    }
    // Fail-closed in release builds: never sideload assets from an arbitrary working directory.
    beside_exe
}
