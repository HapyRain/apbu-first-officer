use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tj_audio::{AudioCommand, VoiceOutput};
use tj_core::{
    AppCommand, ClipId, GuidanceTier, HudAnchor, NavDisplayMode, UserConfig, VoicePackId,
};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(250);
const AUDITION_CLIPS: [ClipId; 3] = [
    ClipId::AuditionSample,
    ClipId::PostTakeoffGearUp,
    ClipId::GpwsPullUp,
];

/// Notification emitted from `AppConfigStore` to `T4` (UI thread) or `T5` (Shell thread).
#[derive(Debug, Clone)]
pub enum UiNotify {
    ConfigChanged,
    Toast { message: String },
    OpenSettings,
    OpenModeChooser,
    ModeChanged,
    MobileStateChanged,
    ResetHudPosition,
    ToggleDragLock,
    HudVisibilityChanged { visible: bool },
}

/// Callback target invoked when config or shell events need to wake `T5`.
pub trait ShellSyncSink: Send + Sync {
    fn sync_config(&self, cfg: &UserConfig);
    fn apply_hotkeys(&self, cfg: &UserConfig);
}

/// Callback target invoked when `AppConfigStore` needs to wake `T4`.
pub trait UiWakeSink: Send + Sync {
    fn notify(&self, event: UiNotify);
}

struct ConfigState {
    cfg: UserConfig,
    revision: u64,
}

struct PendingSave {
    cfg: UserConfig,
    immediate: bool,
    deadline: Instant,
}

struct SaveState {
    pending: Option<PendingSave>,
    writing: bool,
    stop: bool,
}

/// Latest-slot hand-off for `ApplyConfig` when the bounded engine command channel is full:
/// `(revision, config)`. T2 drains it at the top of every loop iteration, so the final config
/// can never be lost.
pub type LatestEngineConfig = Arc<Mutex<Option<(u64, UserConfig)>>>;

/// Applies `new_cfg` to the engine's running config only when `revision` is newer than the last
/// applied one. This closes the reorder window where a queued older `ApplyConfig` (rev N) could
/// arrive from the bounded channel *after* a newer snapshot (rev N+1) was taken from the
/// latest-slot, which would otherwise roll the engine back to stale settings.
pub fn apply_engine_config(
    applied_rev: &mut u64,
    revision: u64,
    new_cfg: UserConfig,
    cfg: &mut UserConfig,
) -> bool {
    if revision <= *applied_rev {
        return false;
    }
    *applied_rev = revision;
    *cfg = new_cfg;
    true
}

struct StoreInner {
    config: Mutex<ConfigState>,
    fanout_lock: Mutex<()>,
    engine_tx: crossbeam_channel::Sender<AppCommand>,
    latest_engine_cfg: LatestEngineConfig,
    audio: Arc<dyn VoiceOutput>,
    save_slot: Arc<(Mutex<SaveState>, Condvar)>,
    saver_handle: Mutex<Option<JoinHandle<()>>>,
    shell_sink: Mutex<Option<Arc<dyn ShellSyncSink>>>,
    ui_sink: Mutex<Option<Arc<dyn UiWakeSink>>>,
    hud_locked: AtomicBool,
    mic_broadcast_enabled: AtomicBool,
    nav_display_mode: Mutex<NavDisplayMode>,
    audition_cursor: Mutex<[usize; 3]>,
    persist_enabled: bool,
}

/// Single-writer configuration coordinator shared between `T4` (UI) and `T5` (Shell).
///
/// Guarantees zero split-brain between `config.toml`, `T2` engine, `T3` audio, `T4` HUD/Settings,
/// and `T5` tray/hotkeys.
#[derive(Clone)]
pub struct AppConfigStore {
    inner: Arc<StoreInner>,
}

impl AppConfigStore {
    pub fn new(
        config_path: PathBuf,
        initial: UserConfig,
        engine_tx: crossbeam_channel::Sender<AppCommand>,
        audio: Arc<dyn VoiceOutput>,
        persist_enabled: bool,
    ) -> Self {
        let save_slot = Arc::new((
            Mutex::new(SaveState {
                pending: None,
                writing: false,
                stop: false,
            }),
            Condvar::new(),
        ));
        let saver_path = config_path.clone();
        let saver_slot = Arc::clone(&save_slot);
        let saver_handle = thread::Builder::new()
            .name("tj-config-saver".to_string())
            .spawn(move || run_saver_loop(saver_path, saver_slot, persist_enabled))
            .expect("failed to spawn config saver thread");

        Self {
            inner: Arc::new(StoreInner {
                config: Mutex::new(ConfigState {
                    cfg: initial.sanitized(),
                    revision: 0,
                }),
                fanout_lock: Mutex::new(()),
                engine_tx,
                latest_engine_cfg: Arc::new(Mutex::new(None)),
                audio,
                save_slot,
                saver_handle: Mutex::new(Some(saver_handle)),
                shell_sink: Mutex::new(None),
                ui_sink: Mutex::new(None),
                hud_locked: AtomicBool::new(true), // ALWAYS boot click-through locked.
                mic_broadcast_enabled: AtomicBool::new(false), // ALWAYS boot OFF to prevent open-mic leaks.
                nav_display_mode: Mutex::new(NavDisplayMode::Choosing),
                audition_cursor: Mutex::new([0; 3]),
                persist_enabled,
            }),
        }
    }

