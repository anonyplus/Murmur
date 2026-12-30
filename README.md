<div align="center">

  <img src="docs/images/logo.png" alt="Murmur logo" width="128" />

  <h1>Murmur</h1>

  <p>
    <strong>Fast, local-first dictation studio for Windows — written in pure Rust.</strong>
  </p>

  <p>
    <a href="https://github.com/anonyplus/Murmur/actions/workflows/ci.yml">
      <img src="https://img.shields.io/github/actions/workflow/status/anonyplus/Murmur/ci.yml?style=flat-square&logo=github&label=CI" alt="CI Status" />
    </a>
    <a href="https://github.com/anonyplus/Murmur/releases/latest">
      <img src="https://img.shields.io/github/v/release/anonyplus/Murmur?style=flat-square&display_name=tag&color=111111" alt="Latest Release" />
    </a>
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/License-AGPL--3.0--or--later-2563EB?style=flat-square" alt="License: AGPL-3.0-or-later" />
    </a>
    <a href="#installation">
      <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square" alt="Platform: Windows 10/11 x64" />
    </a>
    <a href="Cargo.toml">
      <img src="https://img.shields.io/badge/Rust-2024%20Edition-111111?style=flat-square&logo=rust" alt="Rust 2024" />
    </a>
  </p>

  <p>
    <em>~11 MB native binary · Zero Electron / WebView2 · Zero telemetry · 7 offline engine families + BYOM + OpenAI-compatible API</em>
  </p>

  <p>
    <a href="#preview">Preview</a> &bull;
    <a href="#how-murmur-compares">Compare</a> &bull;
    <a href="#key-capabilities">Features</a> &bull;
    <a href="#installation">Download</a> &bull;
    <a href="#supported-speech-engines">Engines</a> &bull;
    <a href="#controls--cli-flags">Shortcuts</a> &bull;
    <a href="#documentation--contributing">Architecture</a>
  </p>

</div>

---

## Preview

<p align="center">
  <img src="docs/images/demo.gif" alt="Murmur demo" width="90%" />
</p>

<p align="center">
  <img src="docs/images/history_dark.png" alt="Murmur History — Dark Mode" width="48%" />
  &nbsp;
  <img src="docs/images/history_light.png" alt="Murmur History — Light Mode" width="48%" />
</p>
<p align="center">
  <img src="docs/images/vocab_dark.png" alt="Murmur Vocabulary Packs & Error Correction" width="48%" />
  &nbsp;
  <img src="docs/images/settings_appearance_dark.png" alt="Murmur Appearance — Indicator & Quick Note Controls" width="48%" />
</p>

<details>
<summary><strong>More screenshots (Maximized Layouts, Models, API Mode, Settings & System Tray)</strong></summary>

<p align="center">
  <img src="docs/images/vocab_wide_dark.png" alt="Murmur Vocabulary — Maximized Responsive Grid" width="48%" />
  &nbsp;
  <img src="docs/images/models_wide_dark.png" alt="Murmur Models — Maximized 2-Column Workspace" width="48%" />
</p>
<p align="center">
  <img src="docs/images/models_custom_api_dark.png" alt="Murmur Models — Local .gguf/.tzf & OpenAI-Compatible API" width="48%" />
  &nbsp;
  <img src="docs/images/models_dark.png" alt="Murmur 7-Family Speech Catalog" width="48%" />
</p>
<p align="center">
  <img src="docs/images/settings_dark.png" alt="Murmur Settings — 01 Dictation & Custom Shortcuts" width="48%" />
  &nbsp;
  <img src="docs/images/settings_privacy_dark.png" alt="Murmur Settings — 03 Privacy & Storage" width="48%" />
</p>
<p align="center">
  <img src="docs/images/settings_updates_dark.png" alt="Murmur Settings — 04 System & Auto-Updater" width="48%" />
  &nbsp;
  <img src="docs/images/settings_appearance_light.png" alt="Murmur Settings — Light Mode" width="48%" />
</p>
<p align="center">
  <img src="docs/images/tray_menu_dark.png" alt="Murmur System Tray Menu — Dark" width="240" />
  &nbsp;&nbsp;
  <img src="docs/images/tray_menu_light.png" alt="Murmur System Tray Menu — Light" width="240" />
</p>

</details>

---

## How Murmur Compares

