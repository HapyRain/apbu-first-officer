use std::collections::HashMap;
use std::str::FromStr;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;
use tj_core::{HotkeyConfig, UiLanguage};

/// Supported global hotkey actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    ToggleMute,
    ToggleHud,
    ToggleDragLock,
    CycleVoicePack,
    CycleGuidanceTier,
    ToggleMicBroadcast,
}

impl HotkeyAction {
    pub const ALL: [Self; 6] = [
        Self::ToggleMute,
        Self::ToggleHud,
        Self::ToggleDragLock,
        Self::CycleVoicePack,
        Self::CycleGuidanceTier,
        Self::ToggleMicBroadcast,
    ];

    pub const fn label_for(self, lang: UiLanguage) -> &'static str {
        match (self, lang) {
            (Self::ToggleMute, UiLanguage::ZhCn) => "一键静音播报",
            (Self::ToggleHud, UiLanguage::ZhCn) => "显隐悬浮条",
            (Self::ToggleDragLock, UiLanguage::ZhCn) => "解锁/锁定拖动",
            (Self::CycleVoicePack, UiLanguage::ZhCn) => "切换语音风格",
            (Self::CycleGuidanceTier, UiLanguage::ZhCn) => "切换播报档位",
            (Self::ToggleMicBroadcast, UiLanguage::ZhCn) => "公麦播报开关",
            (Self::ToggleMute, UiLanguage::EnUs) => "Toggle Mute",
            (Self::ToggleHud, UiLanguage::EnUs) => "Toggle HUD",
            (Self::ToggleDragLock, UiLanguage::EnUs) => "Lock / Unlock Drag",
            (Self::CycleVoicePack, UiLanguage::EnUs) => "Cycle Voice Pack",
            (Self::CycleGuidanceTier, UiLanguage::EnUs) => "Cycle Guidance Tier",
            (Self::ToggleMicBroadcast, UiLanguage::EnUs) => "Toggle Mic Broadcast",
        }
    }

    pub fn get(self, cfg: &HotkeyConfig) -> &str {
        match self {
            Self::ToggleMute => &cfg.toggle_mute,
            Self::ToggleHud => &cfg.toggle_hud,
            Self::ToggleDragLock => &cfg.toggle_drag_lock,
            Self::CycleVoicePack => &cfg.cycle_voice_pack,
            Self::CycleGuidanceTier => &cfg.cycle_guidance_tier,
            Self::ToggleMicBroadcast => &cfg.toggle_mic_broadcast,
        }
    }

    pub fn set(self, cfg: &mut HotkeyConfig, value: String) {
        match self {
            Self::ToggleMute => cfg.toggle_mute = value,
            Self::ToggleHud => cfg.toggle_hud = value,
            Self::ToggleDragLock => cfg.toggle_drag_lock = value,
            Self::CycleVoicePack => cfg.cycle_voice_pack = value,
            Self::CycleGuidanceTier => cfg.cycle_guidance_tier = value,
            Self::ToggleMicBroadcast => cfg.toggle_mic_broadcast = value,
        }
    }
}

/// Structured conflict reason localized by Settings according to active [`UiLanguage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyConflict {
    InvalidFormat(String),
    Duplicate(HotkeyAction),
    ManagerUnavailable,
    Occupied,
}

/// Registration status for each hotkey shown in Settings Tab 4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyRegStatus {
    Registered,
    Conflict(HotkeyConflict),
    Unbound,
    DisabledReplay,
}

/// Parses a human-readable hotkey string such as `"Ctrl+Alt+M"` into a `global_hotkey::HotKey`.
pub fn parse_hotkey(spec: &str) -> Result<HotKey, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("empty".to_string());
    }

    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw in trimmed.split('+') {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        match tok.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" => mods |= Modifiers::SUPER,
            _ => {
                if key_code.is_some() {
                    return Err(format!("multiple primary keys in '{trimmed}'"));
                }
                key_code = Some(parse_code(tok)?);
            }
        }
    }

    let code = key_code.ok_or_else(|| format!("missing primary key in '{trimmed}'"))?;
    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Ok(HotKey::new(mods_opt, code))
}