    pub fn attach_shell_sink(&self, sink: Arc<dyn ShellSyncSink>) {
        *self
            .inner
            .shell_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(sink);
    }

    pub fn attach_ui_sink(&self, sink: Arc<dyn UiWakeSink>) {
        *self
            .inner
            .ui_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(sink);
    }

    pub fn snapshot(&self) -> UserConfig {
        self.inner
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cfg
            .clone()
    }

    /// Atomically returns the config snapshot and the revision it belongs to under a single lock.
    ///
    /// Callers that seed a revision-guarded cache (e.g. the UI's `cfg_cache`/`cfg_rev`) must use
    /// this instead of `snapshot()` followed by `revision()`: a mutation landing between the two
    /// calls would pair config rev N with revision N+1 and pin the cache to stale config until
    /// the next mutation.
    pub fn snapshot_with_revision(&self) -> (UserConfig, u64) {
        let guard = self.inner.config.lock().unwrap_or_else(|e| e.into_inner());
        (guard.cfg.clone(), guard.revision)
    }

    /// Monotonic config revision (bumped on every [`Self::mutate_config`]).
    pub fn revision(&self) -> u64 {
        self.inner
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }

    /// Shared latest-slot for deferred `ApplyConfig` delivery to the T2 engine thread.
    pub fn engine_config_slot(&self) -> LatestEngineConfig {
        Arc::clone(&self.inner.latest_engine_cfg)
    }

    pub fn is_hud_locked(&self) -> bool {
        self.inner.hud_locked.load(Ordering::Relaxed)
    }

