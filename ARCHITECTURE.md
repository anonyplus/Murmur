# Murmur Architecture Guide

Murmur is a **single native Rust binary** designed to feel instant, stay small (~11 MB), and keep every piece easy to understand. Whether you want to fix a UI bug, add a new speech model, or port Murmur to Linux or macOS, this guide walks through the **Front-End**, the **Back-End**, and **how they talk to each other**.

---

## 1. The Big Picture (From Microphone to Screen in <200 ms)

Here is what happens the moment you press your global shortcut (`Ctrl+Shift+Space` by default):

```mermaid
flowchart LR
    subgraph Input["1. Input & Triggers"]
        HK["Global Hotkey & Passive Observer<br/>src/hotkey.rs"]
        MIC["WASAPI Microphone + 16-Band FFT<br/>src/audio.rs"]
    end

    subgraph Core["2. Back-End Coordinator (Zero UI Lock)"]
        COORD["AppCore State Machine<br/>src/coordinator.rs"]
        ENG["EngineManager (7 Local Families + BYOM + API)<br/>src/engine/mod.rs"]
        VOCAB["Vocabulary, Editable Command Packs & Phonetic Rescue<br/>src/vocab.rs · src/commands.rs"]
        DB["SQLite WAL History + 4:1 ADPCM Audio<br/>src/history.rs · src/storage_audio.rs"]
    end

    subgraph Output["3. Front-End & Text Delivery"]
        TYPER["LiveTyper + UIA Focus Lock / Checked Paste<br/>src/live_typer.rs · src/focus_lock.rs · src/paste.rs"]
        OV["Floating Indicator (4 Styles + Refraction)<br/>src/overlay.rs · src/pill_capture.rs"]
        QN["Floating Quick Note Scratchpad<br/>src/quick_note.rs"]
        UI["Main Dashboard (wgpu GPU UI)<br/>src/ui/"]
        TRAY["Themed System Tray Menu<br/>src/tray.rs"]
    end

    HK -->|Press / Release / Manual Edit| COORD
    MIC -->|160 ms 16 kHz PCM chunks| ENG
    MIC -->|Live 16-band spectrum + RMS| OV
    COORD --> ENG
    ENG -->|Live & Final Text| VOCAB
    VOCAB --> TYPER
    VOCAB --> QN
    VOCAB --> DB
    COORD -->|Lock-free UiSnapshot + Waker| UI
    COORD --> TRAY
```

**Core design rule:** Audio recording, speech inference, HTTP downloads, and update checks **never run on the UI thread**. Every long operation runs on a dedicated worker thread and notifies the UI asynchronously via a lightweight `Waker`.

---

## 2. Back-End Layer (Audio, Engines, Vocabulary, Storage & OS Hooks)

### `src/coordinator.rs` — Central State Machine (`AppCore`)
- Owns the dictation lifecycle: `Idle → Recording → Transcribing → Pasting → Idle`.
- Handles **Smart** (tap vs. hold `>550 ms`), **Hold** (push-to-talk), and **Toggle** modes cleanly.
- Coordinates routing between **Live Textbox Streaming** (`LiveTyper`), **Fallback Clipboard Paste** (`paste.rs`), and the **Floating Quick Note** (`quick_note.rs`).
- Manages idle RAM unloading (`idle_unload_minutes`) so speech models drop back to `0 MB` in RAM automatically when not in use.

### `src/engine/` — Multi-Engine Speech Router (Zero Lock-In!)
Murmur is **not** tied to TinyASR. Every engine plugs into the same `EngineManager` trait/router and automatically shares the floating indicator, Quick Note, Vocabulary packs, spoken commands, and History:

| File | What It Runs | Streaming? | Vocabulary Support |
| --- | --- | :---: | --- |
| `src/engine/tinyasr_engine.rs` | Upstream pure-Rust AVX2 [`tinyasr`](https://github.com/dkaraush/tinyasr) (18 modular ~30–37 MB language packs + `TinyLID` auto language switching + Silero VAD). | Native streaming (`~190 ms` stop) | Top-64 `ContextGraph` decoder biasing + 100% local `vocab.rs` post-processing |
| `src/engine/gguf_engine.rs` | Native AVX2 [`transcribe-cpp`](https://crates.io/crates/transcribe-cpp) for **NVIDIA Parakeet**, **Cohere Transcribe**, **NVIDIA Canary**, **NVIDIA Nemotron**, **Moonshine Streaming**, **OpenAI Whisper**, and **Bring Your Own `.gguf`** files. | Native streaming on Parakeet EN, Nemotron & Moonshine; batch on others | Top-64 `RunOptions.vocabulary` decoder hint + model-native PnC/ITN/Translate + 100% local `vocab.rs` post-processing |
| `src/engine/api_engine.rs` | Any OpenAI-compatible `/v1/audio/transcriptions` server (local/LAN `whisper.cpp`, `speaches`, LocalAI, or cloud OpenAI/Groq). | Batch upload (16 kHz WAV) | Top-64 terms sent in API `prompt` + 100% local `vocab.rs` post-processing |

### `src/vocab.rs` & `src/commands.rs` — Deterministic Post-Processing, Domain Packs & Editable Commands (`< 0.2 ms`)
Runs right after *any* speech engine emits text (combining `committed` + `tentative` before post-processing during live streaming):
1. **Editable Spoken Command Packs (`src/commands.rs`, `DictationMode::Commands`):** 4 built-in packs (**Editing & Undo**, **Punctuation & Symbols**, **Formatting & Clinical**, **Arabic Commands**) plus unlimited custom macro packs, individual per-rule toggles, dynamic `"delete [the] last <N> words"` (EN & AR, strictly deleting preceding words), and contextual guards preventing medical/conversational false positives (`"colon cancer"`, `"grace period"`, `"don't delete..."`).
2. **Exact Rules (`spoken → written`):** Single-pass `O(N)` word-boundary phrase engine (handles both user standalone rules and all enabled Built-in / Custom packs).
3. **Canonical Casing & Smart Phonetic Rescue (`VocabBiasMode::Smart`):** Repairs sound-alike errors on specialized clinical/technical terms (e.g. `"metaprolol"` → `"metoprolol"`, `"choly cystectomy"` → `"cholecystectomy"`) while protecting common dictionary words from false positives.
4. **Non-Destructive Pack Overrides:** The 6 built-in compressed lexicons (`4,290+` terms · `381+` rules) live compressed in the binary (`flate2`); user additions/exclusions are stored as minimal JSON diffs (`BuiltinPackOverride`), so **Restore Defaults** and JSON export/import stay instantaneous.

### `src/live_typer.rs`, `src/focus_lock.rs` & `src/paste.rs` — Focus-Locked & Modifier-Safe Text Delivery
- **Pure Diff Engine (`live_typer.rs`):** Computes minimal longest-common-prefix backspaces + Unicode suffix insertions (`compute_lcp_diff`) using monotonic `seal_epoch` tracking, word n-gram boundary anchoring (`locate_anchor_end`), 200 ms anti-churn tentative backspace damping for heavy web editors (Perplexity/Lexical/Notion), fast single-paste finalization for large bursts, and automatic anchor rollback when spoken delete commands shorten text across an auto-frozen prefix.
- **Window + Browser Tab + UI Automation Editability Lock (`focus_lock.rs`):** Locks onto the target window `HWND`, normalized browser/Electron tab title, child focus `HWND`, and off-thread MTA `IUIAutomation` editability classification (blocking non-editable webpages/buttons while allowing dynamic same-tab title updates in Perplexity/Gmail/Windows Terminal). Applies to both live streaming and batch paste.
- **Modifier Safety & Mid-Paragraph Caret Protection:** Guards every 8-character micro-chunk and synthetic paste against held `Ctrl`/`Alt`/`Win` keys (never firing accidental app shortcuts or `Ctrl+V` in terminals). Moving the cursor mid-paragraph switches native Win32 `Edit`/`RichEdit` controls to UTF-16 out-of-caret appends (`EM_SETSEL`/`EM_REPLACESEL`) and detaches web/Electron sessions cleanly to background continuation + clipboard.

### `src/hotkey.rs` — Universal Shortcuts & Passive Observer
- Uses `handy-keys` for blocking global hotkeys (Global Dictation, Quick Note, and recording-only `Escape` cancel).
- Interactive **Shortcut Recorder (`capture_next_hotkey`)** waits cleanly through modifier holds (`Ctrl+Alt+Shift+...`), streams live held-key previews to the UI, and commits on any non-modifier key (or modifier-only chord release).
- Passive Win32 observer detects `Win+Shift+S` / `PrintScreen` in `<0.05 ms` (to coordinate screenshot visibility) and manual typing/clicks while recording.

### `src/audio.rs` — Low-Latency Capture, FFT & Chimes
- `cpal` captures microphone audio and resamples lock-free to 16 kHz mono PCM.
- Runs a 512-point Hann FFT (`rustfft`) to feed real-time 16-band energy + RMS to the floating indicator waveform.
- `rodio` plays synthesized start/stop chimes and saved History recordings.

### `src/history.rs` & `src/storage_audio.rs` — Durable SQLite WAL, Fuzzy Search & 5s Undo
- Stores transcripts in bundled SQLite (`rusqlite`, `journal_mode = WAL`, `synchronous = FULL`, immediate WAL checkpoints so stars and inline edits always survive restarts).
- Encodes optional audio clips in pure-Rust **4:1 IMA-ADPCM WAV** (`~486 KB/min`, playable in any standard media player).
- **Typo-Tolerant Search (`matches_history_query` & `find_search_match_ranges`):** Supports exact Unicode/Arabic substring matches plus 1-edit Damerau-Levenshtein matching on ASCII words ≥ 4 chars (e.g., `"clothse"` finds and highlights `"clothes"`).
- **Reversible Deletions (`delete_reversible` / `delete_all_unstarred_reversible`):** Deletes SQLite rows while holding audio files on disk during the 5-second Undo window so clicking **Undo** restores text, timestamps, and playable audio losslessly. Starred rows (`starred = 1`) are protected from `Clear all` and retention pruning.

### `src/portable.rs`, `src/startup.rs`, `src/updater.rs`, `src/catalog.rs`
- **Storage Detection (`portable.rs`):** Portable (`.\Data\`) when `portable.mode` or `--portable` is present; Installed (`%LOCALAPPDATA%\Murmur\Data\`) when `.installed` is present or directory is read-only. Single-instance Win32 mutex wakes an existing tray instance instead of spawning duplicates.
- **Startup (`startup.rs`):** Pure Win32 `HKCU\...\Run` entry launching `"murmur.exe" --tray` (zero admin rights).
- **Self-Updater (`updater.rs`):** Queries GitHub Releases (`Stable` or rolling `Nightly`), compares commit SHAs + RFC-3339 `published_at` timestamps against compile-time `MURMUR_BUILD_EPOCH` (so Nightly never downgrades a newer Stable or local build), verifies downloads against `SHA256SUMS.txt`, and performs either an Inno Setup silent upgrade or a `Data/`-preserving Portable ZIP swap.

---

## 3. Front-End Layer (GPU Dashboard, Indicator, Quick Note & Tray)

### `src/ui/` & [`studio-glass`](https://github.com/anonyplus/studio-glass) — Main Frameless GPU Dashboard (`wgpu` + `winit`)
- **Reusable Component Crate (`studio-glass` `v0.3.0`):** All core desktop controls live in the standalone open-source crate [`anonyplus/studio-glass`](https://github.com/anonyplus/studio-glass) — standardized `30 px` height and `6 px` chamfers across keyed animated controls (`studio_button_id`, `studio_toggle_id`, `studio_slider_id`, `studio_segment_id`, `studio_picker_id`), 2D gliding glass anchor selector (`studio_anchor_grid`), spring drawers (`studio_collapsible`), `studio_search_input`, `studio_text_input`, `studio_password_input`, `studio_info_button`, `top_glass_nav`, `split_rail_item`, `studio_surface_id` (`Order::Background` exact-height backing), `centered_workspace`, `silent_scroll`, `studio_confirm_bar`, and `draw_undo_toast_bar`.
- **`src/ui/mod.rs`:** Frameless Windows 11 rounded window (`DwmSetWindowAttribute`), native 8-edge resize + maximize/restore subclass (`WM_NCHITTEST` / `WM_GETMINMAXINFO`), fast non-blocking boot (loads initial 48 history items immediately and computes recursive disk stats off-thread), top navigation bar, `⋯` App Menu, smart `×` / `Ctrl+Click ×` / `Ctrl+Q` close logic, and `System | Dark | Light` theme sync.
- **`src/ui/history_view.rs`:** Centered responsive workspace (`<= 1380 px`), three synced layouts (**Grid**, **List**, **Compact**), pixel-accurate search highlighting via `TextLayout::caret`, inline multi-line editing (`Ctrl+Z`/`Ctrl+Y`/`Ctrl+S`), RTL detection, audio playback, Re-run, Star, `Clean up`, and inline `Clear all` confirmation followed by a 5-second lossless Undo bar.
- **`src/ui/models_view.rs`:** Centered `1320 px` workspace with responsive 2-column grids on wide/maximized windows (BYOM + OpenAI API side-by-side; 6 GGUF families in a 2-column matrix), zero per-frame filesystem scanning, `TinyLID` controls, and live download progress.
- **`src/ui/vocab_view.rs`:** Centered `1320 px` workspace with progressive disclosure (`?` info toggle, hover tooltips, collapsible Spoken Commands cheat sheet), pixel-aligned `30 px` chamfered search/inputs, responsive `2 → 3 → 4` column unified Built-in + Custom pack grid, inline Pack Editor (`Save as Custom`, `Restore Defaults`, JSON Import/Export), and personal overrides.
- **`src/ui/settings_view.rs`:** Split-rail 4-section Preferences (`01 Dictation`, `02 Appearance`, `03 Privacy`, `04 System`) with live optical & indicator preview, universal shortcut recorders, Quick Note appearance controls, and SHA-256 updater card.

### `src/overlay.rs` & `src/pill_capture.rs` — Floating Dictation Indicator
- Borderless topmost `WS_EX_NOACTIVATE` layered Win32 window (never steals focus from your active textbox) with locked monitor bounds, `WM_WINDOWPOSCHANGING` + post-drag `HWND_TOPMOST` enforcement (never slips behind windows), and same-session drag position retention across `Ctrl+Space` pauses inside the same target window.
- Renders 4 scalable styles (**Capsule**, **Mini Bar**, flush-bezel **Notch**, **Orb**) at `75%–150%` scale with DWM-VSync-paced (`DwmFlush`) live desktop refraction (`IDXGIOutputDuplication`), voice-reactive 5-ribbon spectral waveform, smooth in-place fade when closing while dragged away, hover-only **Stop (`■`)** / **Discard (`×`)** controls, and optional `WDA_EXCLUDEFROMCAPTURE` screenshot hiding.

### `src/quick_note.rs` & `src/tray.rs` — Native Win32 Auxiliary Surfaces
- **Quick Note (`src/quick_note.rs`):** Pure Win32 layered floating scratchpad synced to Murmur's active Dark/Light mode and color palette, with customizable opacity (`68%–100%`), corner radius (`Crisp` / `Rounded` / `Extra`), font size, `Always on top`, RTL support, `Ctrl+Z`/`Ctrl+Y`, persistent Star, and Record/Stop.
- **System Tray (`src/tray.rs`):** Dedicated Win32 message thread with dynamic status icon and theme-matched custom popup menu (zero OS-white flicker in Dark Mode).

---

## 4. How Front-End & Back-End Stay Synced (Zero UI Freezes)

| Boundary | Mechanism | Why It Stays Fast |
| --- | --- | --- |
| Coordinator → Dashboard | `Arc<AppCore>` + `UiSnapshot` + `rust_glass::Waker` | Dashboard only repaints on state changes, animations, or user input (0% idle GPU/CPU). |
| Dashboard → Settings | Immediate atomic save on toggles; 250 ms debounced save on continuous sliders | Dragging faders stays locked at 120 FPS with zero disk I/O jitter. |
| Audio Thread → Floating Indicator | Lock-free `OverlayShared` mutex (16 floats + RMS) | Zero allocations on audio callback; indicator paces itself to DWM VSync. |
| Background Workers → UI | Dedicated named threads (`model-dl`, `updater`, `api-test`, `hotkey-capture`, `asr-live`) | Network, disk, and inference never block window drag, scroll, or clicks. |

---

## 5. Build Pipeline & GitHub Cloud Builds

- **Fast local iteration (~90s):** `.\build-portable.ps1 -Fast` (Thin-LTO + parallel codegen units).
- **Release local build (~11 MB binary):** `.\build-portable.ps1` (Fat-LTO `opt-level = "s"`, `tinyasr` pinned to `opt-level = 3`).
- **GitHub Actions Cloud Builds (zero local CPU required):**
  - `.github/workflows/ci.yml` — Runs `cargo test` + `cargo clippy --all-targets -- -D warnings` on every PR/push, **and** supports manual **`workflow_dispatch`** (`build_portable: true`) to compile and upload a ready-to-download Windows x64 Portable ZIP right on GitHub's `windows-latest` runners!
  - `.github/workflows/nightly.yml` — Rolling daily builds published to the `nightly` prerelease tag.
  - `.github/workflows/release.yml` — Triggered by `v*` tags; compiles Portable ZIP, Inno Setup Installer EXE, `SHA256SUMS.txt`, and Microsoft WinGet 1.9.0 manifests automatically.

---

## 6. Cross-Platform Porting Checklist (Linux & macOS)

The entire core (`coordinator.rs`, `audio.rs`, `engine/`, `catalog.rs`, `vocab.rs`, `history.rs`, `storage_audio.rs`, `settings.rs`, `ui/*_view.rs`, and `live_typer.rs`'s diff engine) is already OS-agnostic. Community PRs for Linux or macOS only need thin adapters in:

1. `src/portable.rs` — XDG paths are already wired; add a Unix socket/flock `SingleInstanceGuard`.
2. `src/hotkey.rs` — X11 (`handy-keys`), Wayland (`org.freedesktop.portal.GlobalShortcuts`), or macOS `CGEventTap`.
3. `src/live_typer.rs` & `src/paste.rs` — `wtype`/`ydotool` (Wayland), X11 `XTest`, or macOS `CGEventKeyboardSetUnicodeString`.
4. `src/overlay.rs` — Wayland `zwlr_layer_shell_v1` or macOS `NSPanel` (`nonactivatingPanel`).
5. `src/tray.rs` & `src/startup.rs` — `ksni` / `tray-icon` + `~/.config/autostart/murmur.desktop` or macOS `LaunchAgents`.

See also **[docs/DICTATION-FEATURES-AND-ARCHITECTURE.md](docs/DICTATION-FEATURES-AND-ARCHITECTURE.md)** for deeper competitive research and spoken-command design rationale.