| Feature | **Murmur** | Handy | Wispr Flow | Superwhisper | Dragon Medical One | Windows Voice Access |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **100% Local Offline Execution** | **Yes** (default) | Yes | No (Cloud) | Local + BYOK | No (Cloud) | On-device OS |
| **Engine Freedom (Zero Lock-In)** | **7 offline families + BYOM `.gguf`/`.tzf` + OpenAI API** | Whisper / Parakeet | Proprietary cloud | Whisper / Parakeet | Proprietary cloud | Windows built-in |
| **Live Cursor Streaming** | **Yes** (focus-locked + `~190 ms` stop) | Batch paste | Near-live paste | Batch paste | Yes | Yes |
| **Medical & Engineering Vocab Packs** | **4,290+ editable terms + phonetic rescue + JSON share** | Basic | Auto-learned (cloud) | Prompts / model | Enterprise clinical | Limited |
| **Spoken Commands & Clinical Formats** | **EN/AR punctuation, `120/80`, `scratch that`** | Basic | LLM-driven | Prompt-driven | Full clinical | Full OS commands |
| **Floating Scratchpad (Quick Note)** | **Yes** (custom opacity, corners, RTL, Undo/Redo) | No | History buffer | Mode buffer | Dictation Box | No |
| **Floating Indicator Styles** | **4 styles + size slider + hide from screenshots** | Minimal pill | Minimal pill | Mini window | Bar | Top bar |
| **History Search & Views** | **Grid / List / Compact + typo-tolerant highlight + 5s Undo** | Basic list | Cloud history | Local history | EHR only | None |
| **Footprint & Tech Stack** | **~11 MB pure Rust (`wgpu`)** | Tauri / WebView | Electron + Cloud | Native + Python/ggml | Enterprise client | Built-in OS |
| **Price & License** | **Free & Open Source (AGPL-3.0)** | Free (MIT) | Paid subscription | Freemium / Paid | Enterprise SaaS | Included in Windows |

---

## Key Capabilities