    /// Runtime-only navigation display mode (not persisted in `config.toml`; defaults to
    /// [`NavDisplayMode::Choosing`] each launch).
    pub fn nav_display_mode(&self) -> NavDisplayMode {
        *self
            .inner
            .nav_display_mode
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Switches the runtime navigation display mode and wakes `T4`/`T5` consumers.
    ///
    /// Deliberately does not touch `config.toml`: `UserConfig` has no persisted mode field and
    /// `--replay` must stay side-effect free.
    pub fn set_nav_display_mode(&self, mode: NavDisplayMode) {
        let changed = {
            let mut guard = self
                .inner
                .nav_display_mode
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *guard == mode {
                false
            } else {
                *guard = mode;
                true
            }
        };
        if changed {
            self.notify_ui(UiNotify::ModeChanged);
        }
    }

    /// Explicit user choice of the desktop HUD mode: guarantees the full HUD is visible again
    /// (persisting `hud.visible = true` through the normal single-writer path) and switches the
    /// runtime mode to [`NavDisplayMode::Hud`].
    pub fn enter_hud_mode(&self) {
        if !self.snapshot().hud.visible {
            self.mutate_config(false, false, |c| c.hud.visible = true);
        }
        self.set_nav_display_mode(NavDisplayMode::Hud);
    }

    pub fn is_mic_broadcast_enabled(&self) -> bool {
        self.inner.mic_broadcast_enabled.load(Ordering::Relaxed)
    }

    pub fn set_mic_broadcast_enabled(&self, enabled: bool) {
        let _fanout_guard = self
            .inner
            .fanout_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cfg = self.snapshot();
        let is_en = cfg.general.language.is_en();
        if enabled && self.inner.audio.is_null() {
            self.inner.mic_broadcast_enabled.store(false, Ordering::Relaxed);
            self.notify_ui(UiNotify::Toast {
                message: if is_en {
                    "Audio disabled (--no-audio); mic broadcast unavailable"
                } else {
                    "当前处于 --no-audio 无音频模式，无法开启公麦播报"
                }
                .to_string(),
            });
            self.notify_ui(UiNotify::ConfigChanged);
            self.sync_shell(&cfg);
            return;
        }
        if enabled && cfg.audio.mic_broadcast_device.is_none() {
            self.inner.mic_broadcast_enabled.store(false, Ordering::Relaxed);
            self.notify_ui(UiNotify::Toast {
                message: if is_en {
                    "Select a virtual mic device in Settings → Voice first"
                } else {
                    "请先在「设置 → 语音与播报」选择虚拟麦克风设备"
                }
                .to_string(),
            });
            self.notify_ui(UiNotify::ConfigChanged);
            self.sync_shell(&cfg);
            return;
        }
        self.inner
            .mic_broadcast_enabled
            .store(enabled, Ordering::Relaxed);
        self.inner
            .audio
            .send_command(AudioCommand::SetMicBroadcastEnabled(enabled));
        self.notify_ui(UiNotify::Toast {
            message: match (enabled, is_en) {
                (true, true) => "Mic Broadcast ON",
                (true, false) => "公麦播报已开启",
                (false, true) => "Mic Broadcast OFF",
                (false, false) => "公麦播报已关闭",
            }
            .to_string(),
        });
        self.notify_ui(UiNotify::ConfigChanged);
        self.sync_shell(&cfg);
    }

    pub fn toggle_mic_broadcast(&self) -> bool {
        let next = !self.is_mic_broadcast_enabled();
        self.set_mic_broadcast_enabled(next);
        self.is_mic_broadcast_enabled()
    }

    /// Forces T3 to rebuild the virtual-mic stream (even if the device friendly name is unchanged).
    pub fn retry_mic_broadcast_if_enabled(&self) {
        if !self.is_mic_broadcast_enabled() {
            return;
        }
        self.inner.audio.send_command(AudioCommand::ForceReconnectMic);
    }

    pub fn set_hud_locked(&self, locked: bool) {
        self.inner.hud_locked.store(locked, Ordering::Relaxed);
        self.notify_ui(UiNotify::ToggleDragLock);
        let cfg = self.snapshot();
        self.sync_shell(&cfg);
    }

    pub fn toggle_hud_locked(&self) -> bool {
        let new_locked = !self.is_hud_locked();
        self.inner.hud_locked.store(new_locked, Ordering::Relaxed);
        self.notify_ui(UiNotify::ToggleDragLock);
        let cfg = self.snapshot();
        let is_en = cfg.general.language.is_en();
        self.notify_ui(UiNotify::Toast {
            message: match (new_locked, is_en) {
                (true, true) => "HUD locked (click-through)",
                (true, false) => "已锁定点击穿透",
                (false, true) => "HUD unlocked — drag to reposition",
                (false, false) => "位置已解锁，可拖动悬浮条",
            }
            .to_string(),
        });
        self.sync_shell(&cfg);
        new_locked
    }

    /// Central single-writer mutation entrypoint.
    ///
    /// Serializes mutation + fan-out with a monotonic `u64` revision so concurrent callers on `T4`
    /// and `T5` can never deliver stale snapshots out of order, and writes to a latest-slot saver
    /// so rapid slider drags can never lose the final config update.
    pub fn mutate_config<F>(&self, debounce: bool, hotkeys_changed: bool, f: F) -> UserConfig
    where
        F: FnOnce(&mut UserConfig),
    {
        let _fanout_guard = self
            .inner
            .fanout_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let (prev, next, rev) = {
            let mut guard = self
                .inner
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prev = guard.cfg.clone();
            f(&mut guard.cfg);
            let sanitized = guard.cfg.clone().sanitized();
            guard.cfg = sanitized.clone();
            guard.revision = guard.revision.wrapping_add(1);
            (prev, sanitized, guard.revision)
        };
        tracing::trace!(revision = rev, debounce, hotkeys_changed, "config mutated");

        // Fan out to T2 (Engine). If the bounded command queue is momentarily full, park the
        // latest config in the shared slot so T2 picks it up on its next loop iteration instead
        // of silently running with stale settings.
        if let Err(err) = self.inner.engine_tx.try_send(AppCommand::ApplyConfig {
            config: next.clone(),
            revision: rev,
        }) {
            match err {
                crossbeam_channel::TrySendError::Full(AppCommand::ApplyConfig {
                    config,
                    revision,
                }) => {
                    tracing::debug!(
                        revision,
                        "engine command queue full; deferring ApplyConfig to latest-slot"
                    );
                    *self
                        .inner
                        .latest_engine_cfg
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some((revision, config));
                }
                crossbeam_channel::TrySendError::Disconnected(_) => {
                    tracing::debug!(revision = rev, "engine command channel closed; ApplyConfig not delivered");
                }
                crossbeam_channel::TrySendError::Full(_) => {
                    tracing::warn!(revision = rev, "unexpected command type in engine fan-out");
                }
            }
        }

        // Fan out targeted AudioCommands to T3
        if (next.audio.volume - prev.audio.volume).abs() > f32::EPSILON {
            self.inner
                .audio
                .send_command(AudioCommand::SetVolume(next.audio.volume));
        }
        if next.audio.muted != prev.audio.muted {
            self.inner
                .audio
                .send_command(AudioCommand::SetMuted(next.audio.muted));
        }
        if next.audio.voice_pack != prev.audio.voice_pack {
            self.inner
                .audio
                .send_command(AudioCommand::SwitchPack(next.audio.voice_pack));
        }
        if next.audio.earcon_enabled != prev.audio.earcon_enabled {
            self.inner
                .audio
                .send_command(AudioCommand::SetEarconEnabled(next.audio.earcon_enabled));
        }
        if next.audio.mic_broadcast_device != prev.audio.mic_broadcast_device {
            if next.audio.mic_broadcast_device.is_none()
                && self.inner.mic_broadcast_enabled.swap(false, Ordering::Relaxed)
            {
                self.inner
                    .audio
                    .send_command(AudioCommand::SetMicBroadcastEnabled(false));
            }
            self.inner
                .audio
                .send_command(AudioCommand::SetMicBroadcastDevice(
                    next.audio.mic_broadcast_device.clone(),
                ));
        }
        if (next.audio.mic_broadcast_volume - prev.audio.mic_broadcast_volume).abs() > f32::EPSILON {
            self.inner
                .audio
                .send_command(AudioCommand::SetMicBroadcastVolume(
                    next.audio.mic_broadcast_volume,
                ));
        }

        // Fan out to T5 (Shell)
        self.sync_shell(&next);
        if hotkeys_changed {
            if let Some(shell) = self
                .inner
                .shell_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                shell.apply_hotkeys(&next);
            }
        }

        // Fan out to T4 (UI)
        if next.hud.visible != prev.hud.visible {
            self.notify_ui(UiNotify::HudVisibilityChanged {
                visible: next.hud.visible,
            });
        }
        self.notify_ui(UiNotify::ConfigChanged);

        // Overwrite the latest-slot save state (never drops the final update).
        if self.inner.persist_enabled {
            let (lock, cvar) = &*self.inner.save_slot;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            let keep_immediate = !debounce || st.pending.as_ref().is_some_and(|p| p.immediate);
            let now = Instant::now();
            st.pending = Some(PendingSave {
                cfg: next.clone(),
                immediate: keep_immediate,
                deadline: if keep_immediate {
                    now
                } else {
                    now + SAVE_DEBOUNCE
                },
            });
            cvar.notify_one();
        }

        next
    }

