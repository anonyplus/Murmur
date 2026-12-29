# Changelog

All notable changes to **Murmur** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.0] - 2026-12-29

### Added
- **Floating Quick Note / Scratchpad Mode (`Ctrl+Alt+Space`, configurable):** Dedicated always-on-top draggable & resizable Liquid Glass scratchpad window that streams dictation directly into an editable note (with automatic Arabic RTL / English LTR alignment, multi-level `Ctrl+Z` / `Ctrl+Y` undo/redo, persistent Star synced to SQLite History, one-click Copy, Clear, and Record/Stop) without injecting keystrokes into external windows.
- **Inline History Editing, Undo/Redo, Persistent Starring & Unlimited Storage Alert:** Click **Edit** on any saved History card to edit transcripts inline with multi-level Undo/Redo (`Ctrl+Z` / `Ctrl+Y`), backed by SQLite `synchronous = FULL` + immediate WAL checkpointing so stars and edits reliably survive restarts. Retention now defaults to **Unlimited (Keep all)** with a configurable soft storage alert (`Off` / `250 MB` / `500 MB` / `1 GB` / `2 GB`) recommending safe cleanup of unstarred entries older than 30 days while always protecting starred notes.
- **Editable Built-In Vocabulary Presets, JSON Import/Export, Spoken Commands & Bias Modes:**
  - Every built-in compressed lexicon pack (`4,290` terms · `381` rules across Medical, Engineering, Science, Finance, Arabic & European) can now be customized non-destructively (add/remove terms & rules, reset to defaults, clone to a custom pack, and **Import / Export** `.json` presets).
  - Added **`DictationMode`** (**`Natural` | `Commands` | `Literal`**) with EN & AR spoken punctuation, clinical formatting (`"120 over 80" → 120/80`, `"37 point 5" → 37.5`), `"new line"` / `"new paragraph"`, and `"scratch that"` clause undo — plus **`VocabBiasMode`** (**`Smart` | `Fixed` | `Off`**) and a clearer 3-step *How Vocabulary Boosts Accuracy* guide.
- **4 Selectable Floating Indicator Styles, Flush Bezel-Welded Notch & 6-Point Home Anchor:** Choose between **`Capsule`**, **`Mini Bar`**, **`Notch`** (now genuinely budding flush off the top/bottom monitor bezel with concave liquid shoulders), and **`Orb`** anchored at any of 6 screen positions (`Top/Bottom` × `Left/Center/Right`) in **Settings → 02 Appearance**. Dragging the indicator while speaking moves it temporarily for that transcript only and returns to your home position next time.
- **Screenshot & Screen-Share Privacy Toggle:** Added **Hide indicator from screenshots & screen shares** (`WDA_EXCLUDEFROMCAPTURE`) in **02 Appearance**, plus an immediate off-switch when disabling the indicator.
- **OpenAI-Compatible API Mode & Bring Your Own Model (BYOM):** Connect local/LAN servers (`whisper.cpp`, `speaches`, LocalAI) or cloud `/v1/audio/transcriptions` endpoints in **Models** with connection testing, or load local `.gguf` and TinyASR `.tzf` files via native Windows picker or `Data/models/custom/`.
- **Resizable & Full-Window Maximizable Frameless Dashboard:** Added native Windows 11 8-edge resizing, **Maximize / Restore (`□`)** button, top-bar double-click maximize, work-area clamping, responsive 1–4 column History Bento grid, live **`System | Dark | Light`** Windows theme tracking (`AppsUseLightTheme` + `WM_SETTINGCHANGE`), and 4 visual color palettes (Monochrome default).
- **Live Interactive Appearance Preview:** Faithful side-by-side GPU `rust-glass` optical preview and animated indicator style preview (matching the live flowing pearlescent-to-rainbow waves and bezel-welded Notch) directly above `Glass frost` and `Liquid stretch` in **02 Appearance**.
- **Launch on Startup (in Tray) in System Tray Menu & Settings:** Added a live checkmark-synced **`Launch on Startup (Tray)`** toggle directly inside the custom Liquid Glass tray right-click menu alongside **Settings → 04 System**.
- **Competitive Dictation Feature & Systems Architecture Guide:** Added [`docs/DICTATION-FEATURES-AND-ARCHITECTURE.md`](docs/DICTATION-FEATURES-AND-ARCHITECTURE.md) analyzing 12 dictation platforms, spoken command disambiguation, Smart vs. Fixed biasing, and the Front-End vs. Model/Back-End architecture boundary.

### Changed
- **Gliding Liquid Glass Picker (`murmur_picker`):** Replaced sluggish pop-out `ComboBox` menus across Models & Settings with a crisp top-nav-style gliding Liquid Glass picker with keyboard navigation and zero-scrollbar wheel scrolling.
- **Instant Streaming Stop (~190 ms vs full-clip re-decode):** Streaming workers (`TinyASR` & streaming GGUF) now finalize their active decoder tail directly instead of re-decoding the entire recording from `t=0`.
- **Base-Up Size & Dependency Optimization (~40% Smaller):** Replaced `enigo` with pure Win32 `SendInput`, trimmed `chrono` features, pruned unused Xeon-only and VC++ CRT DLLs (`21 → 12` runtime DLLs), and enabled Fat-LTO `opt-level = "s"` (keeping `tinyasr` at `opt-level = 3`).
- **Zero-Glitch Card Backings & Bespoke Studio Glass Controls:** Moved `subtle_surface` card backings onto a dedicated `Order::Background` layer painted *after* measuring exact content bounds (eliminating 1-frame expand/collapse border glitches when clicking **Options** under model cards), stabilized header button widths, and refined chamfered rocker switches, studio faders, prism selectors, and DWM-VSync-synced DXGI refraction.

### Fixed
- **Locked-Anchor Live Typing & Zero-Stall Long Paragraphs:** Tabbing away to another window buffers silently without injecting into the new window and resumes cleanly on the original textbox; switched TinyASR live sessions to `low_cpu: true` (`beam = 1` mid-sentence / `beam = 4` sentence commits & stop) to prevent RTF throttling stalls, and added back-off n-gram boundary anchoring + self-healing watchdog in `LiveTyper`.
- **Windows Taskbar Icon on Both MSVC & GNU Toolchains:** Embeds the multi-res rainbow glass capsule PE icon via `rc.exe` (MSVC) and `windres` (GNU), plus a runtime `CreateIconFromResourceEx` fallback bound to `GCLP_HICON`/`WM_SETICON`.
- **Per-Monitor V2 DPI Centering & Monotonic Indicator Retract:** Exact physical-pixel positioning across scaled monitors and bounce-free overdamped retract on stop.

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