fn parse_code(raw_tok: &str) -> Result<Code, String> {
    let lower = raw_tok.to_ascii_lowercase();
    // Letters A-Z -> KeyA..KeyZ, Digits 0-9 -> Digit0..Digit9
    if lower.len() == 1 {
        let ch = lower.chars().next().unwrap().to_ascii_uppercase();
        if ch.is_ascii_alphabetic() {
            return Code::from_str(&format!("Key{ch}"))
                .map_err(|_| format!("unsupported key '{raw_tok}'"));
        }
        if ch.is_ascii_digit() {
            return Code::from_str(&format!("Digit{ch}"))
                .map_err(|_| format!("unsupported key '{raw_tok}'"));
        }
    }

    // Function keys F1-F24
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u8>() {
            if (1..=24).contains(&n) {
                return Code::from_str(&format!("F{n}"))
                    .map_err(|_| format!("unsupported key '{raw_tok}'"));
            }
        }
    }

    match lower.as_str() {
        "space" => Ok(Code::Space),
        "insert" | "ins" => Ok(Code::Insert),
        "delete" | "del" => Ok(Code::Delete),
        "home" => Ok(Code::Home),
        "end" => Ok(Code::End),
        "pageup" | "pgup" => Ok(Code::PageUp),
        "pagedown" | "pgdn" => Ok(Code::PageDown),
        "up" => Ok(Code::ArrowUp),
        "down" => Ok(Code::ArrowDown),
        "left" => Ok(Code::ArrowLeft),
        "right" => Ok(Code::ArrowRight),
        "numpad0" => Ok(Code::Numpad0),
        "numpad1" => Ok(Code::Numpad1),
        "numpad2" => Ok(Code::Numpad2),
        "numpad3" => Ok(Code::Numpad3),
        "numpad4" => Ok(Code::Numpad4),
        "numpad5" => Ok(Code::Numpad5),
        "numpad6" => Ok(Code::Numpad6),
        "numpad7" => Ok(Code::Numpad7),
        "numpad8" => Ok(Code::Numpad8),
        "numpad9" => Ok(Code::Numpad9),
        // Preserve original casing for exact `global_hotkey::hotkey::Code` variants (e.g. `Backquote`).
        _ => Code::from_str(raw_tok).map_err(|_| format!("unsupported key '{raw_tok}'")),
    }
}

/// Manages `GlobalHotKeyManager` on the dedicated `T5` Win32 Shell thread.
pub struct HotkeyRegistry {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    id_to_action: HashMap<u32, HotkeyAction>,
    active_config: HotkeyConfig,
    suspended: bool,
}