    pub fn toggle_mute(&self) {
        let next = self.mutate_config(false, false, |c| {
            c.audio.muted = !c.audio.muted;
        });
        let msg = match (next.audio.muted, next.general.language.is_en()) {
            (true, true) => "Voice muted",
            (true, false) => "已静音播报",
            (false, true) => "Voice unmuted",
            (false, false) => "已取消静音",
        };
        self.notify_ui(UiNotify::Toast {
            message: msg.to_string(),
        });
    }

    pub fn toggle_hud_visible(&self) {
        if self.nav_display_mode() == NavDisplayMode::Mobile {
            let next = self.mutate_config(false, false, |c| {
                c.mobile.lite_hud_enabled = !c.mobile.lite_hud_enabled;
            });
            if next.mobile.lite_hud_enabled {
                self.notify_ui(UiNotify::Toast {
                    message: if next.general.language.is_en() {
                        "Lite island HUD shown"
                    } else {
                        "灵动岛简易 HUD 已显示"
                    }
                    .to_string(),
                });
            }
            return;
        }
        let next = self.mutate_config(false, false, |c| {
            c.hud.visible = !c.hud.visible;
        });
        if next.hud.visible {
            self.notify_ui(UiNotify::Toast {
                message: if next.general.language.is_en() {
                    "HUD shown"
                } else {
                    "悬浮条已显示"
                }
                .to_string(),
            });
        }
    }

    pub fn cycle_voice_pack(&self) {
        // Avoid bumping revision / writing config.toml when English mode locks the voice pack.
        if self.snapshot().general.language.is_en() {
            self.notify_ui(UiNotify::Toast {
                message: "English uses Pro Nav (EN) voice only".to_string(),
            });
            return;
        }
        let mut skipped_en = false;
        let next = self.mutate_config(false, false, |c| {
            if c.general.language.is_en() {
                skipped_en = true;
            } else {
                c.audio.voice_pack = c.audio.voice_pack.cycle();
            }
        });
        if skipped_en {
            self.notify_ui(UiNotify::Toast {
                message: "English uses Pro Nav (EN) voice only".to_string(),
            });
            return;
        }
        let label = crate::ui::i18n::pack_label(next.audio.voice_pack, next.general.language);
        self.notify_ui(UiNotify::Toast {
            message: if next.general.language.is_en() {
                format!("Voice pack: {label}")
            } else {
                format!("已切换：{label}")
            },
        });
        // Speak a short confirmation clip from the new pack if not muted.
        if !next.audio.muted {
            self.inner.audio.send_command(AudioCommand::AuditionClip {
                pack: next.audio.voice_pack,
                clip: ClipId::AuditionSample,
            });
        }
    }

