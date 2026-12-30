# Changelog

All notable changes to **Murmur** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- An opt-in DirectComposition renderer for the floating indicator on Windows. Enable it with the Cargo feature `gpu-indicator`.

### Changed

- Studio Glass 0.3.2 makes the entire shortcut control start recording. Select **Type keys** to enter names manually.
- Updated the Windows, audio engine, database, tray, synchronization and hashing dependencies.

### Fixed

- Removed Quick Note’s permanent scrollbar and overlapping window borders. Precision wheel scrolling respects the Windows line or page setting.

- Restored animated sections and language badges in the full model catalog.
- Auto now checks the language before live transcription starts with a built-in GGUF model. An uncertain switch can take up to two seconds of audio to confirm. If confidence stays low, Murmur keeps the selected fallback language. Fixed mode starts immediately.

## [0.3.3] - 2026-12-30

### Added
- **Model recommendations.** Choose a language and compare Top picks, Streaming and On stop. The guide shows benchmark error rates and language coverage. Fixed keeps one language. Auto uses TinyLID to switch between supported languages. Full catalog keeps installed models visible and offers Show all for other variants.
- **Portable imports.** Add a local GGUF or TinyASR file to copy it into `Data/models/custom/` in the background. You can also link an external file in place. Removing a link preserves the original file.
- **Spoken commands.** Edit four built-in command packs or make your own. In English and Arabic, a command such as “delete the last two words” removes the words immediately before it, including across live transcription updates.
- **Custom shortcuts.** Record or type a combination of up to five simultaneous keys. Murmur warns about common conflicts and shortcuts Windows reports as registered. Some app-specific bindings can still overlap.

### Changed
- New default shortcuts are `Ctrl+Shift+Space` for dictation and `Ctrl+Alt+Space` for Quick Note. Use **Default** in Settings to restore them.
- Appearance now previews the actual recording indicator, including scale, position and status text. The app and tray use a new three-bar emblem with the indicator’s colored waves.
- When no model is ready, Murmur opens Models with a quick download option. Vocabulary editors now paginate long custom packs.

### Fixed
- Dictation pauses if the target changes or a held modifier could turn text into a shortcut. This also applies to pasting a completed transcript.
- Fixed repeated phrases after a pause, missing text after manual edits and a freeze when opening Models during GGUF streaming.
- Floating messages adjust their text and glass background for readability on light and dark screens.
- The updater checks every four hours, handles installations while hidden in the tray and uses asset timestamps for rolling nightly builds. It rejects downloads without a matching checksum.

