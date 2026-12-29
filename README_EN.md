# APBU First Officer · Flight Copilot for *ALL PASSENGERS BUCKLE UP*

[简体中文](README.md) | **English**

**v0.2.1** · **MIT License** · Rust desktop flight navigation copilot

![APBU First Officer Hero Banner](docs/images/banner.jpg)

> **Live Demo (Bilibili)**: [Watch gameplay demo (BV1Kt1ZzuERM)](https://www.bilibili.com/video/BV1Kt1ZzuERM)
> *Note: This demo video was recorded on **v0.1.1**. The current **v0.2.1** release now includes full **English & Chinese UI localization, aviation-abbreviation HUD, and a professional English voice pack (`pro_nav_en`)**, alongside natural whole-sentence `km/h` callouts and takeoff airport/difficulty briefings.*

**APBU First Officer** is an **unofficial** voice and HUD copilot built for the *ALL PASSENGERS BUCKLE UP* Demo (developed/published by **Bonkworks**, UE 5.8). It pairs a glass-cockpit mini HUD overlay with bilingual (**English & Simplified Chinese**) voice callouts covering pre-takeoff/landing checklists, takeoff airport & difficulty briefings, lookahead navigation, `km/h` cruise speed coaching, emergency warnings, and landing feedback.

> **Naming note**: APBU stands for *ALL PASSENGERS BUCKLE UP*; *First Officer* is the aviation term for the copilot. App ID (`APBUFirstOfficer.App`), config/data directories (`%APPDATA%\APBUFirstOfficer` / `%LOCALAPPDATA%\APBUFirstOfficer`), log prefix (`apbu-first-officer`), diagnostics bundle, single-instance mutex, and startup entry all use the unified name. Only internal Rust crate names (`tj-*`) and the game binary/process name `TrashJet-Win64-Shipping.exe` retain the legacy `tj` / `TrashJet` prefix (from the in-game fictional airline *Trash Jets*, **not** the developer's name).
>
> **Unofficial disclaimer**: This is a third-party fan project, unaffiliated with and not endorsed by Bonkworks. The game title and trademarks belong to their respective owners. Neither the repository nor the release bundle contains the game, game assets, or official artwork.
>
> **Read-only & privacy**: APBU First Officer is a strictly read-only external companion — it opens the game process with `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` and reads telemetry via `ReadProcessMemory` only. It **never injects code, writes memory, or modifies game files**, makes no network requests at runtime, and plays all audio locally offline.

## Highlights

![HUD & Route Lookahead Concept Illustration](docs/images/hud_lookahead.jpg)

*Concept illustration: translucent floating HUD overlay and route lookahead (ridge climb / storm avoidance).*

- **Glass-Cockpit Mini HUD**: Anchors cleanly near the top of the game window and stays click-through when locked. Supports both Chinese and standard aviation English abbreviations (`DOOR` / `BELT` / `GEAR` / `FLAP` / `AP`, `FU` / `HL`, `CRZ` / `APP` / `TURB` / `STRM`, etc.), showing role beacon, distance / `ETA` / `HDG`, unbuckled passenger count, threat radar bearing & closing speed, animated turn chevrons & lateral deviation bar, weather chip, altitude / airspeed (`km/h`) / vertical speed (`m/s`), fuel & hull micro-bars, 5-pill checklist strip, and a live waveform caption pill.
- **Lookahead Navigation & Natural Whole-Sentence Voice**:
  - Automatically announces the destination airport name and primary route difficulty at takeoff roll (covers all 7 official in-game airports, e.g. *Yeehaw Intl*, *Coconut Strip*, *Goat's Ledge*).
  - Calls out upcoming route turns, ridge climb clearance recommendations, storm / icing / turbulence / air-pocket zones, periodic `km/h` cruise speed updates (`10 km/h` steps) plus too-fast / too-slow advisories, and pre-approach slow-down / descent / night / high-risk briefings.
  - **Pro Nav (`pro_nav`)** and **Pro Nav English (`pro_nav_en`)** each ship **173** natural whole-sentence / 2-clause phrases (zero single-character numeral splicing; `80 ms` soft pause between clauses; kept compressed as OGG in RAM and lazily decoded). **Meme Copilot (`meme_copilot`, Chinese only)** keeps full humorous lines while the HUD caption shows exact telemetry values.
- **Standalone Settings Window (Obsidian Cockpit · 5 Tabs · Bilingual)**:
  - **Overview**: Live link status, active role/phase, telemetry diagnostics, voice pack health, and `.zip` diagnostics export.
  - **Voice & Audio**: Hot-switch voice packs (English mode uses the single authoritative `pro_nav_en` pack), verbosity tier, volume, earcons, and 5 independent category toggles.
  - **HUD Overlay**: Live interactive preview stage, opacity/scale sliders, cockpit-only auto-hide, and drag-lock controls.
  - **Hotkeys & General**: Visual keycap recorder with real conflict reporting, **Chinese / English** language selector (also available via the `中文 | EN` toggle at the bottom of the sidebar), startup toggle, and setup guide replay.
  - **About**: App ID (`APBUFirstOfficer.App`), author (`HapyRain`), MIT license, and one-click copy of the **full executable SHA-256 fingerprint**.
- **Original Tiered Aviation Earcons** (48 kHz procedural Rust synthesis, zero lead-in latency):

![Three Offline Voice Packs Concept Illustration](docs/images/voice_packs.jpg)

*Concept illustration: three offline voice packs — Pro Nav ZH (`pro_nav`), Meme Copilot ZH (`meme_copilot`), and Pro Nav EN (`pro_nav_en`).*

| Priority | File | Style | Usage |
|---|---|---|---|
| P2 / P3 | `assets/earcons/p2_chime.ogg` | A1 · ARINC 715 D5 single chime | Routine navigation, checklists, tips |
| P1 | `assets/earcons/p1_alert.ogg` | B2 · Boeing-style dual caution tone | Important cautions (birds, power trip, icing, etc.) |
| P0 | `assets/earcons/p0_alarm.ogg` | C1 · Airbus-style dual CRC alarm | Critical emergencies (GPWS, stall, fire, breach, engine failure) |

## Quick Start (2 Minutes)

1. Extract `APBU-First-Officer-v0.2.1-win64-portable.zip` (contains `apbu-first-officer.exe`, `assets\`, `portable.flag`, `README.txt`, `LICENSE`, `THIRD_PARTY_LICENSES.md`; config and logs are stored in `data\` alongside the executable). Keep `assets\` next to `apbu-first-officer.exe`, or voice packs cannot load.
   - If `APBU-First-Officer-v0.2.1-win64-setup.exe` is provided on the release page, you can use the installer instead (built from `packaging\installer.iss` with Inno Setup 6.5+).
2. Complete the 3-step onboarding wizard (switch to **EN** at the top-right anytime).
3. In the game, set display mode to **Borderless Windowed** (*Settings → Display → Window Mode*). Exclusive fullscreen hides transparent overlays (voice callouts still work).
4. Sit in the Pilot or Copilot seat — the HUD fades in automatically and begins callouts.

### System Requirements

- Windows 10 / 11 x64 (64-bit Windows only).
- GPU & driver supporting OpenGL 2.0+ (required by the eframe/glow transparent HUD).
- Game running in **Borderless Windowed** mode (if the game runs as Administrator, see *Access Denied* below).
- Automatically attaches read-only to `TrashJet-Win64-Shipping.exe`. Reflection checks target *ALL PASSENGERS BUCKLE UP* Demo (UE 5.8); if a future game patch breaks layout matching, the app pauses alerts and displays an unsupported-build warning instead of emitting false callouts.

### Release Assets (v0.2.1)

| File | Description |
|---|---|
| `APBU-First-Officer-v0.2.1-win64-portable.zip` | Portable bundle including all 3 pre-synthesized voice packs (**443 full clips + 346 natural phrase clips = 789 voice files**, see Audio Notice) |
| `SHA256SUMS.txt` | Checksums for the `.zip`, optional `*-setup.exe`, and the bundled `apbu-first-officer.exe` |
| `APBU-First-Officer-v0.2.1-win64-setup.exe` (optional) | Generated by `packaging\build_release.ps1` when Inno Setup 6.5+ is installed |

## Default Global Hotkeys

| Hotkey | Action |
|---|---|
| `Ctrl+Alt+Shift+M` | Toggle Mute (extra `Shift` avoids common conflicts with `Ctrl+Alt+M`) |
| `Ctrl+Alt+H` | Show / Hide HUD |
| `Ctrl+Alt+L` | Lock / Unlock HUD Drag |
| `Ctrl+Alt+V` | Cycle Voice Pack (`pro_nav` ↔ `meme_copilot` in Chinese; English uses `pro_nav_en` only) |
| `Ctrl+Alt+G` | Cycle Guidance Tier (Minimal / Standard / Detailed) |

All hotkeys can be rebound in **Settings → Hotkeys & General**. Conflicts are reported accurately without affecting other bindings. Windows-key chords are rejected because Windows reserves them.

## Offline Replay Mode (Dev / QA)

```powershell
apbu-first-officer.exe --replay logs\run5_multi2_snap.log --speed 3.0 --start-sec 705 --role pilot
```

Common flags: `--replay <path>`, `--speed <0.25..=16.0>`, `--start-sec <s>`, `--role <auto|pilot|copilot>`, `--no-audio`, `--silent`, `--reset-hud`.

## Repository Layout

```text
apbu-first-officer/
├─ Cargo.toml / Cargo.lock     # Rust 2021 workspace (v0.2.1, MSRV 1.89; crates keep tj-* prefix)
├─ crates/
│  ├─ tj-core/                 # Pure domain logic, contracts, nav/checklist/hazard detectors, replay, phrase catalogs
│  ├─ tj-reader/               # Read-only Windows telemetry sampler & UE 5.8 reflection resolver
│  ├─ tj-audio/                # rodio playback engine, priority queue, WASAPI watcher, earcon synth
│  ├─ tj-app/                  # eframe HUD, Settings UI, onboarding, tray/hotkeys, diagnostics sanitizer
│  └─ tj-voicegen/             # Dev-only offline voicepack builder CLI (only crate using tokio/reqwest)
├─ assets/                     # Original earcons, icon, and voicepack manifests (no synthesized .ogg committed)
├─ docs/images/                # README promo concept art (not bundled in release zip)
├─ logs/                       # 4 golden replay fixtures used by cargo test
├─ packaging/                  # Release script, Inno Setup script, icon generator & exe manifest
├─ .github/workflows/ci.yml    # Windows CI: cargo test + clippy -D warnings
├─ LICENSE / THIRD_PARTY_LICENSES.md
├─ README.md                   # Simplified Chinese README
└─ README_EN.md                # English README
```

## Building from Source

Requires **Rust 1.89+** (stable, MSVC toolchain) and VS 2022 C++ Build Tools (release builds require `rc.exe` on `PATH` from a VS Developer PowerShell).

```powershell
cargo test --workspace
cargo build --release -p tj-app                                      # outputs target\release\apbu-first-officer.exe
powershell -ExecutionPolicy Bypass -File packaging\build_release.ps1 # portable ZIP + optional setup.exe + SHA256SUMS
```

`build_release.ps1` rebuilds `tj-voicegen` from current source and gates on `check --pack all --strict --require-clips`, failing early if any synthesized `.ogg` file is missing.

### Generating Voice Packs (Source Builders / Contributors)

Only `manifest.toml` files and original procedural earcons (`assets/earcons/*.ogg`) are committed to Git. Synthesized TTS `.ogg` files (`assets/voicepacks/*/{clips,tokens}/*.ogg`) are gitignored and can be generated locally:

```powershell
cargo run -p tj-voicegen -- check --pack all --strict
cargo run -p tj-voicegen -- earcons
# Offline placeholders (no API key required):
cargo run -p tj-voicegen -- build --pack all --provider stub
# Production Chinese packs (Doubao Seed-TTS 3.0, requires DOUBAO_API_KEY):
cargo run -p tj-voicegen -- build --pack pro-nav --provider doubao-3
cargo run -p tj-voicegen -- build --pack meme-copilot --provider doubao-3
# Production English pack (Doubao Seed-TTS 2.0, single authoritative female voice):
cargo run -p tj-voicegen -- build --pack pro-nav-en --provider doubao-v3
```

## FAQ

- **HUD is hidden behind the game**: Switch the game to **Borderless Windowed** mode. Multi-monitor users can press `Ctrl+Alt+L`, drag the HUD to another display, and lock it again.
- **No audio / "Voice Pack Error"**: Ensure the `assets\` folder sits next to `apbu-first-officer.exe`. Check mute (`Ctrl+Alt+Shift+M`), volume, and default Windows audio device; click **Reconnect Audio** in Settings.
- **"Unsupported Game Build"**: Alerts pause automatically to avoid false calls. Click **Export Diagnostics (.zip)** in Settings to submit build info. Exported archives scrub usernames, computer names, local path prefixes, UNC paths, IPv4 addresses, PIDs/TIDs/handles, memory addresses, and `scan_cache.json`'s `by_pid` map.
- **"Access Denied"**: The game is running as Administrator while this app runs as `asInvoker`. Restart the game/Steam without admin privileges, or run APBU First Officer as Administrator.
- **Windows SmartScreen warning**: Unsigned builds may trigger SmartScreen on first launch (*More info → Run anyway*). Verify the ZIP hash against `SHA256SUMS.txt`, and match the EXE hash against **Settings → About**.

## Feedback & Bugs

- Open a GitHub Issue, or email: `949140960@qq.com`

## License & Credits

Maintained by [HapyRain](https://github.com/HapyRain) at <https://github.com/HapyRain/apbu-first-officer> under the [MIT License](LICENSE) (`Copyright (c) 2026 HapyRain`). Third-party crate and font licenses are listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

> **Audio notice**: `assets/earcons/*.ogg` are original procedural tones freely redistributable with this repo. Third-party TTS audio files (`assets/voicepacks/*/{clips,tokens}/*.ogg`) are excluded from Git, while the **release portable ZIP bundles pre-synthesized clips** (`pro_nav`: 141 clips + 173 phrases, `meme_copilot`: 180 clips, `pro_nav_en`: 122 clips + 173 phrases — **789 voice files** + 3 original earcons). If you regenerate or redistribute synthesized audio, follow the corresponding TTS provider's terms of service.

Thanks to Rust, `egui`/`eframe`, `rodio`, `tray-icon`, `global-hotkey`, `windows-rs`, `sha2`, and `zip`.
