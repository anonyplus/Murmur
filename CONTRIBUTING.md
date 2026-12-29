# Contributing to Murmur

Thank you for your interest in contributing to **Murmur**! Pull requests, bug reports, platform ports (especially **Linux Wayland/X11** and **macOS**), new speech models, and UI refinements are warmly welcome.

---

## Quick Local Setup (Windows)

### Prerequisites
1. **Rust toolchain** (edition 2024, Rust `1.90+` stable): <https://rustup.rs>
2. **Visual Studio Build Tools 2022+** with the **Desktop development with C++** workload (MSVC `cl.exe`, Windows SDK `rc.exe`, CMake, and Ninja — required to compile `transcribe-cpp` native AVX2 backends).
3. *(Optional)* **Inno Setup 6** (`iscc.exe`) if you want to build the Windows `.exe` installer locally.

### Build & Test Commands

```powershell
# 1. Run all unit tests (LiveTyper edge cases, trigger state machine, catalog SHA-256, portable paths)
cargo test

# 2. Check lints (CI enforces zero warnings)
cargo clippy --all-targets -- -D warnings

# 3. Build & assemble a portable bundle in .\dist\Murmur-Portable\
powershell -NoProfile -ExecutionPolicy Bypass -File .\build-portable.ps1

# 4. Run non-interactive ASR smoke test (requires at least one downloaded model in Data\models)
.\dist\Murmur-Portable\murmur.exe --verify-engines .\verify_engines.txt

# 5. Render clean synthetic-data GPU UI screenshots (zero personal data!)
.\dist\Murmur-Portable\murmur.exe --capture-demo .\captures
```

> **Tip for GPU debugging:** Murmur defaults to `WGPU_BACKEND=dx12` on Windows for compatibility with Intel UHD / integrated GPUs. You can override this with `$env:WGPU_BACKEND = "vulkan"` when testing renderers.

---

## High-Value Areas for Pull Requests

Check [ARCHITECTURE.md](ARCHITECTURE.md) for the full module map! Some great places to jump in:

- **Linux Support (Wayland & X11):**
  - Split OS-specific hooks behind small platform modules (`src/platform/windows.rs` + `src/platform/linux.rs`) for global hotkeys (`xdg-desktop-portal` / `XRecord`), live typing (`wtype` / `ydotool` / X11 `enigo`), floating pill (`zwlr_layer_shell_v1` / X11 ARGB32), and tray (`ksni`).
  - Core audio (`cpal`), `rust-glass` (`wgpu`/`winit`), `tinyasr`, `transcribe-cpp`, SQLite history, and `LiveTyper`'s pure diff engine are already cross-platform!
- **macOS Support:** CoreAudio + `NSPanel` floating pill + `CGEventTap` live typing + `NSStatusItem`.
- **New Open-Source Speech Models:** Add verified GGUF or TinyASR entries to `src/catalog.rs` (with SHA-256 checksums and clear size/language metadata).
- **Starter Vocabulary Packs:** Add useful domain starter templates (e.g., *Academic / LaTeX*, *Audio Engineering*, *Data Science*) in `src/vocab.rs`.
- **Performance & Polish:** Reducing idle RAM/CPU, improving pill refraction / shader efficiency, or refining keyboard accessibility.

---

## Pull Request Checklist

Before opening a PR, please verify:

- [ ] `cargo test` passes with **0 failures** and **0 compiler warnings**.
- [ ] `cargo clippy --all-targets` is clean (no new warnings).
- [ ] New behavior in `live_typer.rs`, `coordinator.rs`, `catalog.rs`, or `portable.rs` includes focused unit tests.
- [ ] **No personal data, hardcoded paths, or proprietary assets** are committed (`Data/`, `captures/`, `dist/`, and `transcribe-libs/` remain gitignored).
- [ ] If your PR changes UI layout, attach clean screenshots generated with `--capture-demo` (never personal transcripts!).
- [ ] Platform-specific Win32/Linux/macOS code is properly gated behind `#[cfg(...)]` so cross-platform modules stay clean.

---

## Licensing

Murmur is licensed under the **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)** (fully compatible with statically linked [`tinyasr`](https://github.com/dkaraush/tinyasr) under GPLv3/AGPLv3 §13). By submitting a pull request, you agree that your contributions will be licensed under `AGPL-3.0-or-later`.