- **Works with Any Engine — Never Locked to One Model:** Run ultra-light `~30–37 MB` pure-Rust streaming models ([`tinyasr`](https://github.com/dkaraush/tinyasr) + `TinyLID` automatic multi-language detection), heavier AVX2 GGUF engines (**NVIDIA Parakeet**, **Cohere Transcribe**, **NVIDIA Canary**, **NVIDIA Nemotron**, **Moonshine Streaming**, **OpenAI Whisper**), **Bring Your Own Model** (`.gguf` or `.tzf` straight from disk), or **any OpenAI-compatible `/v1/audio/transcriptions` endpoint** (local/LAN `whisper.cpp`, `speaches`, LocalAI, OpenAI, Groq). Every engine shares the exact same indicator, Quick Note, Vocabulary packs, spoken commands, and History.
- **Focus-Safe Live Typing & Floating Quick Note:** Press your custom global shortcut (`Ctrl+Space` default, or record *any* key combo) to stream Unicode directly at your cursor with zero hook lag. Tabbing away pauses safely instead of typing into the wrong window, and manual edits seal without backspacing. Or trigger **Quick Note** (`Ctrl+Alt+Space`, customizable) for a clean translucent floating scratchpad with adjustable opacity/roundness/font size, RTL Arabic support, `Ctrl+Z`/`Ctrl+Y` undo, and persistent starring.
- **4 Resizable Floating Indicator Styles + Screenshot Privacy:** Pick **Capsule**, **Mini Bar**, flush-bezel **Notch**, or **Orb**, scale its size (`75%–150%`), tune animation speed (`0.5×–2.0×`), anchor it to any of 6 screen corners/edges, drag it out of the way across a dictation session without snapping back or slipping behind windows, or hide it from screenshots & screen shares (`WDA_EXCLUDEFROMCAPTURE`).
- **Unified Vocabulary Packs & Smart Error Correction:** Enable, search, and edit built-in **Medical & Clinical** (`3,060+` terms), **Software & Systems** (`629+`), **Science & Math**, **Finance & Legal**, **Arabic Clinical & Tech**, and **European (ES/FR/DE/IT/PT)** packs — or create your own, save modified built-ins as custom copies, restore factory defaults anytime, and import/export JSON presets. Combines top-64 decoder biasing with `<0.2 ms` deterministic exact rules and phonetic rescue (`"metaprolol"` → `"metoprolol"`, `"cube control"` → `"kubectl"`).
- **Flexible History with Highlighted Search, Confirmation & 5-Second Undo:** Browse transcripts in **Grid**, **List**, or **Compact** views, search with **1-edit typo tolerance** and highlighted match terms (`"clothse"` → **`clothes`**), edit notes inline (`Ctrl+Z`/`Ctrl+Y`/`Ctrl+S`), protect important items with persistent stars, and bulk-clear unstarred notes with an inline confirmation prompt plus a **5-second lossless Undo popup**.
- **Portable or Installed + Verified Updates:** Run completely self-contained from a folder or USB drive (`.\Data\`) or install normally (`%LOCALAPPDATA%\Murmur\Data\`). Switch between **Stable** and **Nightly** channels with `SHA256SUMS.txt` verification and downgrade protection, launch minimized in tray on startup, and control whether `×` hides to tray or quits (`Ctrl+Click ×` inverts anytime; `Ctrl+Q` quits).

---

## Installation

### Option 1: Windows Installer (Recommended)

Download **`Murmur-vX.Y.Z-windows-x64-setup.exe`** from [GitHub Releases](https://github.com/anonyplus/Murmur/releases/latest).
- Per-user (no admin required) or machine-wide install, optional start-in-tray autostart.
- Preserves settings, models, and history in `%LOCALAPPDATA%\Murmur\Data` across upgrades.

### Option 2: Portable ZIP (Zero Install)

Download **`Murmur-vX.Y.Z-windows-x64-portable.zip`** (or the rolling **`nightly`** build) from [GitHub Releases](https://github.com/anonyplus/Murmur/releases), extract anywhere, and run `murmur.exe`.
- Ships with `portable.mode`, storing everything inside `.\Data\` beside `murmur.exe`.

### Option 3: Microsoft WinGet

Every release includes validated WinGet 1.9.0 manifests (`Murmur-vX.Y.Z-winget-manifests.zip`):

```powershell
winget install --manifest .\winget
```

### Option 4: Cloud Build (GitHub Actions) or Local Source Build

- **Build on GitHub's cloud runners (no local compile needed):** Fork or open **Actions → CI → Run workflow** and enable **`Compile & upload a Windows x64 Portable ZIP artifact`** to build a ready-to-download Portable ZIP on `windows-latest`.
- **Build locally (Windows MSVC + Ninja):**
  ```powershell
  git clone https://github.com/anonyplus/Murmur.git
  cd Murmur
  cargo test
  # Fast local iteration (~90s incremental) or omit -Fast for full Fat-LTO (~11 MB)
  powershell -NoProfile -ExecutionPolicy Bypass -File .\build-portable.ps1 -Fast
  ```

---

## Choosing a model

Open **Models → Recommended**, pick any language, then choose **Use** on a row. Browsing never changes your current setup.

- **Fixed / Pair / Auto:** keep one language, detect between two (for example English + Arabic or French + German), or detect across every installed TinyASR language.
- **Top picks / Streaming / On stop:** see a short speed-to-accuracy ladder, only models that type while you speak, or only models that transcribe after you release the key.
- **Speed / Size:** rank the ladder by CPU speed or by download size when benchmark scores exist.

Each row is labelled **Fastest**, **Balanced** or **Best accuracy**. For English, the top picks were measured on a ThinkPad T480:

| Role | Model | Type | Wait after release | WER |
| --- | --- | --- | ---: | ---: |
| Fastest | TinyASR | Streaming | 439 ms | 13.86% |
| Balanced | Parakeet 110M Q4 | On stop | 490 ms | 12.38% |
| Best accuracy | Canary 180M Flash Q4 | On stop | 785 ms | 9.90% |

**Only frontier models are offered for download.** If another model is smaller or faster *and* more accurate, the slower or larger model is hidden from the catalog. A few specialists with a clear use stay listed, and models you already installed always remain available. **Full catalog → Show all** reveals every variant. The rules, sources and update steps are documented in [docs/model-guide.md](docs/model-guide.md).

**Full catalog** keeps every model family, custom file and API endpoint available. Choosing a model there clears the guided language settings.

**Import your own model:** **Full catalog → Custom Local Models → Add Local** accepts any `.gguf` or `.tzf` file. With **Copy into Murmur (portable)** on, Murmur copies it into `Data\models\custom\` so it travels with a portable folder, and shows where it was saved. Removing the model deletes that copy. With copying off, Murmur links the file in place and never deletes it.

---

## Supported Speech Engines

7 built-in families (**47 model variants**) plus unlimited BYOM local files and OpenAI-compatible APIs:

| Engine Family | Backend | Live Streaming | Highlights |
| --- | --- | :---: | --- |
| **TinyASR** (18 language packs + `TinyLID`) | Pure-Rust AVX2 (`tinyasr`) | Yes | `~30–37 MB` per language pack, Silero VAD, automatic multi-language detection, native `ContextGraph` hotwords |
| **NVIDIA Parakeet** (6 variants) | GGUF AVX2 (`transcribe-cpp`) | Unified EN | Fast high-accuracy English & 25-language European TDT (`110M`–`0.6B`, Q4/Q8) |
| **Cohere Transcribe** (5 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | High-accuracy Nano (`Q4/Q5/Q8`), `2.0 2B`, and Arabic specialist |
| **NVIDIA Canary** (5 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | Multilingual `180M Flash` / `1B v2` with Punctuation, ITN, and Translate-to-English |
| **NVIDIA Nemotron** (4 variants) | GGUF AVX2 (`transcribe-cpp`) | Yes | Streaming 32-language & English cache-aware models (`Q4/Q8`) |
| **Moonshine Streaming** (3 variants) | GGUF AVX2 (`transcribe-cpp`) | Yes | Compact edge streaming (`Tiny`, `Small`, `Medium` Q8) |
| **OpenAI Whisper** (6 variants) | GGUF AVX2 (`transcribe-cpp`) | Batch | Classic multilingual fallback (`Tiny` through `Large v3 Turbo` + Translate-to-English) |
| **Custom Local Models (BYOM)** | Any `.gguf` or TinyASR `.tzf` | Auto-detected | Import any local weight file (optionally copied into `Data/models/custom/` for portability) or drop files there directly |
| **OpenAI-Compatible API** | Any `/v1/audio/transcriptions` API | Batch | Connect local/LAN servers (`whisper.cpp`, `speaches`, LocalAI) or cloud APIs with built-in test button |

---

## Controls & CLI Flags

| Shortcut / Action | Behavior |
| --- | --- |
| **`Ctrl+Space`** *(fully customizable)* | Smart mode: tap to start/stop, or hold `>550 ms` for push-to-talk |
| **`Ctrl+Alt+Space`** *(fully customizable)* | Open floating Quick Note scratchpad & dictate directly into it |
| **Hover Indicator → `■` / `×` or `Esc`** | Stop & keep (`■`) or discard (`×` / `Esc`); drag indicator to keep a custom position across pauses in the same session |
| **Top-bar `⋯` menu · `×` · `Ctrl+Click ×` · `Ctrl+Q`** | `×` follows your preference (`Hide to Tray` or `Quit`); `Ctrl+Click ×` inverts it; `Ctrl+Q` quits cleanly |
| **Right-click Tray Icon** | Theme-matched menu (Open, Start/Stop, Auto Language Detection, Launch on Startup, Quit) |

**CLI flags:** `--tray` / `--minimized` · `--portable` · `--verify-engines [report.txt]` · `--capture-demo [dir]` · `--version` · `--help`

---

## Documentation & Contributing

- **[ARCHITECTURE.md](ARCHITECTURE.md)** — End-to-end guide to the Front-End, Back-End, data flow, cloud builds, and Linux/macOS porting checklist.
- **[docs/DICTATION-FEATURES-AND-ARCHITECTURE.md](docs/DICTATION-FEATURES-AND-ARCHITECTURE.md)** — Competitive analysis and spoken-command / vocabulary architecture notes.
- **[CONTRIBUTING.md](CONTRIBUTING.md)** — Local build prerequisites and PR workflow.
- **[CHANGELOG.md](CHANGELOG.md)** — Full version history.

Contributions, bug reports, and engine or vocabulary pack improvements are welcome — open an issue or pull request against `main`.

---

## Acknowledgments & License

Murmur is built on great open-source projects:

- [anonyplus/studio-glass](https://github.com/anonyplus/studio-glass) — Reusable monochrome architectural glass UI component library extracted from Murmur (`MIT OR Apache-2.0`)
- [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) — Pure-Rust AVX2 streaming ASR, Silero VAD, TinyLID, and ContextGraph (`GPL-3.0-or-later`)
- [MasterKPG/rust-glass](https://github.com/MasterKPG/rust-glass) — Native GPU UI framework in Rust
- [transcribe-cpp](https://crates.io/crates/transcribe-cpp) — Native AVX2 GGUF speech engine bindings
- [handy-keys](https://crates.io/crates/handy-keys) — Global shortcut handling

Licensed under the **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)** — see [LICENSE](LICENSE).
