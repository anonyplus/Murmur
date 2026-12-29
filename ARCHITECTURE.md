# Architecture & Cross-Platform Porting Guide

Murmur is intentionally structured as a **small, readable, pure-Rust binary** with clear separation between the **cross-platform core** (audio capture, speech engines, SQLite history, vocabulary biasing, GPU dashboard UI) and **OS integration adapters** (floating glass pill, global hotkeys, live typing, tray popup).

This guide is designed so contributors can understand the whole codebase in minutes — and so future **Linux (Wayland/X11)** and **macOS** pull requests can slot in cleanly without rewriting core logic.

---

## High-Level Data Flow

```mermaid
flowchart LR
    HK["Global Hotkey & Passive Input Observer<br/>(src/hotkey.rs)"] -->|Press / Release / Manual Edit| COORD["AppCore State Machine<br/>(src/coordinator.rs)"]
    AUDIO["Audio Recorder + 16-Band FFT<br/>(src/audio.rs — cpal + rustfft)"] -->|160 ms 16 kHz PCM chunks| STREAM["Live ASR Worker<br/>(TinyASR / transcribe-cpp)"]
    AUDIO -->|16-band spectrum + RMS| PILL["60 FPS Refractive Siri Pill<br/>(src/overlay.rs + src/pill_capture.rs)"]
    STREAM -->|Incremental text| TYPER["LiveTyper Anchored Streamer<br/>(src/live_typer.rs)"]
    STREAM -->|Final transcript| VOCAB["Vocabulary & Replacement Pipeline<br/>(src/vocab.rs)"]
    VOCAB --> HIST["SQLite WAL + IMA-ADPCM Storage<br/>(src/history.rs + src/storage_audio.rs)"]
    COORD --> UI["Liquid Glass Dashboard<br/>(src/ui/ — rust-glass wgpu)"]
    COORD --> TRAY["Themed Tray Controller<br/>(src/tray.rs)"]
```

---

## Module Map

### 1. Cross-Platform Core (Already OS-Agnostic)

| Module | Responsibility | Notes for Linux / macOS PRs |
| --- | --- | --- |
| `src/coordinator.rs` | Dictation lifecycle (`Idle → Starting → Listening → Transcribing → Pasting`), Smart/Hold/Toggle trigger state machine, cancel teardown, idle VRAM/RAM unloading. | **Zero Win32 code.** Works as-is on all OSes. |
| `src/audio.rs` | Low-latency microphone capture (`cpal`), zero-allocation resampling to 16 kHz mono, 512-point Hann FFT (`rustfft`), iOS-style chimes & history playback (`rodio`). | **Cross-platform** (`cpal` supports ALSA/PipeWire/JACK on Linux, CoreAudio on macOS). |
| `src/engine/` | Unified speech engine manager: `tinyasr_engine.rs` (pure-Rust streaming + Silero VAD + `TinyLID` + `ContextGraph`), `gguf_engine.rs` (`transcribe-cpp` AVX2/NEON GGUF models). | **Cross-platform.** `build.rs` already stages `.dll`, `.so`, and `.dylib` runtime libs. |
| `src/catalog.rs` | Declarative catalog of 7 model families (47 verified models/language packs), Hugging Face URLs, and SHA-256 checksums. | Pure data + unit tests. Easy PR target for adding new models! |
| `src/vocab.rs` | Custom Vocabulary Packs (hotwords + exact `spoken → written` replacements) and optional starter templates. | Pure Rust + `serde`. |
| `src/history.rs` & `src/storage_audio.rs` | SQLite WAL history database (`rusqlite` bundled) + pure-Rust 4:1 IMA-ADPCM WAV codec + retention pruning (protecting starred items). | Pure Rust, zero external codecs. |
| `src/settings.rs` | Persistent JSON settings with backward-compatible defaults and atomic writes. | Pure Rust + `serde`. |
| `src/ui/` | Frameless GPU Liquid Glass dashboard (`rust-glass` 0.5.1 over `wgpu` + `winit`): `history_view.rs`, `models_view.rs`, `vocab_view.rs`, `settings_view.rs`. | Mostly cross-platform! Only `src/ui/mod.rs` has small `#[cfg(windows)]` helpers for DWM rounded corners (`DwmSetWindowAttribute`) and frameless `HTCAPTION` drag/show-hide. |

### 2. Platform Integration Adapters (Windows Implemented · Linux/macOS PR Targets)

