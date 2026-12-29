<div align="center">

# Murmur

**100% pure-Rust, local, privacy-first Liquid Glass dictation studio for Windows.**

[![CI](https://github.com/anonyplus/Murmur/actions/workflows/ci.yml/badge.svg)](https://github.com/anonyplus/Murmur/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/anonyplus/Murmur?display_name=tag)](https://github.com/anonyplus/Murmur/releases)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6.svg)](#installation)
[![Rust 2024](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg)](Cargo.toml)

*Zero WebView2 · Zero Electron · Zero cloud telemetry · Works Portable or Installed via WinGet*

</div>

---

## Showcase

<p align="center">
  <img src="docs/images/history_dark.png" alt="Murmur History — Dark Mode" width="48%" />
  &nbsp;
  <img src="docs/images/history_light.png" alt="Murmur History — Light Mode" width="48%" />
</p>
<p align="center">
  <img src="docs/images/settings_appearance_dark.png" alt="Murmur Appearance — Live Optical Preview & 4 Indicator Styles (Dark)" width="48%" />
  &nbsp;
  <img src="docs/images/settings_appearance_light.png" alt="Murmur Appearance — Live Optical Preview (Light)" width="48%" />
</p>
<p align="center">
  <img src="docs/images/models_custom_api_dark.png" alt="Murmur Models — Local .gguf/.tzf & OpenAI-Compatible API Endpoints" width="48%" />
  &nbsp;
  <img src="docs/images/vocab_dark.png" alt="Murmur Built-in Medical, Engineering & Multilingual Vocabulary Packs" width="48%" />
</p>

### Floating Indicator Styles

<p align="center">
  <img src="docs/images/indicator_capsule.png" alt="Capsule Style" width="23%" />
  &nbsp;
  <img src="docs/images/indicator_minibar.png" alt="Mini Bar Style" width="23%" />
  &nbsp;
  <img src="docs/images/indicator_notch.png" alt="Notch Style" width="23%" />
  &nbsp;
  <img src="docs/images/indicator_orb.png" alt="Orb Style" width="23%" />
</p>
<p align="center">
  <em>Capsule · Mini Bar · Notch · Orb — 6-point home anchor, per-transcript drag, and optional screenshot exclusion</em>
</p>

<details>
<summary><strong>More screenshots (Dictation, Privacy, System Updater, Full Model Catalog & Tray Menus)</strong></summary>

<p align="center">
  <img src="docs/images/settings_dark.png" alt="Murmur Settings — 01 Dictation" width="48%" />
  &nbsp;
  <img src="docs/images/settings_privacy_dark.png" alt="Murmur Settings — 03 Privacy" width="48%" />
</p>
<p align="center">
  <img src="docs/images/settings_system_dark.png" alt="Murmur Settings — 04 System & Auto-Updater" width="48%" />
  &nbsp;
  <img src="docs/images/models_dark.png" alt="Murmur Unified 7-Family Speech Catalog" width="48%" />
</p>
<p align="center">
  <img src="docs/images/tray_menu_dark.png" alt="Murmur Themed Liquid Glass Tray Menu — Dark" width="240" />
  &nbsp;&nbsp;
  <img src="docs/images/tray_menu_light.png" alt="Murmur Themed Liquid Glass Tray Menu — Light" width="240" />
</p>

</details>

---

## Why Murmur?

- **Locked-Anchor Real-Time Live Typing & Instant Stop:** Press **`Ctrl+Space`** (configurable) anywhere on Windows and speak. Murmur streams Unicode directly into your focused textbox with strict window-anchor safety — if you tab away to check another app, Murmur silently buffers without injecting into the new window and resumes cleanly when you return, and if you manually type mid-sentence it seals cleanly without backspacing over your words. On streaming models (`TinyASR`, streaming GGUF), hitting Stop finalizes the live decoder tail in **`~200 ms`** instead of re-decoding the whole clip.
- **Resizable Frameless Glass UI (`MasterKPG/rust-glass`) with System / Dark / Light Modes:** Native frameless Windows 11 rounded window on DirectX 12 (`Quality::Auto` adaptive frame pacing) with native 8-edge resizing, custom chamfered studio-glass controls, calm zero-overshoot transitions, zero scrollbars, a responsive 1–3 column Bento History grid (with automatic RTL support), live optical & indicator previews inside **02 Appearance**, automatic **System** (Windows Light/Dark) theme tracking, and **4 visual color palettes** synced across the GPU canvas, DWM border, and custom Liquid Glass system tray popup.
- **Refractive Floating Dictation Indicator (4 Styles + Screenshot Privacy):** Choose between **Capsule**, **Mini Bar**, **Notch**, or **Orb** styles anchored to any of **6 screen positions** (`Top/Bottom` × `Left/Center/Right`) — or turn it completely off in Settings. Drag it anywhere during a recording to dodge UI for that transcript (automatically returns to your chosen home anchor on the next recording), toggle **Hide indicator from screenshots & screen shares** (`WDA_EXCLUDEFROMCAPTURE`) for privacy, and enjoy DWM-VSync-locked live desktop refraction with hover-only **`■` Stop** and **`×` Discard** controls.
- **7 Modular Offline Speech Engine Families (47 Verified Models/Packs) + BYOM + OpenAI-Compatible API Mode:** Run tiny `~30–37 MB` pure-Rust streaming models via upstream [`dkaraush/tinyasr`](https://github.com/dkaraush/tinyasr) (language packs fetched on demand from [`TelegramMessenger/TinyASR`](https://huggingface.co/TelegramMessenger/TinyASR) + `TinyLID` automatic language switching), download heavier AVX2 GGUF engines (`NVIDIA Parakeet`, `Cohere Transcribe`, `NVIDIA Canary`, `NVIDIA Nemotron`, `Moonshine Streaming`, `OpenAI Whisper`) with SHA-256 verification, **bring your own local `.gguf` or `.tzf` model** from disk, **or connect any local/LAN or cloud OpenAI-compatible `/v1/audio/transcriptions` endpoint** (e.g. `whisper.cpp`, `speaches`, LocalAI, OpenAI, Groq) with built-in connection testing.
- **Massive Built-In Domain & Multilingual Vocabulary Packs (4,290+ Terms & 380+ Rules):** Toggle built-in **Medical & Clinical** (`3,060+` drugs, anatomy, pathology, lab & procedure terms), **Software & Systems** (`629+` engineering/DevOps/AI terms), **Science & Math**, **Finance & Legal**, **Arabic Clinical & Tech**, and **European (ES/FR/DE/IT/PT)** packs individually or **all at once** alongside your own custom packs. Top-64 priority terms feed native decoder biasing (`TinyASR::ContextGraph`, GGUF `vocabulary`, or API `prompt`) while **100%** of enabled terms, exact rules, canonical casing, and common-English-shielded phonetic & split-compound rescue run in single-pass O(N) local post-processing with zero false positives on everyday speech.
- **In-App Auto-Updater (`Stable` & `Nightly`) + Launch at Sign-In:** Choose **Stable** releases or rolling **Nightly** prereleases right inside **Settings**, toggle **`Off` / `Notify` / `Auto`** background update behavior, and apply updates with 1 click — cryptographically verified against `SHA256SUMS.txt` before touching a single file (runs Inno Setup silent upgrade when installed, or swaps binaries while preserving `.\Data\` when portable). Also includes a pure-Win32 **`Launch at Windows sign-in`** toggle (zero admin required).
- **Lean Native Footprint & Granular Privacy Toggles:** Fat-LTO size-optimized native executable (`~11.4 MB` + `12` runtime DLLs, zero `enigo`, zero dead Xeon/CRT DLLs). Independently disable **Save history** for zero-trace dictation, keep text-only transcripts (`~0.2 KB/item`), or store compact 4:1 IMA-ADPCM WAV (`~486 KB/min`) with starred-safe automatic retention policies.

---

## Installation

### Option 1: Windows Installer (Recommended for Daily Use)
Download **`Murmur-vX.Y.Z-windows-x64-setup.exe`** from [GitHub Releases](https://github.com/anonyplus/Murmur/releases/latest).
- Supports per-user (no admin required) or machine-wide installation, plus optional start-minimized-to-tray autostart.
- Stores settings, downloaded models, and history safely in `%LOCALAPPDATA%\Murmur\Data` so upgrades never touch your data.

### Option 2: Portable ZIP (Zero Install / USB Friendly)
Download **`Murmur-vX.Y.Z-windows-x64-portable.zip`** (or the rolling **`nightly`** prerelease) from [GitHub Releases](https://github.com/anonyplus/Murmur/releases), extract anywhere, and run `murmur.exe`.
- Includes `portable.mode`, keeping 100% of settings, SQLite history, models, and audio strictly inside `.\Data\` beside `murmur.exe` (zero `%APPDATA%` or registry writes unless you enable **Launch at Windows sign-in**).
- Both Installer and Portable builds support **1-click in-app updates** across **Stable** and **Nightly** channels.

### Option 3: Microsoft WinGet
Every GitHub Release automatically builds and attaches validated WinGet 1.9.0 manifests (`Murmur-vX.Y.Z-winget-manifests.zip`).
- Once published to `microsoft/winget-pkgs`:
  ```powershell
  winget install anonyplus.Murmur
  ```
- Or install directly today from any release's extracted manifest folder:
  ```powershell
  winget install --manifest .\winget
  ```

### Option 4: Build from Source (Windows MSVC + Ninja)
See [CONTRIBUTING.md](CONTRIBUTING.md) for prerequisites (Rust stable 1.90+ and Visual Studio C++ Build Tools).

```powershell
git clone https://github.com/anonyplus/Murmur.git
cd Murmur

# Run unit tests
cargo test

# Build & assemble portable bundle into .\dist\Murmur-Portable\
powershell -NoProfile -ExecutionPolicy Bypass -File .\build-portable.ps1
```

---

## Supported Speech Engines (7 Families · 47 Variants)

| Engine Family | Backend | Live Streaming | Highlights |
| --- | --- | :---: | --- |
| **TinyASR** (18 language packs + `TinyLID`) | Pure-Rust AVX2 (`tinyasr`) | Yes | `~30–37 MB` per language pack, Silero VAD, automatic multi-language detection, native `ContextGraph` hotword boosting |
| **NVIDIA Parakeet** (6 variants) | GGUF AVX2 (`transcribe-cpp`) | Unified EN | Fast high-accuracy English & 25-language European TDT models (`110M`–`0.6B`, Q4/Q8) |
| **Cohere Transcribe** (5 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | High-accuracy Nano (`Q4/Q5/Q8`), `2.0 2B`, and Arabic specialist |
| **NVIDIA Canary** (5 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | Multilingual `180M Flash` / `1B v2` with Punctuation (`Pnc`), ITN, and Translate-to-English |
| **NVIDIA Nemotron** (4 variants) | GGUF AVX2 (`transcribe-cpp`) | Yes | Streaming 32-language & English cache-aware models (`Q4/Q8`) |
| **Moonshine Streaming** (3 variants) | GGUF AVX2 (`transcribe-cpp`) | Yes | Ultra-compact edge streaming (`Tiny`, `Small`, `Medium` Q8) |
| **OpenAI Whisper** (6 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | Classic multilingual fallback (`Tiny` through `Large v3 Turbo` Q4/Q8 + Translate-to-English) |
| **Custom Local Models (BYOM)** | Any `.gguf` or TinyASR `.tzf` | Auto-detected | Browse, paste a path, or drop models into `Data/models/custom/` — capabilities auto-detected without copying weights |
| **OpenAI-Compatible API** | Any `/v1/audio/transcriptions` HTTP API | Batch | Connect local/LAN servers (`whisper.cpp`, `speaches`, LocalAI) or cloud APIs (OpenAI, Groq) with optional Bearer key & connection tester |

---

## Controls & CLI Flags

| Shortcut / Action | Behavior |
| --- | --- |
| **`Ctrl+Space`** (Smart mode, default) | Tap to start hands-free & tap again to stop and keep; hold `>550 ms` for Push-to-Talk |
| **Hover Indicator → `■` (left) or click** | Stop dictation, keep transcript, and dismiss indicator |
| **Drag Indicator while recording** | Temporarily move it out of the way for the current transcript (resets to Appearance home anchor next time) |
| **Hover Indicator → `×` (right) or `Esc`** | Cancel and discard active recording |
| **Right-click Tray Icon** | Themed Dark/Light Liquid Glass menu (Start/Stop, Auto Language Detection toggle with `✓`, Open Dashboard, Quit) |

### CLI Flags
- `murmur.exe` — launch dashboard + system tray (closing the window minimizes to tray).
- `murmur.exe --minimized` / `--tray` — start silently in the system tray.
- `murmur.exe --portable` — force portable `.\Data\` storage beside the executable.
- `murmur.exe --verify-engines [report.txt]` — non-interactive local ASR smoke test.
- `murmur.exe --capture-demo [dir]` — render clean synthetic-data GPU UI captures.
- `murmur.exe --version` / `--help` — display version or CLI usage.

---

## Storage Layout (Portable vs. Installed)

| Mode | Detection | Data Directory |
| --- | --- | --- |
| **Portable** | `portable.mode` present, `--portable` passed, or writable folder without `.installed` | `.\Data\` next to `murmur.exe` |
| **Installed (Setup / WinGet)** | `.installed` present (written by Setup EXE) or read-only `Program Files` | `%LOCALAPPDATA%\Murmur\Data\` |

Inside `Data/`: `settings.json` (atomic writes), `murmur.db` (SQLite WAL), `models/`, `recordings/` (4:1 IMA-ADPCM WAV), and `logs/` (rolling 2 MB log).

---

## Contributing & Linux / macOS Roadmap

Murmur is designed for clean community pull requests — including **Linux (Wayland/X11)** and **macOS** support!
- Core audio (`cpal`), speech engines (`tinyasr` + `transcribe-cpp`), GPU UI (`rust-glass`), history, settings, and `LiveTyper`'s pure diff engine are already cross-platform.
- Read **[ARCHITECTURE.md](ARCHITECTURE.md)** for the complete module map and platform adapter checklist, and **[CONTRIBUTING.md](CONTRIBUTING.md)** for build commands and PR guidelines.

---

## Acknowledgments & License

Murmur builds on outstanding open-source work:
- [`dkaraush/tinyasr`](https://github.com/dkaraush/tinyasr) — Pure-Rust AVX2 streaming ASR, Silero VAD, `TinyLID`, and `ContextGraph` (`GPL-3.0-or-later`)
- [`MasterKPG/rust-glass`](https://github.com/MasterKPG/rust-glass) — GPU Liquid Glass UI framework in Rust
- [`transcribe-cpp`](https://crates.io/crates/transcribe-cpp) — Native AVX2 GGUF speech engine bindings
- [`handy-keys`](https://crates.io/crates/handy-keys) — Global shortcut handling

Licensed under the **GNU General Public License v3.0 or later** — see [LICENSE](LICENSE) for details.
