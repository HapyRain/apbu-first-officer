# APBU First Officer

[简体中文](README.md) | **English**

**v1.0.1** · **MIT License** · Windows 10/11 x64 · Rust desktop flight navigation copilot

![APBU First Officer Hero Banner](docs/images/banner.jpg)

> **Live Demo (Bilibili)**: [BV1Kt1ZzuERM](https://www.bilibili.com/video/BV1Kt1ZzuERM) (recorded on v0.1.1; **v1.0.1** adds bilingual UI & voice, public mic broadcast (virtual mic), aviation-abbreviation HUD, Light/Dark themes, natural whole-sentence `km/h` callouts, and takeoff briefings).

An **unofficial** voice and HUD copilot for *ALL PASSENGERS BUCKLE UP* Demo (Bonkworks, UE 5.8). Strictly read-only (`PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` + `ReadProcessMemory` — no injection, no game file changes, no runtime network calls). All voice packs play locally offline.

> Internal crates (`tj-*`) and the game process `TrashJet-Win64-Shipping.exe` keep the fictional in-game airline prefix (*Trash Jets*). Unaffiliated with Bonkworks; no game assets are included.

## Highlights

![HUD & Route Lookahead Concept Illustration](docs/images/hud_lookahead.jpg)

- **Glass-Cockpit HUD**: Top-anchored, click-through when locked; supports Chinese and aviation abbreviations (`DOOR` / `BELT` / `GEAR` / `FLAP` / `AP`, `FU` / `HL`), showing role, distance / `ETA` / `HDG`, turn chevrons, threat radar, weather chip, altitude / airspeed (`km/h`) / VS, fuel & hull bars, 5-dot checklist, and live waveform captions.
- **Lookahead Navigation & Natural Speech**: Announces destination airport & primary difficulty on takeoff (all 7 official airports), upcoming turns, ridge climbs, severe weather, periodic `km/h` cruise speed (`10 km/h` steps), and pre-approach slow-down/descent planning. `pro_nav` and `pro_nav_en` each include **173** whole-sentence/2-clause phrases; `meme_copilot` (ZH) pairs playful lines with exact caption values.
- **Redesigned Settings & Onboarding (Dark / Light Themes)**: Switch live between **Obsidian Cockpit (Dark)** and **Nordic Alabaster (Light)** with automatic persistence (the in-game HUD stays dark glass). Overview focuses on everyday quick toggles, while diagnostics, log export, and `EXE SHA-256` live cleanly inside collapsible **About** drawers.

![Three Offline Voice Packs Concept Illustration](docs/images/voice_packs.jpg)

| Priority | Earcon | Usage |
|---|---|---|
| P2 / P3 | `p2_chime.ogg` · A1 single chime | Routine navigation, checklists, tips |
| P1 | `p1_alert.ogg` · B2 dual caution | Cautions (birds, power trip, icing, etc.) |
| P0 | `p0_alarm.ogg` · C1 dual CRC alarm | Emergencies (GPWS, stall, fire, breach, engine failure) |

## Quick Start (2 Minutes)

1. Extract **`APBU-First-Officer-v1.0.1-win64-portable.zip`** (keep `assets\` beside `apbu-first-officer.exe`; or use `*-setup.exe` when provided).
2. Finish the 3-step onboarding guide (switch **Dark/Light** and **中文/EN** anytime in the top bar).
3. Set the game display mode to **Borderless Windowed** (exclusive fullscreen hides overlays; voice still works).
4. Sit in the Pilot or Copilot seat — the HUD appears and begins callouts automatically.

**Requirements**: Windows 10/11 x64 · OpenGL 2.0+ · Borderless Windowed. If a future game patch breaks layout matching, alerts pause automatically with an unsupported-build warning.

## Default Hotkeys

| Hotkey | Action |
|---|---|
| `Ctrl+Alt+Shift+M` | Mute / Unmute |
| `Ctrl+Alt+H` | Show / Hide HUD |
| `Ctrl+Alt+L` | Lock / Unlock HUD Drag |
| `Ctrl+Alt+V` | Cycle Voice Style |
| `Ctrl+Alt+G` | Cycle Guidance Tier (Minimal / Standard / Detailed) |

Rebind in **Settings → Hotkeys & General** (conflicts are reported accurately; Windows-key chords are disallowed).

## FAQ

- **HUD hidden behind game**: Use **Borderless Windowed** mode; press `Ctrl+Alt+L` to move it to another monitor.
- **No audio / Voice Pack Error**: Ensure `assets\` sits beside the exe; check mute and default output device, or click **Reconnect Audio** under **Settings → About → Troubleshooting**.
- **Access Denied**: Restart the game/Steam without Administrator privileges, or run APBU First Officer as Administrator.
- **Unsupported Game Build**: Export a sanitized diagnostics `.zip` from **Settings → About → Troubleshooting** (strips usernames, paths, IPs, PIDs, and memory addresses).
- **SmartScreen warning**: Unsigned builds may trigger *More info → Run anyway*. Verify hashes against `SHA256SUMS.txt` and **Settings → About → Checksums & Technical Info**.

## Build from Source

Requires **Rust 1.89+** (MSVC) and VS 2022 C++ Build Tools (`rc.exe` for release builds; optional Inno Setup 6.5+ for installer).

```powershell
cargo test --workspace
cargo build --release -p tj-app
powershell -ExecutionPolicy Bypass -File packaging\build_release.ps1  # portable ZIP + optional installer + SHA256SUMS
```

Offline replay & local voicepack generation (synthesized `.ogg` files are gitignored; release ZIP bundles all 789):

```powershell
# Replay a golden QA snapshot log
apbu-first-officer.exe --replay logs\run5_multi2_snap.log --speed 3.0 --start-sec 705 --role pilot

# Generate voice packs locally (stub needs no key; production needs DOUBAO_API_KEY)
cargo run -p tj-voicegen -- check --pack all --strict
cargo run -p tj-voicegen -- build --pack all --provider stub
cargo run -p tj-voicegen -- build --pack pro-nav --provider doubao-3
cargo run -p tj-voicegen -- build --pack meme-copilot --provider doubao-3
cargo run -p tj-voicegen -- build --pack pro-nav-en --provider doubao-v3
```

## Layout

`crates/tj-core` (domain logic, detectors, replay) · `tj-reader` (read-only UE 5.8 sampler) · `tj-audio` (rodio playback & earcons) · `tj-app` (HUD, settings, onboarding, tray/hotkeys) · `tj-voicegen` (offline TTS CLI) · `assets/` (earcons, icon, manifests) · `logs/` (golden fixtures) · `packaging/` (release & installer scripts).

## Feedback & License

- Feedback / bugs: GitHub Issues or `949140960@qq.com`
- Maintained by [HapyRain](https://github.com/HapyRain) · <https://github.com/HapyRain/apbu-first-officer> · [MIT License](LICENSE) · Third-party notices: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)
- Release portable ZIP includes 3 pre-synthesized packs (`pro_nav`: 141 clips + 173 phrases, `meme_copilot`: 180 clips, `pro_nav_en`: 122 clips + 173 phrases — **789 voice files** + 3 original earcons). Follow the respective TTS provider's terms when regenerating or redistributing synthesized audio.
