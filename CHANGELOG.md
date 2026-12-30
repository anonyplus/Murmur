# Changelog

All notable changes to **Murmur** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.3] - 2026-12-30

### Added
- **Simplified Guided Model Picker & Multilingual Routing (`src/ui/models_view/guide.rs`, `src/engine/mod.rs`, `src/catalog.rs`):** Added a clean **Recommended | Full catalog** switcher in **Models** powered by real accuracy-frontier rankings (`Top picks` | `Streaming` | `On stop`), **Fixed | Auto** language routing (with full 99-language Whisper support and Nemotron locale mapping), honest qualitative descriptions (zero hardware-specific millisecond claims), and clear **Multilingual** vs. per-language pack badges.
- **Fusion Brand Emblem (`build.rs`, `src/tray.rs`, `docs/images/logo.png`):** Fused Murmur's iconic dark refractive rainbow-wave glass pill with the crisp 3-bar asymmetric acoustic mark (`8 : 15 : 10.5`, wordless) consistently across the README emblem, Windows `.ico` PE icon, and system tray.
- **Editable, Pack-Structured Spoken Commands Studio (`src/commands.rs`, `src/ui/vocab_view.rs`):** Built 4 toggleable, individually customizable command packs (**Editing & Undo**, **Punctuation & Symbols**, **Formatting & Clinical**, **Arabic Commands**) plus unlimited user **Custom Command Packs** (macros, templates, snippets, and custom delete triggers). Added dynamic natural-language deletion (`"delete the last two words"`, `"delete last 3 words"`, Arabic `"احذف آخر ٣ كلمات"` / `"احذف اخر كلمتين"`) that strips the command phrase and deletes strictly the N preceding words, with contextual medical & negation guards (`"colon cancer"`, `"grace period"`, `"don't delete..."`).
- **Universal Custom Shortcuts + Type-to-Edit & Conflict Detection (`src/hotkey.rs`, `src/ui/settings_view.rs`):** Removed preset-only dropdown lock-in. Bind *any* shortcut up to 5 simultaneous keys (up to 4 modifiers + 1 key, modifier-only chords like `AltRight` / `Ctrl+Win`, F-keys, or `MouseX1`/`MouseX2`) via live **Record** or direct **Type** input (`Enter` to apply, `Esc` to cancel), with live OS/IDE/IME/Murmur + Win32 `RegisterHotKey` clash warnings and one-click **Default** reset (`Ctrl+Shift+Space` / `Ctrl+Alt+Space` conflict-free defaults).
- **Window + Browser Tab + UI Automation Editability Lock (`src/focus_lock.rs`):** Combines Win32 HWND/title checks with an off-thread MTA `IUIAutomation` editability probe so dictation pauses automatically instead of firing stray app shortcuts when clicking outside a textbox, never migrates across browser/Electron tabs, preserves same-tab dynamic title updates (Perplexity/Gmail/Windows Terminal), and prevents mid-paragraph catch-up splicing (using UTF-16 out-of-caret appends on native Win32 `Edit`/`RichEdit` and detached clipboard continuation on web editors).
- **Pixel-Exact Real Floating Indicator Preview & Live Status Chip (`src/overlay.rs`, `src/ui/settings_view.rs`):** Replaced the simplified Appearance preview with live renders from the actual `overlay::render_morphing_pill_bgra` shader at true `75%–150%` scale and Left/Center/Right anchor alignment, and added a configurable **Live status chip** (`Auto` | `Always` | `Off`) showing `"Working..."`, `"Typing..."`, `"Release Ctrl/Alt..."`, or `"Paused · tab changed"` while keeping the indicator visible until typing finishes.
- **No-Model Redirect Banner & Actionable Onboarding (`src/ui/models_view.rs`, `src/coordinator.rs`):** Trying to dictate with zero downloaded models surfaces Murmur straight to **Models** with a one-click **Download TinyASR EN (31 MB)** banner and clearer built-in vs. per-language pack explanations.
- **`studio-glass` `v0.3.0` Keyed Animations, 2D Anchor Grid & Spring Drawers:** Upgraded all 4 views to keyed `studio_*_id` controls, added the 2D gliding glass **Home position** selector (`studio_anchor_grid`), animated all expandable drawers with `studio_collapsible`, and added `View all` / `Show 300` / `Show less` pagination across both Built-in and Custom vocabulary pack editors.
- **Design Docs & Automated Release Notes:** Added [`docs/COMMUNITY-VOCAB-AND-PLUGINS.md`](docs/COMMUNITY-VOCAB-AND-PLUGINS.md) (design brainstorm only), wired `.github/workflows/release.yml` to publish matching `CHANGELOG.md` release notes automatically on every `v*` tag, and added a `CHANGELOG.md` item to `.github/PULL_REQUEST_TEMPLATE.md`.

### Fixed
- **Adaptive Floating Toast Readability (`src/overlay.rs`):** Added high-contrast adaptive frosted veils and matching dark/light ink colors (`toast_text_rgb`) so floating status & error toasts (e.g., `"No speech detected (check mic)"`) stay crisp over pure white, pure black, and busy mixed backgrounds alike.
- **4–14× Post-Seal Phrase Repetition Glitch (`src/live_typer.rs`):** Replaced the deadlocking `!awaiting_post_seal_speech` gate with monotonic `seal_epoch` tracking so post-edit streaming updates always advance `emitted_tail` instead of re-typing phrases repeatedly; also ensured words spoken right after a manual edit before Stop are never discarded.
- **Held `Ctrl`/`Alt`/`Win` Shortcut Leaks (`src/live_typer.rs`, `src/paste.rs`):** Guarded every 8-character micro-chunk and synthetic paste against physical modifier keys (aborting safely instead of firing `Ctrl+D`, `Ctrl+Backspace`, or `Ctrl+V` in terminals), re-verified focus after modifier waits, and enforced full window/tab locking in batch-paste mode too.
- **Live Streaming Spoken Delete & Streaming GGUF UI Deadlock (`src/engine/mod.rs`):** Combined `committed` + `tentative` before running `vocab.post_process()` so spoken commands work across stream boundaries, added auto-frozen anchor rollback for spoken deletes, coalesced queued audio chunks to eliminate stop lag, held bilingual live typing during the initial ~0.85 s `TinyLID` window, and split `EngineManager`'s GGUF lock from `EngineCache` so viewing **Models** while recording with streaming GGUF models never freezes the UI.
- **Auto-Updater Reliability & Rolling Nightly Detection (`src/updater.rs`, `src/ui/mod.rs`):** Fixed hidden-in-tray exit deadlock via direct clean teardown, added 4-hour periodic background checks and immediate action on switching to **Auto**, checked `asset.updated_at` so rolling `nightly` uploads aren't masked by frozen `release.published_at`, enforced fail-closed `SHA256SUMS.txt` verification, and hardened `apply_portable_update.ps1` with `-LiteralPath`, PID-exit verification, `logs/updater.log`, and `.bak` rollback on failure.
- **UI Consistency, Animations & Performance:** Fixed non-animating `Show floating indicator` toggle, raised `overlay.rs` `col_waves` table to `640 px` (fixing vanished waveforms at `150%` scale and wide previews), fixed responsive toolbar overflows at `760 px`–`960 px`, wired `Ctrl+Z`/`Ctrl+Y` in the History inline editor, fixed failed model downloads spinning at 60 FPS, removed boastful in-app copy, and pruned dead code/unused settings fields.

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
