# Changelog

All notable changes to **Murmur** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [0.2.1] - 2026-12-29

### Changed
- **Reorganized Settings into 4 Balanced Zero-Scroll Tabs:** Replaced the dense single-page toggle wall with centered editorial tabs (**`Dictation`** · **`Appearance`** · **`Privacy`** · **`System`**) featuring grouped translucent cards, hairline separators, inline chime preview, and a permanently visible bottom utility bar.

## [0.2.0] - 2026-12-29

### Added
- **In-App Self-Updater (`src/updater.rs`):** Check, download, cryptographically verify (`SHA256SUMS.txt`), and install updates directly from **Settings → Startup & Updates** — supports both **Installed (Inno Setup silent upgrade)** and **Portable (`Data/`-preserving ZIP swap)** modes.
- **Release Channel Selector (`Stable` | `Nightly`):** Switch between tagged stable releases and rolling nightly prereleases built automatically from `main`.
- **Auto-Update Modes (`Off` | `Notify` | `Auto`):** Choose manual-only checks (zero background network calls), quiet launch notifications, or automatic idle updates.
- **Launch at Windows Sign-In (`src/startup.rs`):** Pure Win32 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` toggle in Settings (zero admin privileges required, works for both Portable and Installed builds).
- **Automated Nightly Builds & Professional GitHub Automation:** Added `.github/workflows/nightly.yml`, `.github/dependabot.yml`, `.github/release.yml`, and curated repository labels.

## [0.1.0] - 2026-12-29

### Added
- Initial public open-source release of **Murmur** (`GPL-3.0-or-later`).
- Frameless Windows 11 native Liquid Glass dashboard (`rust-glass` 0.5.1, DirectX 12 `Quality::Full`), horizontal gliding glass top-nav pill, zero scrollbars, and 2-column Bento History grid with RTL support.
- 120 Hz-paced DXGI-refracting budding top-edge Siri pill with voice-reactive white-to-rainbow waves, lockstep anti-aliased toast typography, hover-only Stop/Discard controls, and screenshot bypass.
- Custom theme-matched Dark/Light Liquid Glass system tray popup menu.
- Concurrent-edit-safe & focus-switch-safe live Unicode textbox streaming (`LiveTyper`).
- Unified catalog of 7 offline speech engine families (47 verified models/packs): TinyASR + TinyLID, NVIDIA Parakeet, Cohere Transcribe, NVIDIA Canary, NVIDIA Nemotron, Moonshine Streaming, and OpenAI Whisper.
- Transparent open-source Vocabulary Packs (hotwords + exact spoken-to-written replacements).
- Granular **Storage & Privacy** toggles (`Save history` zero-trace mode and `Save audio recordings` text-only vs 4:1 IMA-ADPCM WAV).
- Dual Portable ZIP and Inno Setup Windows Installer + validated WinGet 1.9.0 manifests.