| Module | Current Windows Implementation | Recommended Linux Backend (Wayland / X11) | Recommended macOS Backend |
| --- | --- | --- | --- |
| `src/portable.rs` | Portable `Data/` beside executable, or `%LOCALAPPDATA%\Murmur\Data` when `.installed` is present; Win32 named mutex + wake event (`SingleInstanceGuard`). | XDG fallback (`$XDG_DATA_HOME/murmur` / `~/.local/share/murmur`) is **already wired**! Add a Unix domain socket or flock-based `SingleInstanceGuard` under `#[cfg(unix)]`. | `~/Library/Application Support/Murmur` + Unix socket single-instance guard. |
| `src/hotkey.rs` | `handy-keys` global shortcut + lightweight `WH_KEYBOARD_LL`/`WH_MOUSE_LL` passive observer (detects physical typing/clicks for `LiveTyper` anchor sealing and screenshot shortcuts). | X11 (`handy-keys` / `XRecord`) and Wayland (`org.freedesktop.portal.GlobalShortcuts` via `ashpd` or `evdev` opt-in). | `CGEventTap` (`Accessibility` permission). |
| `src/live_typer.rs` | Pure diff + word-anchored sliding-window engine (**100% platform-independent**, unit-tested) + thin Win32 `SendInput` (`KEYEVENTF_UNICODE` + `MURMUR_EXTRA_INFO`) and `GetForegroundWindow` focus tracking. | Keep the entire `TyperInner` / `locate_anchor_end` / `compute_lcp_diff` state machine untouched! Only implement the 4 thin platform functions: `foreground_window_id()`, `are_command_modifiers_held()`, `is_shell_chrome()`, and `inject_diff(backspaces, suffix)` via `wtype` / `ydotool` / `enigo` (X11). | `NSWorkspace` frontmost app + `CGEventKeyboardSetUnicodeString`. |
| `src/paste.rs` | Clipboard copy (`arboard`) + clipboard-restore paste (`enigo` `Ctrl+V` / direct typing). | `arboard` + `wl-copy`/`xclip` fallback + `enigo`/`wtype`. | `arboard` + `Cmd+V` (`enigo`). |
| `src/overlay.rs` & `src/pill_capture.rs` | Borderless topmost `WS_EX_NOACTIVATE` layered Win32 window + DXGI Desktop Duplication (`IDXGIOutputDuplication`) for real-time desktop refraction behind the pill, 120 Hz `CreateWaitableTimerExW` pacing, and `WDA_EXCLUDEFROMCAPTURE` screenshot bypass. | Wayland `zwlr_layer_shell_v1` (`smithay-client-toolkit` / `gtk4-layer-shell`) or X11 override-redirect `ARGB32` window with optional compositor blur (`_KDE_NET_WM_BLUR_BEHIND_REGION` / translucent fallback without screen-capture permissions). | `NSPanel` (`nonactivatingPanel`, `floating` level) + `NSVisualEffectView` / Metal shader. |
| `src/tray.rs` | Dedicated Win32 message thread + `tray-icon` + custom layered Liquid Glass popup menu synced to Dark/Light theme. | `ksni` (StatusNotifierItem / AppIndicator) or `tray-icon` on GTK/AppIndicator. | `tray-icon` (`NSStatusItem` + `NSMenu`). |
| `src/startup.rs` | Pure Win32 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` toggle (`"<exe>" --tray`, zero admin required). | Write/remove `~/.config/autostart/murmur.desktop` (XDG Autostart). | Write/remove `~/Library/LaunchAgents/io.github.anonyplus.murmur.plist`. |
| `src/updater.rs` | GitHub Releases API (`Stable` / `Nightly`), `SHA256SUMS.txt` verification, Inno Setup silent upgrade / `Data/`-preserving Portable ZIP swap. | Verify `.tar.gz`/AppImage against `SHA256SUMS.txt` and atomic-replace binary. | Sparkle or `.dmg`/`.app` bundle swap. |

---

## Live Dictation & Focus-Safety Invariants (`src/live_typer.rs`)

Real-time dictation into arbitrary desktop textboxes has subtle edge cases. Every PR touching `src/live_typer.rs` or `src/coordinator.rs` must preserve these invariants (all covered by `cargo test`):

1. **Tagged Synthetic Input:** Synthetic keystrokes carry `MURMUR_EXTRA_INFO` (`0x4D4D_4C54`) so the passive input observer never confuses Murmur's own typing with manual user edits.
2. **Zero Backspace Over Manual User Edits:** Physical typing or clicking inside the active textbox immediately seals `anchor_spoken = latest_asr` and clears `emitted_tail`.
3. **Zero Stale Bursts After Switching Windows:** Focusing Murmur (`main_hwnd`) or another app pauses live typing and clears `pending`. Returning to the textbox seals at `latest_asr` (`awaiting_post_seal_speech = true`), so sentences spoken while looking at the app are **never** retroactively dumped at the cursor — only brand-new words spoken after returning stream in, while the full recording is still preserved in History.
4. **High-Confidence Word-Anchored Resync:** `locate_anchor_end` uses consecutive word n-grams (`4 → 3 → 2` words) with wide tolerance for second-pass shifts and returns `None` instead of guessing an arbitrary word index, preventing mid-sentence splicing.
5. **No Duplicate Full-Utterance Paste:** Once `LiveTyper` has emitted characters into a textbox, `coordinator.rs` only runs the gentle `finalize()` tail diff and never falls back to pasting the entire transcript a second time.
6. **Non-Blocking Hotkey & Mic Teardown:** Hotkey timestamps are processed on a 5 ms loop while WASAPI mic init runs asynchronously on `mic-starter`; stop/cancel always drops `AudioIngest` before joining the live ASR worker to avoid channel deadlocks.

---

## Adding a New Speech Model or Vocabulary Template

- **Add a Model Variant:** Append a `ModelSpec` in `src/catalog.rs` with its `ModelFamily`, Hugging Face URL, approximate size, and 64-char hex `sha256`. Run `cargo test` — the `all_model_families_and_checksums_valid` test validates uniqueness and checksum formatting automatically.
- **Add a Starter Vocabulary Pack:** Add a `StarterPackTemplate` in `src/vocab.rs` with generic, domain-focused hotwords and exact `spoken → written` replacements (keep all templates open-source and non-personal).
