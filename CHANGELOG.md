# Changelog

All notable changes to **Murmur** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- **Visual Color Palette Swatch Picker (Monochrome Black & White Default + 3 Accent Palettes):** Defaults to a crisp monochrome black-and-white studio glass palette (with dedicated Dark & Light modes), plus 3 additional color palettes selectable via visual swatches in **Settings → 02 Appearance** — synced across the GPU canvas, controls, DWM border, and Liquid Glass tray menu.
- **Bring Your Own Model (Local `.gguf` & TinyASR `.tzf`):** Browse with a native Windows file picker, paste a local file path, or drop files into `Data/models/custom/` right from the **Models** tab. Murmur auto-detects `transcribe-cpp` GGUF architectures/streaming capabilities and TinyASR `.tzf` languages without duplicating weight files on disk.

### Changed
- **Bespoke Studio Glass Design System & Custom Controls:** Replaced Apple-style oval toggles, marble sliders, pill-in-pill segmented bars, and rounded capsule buttons with Murmur's own studio-instrument controls — **chamfered glass rocker switches (`murmur_toggle`)**, **calibrated studio console faders (`murmur_slider`)**, **chamfered prism selectors (`murmur_segment`)**, **chamfered studio buttons (`murmur_button`)**, an **architectural top navigation deck** with a living **3-bar acoustic mark**, a palette-agnostic **Liquid Glass rainbow capsule wave** taskbar & tray icon, and **architectural split-rail Settings** (`01 Dictation` · `02 Appearance` · `03 Privacy` · `04 System`).
- **Defaulted Reduced Motion & Lag-Free Transitions:** Removed the redundant *Reduce motion* toggle and defaulted calm, overshoot-free critically-damped transitions everywhere; switched live windows to `Quality::Auto` adaptive 14 ms GPU frame pacing, eliminated unnecessary per-knob fullscreen backdrop copies, and removed per-frame History/Download allocations.

### Fixed
- **Windows 11 Taskbar Icon on `--tray` Launch:** Explicitly bind the embedded multi-res PE icon (`#1`) to `GCLP_HICON`, `GCLP_HICONSM`, and `WM_SETICON` (`ICON_BIG` & `ICON_SMALL`) on creation and tray restore so Windows never displays a blank default icon.
- **Floating Pill Monitor & DPI Centering:** Initialize `Per-Monitor V2` DPI awareness before creating the overlay window and center using `MonitorFromWindow` + `GetMonitorInfoW` on the active display.
- **Smooth Monotonic Pill Retract on Stop:** Switched close animation to an overdamped monotonic retract (`ζ = 1.18`) with clamped exit velocity and edge-clearance hide so the pill never bounces back onto the screen after clicking Stop.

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
