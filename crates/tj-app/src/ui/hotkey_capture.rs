use egui::{Event, Key, Modifiers};
use tj_core::{HotkeyConfig, UiLanguage};

use crate::shell::HotkeyAction;

/// State machine for safe hotkey rebinding in Settings Tab 4.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HotkeyCaptureState {
    #[default]
    Idle,
    Listening {
        action: HotkeyAction,
    },
    PendingConfirm {
        action: HotkeyAction,
        binding: String,
        warning: String,
        conflict_with: Option<HotkeyAction>,
    },
}

/// Result of inspecting an `egui` key press event while listening.
pub enum CaptureOutcome {
    None,
    Cancel,
    Invalid(String),
    Captured(String),
    NeedsConfirm {
        binding: String,
        warning: String,
        conflict_with: Option<HotkeyAction>,
    },
}

/// Processes `egui` input events during `HotkeyCaptureState::Listening`.
///
/// `win_down` must be true while either Windows key is physically held: egui-winit on Windows
/// drops `Super` from `Modifiers`, so `Win+Shift+X` / `Win+G` would otherwise be recorded as
/// `Shift+X` / bare `G` and registered as a global shortcut.
#[cfg_attr(not(test), allow(dead_code))]
pub fn poll_capture_event(
    events: &[Event],
    target: HotkeyAction,
    cfg: &HotkeyConfig,
    win_down: bool,
) -> CaptureOutcome {
    poll_capture_event_lang(events, target, cfg, win_down, UiLanguage::ZhCn)
}

pub fn poll_capture_event_lang(
    events: &[Event],
    target: HotkeyAction,
    cfg: &HotkeyConfig,
    win_down: bool,
    lang: UiLanguage,
) -> CaptureOutcome {
    let is_en = lang.is_en();
    for ev in events {
        let Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } = ev
        else {
            continue;
        };

        if *key == Key::Escape {
            return CaptureOutcome::Cancel;
        }

        if win_down {
            return CaptureOutcome::Invalid(
                if is_en {
                    "Win-key chords are not supported (reserved by Windows)"
                } else {
                    "不支持 Win 组合键（系统保留，且 Windows 下无法可靠录制）"
                }
                .to_string(),
            );
        }

        let Some(key_name) = format_key_name(*key) else {
            continue;
        };

        // Forbidden system-critical combinations.
        if modifiers.mac_cmd || modifiers.command && cfg!(target_os = "macos") {
            return CaptureOutcome::Invalid(
                if is_en {
                    "System-reserved shortcut is not supported"
                } else {
                    "不支持系统保留快捷键"
                }
                .to_string(),
            );
        }
        if modifiers.alt && *key == Key::F4 {
            return CaptureOutcome::Invalid(
                if is_en {
                    "Alt+F4 cannot be bound"
                } else {
                    "禁止绑定 Alt+F4"
                }
                .to_string(),
            );
        }

        let binding = format_combo(*modifiers, key_name);
        let no_mods = !modifiers.ctrl && !modifiers.alt && !modifiers.shift;

        // Check internal duplicates using canonical HotKey IDs so equivalent spellings
        // (e.g. "Control+Alt+V" vs "Ctrl+Alt+V" vs "Alt+Ctrl+V") are caught before T5 registration.
        let binding_id = crate::shell::hotkeys::parse_hotkey(&binding).ok().map(|hk| hk.id());
        let conflict_with = HotkeyAction::ALL.into_iter().find(|&other| {
            if other == target {
                return false;
            }
            let existing = other.get(cfg);
            if existing.trim().is_empty() {
                return false;
            }
            let existing_id = crate::shell::hotkeys::parse_hotkey(existing).ok().map(|hk| hk.id());
            match (binding_id, existing_id) {
                (Some(a), Some(b)) => a == b,
                _ => existing.eq_ignore_ascii_case(&binding),
            }
        });
        if let Some(other) = conflict_with {
            let lbl = other.label_for(lang);
            return CaptureOutcome::NeedsConfirm {
                binding,
                warning: if is_en {
                    format!("Conflicts with \"{lbl}\". Clear old binding and replace?")
                } else {
                    format!("与「{lbl}」重复，是否清空原绑定并替换？")
                },
                conflict_with: Some(other),
            };
        }

        // Warn on any bare non-function key (and Steam screenshot key F12) so single letters/digits
        // cannot silently hijack global input without explicit user confirmation.
        let is_function_key = matches!(
            key,
            Key::F1
                | Key::F2
                | Key::F3
                | Key::F4
                | Key::F5
                | Key::F6
                | Key::F7
                | Key::F8
                | Key::F9
                | Key::F10
                | Key::F11
                | Key::F13
                | Key::F14
                | Key::F15
                | Key::F16
                | Key::F17
                | Key::F18
                | Key::F19
                | Key::F20
        );
        let is_bare_risky_key = no_mods && !is_function_key;
        if is_bare_risky_key {
            return CaptureOutcome::NeedsConfirm {
                binding,
                warning: if is_en {
                    format!("\"{key_name}\" has no modifier and may conflict with typing, game controls, or Steam screenshot. Use anyway?")
                } else {
                    format!("「{key_name}」未配合修饰键，可能与输入、游戏操控或 Steam 截图冲突，确定使用？")
                },
                conflict_with: None,
            };
        }

        return CaptureOutcome::Captured(binding);
    }
    CaptureOutcome::None
}