    pub fn cycle_guidance_tier(&self) {
        let next = self.mutate_config(false, false, |c| {
            c.audio.tier = c.audio.tier.cycle();
        });
        let is_en = next.general.language.is_en();
        let label = match (next.audio.tier, is_en) {
            (GuidanceTier::Minimal, false) => "极简档",
            (GuidanceTier::Standard, false) => "标准档",
            (GuidanceTier::Detailed, false) => "详细档",
            (GuidanceTier::Minimal, true) => "Minimal",
            (GuidanceTier::Standard, true) => "Standard",
            (GuidanceTier::Detailed, true) => "Detailed",
        };
        self.notify_ui(UiNotify::Toast {
            message: if is_en {
                format!("Tier: {label}")
            } else {
                format!("播报档位：{label}")
            },
        });
    }

    /// Plays the next clip in `[AuditionSample, PostTakeoffGearUp, GpwsPullUp]` for the given pack.
    pub fn audition_next_clip(&self, pack: VoicePackId) {
        let idx = match pack {
            VoicePackId::ProNav => 0,
            VoicePackId::MemeCopilot => 1,
            VoicePackId::ProNavEn => 2,
        };
        let clip = {
            let mut cursors = self
                .inner
                .audition_cursor
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let c = AUDITION_CLIPS[cursors[idx] % AUDITION_CLIPS.len()];
            cursors[idx] = (cursors[idx] + 1) % AUDITION_CLIPS.len();
            c
        };
        self.inner
            .audio
            .send_command(AudioCommand::AuditionClip { pack, clip });
    }

    pub fn set_custom_hud_pos(&self, x: i32, y: i32) {
        self.mutate_config(false, false, |c| {
            c.hud.anchor = HudAnchor::Custom;
            c.hud.pos_x = x;
            c.hud.pos_y = y;
        });
    }

    /// Resets anchor to `TopCenter` without forcing visibility or emitting a toast.
    pub fn reset_hud_anchor_silent(&self) {
        self.mutate_config(false, false, |c| {
            c.hud.anchor = HudAnchor::TopCenter;
            c.hud.pos_x = 0;
            c.hud.pos_y = 0;
        });
    }

    pub fn reset_hud_pos(&self) {
        self.inner.hud_locked.store(true, Ordering::Relaxed);
        let next = self.mutate_config(false, false, |c| {
            c.hud.anchor = HudAnchor::TopCenter;
            c.hud.pos_x = 0;
            c.hud.pos_y = 0;
            c.hud.visible = true;
        });
        self.notify_ui(UiNotify::ResetHudPosition);
        self.notify_ui(UiNotify::Toast {
            message: if next.general.language.is_en() {
                "HUD reset to top-center"
            } else {
                "已重置悬浮条位置"
            }
            .to_string(),
        });
    }

    pub fn notify_ui(&self, event: UiNotify) {
        if let Some(ui) = self
            .inner
            .ui_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            ui.notify(event);
        }
    }

    fn sync_shell(&self, cfg: &UserConfig) {
        if let Some(shell) = self
            .inner
            .shell_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            shell.sync_config(cfg);
        }
    }

    /// Forces any debounced pending write to disk immediately before process exit.
    pub fn flush_now(&self) {
        if !self.inner.persist_enabled {
            return;
        }
        let (lock, cvar) = &*self.inner.save_slot;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = st.pending.as_mut() {
            p.immediate = true;
            p.deadline = Instant::now();
            cvar.notify_all();
        }
        let (next_st, _) = cvar
            .wait_timeout_while(st, Duration::from_secs(2), |s| {
                (s.pending.is_some() || s.writing) && !s.stop
            })
            .unwrap_or_else(|e| e.into_inner());
        drop(next_st);
    }

    /// Stops the background saver thread cleanly after flushing.
    pub fn shutdown(&self) {
        self.flush_now();
        {
            let (lock, cvar) = &*self.inner.save_slot;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self
            .inner
            .saver_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

/// Loads `config.toml` with corrupt-file backup enabled.
#[cfg(test)]
pub fn load_config(path: &Path) -> UserConfig {
    load_config_with_backup(path, true)
}

/// Loads `config.toml`, migrating schema versions and (when `allow_backup` is true) backing up
/// corrupt files before resetting to defaults. Replay mode passes `allow_backup = false`.
pub fn load_config_with_backup(path: &Path, allow_backup: bool) -> UserConfig {
    if !path.is_file() {
        return UserConfig::default();
    }
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            tracing::error!(path = %path.display(), %err, "failed to read config.toml; using defaults");
            return UserConfig::default();
        }
    };

    let mut value: toml::Value = match toml::from_str(&raw) {
        Ok(v) => v,
        Err(err) => {
            tracing::error!(path = %path.display(), %err, allow_backup, "corrupt config.toml; resetting in memory");
            if allow_backup {
                backup_corrupt_file(path);
            }
            return UserConfig::default();
        }
    };

    migrate_toml_value(&mut value);

    match value.try_into::<UserConfig>() {
        Ok(cfg) => cfg.sanitized(),
        Err(err) => {
            tracing::error!(path = %path.display(), %err, allow_backup, "schema mismatch in config.toml; resetting in memory");
            if allow_backup {
                backup_corrupt_file(path);
            }
            UserConfig::default()
        }
    }
}