impl HotkeyRegistry {
    pub fn new() -> Self {
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => Some(m),
            Err(err) => {
                tracing::error!(%err, "failed to initialize GlobalHotKeyManager");
                None
            }
        };
        Self {
            manager,
            registered: Vec::new(),
            id_to_action: HashMap::new(),
            active_config: HotkeyConfig::default(),
            suspended: false,
        }
    }

    pub fn lookup(&self, id: u32) -> Option<HotkeyAction> {
        if self.suspended {
            return None;
        }
        self.id_to_action.get(&id).copied()
    }

    pub fn unregister_all(&mut self) {
        if let Some(manager) = &self.manager {
            for hk in self.registered.drain(..) {
                let _ = manager.unregister(hk);
            }
        } else {
            self.registered.clear();
        }
        self.id_to_action.clear();
    }

    pub fn suspend_all(&mut self) {
        self.suspended = true;
        self.unregister_all();
    }

    pub fn resume_all(&mut self) -> HashMap<HotkeyAction, HotkeyRegStatus> {
        self.suspended = false;
        let cfg = self.active_config.clone();
        self.apply_config(&cfg)
    }

    /// Re-registers every configured hotkey without panicking on external conflicts.
    pub fn apply_config(&mut self, cfg: &HotkeyConfig) -> HashMap<HotkeyAction, HotkeyRegStatus> {
        self.active_config = cfg.clone();
        self.unregister_all();
        self.suspended = false;

        let mut statuses = HashMap::new();
        let mut seen_ids: HashMap<u32, HotkeyAction> = HashMap::new();
        for action in HotkeyAction::ALL {
            let spec = action.get(cfg).trim();
            if spec.is_empty() {
                statuses.insert(action, HotkeyRegStatus::Unbound);
                continue;
            }
            let hk = match parse_hotkey(spec) {
                Ok(h) => h,
                Err(err) => {
                    tracing::warn!(?action, spec, %err, "invalid hotkey specification");
                    statuses.insert(
                        action,
                        HotkeyRegStatus::Conflict(HotkeyConflict::InvalidFormat(err)),
                    );
                    continue;
                }
            };
            if let Some(&prev_action) = seen_ids.get(&hk.id()) {
                tracing::warn!(
                    ?action,
                    ?prev_action,
                    spec,
                    "duplicate hotkey binding in config.toml"
                );
                statuses.insert(
                    action,
                    HotkeyRegStatus::Conflict(HotkeyConflict::Duplicate(prev_action)),
                );
                continue;
            }
            seen_ids.insert(hk.id(), action);
            let Some(manager) = &self.manager else {
                statuses.insert(
                    action,
                    HotkeyRegStatus::Conflict(HotkeyConflict::ManagerUnavailable),
                );
                continue;
            };
            match manager.register(hk) {
                Ok(()) => {
                    self.id_to_action.insert(hk.id(), action);
                    self.registered.push(hk);
                    statuses.insert(action, HotkeyRegStatus::Registered);
                    tracing::info!(?action, spec, "global hotkey registered");
                }
                Err(err) => {
                    tracing::warn!(?action, spec, %err, "global hotkey registration conflict");
                    statuses.insert(
                        action,
                        HotkeyRegStatus::Conflict(HotkeyConflict::Occupied),
                    );
                }
            }
        }
        statuses
    }
}

impl Drop for HotkeyRegistry {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkey_accepts_defaults_and_win_super_combos() {
        let cfg = HotkeyConfig::default();
        for spec in [
            cfg.toggle_mute.as_str(),
            cfg.toggle_hud.as_str(),
            cfg.toggle_drag_lock.as_str(),
            cfg.cycle_voice_pack.as_str(),
            cfg.cycle_guidance_tier.as_str(),
        ] {
            parse_hotkey(spec).unwrap_or_else(|e| panic!("default `{spec}`: {e}"));
        }

        // Default mute chord carries the extra Shift modifier.
        let mute = parse_hotkey(&cfg.toggle_mute).unwrap();
        let expected = HotKey::new(
            Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT),
            Code::KeyM,
        );
        assert_eq!(mute.id(), expected.id());

        // Config-file "win"/"super" still parses to the SUPER modifier.
        let win_q = parse_hotkey("win+shift+q").unwrap();
        let expected_win = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyQ);
        assert_eq!(win_q.id(), expected_win.id());

        // Bare function keys and digits are accepted.
        assert_eq!(parse_hotkey("F9").unwrap().id(), HotKey::new(None, Code::F9).id());
        assert_eq!(parse_hotkey("Ctrl+5").unwrap().id(), HotKey::new(Some(Modifiers::CONTROL), Code::Digit5).id());
    }

    #[test]
    fn parse_hotkey_rejects_malformed_specs_and_is_stable() {
        for bad in ["", "   ", "Ctrl+Alt", "Ctrl+A+B", "Hyper+A", "Ctrl+NotAKey"] {
            assert!(parse_hotkey(bad).is_err(), "`{bad}` should be rejected");
        }
        let a = parse_hotkey("Ctrl+Alt+Shift+M").unwrap();
        let b = parse_hotkey("shift + alt + ctrl + m").unwrap();
        assert_eq!(a.id(), b.id());
    }
}