See [the model guide](https://github.com/anonyplus/Murmur/blob/v0.3.3/docs/model-guide.md) and the changes in [#14](https://github.com/anonyplus/Murmur/pull/14) and [#15](https://github.com/anonyplus/Murmur/pull/15).

## [0.3.2] - 2026-12-29

### Added
- **Standalone Open-Source Rust UI Component Library ([`anonyplus/studio-glass`](https://github.com/anonyplus/studio-glass) `v0.1.0`):** Extracted Murmur's reusable architectural desktop UI controls (`studio_button`, `studio_toggle`, `studio_slider`, `studio_segment`, `studio_picker`, `studio_search_input`, `studio_text_input`, `studio_password_input`, `studio_info_button`, `studio_badge`, `top_glass_nav`, `split_rail_item`, `studio_surface_id`, `centered_workspace`, `silent_scroll`, `studio_confirm_bar`, `draw_undo_toast_bar`, and 4 Dark/Light palettes) into an independent MIT/Apache-2.0 crate with high-DPI component preview renders, slashing over 2,600 lines of duplicated UI code from `src/ui/mod.rs`.
- **Inline `Clear all` Confirmation (With 5-Second Undo Retained):** Clicking **Clear all** in History now shows a non-blocking inline confirmation bar stating exact unstarred and protected-starred counts before deleting, while preserving the 5-second lossless Undo popup afterward.
- **Responsive Maximized Layouts & Progressive-Disclosure Vocabulary UI:**
  - Centered workspaces (`1320 px` for Models & Vocabulary, `1380 px` for History) prevent cards from stretching across wide/maximized screens.
  - **Vocabulary:** Replaced the permanent 3-column top guide and verbose caption blocks with a compact **`?` Info toggle** and hover tooltips, fixed the search bar to a pixel-aligned `30 px` chamfered `studio_search_input` with zero clipped placeholder text, and scaled the unified Pack grid across **2 → 3 → 4 columns** when maximized.
  - **Models:** Arranged **Custom Local Models (BYOM)** + **OpenAI-Compatible API** side-by-side and all 6 **GGUF Engine Families** in a balanced **2-column grid** on wide/maximized screens.

### Changed
- **License Updated to `AGPL-3.0-or-later`:** Switched Murmur's license from `GPL-3.0-or-later` to **GNU Affero General Public License v3.0 or later** across `LICENSE`, `Cargo.toml`, `README.md`, `CONTRIBUTING.md`, and WinGet manifest metadata (compatible with `tinyasr` via GPLv3/AGPLv3 §13).

### Fixed
- **Nightly Updater Downgrade Protection:** `build.rs` now embeds compile-time `MURMUR_BUILD_EPOCH` and `src/updater.rs` parses RFC-3339 `published_at` timestamps — selecting **Nightly** will never offer or install a stale nightly prerelease built before the current build or before the latest Stable release.
- **Faster Startup Time:** Made `QuickNoteWindow::spawn` non-blocking, deferred recursive `HistoryStore::stats()` & full history loading off the boot thread (rendering initial rows immediately), memoized MSAA icon rendering (`render_orb_rgba`), deferred secondary tray status icon rendering off startup, and removed per-frame `discover_dropped_custom_models` disk scanning in Models.
- **Zero-Lag Typing & Window Switching:** Decoupled `WH_KEYBOARD_LL` / `WH_MOUSE_LL` `UserManualEdit` callbacks onto a non-blocking channel worker thread, released `LiveTyper`'s mutex before Win32 `SendInput`, and removed synchronous per-keystroke disk logging.
- **Floating Indicator Z-Order & Same-Session Drag Retention:** Locked monitor bounds on open, enforced `HWND_TOPMOST` across `WM_WINDOWPOSCHANGING`, post-drag `WM_LBUTTONUP`, recording/transcribing transitions, and a 350 ms watchdog so the indicator never slips behind windows; preserved dragged positions across `Ctrl+Space` pause/resume cycles inside the same target window (up to 90 s idle) and faded smoothly in place when closing away from the screen edge.
- **Toggle Switch Convention & App-Wide UI Consistency:** Removed the duplicate vertical grip bar on the toggle actuator so switches show a single unambiguous convention (`|` ON on track, `○` OFF on track, clean smooth bevelled crystal cap) and standardized all toolbar inputs, buttons, keycaps, segments, and pickers to `30 px` height / `6 px` chamfer.

## [0.3.1] - 2026-12-29

### Added
- **Universal Custom Shortcut Recorder (Global & Quick Note):** Click **Record** on either shortcut in **Settings → 01 Dictation** to bind *any* key combination (multi-modifier + key, function keys `F1–F12`, or modifier-only chords) with live held-key readout, conflict checks, `Esc` cancel, and a compact **Presets** picker (plus **Disable** for Quick Note).
- **History Display Layouts (`Grid` | `List` | `Compact`), Search Highlighting & 5-Second Lossless Undo:**
  - Switch seamlessly between **Grid** (responsive 1–4 column cards), **List** (centered editorial stream), and **Compact** (single-line scannable rows) directly from the History bar or **Settings → 02 Appearance**.
  - Searching History highlights matched words right inside cards — including **1-edit typo tolerance** (e.g., searching `"clothse"` finds and highlights `"clothes"`).
  - Added **Clear all** to delete all unstarred transcripts at once while **always protecting starred notes**, backed by a floating **5-second Undo popup** with a live countdown bar that restores both text and audio losslessly.
- **Customizable Floating Indicator Size (`75%–150%`) & Global Animation Speed (`0.5×–2.0×`):** Scale Capsule, Mini Bar, Notch, or Orb sizing dynamically and tune spring/waveform animation speed across the entire app in **02 Appearance** (reflected live in the preview).
- **Redesigned Studio Quick Note + Appearance Controls:** Quick Note now matches all 4 Murmur palettes in Dark/Light with the animated 3-bar acoustic mark, subtle layered translucency (`68%–100%`), selectable corner roundness (`Crisp` / `Rounded` / `Extra`), editor font size (`Compact` / `Normal` / `Large`), and an `Always on top` toggle inside **02 Appearance**.
- **Unified Searchable Vocabulary Packs:** Combined Built-in and Custom packs into one clean filterable gallery — searching now filters **both** built-in packs (with live match counts) and custom packs, with inline editing, **Save as Custom**, **Restore Defaults**, and JSON import/export.
- **Top-Bar `⋯` App Menu & Standard Window Close Convention (`×`, `Ctrl+Click ×`, `Ctrl+Q`):** Moved **Hide to Tray** and **Quit Murmur** out of the bottom-left Settings rail into a clean top-right `⋯` popover menu, added an explicit **Window close button (`×`)** preference (`Hide to Tray` | `Quit Immediately`) in **04 System**, and wired **`Ctrl+Click ×`** to invert the default action on demand.
- **GitHub Actions Cloud Portable Builder & `-Fast` Local Builds:** Added on-demand `workflow_dispatch` cloud Portable ZIP builds to `.github/workflows/ci.yml` and a `-Fast` Thin-LTO flag to `build-portable.ps1`.

### Fixed
- **Dropdown Picker Selection Bug (`murmur_picker`):** Fixed a hit-test registration order bug where the popup backdrop intercepted clicks on every row after index 0 (preventing selection of non-first items in TinyASR and other expandable pickers).
- **App-Wide 1-Frame Layout Glitches:** Replaced wrapping `horizontal_centered` rows with fixed-height single-pass `studio_row` / `pref_row`, constant-width dynamic action buttons (`murmur_button_min_w`), and `Order::Background` card backings across Settings, Models, Vocabulary, and History — eliminating millisecond glitches when switching shortcuts, toggling the indicator, checking for updates, or clicking **Edit** on packs/notes.
- **Manual Update Check Feedback:** Clicking **Check for Updates** now holds a smooth `320 ms` minimum checking state and always displays an explicit confirmation toast (`Up to date` or error details).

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