fn migrate_toml_value(value: &mut toml::Value) {
    if let Some(table) = value.as_table_mut() {
        let ver = table
            .get("schema_version")
            .and_then(|v| v.as_integer())
            .unwrap_or(0);
        if ver < UserConfig::CURRENT_SCHEMA_VERSION as i64 {
            table.insert(
                "schema_version".to_string(),
                toml::Value::Integer(UserConfig::CURRENT_SCHEMA_VERSION as i64),
            );
        }
    }
}

fn backup_corrupt_file(path: &Path) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut backup = path.with_extension(format!("toml.corrupt.{ts}"));
    for seq in 1..=1000u32 {
        if !backup.exists() {
            break;
        }
        backup = path.with_extension(format!("toml.corrupt.{ts}.{seq}"));
    }
    if let Err(err) = fs::rename(path, &backup) {
        tracing::warn!(%err, backup = %backup.display(), "failed to rename corrupt config file");
    }
}

fn write_config_atomic(path: &Path, cfg: &UserConfig) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = match toml::to_string_pretty(cfg) {
        Ok(s) => s,
        Err(err) => {
            tracing::error!(%err, "failed to serialize UserConfig");
            return;
        }
    };
    let tmp = path.with_extension("toml.tmp");
    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        tracing::error!(path = %tmp.display(), %err, "failed to write temp config");
        let _ = fs::remove_file(&tmp);
        return;
    }

    for attempt in 0..3 {
        match fs::rename(&tmp, path) {
            Ok(()) => {
                tracing::debug!(path = %path.display(), "config.toml saved atomically");
                return;
            }
            Err(err) if attempt < 2 => {
                tracing::debug!(%err, attempt, "config rename blocked; retrying after 50ms");
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                tracing::error!(path = %path.display(), %err, "failed to finalize atomic config rename");
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

fn run_saver_loop(path: PathBuf, slot: Arc<(Mutex<SaveState>, Condvar)>, persist_enabled: bool) {
    let (lock, cvar) = &*slot;
    loop {
        let cfg_to_write = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(pending) = st.pending.take() {
                    let now = Instant::now();
                    if pending.immediate || st.stop || now >= pending.deadline {
                        st.writing = true;
                        break Some(pending.cfg);
                    }
                    let wait = pending.deadline.saturating_duration_since(now);
                    st.pending = Some(pending);
                    let (next_st, _) = cvar
                        .wait_timeout(st, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    st = next_st;
                } else if st.stop {
                    break None;
                } else {
                    st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            }
        };

        let Some(cfg) = cfg_to_write else {
            break;
        };
        if persist_enabled {
            write_config_atomic(&path, &cfg);
        }
        {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.writing = false;
            cvar.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tj_config_store_{tag}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_config_corrupt_file_is_backed_up_and_reset_to_defaults() {
        let dir = temp_dir("corrupt");
        let path = dir.join("config.toml");
        fs::write(&path, "this is = not [valid toml").unwrap();

        let cfg = load_config(&path);
        assert_eq!(cfg, UserConfig::default());
        assert!(!path.exists(), "corrupt config should be renamed away");
        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("config.toml.corrupt."))
            .collect();
        assert_eq!(backups.len(), 1, "expected one .corrupt backup, got {backups:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_config_migrates_schema_and_sanitizes_out_of_range_values() {
        let dir = temp_dir("migrate");
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[audio]\nvolume = 9.0\n[hud]\nopacity = 0.01\nscale = 99.0\nstandby_p0_hold_secs = 250\n",
        )
        .unwrap();

        let cfg = load_config(&path);
        assert_eq!(cfg.schema_version, UserConfig::CURRENT_SCHEMA_VERSION);
        assert_eq!(cfg.audio.volume, 1.0);
        assert_eq!(cfg.hud.opacity, 0.35);
        assert_eq!(cfg.hud.scale, 1.40);
        assert_eq!(cfg.hud.standby_p0_hold_secs, 60);
        // Missing sections fall back to defaults.
        assert_eq!(cfg.hotkeys, tj_core::HotkeyConfig::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_config_atomic_round_trips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("nested").join("config.toml");
        let mut cfg = UserConfig {
            onboarding_completed: true,
            ..UserConfig::default()
        };
        cfg.audio.volume = 0.42;
        cfg.hotkeys.toggle_mute = "Ctrl+Alt+Shift+M".into();

        write_config_atomic(&path, &cfg);
        assert!(path.is_file());
        assert!(!path.with_extension("toml.tmp").exists());
        assert_eq!(load_config(&path), cfg);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_persists_latest_debounced_update_on_shutdown() {
        let dir = temp_dir("saver");
        let path = dir.join("config.toml");
        let (engine_tx, _engine_rx) = crossbeam_channel::bounded::<AppCommand>(16);
        let store = AppConfigStore::new(
            path.clone(),
            UserConfig::default(),
            engine_tx,
            Arc::new(tj_audio::NullVoiceOutput),
            true,
        );

        // Rapid debounced slider updates: the latest write must win when the store shuts down.
        for v in [0.10_f32, 0.25, 0.40, 0.55] {
            store.mutate_config(true, false, |c| c.audio.volume = v);
        }
        store.mutate_config(false, false, |c| {
            c.audio.muted = true;
            c.audio.voice_pack = VoicePackId::MemeCopilot;
        });
        store.shutdown();

        let saved = load_config(&path);
        assert!((saved.audio.volume - 0.55).abs() < 1e-6, "{}", saved.audio.volume);
        assert!(saved.audio.muted);
        assert_eq!(saved.audio.voice_pack, VoicePackId::MemeCopilot);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_mode_store_never_writes_config() {
        let dir = temp_dir("no_persist");
        let path = dir.join("config.toml");
        let (engine_tx, _engine_rx) = crossbeam_channel::bounded::<AppCommand>(16);
        let store = AppConfigStore::new(
            path.clone(),
            UserConfig::default(),
            engine_tx,
            Arc::new(tj_audio::NullVoiceOutput),
            false,
        );
        store.mutate_config(false, false, |c| c.audio.volume = 0.3);
        store.shutdown();
        assert!(!path.exists(), "persist_enabled=false must not write config.toml");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_engine_channel_defers_apply_config_to_latest_slot() {
        let dir = temp_dir("engine_slot");
        let path = dir.join("config.toml");
        // Capacity 1, pre-filled: the next try_send(ApplyConfig) hits Full.
        let (engine_tx, engine_rx) = crossbeam_channel::bounded::<AppCommand>(1);
        engine_tx
            .try_send(AppCommand::ApplyConfig {
                config: UserConfig::default(),
                revision: 0,
            })
            .unwrap();
        let store = AppConfigStore::new(
            path,
            UserConfig::default(),
            engine_tx,
            Arc::new(tj_audio::NullVoiceOutput),
            false,
        );
        let slot = store.engine_config_slot();

        let rev_before = store.revision();
        store.mutate_config(false, false, |c| c.audio.volume = 0.33);
        assert_eq!(store.revision(), rev_before + 1);
        assert!(
            engine_rx.try_recv().is_ok(),
            "the pre-filled command still drains from the channel"
        );
        let (deferred_rev, deferred) = slot
            .lock()
            .unwrap()
            .take()
            .expect("full channel must stash the latest ApplyConfig");
        assert_eq!(deferred_rev, rev_before + 1);
        assert!((deferred.audio.volume - 0.33).abs() < 1e-6);

        // Once the channel has room again, mutate_config delivers directly (slot stays empty).
        store.mutate_config(false, false, |c| c.audio.volume = 0.44);
        assert!(slot.lock().unwrap().is_none());
        match engine_rx.try_recv() {
            Ok(AppCommand::ApplyConfig { config, revision }) => {
                assert_eq!(revision, rev_before + 2);
                assert!((config.audio.volume - 0.44).abs() < 1e-6);
            }
            other => panic!("expected direct ApplyConfig, got {other:?}"),
        }
        store.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_apply_config_revision_never_rolls_back_engine() {
        let mut running = UserConfig::default();
        let mut applied_rev = 0u64;

        let mut rev9 = UserConfig::default();
        rev9.audio.volume = 0.19;
        let mut rev10 = UserConfig::default();
        rev10.audio.volume = 0.77;

        // The deferred newest snapshot (rev 10) lands first...
        assert!(apply_engine_config(&mut applied_rev, 10, rev10.clone(), &mut running));
        assert_eq!(applied_rev, 10);
        assert!((running.audio.volume - 0.77).abs() < 1e-6);

        // ...then the queued stale rev 9 drains from the channel: it must be ignored.
        assert!(!apply_engine_config(&mut applied_rev, 9, rev9, &mut running));
        assert_eq!(applied_rev, 10);
        assert!((running.audio.volume - 0.77).abs() < 1e-6);

        // Duplicate delivery of the same revision is also a no-op.
        assert!(!apply_engine_config(&mut applied_rev, 10, UserConfig::default(), &mut running));
        assert!((running.audio.volume - 0.77).abs() < 1e-6);

        // A genuinely newer revision applies.
        let mut rev11 = UserConfig::default();
        rev11.audio.volume = 0.5;
        assert!(apply_engine_config(&mut applied_rev, 11, rev11, &mut running));
        assert!((running.audio.volume - 0.5).abs() < 1e-6);
    }

    #[test]
    fn snapshot_with_revision_is_atomic_under_concurrent_mutations() {
        let dir = temp_dir("snapshot_atomic");
        let path = dir.join("config.toml");
        let (engine_tx, _engine_rx) = crossbeam_channel::bounded::<AppCommand>(256);
        let mut initial = UserConfig::default();
        initial.audio.volume = 0.0; // matches revision 0
        let store = AppConfigStore::new(
            path,
            initial,
            engine_tx,
            Arc::new(tj_audio::NullVoiceOutput),
            false,
        );

        // Writer encodes the revision into the config: rev N always has volume == N / 1000.
        let writer = {
            let store = store.clone();
            std::thread::spawn(move || {
                for i in 1..=400u32 {
                    store.mutate_config(true, false, |c| c.audio.volume = i as f32 / 1000.0);
                }
            })
        };

        // Every atomically-read (config, revision) pair must agree. The old split
        // snapshot()+revision() calls could pair rev N's config with revision N+1.
        let mut checks = 0usize;
        loop {
            let (cfg, rev) = store.snapshot_with_revision();
            let encoded = (cfg.audio.volume * 1000.0).round() as u64;
            assert_eq!(
                encoded, rev,
                "config (encoded rev {encoded}) paired with revision {rev}"
            );
            checks += 1;
            if checks >= 200 && writer.is_finished() {
                break;
            }
            std::thread::yield_now();
        }
        writer.join().expect("writer thread");

        let (cfg, rev) = store.snapshot_with_revision();
        assert_eq!(rev, 400);
        assert!((cfg.audio.volume - 0.4).abs() < 1e-6);
        store.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nav_display_mode_is_runtime_only_and_defaults_to_choosing() {
        let dir = temp_dir("nav_mode");
        let path = dir.join("config.toml");
        let (engine_tx, _engine_rx) = crossbeam_channel::bounded::<AppCommand>(8);
        let store = AppConfigStore::new(
            path.clone(),
            UserConfig::default(),
            engine_tx,
            Arc::new(tj_audio::NullVoiceOutput),
            true,
        );
        assert_eq!(store.nav_display_mode(), NavDisplayMode::Choosing);
        store.set_nav_display_mode(NavDisplayMode::Mobile);
        assert_eq!(store.nav_display_mode(), NavDisplayMode::Mobile);
        store.set_nav_display_mode(NavDisplayMode::Hud);
        assert_eq!(store.nav_display_mode(), NavDisplayMode::Hud);
        // Runtime mode switches must not persist anything to config.toml.
        store.shutdown();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mic_broadcast_boots_off_and_requires_configured_device() {
        let dir = temp_dir("mic_broadcast");
        let path = dir.join("config.toml");
        let (engine_tx, _engine_rx) = crossbeam_channel::bounded::<AppCommand>(32);
        let audio = Arc::new(tj_audio::RecordingVoiceOutput::default());
        let store = AppConfigStore::new(
            path,
            UserConfig::default(),
            engine_tx,
            audio.clone(),
            false,
        );

        assert!(!store.is_mic_broadcast_enabled());
        // Cannot enable without selecting a virtual output device first.
        assert!(!store.toggle_mic_broadcast());
        assert!(!store.is_mic_broadcast_enabled());
        assert!(audio.commands().is_empty());

        // Selecting a device allows toggling independently of local mute.
        store.mutate_config(false, false, |c| {
            c.audio.mic_broadcast_device = Some("CABLE Input (VB-Audio Virtual Cable)".into());
            c.audio.mic_broadcast_volume = 1.5; // sanitized down to 1.0
        });
        assert!((store.snapshot().audio.mic_broadcast_volume - 1.0).abs() < 1e-6);
        assert!(store.toggle_mic_broadcast());
        assert!(store.is_mic_broadcast_enabled());
        assert!(!store.toggle_mic_broadcast());
        assert!(!store.is_mic_broadcast_enabled());
        assert!(
            audio.commands().iter().any(|c| matches!(c, AudioCommand::SetMicBroadcastEnabled(true))),
            "expected SetMicBroadcastEnabled(true) command"
        );
        assert!(
            audio.commands().iter().any(|c| matches!(c, AudioCommand::SetMicBroadcastEnabled(false))),
            "expected SetMicBroadcastEnabled(false) command"
        );
        store.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