fn format_combo(mods: Modifiers, key_name: &str) -> String {
    let mut parts = Vec::with_capacity(4);
    if mods.ctrl {
        parts.push("Ctrl");
    }
    if mods.alt {
        parts.push("Alt");
    }
    if mods.shift {
        parts.push("Shift");
    }
    parts.push(key_name);
    parts.join("+")
}

fn format_key_name(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Space => "Space",
        Key::Insert => "Insert",
        Key::Delete => "Delete",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn win_key_chords_are_rejected_even_without_egui_modifiers() {
        // Windows: egui reports Win+Shift+X as Shift+X (Super is dropped), or Win+G as bare G.
        let cfg = HotkeyConfig::default();
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let out = poll_capture_event(
            &[key_event(Key::X, shift)],
            HotkeyAction::ToggleMute,
            &cfg,
            true,
        );
        assert!(matches!(out, CaptureOutcome::Invalid(_)), "Win+Shift+X must be rejected");

        let out_bare = poll_capture_event(
            &[key_event(Key::G, Modifiers::default())],
            HotkeyAction::ToggleMute,
            &cfg,
            true,
        );
        assert!(matches!(out_bare, CaptureOutcome::Invalid(_)), "Win+G must be rejected");
    }

    #[test]
    fn normal_chords_capture_and_bare_keys_warn() {
        let cfg = HotkeyConfig::default();
        let chord = Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::M, chord)],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::Captured(ref s) if s == "Ctrl+Alt+Shift+M"
        ));

        // Bare G now warns because any bare non-function key can hijack typing/games.
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::G, Modifiers::default())],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::NeedsConfirm { conflict_with: None, .. }
        ));

        // Bare F9 (non-F12 function key) is still captured directly.
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::F9, Modifiers::default())],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::Captured(ref s) if s == "F9"
        ));

        // Bare W warns about game controls.
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::W, Modifiers::default())],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::NeedsConfirm { conflict_with: None, .. }
        ));
    }

    #[test]
    fn escape_cancels_and_duplicate_asks_confirmation() {
        let cfg = HotkeyConfig::default();
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::Escape, Modifiers::default())],
                HotkeyAction::ToggleMute,
                &cfg,
                true
            ),
            CaptureOutcome::Cancel
        ));

        // Ctrl+Alt+H is ToggleHud's default -> conflict when binding ToggleMute.
        let ctrl_alt = Modifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::H, ctrl_alt)],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::NeedsConfirm {
                conflict_with: Some(HotkeyAction::ToggleHud),
                ..
            }
        ));

        // Alt+F4 is always rejected.
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        assert!(matches!(
            poll_capture_event(
                &[key_event(Key::F4, alt)],
                HotkeyAction::ToggleMute,
                &cfg,
                false
            ),
            CaptureOutcome::Invalid(_)
        ));
    }
}
