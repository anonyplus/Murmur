# Dictation Features, Competitive Research & Systems Architecture

**Project:** Murmur (`anonyplus/Murmur`) — Pure-Rust, local-first Liquid Glass dictation studio for Windows  
**Scope:** Competitive landscape analysis, spoken punctuation & clinical command disambiguation, vocabulary biasing strategy, and strict architectural separation between Murmur's deterministic **Front-End / App Layer** and future **ASR Model / Back-End Layer** work.

---

## Executive Summary & Current Murmur Pipeline

Murmur is engineered around a tight, deterministic native pipeline (`src/coordinator.rs`, `src/engine/`, `src/vocab.rs`, `src/live_typer.rs`, `src/history.rs`) that achieves sub-200 ms streaming finalization on CPU without Electron, WebView2, or mandatory cloud dependencies:

```mermaid
flowchart LR
    MIC["WASAPI Capture<br/>(src/audio.rs · 16 kHz PCM)"] -->|160 ms chunks| ROUTER["EngineManager & TinyLID<br/>(src/engine/mod.rs)"]
    ROUTER -->|Top-64 hotwords| ASR["ASR Backends<br/>TinyASR ContextGraph · transcribe-cpp GGUF · OpenAI API"]
    ASR -->|Live committed + tentative| FE["Front-End Post-Processing<br/>DictationMode · Commands · VocabBiasMode<br/>(src/vocab.rs · < 0.2 ms)"]
    FE -->|Anchored LCP diff| TYPER["LiveTyper / Clipboard Paste<br/>(src/live_typer.rs · src/paste.rs)"]
    FE -->|Final transcript| HIST["SQLite WAL + 4:1 ADPCM<br/>Quick Note · Inline Editor<br/>(src/history.rs · src/ui/)"]
```

To evolve Murmur from a fast local speech-to-text utility into a best-in-class clinical, engineering, and multilingual dictation studio **without sacrificing its ~11 MB native footprint, sub-millisecond deterministic predictability, or zero-hallucination safety**, every feature must be placed on the right side of the **App Layer vs. Model/Back-End Layer** boundary.

---

## Section 1 — Competitive Feature Matrix & Murmur Roadmap

### 1.1 Three-Tier Competitive Landscape

The modern dictation market divides cleanly into three distinct architectural tiers:

1. **Tier 1 — Clinical / Medical & Enterprise Dictation:**
   - **Dragon Medical One (Nuance / Microsoft):** Cloud-hosted front-end clinical ASR deeply embedded in EHR workflows. Gold standard for micro-pause command gating, bracketed `[Field]` Auto-Text templates, `"scratch that"` / `"next field"` navigation, and automatic clinical formatting (`"120 over 80"` → `120/80`).
   - **Solventum Fluency Direct (formerly 3M M\*Modal):** Enterprise front-end clinical speech recognition and computer-assisted physician documentation (CAPD) featuring inline formatting commands (`"cap that"`, `"bold that"`, `"select current sentence"`), template field navigation, and macro expansion blocks.
   - **DAX Copilot (Microsoft Dragon Copilot) & Nabla:** Next-generation **ambient clinical AI scribes**. Rather than front-end cursor dictation, they passively record multi-party clinician–patient encounters and use generative LLMs to draft structured **SOAP** (Subjective, Objective, Assessment, Plan) notes and coding suggestions.
2. **Tier 2 — Modern Desktop & Local AI Dictation:**
   - **Wispr Flow:** Polished cloud-first AI writing assistant with automatic per-app **Styles** (formal in docs/email, casual in chat), personal/team **Snippets**, mid-sentence self-correction backtracking (*"meet at 2... actually 3"* → `3`), automatic dictionary learning from manual edits, and a meeting Notetaker.
   - **Superwhisper:** Local-first + BYOK power-user studio built around configurable **Modes** (Voice, Email, Message, Super/LLM), accessibility field-context reading, local Whisper/Parakeet execution, and bot-free local **Superwhisper Meetings** with speaker diarization.
   - **MacWhisper:** The benchmark local pre-recorded **audio/video file & meeting transcriber** on macOS (Whisper / Parakeet), featuring local speaker diarization, batch export, and searchable transcript libraries, with lighter live cursor dictation.
   - **Aqua Voice:** Low-latency cloud dictation powered by a custom ASR model (*Avalon*), standout **"Deep Context"** screen-reading (reads visible window text/names to spell proper nouns accurately), app-aware formatting, and synced replacements/dictionary.
   - **Handy (`cjpais/Handy`):** Minimalist, MIT-licensed cross-platform open-source offline voice-to-text utility (Whisper / Parakeet) prioritizing simplicity and strict local execution.
   - **Spokenly:** Cross-platform (desktop + mobile) local-first dictation with strict *Local Only Mode* plus optional BYOK LLM post-processing for cleanup and tone formatting.
   - **Talon Voice:** Scriptable hands-free **voice computing** platform (`.talon` grammars + Python scripting + eye-tracking) built for full OS control, cursor manipulation, and voice coding rather than casual prose dictation.
3. **Tier 3 — OS Built-In Dictation:**
   - **Windows 11 Voice Access / Voice Typing:** On-device Windows accessibility & dictation suite with automatic punctuation, broad voice editing commands (`"delete that"`, `"undo that"`, `"select [word]"`, character spelling), and system navigation.
   - **Apple Dictation (macOS / iOS):** Built-in hybrid on-device/cloud keyboard dictation with Auto-Punctuation, rich explicit spoken punctuation across major languages (including Arabic), and basic voice editing (with deeper hands-free control separated into *Voice Control*).

### 1.2 Feature Comparison Matrix

| Capability | Dragon Medical One | Solventum Fluency Direct | DAX Copilot / Nabla | Wispr Flow | Superwhisper | MacWhisper | Aqua Voice | Handy | Spokenly | Talon Voice | Windows 11 Voice Access | Apple Dictation | **Murmur (v0.3.x → Roadmap)** |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Execution & Privacy** | Cloud (HIPAA) | Cloud (HIPAA) | Cloud Ambient | Cloud AI | Local + BYOK | Local-first | Cloud AI | 100% Local (OSS) | Local + BYOK | Local (Conformer / Wav2Letter) | On-device OS | On-device / Cloud | **100% Local (OSS) + Optional API** |
| **Live Streaming to Cursor** | Yes | Yes | No (Encounter summary) | Near-live paste | Batch / Mode paste | Batch paste | Low-latency paste | Batch paste | Batch paste | Command stream | Yes | Yes | **Yes (`LiveTyper` anchored diff + instant stop)** |
| **Per-App Style / Tone Profiles** | EHR context | EHR context | Specialty templates | Yes (Styles) | Yes (Modes) | No | Yes (App-aware) | No | Via prompts | Yes (`.talon` app tags) | No | No | **Roadmap (App-layer `AppProfile`)** |
| **Snippets / Voice Macros** | Auto-Text + `[Fields]` | Macros + `[Fields]` | Note templates | Yes (Personal + Team) | Replacements / Prompts | No | Yes (Replacements) | No | Prompts | Full Python macros | Custom shortcuts (limited) | Text Replacements (OS) | **Exact rules now → Multi-line Snippets + `[Fields]`** |
| **Scratchpad / Quick Note** | Dictation Box | Dictation Box | Visit canvas | History / Note | Mode buffer | File library | History | History | History | External editor | No | Notes app | **Implemented (`Quick Note` floating scratchpad)** |
| **Spoken Punctuation & Editing** | Full (`scratch that`, `select`, pause-gated) | Full (`cap/bold/delete that`) | N/A (Ambient) | Natural / LLM backtracking | Prompt-driven | Basic | Natural / Commands | Basic | Prompt-driven | Full grammar | Full (`delete/undo/select`) | Full (`comma`, `period`, AR/EU) | **Implemented (Contextual EN + AR + `scratch that`) → Pause gating later** |
| **Clinical Formatting / ITN** | Native (`120/80`, dosing, labs) | Native medical ITN | LLM clinical formatting | General ITN | Model / LLM | Model-level | General ITN | Model-level | Model / LLM | Custom grammars | Basic ITN | Basic ITN | **Implemented (`120/80`, units, GGUF ITN) → WFST ITN later** |
| **Vocabulary / Biasing** | Cloud medical lexicon + custom | Enterprise medical + custom | Medical LLM context | Auto-learned + manual/team | Model / prompt | Model-size bound | Deep Context + synced dict | Basic | Prompt / dict | Custom `.talon` lists | Limited | Contacts / OS dict | **Implemented (`Smart`/`Fixed`/`Off`, Top-64 + 4,290+ O(N) & editable packs)** |
| **File & Meeting Transcription** | Clinical workflow | Clinical workflow | Ambient encounters | Notetaker (cloud) | Local Meetings (Pro) | Best-in-class files & meetings | No | No | Basic | No | No | No | **Roadmap (Drag-drop audio + WASAPI loopback)** |
| **Speaker Diarization** | No (single clinician) | No | Multi-party encounter | Yes (Notetaker) | Yes (Local Meetings) | Yes (Local) | No | No | No | No | No | No | **Future Back-End (`pyannote-rs` / Sortformer)** |
| **Local / BYOK LLM Polish** | Dragon Copilot add-on | CAPD nudges | Core generative engine | Cloud LLM | Yes (Local + BYOK) | External / Pro | Cloud LLM | No | Yes (BYOK) | User scripts | No | Apple Intelligence (OS) | **Future Back-End (OpenAI `/v1/chat/completions` + guardrails)** |
| **Self-Learning Correction Loop** | Yes (Acoustic + vocab) | Yes | Clinician edit feedback | Yes (Auto-adds to dict) | Manual | Manual | Manual | No | Manual | Manual | Manual | Manual | **Roadmap (Diff-assisted suggestion from History inline edits)** |
| **Platform & License** | Windows / Enterprise SaaS | Windows / Enterprise SaaS | Cloud / EHR SaaS | Win / macOS / iOS (Sub) | macOS / Win (Sub / Lifetime) | macOS (Paid) | macOS / Win (Sub) | Win / macOS / Linux (MIT) | Cross-platform (Freemium) | Cross-platform (Free / Sponsor) | Windows 11 (Built-in) | macOS / iOS (Built-in) | **Windows x64 (GPL-3.0-or-later, Linux/macOS ready)** |

---

### 1.3 Concrete Murmur Implementation Blueprints (Top Features)

Every blueprint below maps directly onto Murmur's existing modules (`src/settings.rs`, `src/coordinator.rs`, `src/vocab.rs`, `src/live_typer.rs`, `src/engine/`, `src/history.rs`, `src/ui/`).

#### Blueprint 1: Per-App Style, Dictation Mode & Vocabulary Profiles
*Inspired by Wispr Flow Styles, Superwhisper Modes, and Talon app-scoped contexts.*

1. **Foreground Process Detection (`src/live_typer.rs`):** When `LiveTyper::begin()` locks onto `target_hwnd`, resolve the owning executable basename once via Win32 `GetWindowThreadProcessId` + `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` (e.g., `code.exe`, `slack.exe`, `winword.exe`, `epic.exe`, `obsidian.exe`). Store `target_process: Option<String>` on `TyperInner`. Never poll this on the audio thread.
2. **Profile Schema (`src/settings.rs`):** Add `pub app_profiles: Vec<AppProfile>` to `AppSettings`:
   ```rust
   pub struct AppProfile {
       pub process_glob: String,                  // e.g. "code.exe", "slack.exe"
       pub dictation_mode: Option<DictationMode>, // Natural / Commands / Literal
       pub vocab_mode: Option<VocabBiasMode>,     // Smart / Fixed / Off
       pub extra_packs: Vec<String>,              // e.g. ["engineering"] or ["medical"]
       pub paste_method: Option<PasteMethod>,     // e.g. CtrlShiftV for WindowsTerminal.exe
       pub trailing_period_strip: bool,           // Casual chat mode (Slack/Discord)
       pub llm_prompt_id: Option<String>,         // Optional future LLM preset
   }
   ```
3. **Effective Config Resolution (`src/coordinator.rs`):** In `start_recording()`, derive an ephemeral `EffectiveSessionConfig` by overlaying the matching `AppProfile` onto `settings` before calling `start_live_preview_worker()` and `transcribe_pcm()`. Display the active profile pill in `build_overlay_badge()` (e.g., `TinyASR · Code`).

#### Blueprint 2: Voice Snippets, Multi-Line Macros & `[Field]` Auto-Text Templates
*Inspired by Dragon Medical One Auto-Text, Solventum Fluency Direct Macros, and Wispr Flow Snippets.*

1. **Data Model (`src/vocab.rs`):** Extend replacement capabilities with a dedicated `SnippetRule` (or multi-line `ReplacementRule` flag) supporting `\n`, dynamic tokens (`{{date}}`, `{{time}}`, `{{clipboard}}`), and Dragon-style bracketed placeholders (`[normal]`, `[none reported]`).
2. **Trigger Safety:** Require snippet triggers to match at utterance boundaries (or in `DictationMode::Commands`, preceded by an explicit prefix like `"insert <name>"` or standalone utterance) so multi-paragraph templates never misfire inside casual conversation.
3. **Field Navigation (Optional Phase 2):** If the user dictates inside Murmur's **Quick Note** scratchpad (where Murmur owns the text buffer and caret directly), `"next field"` / `"previous field"` selects the next `[...]` span in `O(N)` with zero external UI Automation fragility. External EHR/editor `[Field]` jumping can optionally use UIA `TextPattern` or stay scoped to Quick Note to guarantee reliability.

#### Blueprint 3: Floating Quick Note / Scratchpad Mode
*Inspired by Dragon Medical One's Dictation Box and Superwhisper Note Mode.*

1. **Why It Matters:** Many Windows apps (remote Citrix EHRs, elevated UAC windows, legacy Win32 grids, games) block `SendInput` or break caret state. A built-in **Quick Note** scratchpad gives users an always-reliable, distraction-free target buffer that supports continuous multi-turn appending, inline editing, Undo/Redo, RTL Arabic layout, and 1-click **Copy & Clear** or **Save to History**.
2. **Integration (`src/ui/` + `src/coordinator.rs`):**
   - Expose a Quick Note floating window / dedicated tab backed by an in-memory edit buffer with an undo/redo stack (`Vec<String>` snapshots).
   - When Quick Note is active and focused, `coordinator.rs` routes live preview and finalized transcripts directly into the scratchpad buffer instead of `SendInput` / clipboard fallback.
   - Support voice editing commands (`"scratch that"`, `"new line"`, `"new paragraph"`) cleanly against the buffer without fighting external app caret drift.

#### Blueprint 4: Spoken Punctuation, Voice Editing & Clinical Formatting
*Detailed deeply in Section 2.*
- Front-end deterministic pipeline running after ASR decoding and before `LiveTyper` / `HistoryStore` persistence.
- Governed by `DictationMode` (`Natural`, `Commands`, `Literal`) so users who want zero spoken-command interpretation (`Literal`) or natural prose without `"stop"`/`"period"` collisions (`Natural`) are completely protected.

#### Blueprint 5: Auto-Formatting & Inverse Text Normalization (ITN)
1. **Model-Native ITN (Already Wired):** `src/engine/gguf_engine.rs` already exposes `GgufEngineOptions { punctuation_mode, itn_mode, transcript_style }` for `Parakeet`, `Canary`, `Nemotron`, and `Cohere`.
2. **Front-End Clinical & Numeric ITN (App Layer):** For `TinyASR` (which has no native ITN flag) and Whisper, add a fast deterministic clinical/numeric normalizer covering:
   - Blood pressure & ratios: `(\d{2,3})\s+over\s+(\d{2,3})` → `$1/$2` (plus spoken number pairs like `"one twenty over eighty"` → `120/80`).
   - Temperatures & decimals: `"ninety eight point six"` / `"98 point 6"` → `98.6`.
   - Clinical units & schedules: `(\d+)\s+m\s*g\b` → `$1 mg`, `m\s*l\b` → `mL`, `m\s*c\s*g\b` → `mcg`, `mm\s*hg` → `mmHg`.
3. **Full Semiotic ITN (Future Back-End):** Currency, dates, ordinals, phone numbers, and multi-language number words belong in a compiled WFST grammar (NVIDIA NeMo / Sparrowhawk) or model-side ITN head (Section 4).

#### Blueprint 6: Audio File & Bot-Free Meeting Transcription
*Inspired by MacWhisper and Superwhisper Meetings.*

1. **Audio File Drop / Import (`src/storage_audio.rs` + `src/engine/mod.rs`):**
   - Decode `.wav` (already supported via `read_wav_to_f32`), plus optional pure-Rust `symphonia` decoding for `.mp3`, `.m4a`, `.flac`, `.ogg`, `.opus`, resampled to 16 kHz mono `f32`.
   - Slice long files (`> 30 s`) using Silero VAD (`TINYASR_VAD`, already downloaded with TinyASR) into natural speech segments (`5–25 s` windows) and stream progress into `EngineManager::transcribe_pcm()` with cancellation via `AtomicBool`.
   - Persist as a `HistoryEntry` with export to `.txt`, `.md`, `.srt`, or `.vtt`.
2. **Bot-Free Meeting Capture (Windows WASAPI Loopback):**
   - `cpal` on Windows natively supports WASAPI loopback capture on output devices. Capture dual streams (Microphone + System Loopback), mix or keep separate channels (dual-channel naturally gives **free 2-speaker separation**: `You` vs. `Remote` before even running diarization!), and process in rolling VAD chunks.

#### Blueprint 7: Local Speaker Diarization (Future Back-End)
*Inspired by MacWhisper, Superwhisper Meetings, and DAX Copilot.*
- **Approach A (Batch Meetings — `pyannote-rs` / `ort`):** Run ONNX `pyannote-segmentation-3.0` + speaker embedding (`CAM++` / `WeSpeaker`) + agglomerative clustering locally, then align speaker intervals `[start_ms, end_ms]` with ASR word timestamps.
- **Approach B (Live Streaming — NVIDIA Streaming Sortformer):** Sliding-window Conformer/Transformer with Arrival-Order Speaker Cache (`AOSC`) emitting frame-level speaker IDs (`spk_0..spk_3`) in real time.
- Both require word/segment timestamps from the ASR backend (Section 4).

#### Blueprint 8: Optional Local LLM Polish & Clinical Structuring Pass (Future Back-End)
*Inspired by Superwhisper Super Mode, Spokenly BYOK, and DAX Copilot.*
- Reuse Murmur's existing `reqwest` HTTP stack (`src/engine/api_engine.rs`) to add an optional post-transcription `/v1/chat/completions` client pointing at any local OpenAI-compatible server (e.g., `llama-swap`, Ollama, `llama.cpp`, LM Studio at `http://127.0.0.1:8080/v1`) or user-supplied API endpoint.
- Strictly **opt-in per profile/mode**, never blocking `LiveTyper` during live streaming (runs as an explicit post-pass or Quick Note button: *Clean Prose*, *Bullet Summary*, *Email*, *Clinical SOAP Note*).
- Protected by a **Deterministic Safety Verifier** (Section 2.2.3) that flags or rejects hallucinated numbers, inverted negations, or dropped clinical entities.

#### Blueprint 9: Self-Learning Correction Loop from Manual Edits
*Inspired by Wispr Flow's auto-dictionary learning, redesigned for transparent local-first control.*
1. **Signal Source (`src/history.rs` + `src/ui/history_view.rs`):** When a user edits a transcript inline in Murmur's History editor (or Quick Note), compute a word-level diff between `original_asr_text` and `edited_text`.
2. **Candidate Extraction:** Extract isolated 1-to-3 word substitutions where the edit distance is small or phonetic skeletons are close (e.g., user changed `"kuber netes"` → `"Kubernetes"` or `"meta prolol"` → `"metoprolol"`), ignoring structural rewrites.
3. **Explicit User Consent (Never Silent Pollution):** Surface a non-intrusive inline chip: *`Add "meta prolol" → "metoprolol" to Custom Pack? [Save] [Dismiss]`*. On click, append to `VocabConfig::replacements` / `custom_terms`, persist `settings.json`, and invalidate `CompiledMatcher`'s fingerprint cache immediately.

---

## Section 2 — Deep Analysis: Spoken Punctuation, Medical Dictation Commands & Multilingual Handling (EN / AR / EU)

### 2.1 Cross-Language Spoken Command & Clinical Formatting Taxonomy

Power users and clinicians switch fluidly between natural prose and explicit structural commands. Notably, **Arabic dictation does not reliably receive automatic punctuation** from many lightweight ASR engines (including `TinyASR`), making explicit spoken Arabic commands essential for clinical and professional Arabic users.

#### A. Spoken Punctuation & Layout Commands (EN / AR / FR / DE / ES)

| Action / Output | English | Arabic (`العربية`) | French | German | Spanish |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Period `.`** | `period`, `full stop`, `stop` *(strictly gated)* | `نقطة` / `نقطه` | `point` | `Punkt` | `punto` |
| **Comma `,` / `،`** | `comma` | `فاصلة` / `فاصله` (`،`) | `virgule` | `Komma` | `coma` |
| **Question `?` / `؟`** | `question mark` | `علامة استفهام` / `استفهام` (`؟`) | `point d'interrogation` | `Fragezeichen` | `signo de interrogación` |
| **Exclamation `!`** | `exclamation mark`, `exclamation point` | `علامة تعجب` | `point d'exclamation` | `Ausrufezeichen` | `signo de exclamación` |
| **Colon `:`** | `colon` | `نقطتان` / `نقطتين` / `نقطتان رأسيتان` | `deux-points` | `Doppelpunkt` | `dos puntos` |
| **Semicolon `;` / `؛`** | `semicolon` | `فاصلة منقوطة` (`؛`) | `point-virgule` | `Semikolon` | `punto y coma` |
| **New Line `\n`** | `new line`, `next line` | `سطر جديد` | `nouvelle ligne`, `à la ligne` | `neue Zeile` | `nueva línea` |
| **New Paragraph `\n\n`** | `new paragraph`, `next paragraph` | `فقرة جديدة` / `فقره جديده` | `nouveau paragraphe` | `neuer Absatz` | `nuevo párrafo` |
| **Dash / Hyphen** | `hyphen` (`-`), `dash` (` — `) | `شرطة` / `واصلة` | `tiret` / `trait d'union` | `Bindestrich` / `Gedankenstrich` | `guion` |
| **Quotes / Parens** | `open quote` / `close quote`, `open paren` / `close paren` | `افتح قوس` / `اغلق قوس` | `ouvrez les guillemets` / `fermez...` | `Anführungszeichen auf/zu` | `abrir comillas` / `cerrar comillas` |
| **Undo / Scratch** | `scratch that`, `delete that`, `undo that` | `امسح ذلك` / `احذف ذلك` / `تراجع` | `annuler ça`, `effacer ça` | `streich das`, `rückgängig` | `borrar eso`, `deshacer eso` |
| **Literal Escape** | `literal <word>` | `كلمة <word>` | `littéralement <mot>` | `wörtlich <Wort>` | `literal <palabra>` |

**Arabic Orthographic & Typographic Nuances:**
1. **Native Arabic Punctuation Codepoints:** Use `،` (`U+060C`, Arabic Comma), `؟` (`U+061F`, Arabic Question Mark), and `؛` (`U+061B`, Arabic Semicolon) when the surrounding script is Arabic; attach directly to the preceding Arabic word with zero leading space and a single trailing space.
2. **Taa Marbuta / Haa ASR Drift:** Lightweight Arabic ASR models frequently output final `ه` (`U+0647`) instead of `ة` (`U+0629`). Command matchers MUST normalize both (`نقطة`/`نقطه`, `فاصلة`/`فاصله`, `فقرة جديدة`/`فقره جديده`) and strip optional Arabic diacritics (Tashkeel `U+064B..U+065F`) during matching.
3. **Capitalization Invariance:** Unlike Latin scripts (where `.`, `?`, `!`, and `\n\n` trigger uppercase on the next alphabetic character), Arabic is unicameral — sentence-start capitalization must cleanly no-op on Arabic tokens.

#### B. Clinical Vitals, Dosing & Structured Medical Patterns

| Category | Spoken Input | Normalized Output | Safety / Disambiguation Guard |
| :--- | :--- | :--- | :--- |
| **Blood Pressure** | `"BP 120 over 80"` / `"one twenty over eighty"` | `BP 120/80` | Restrict numerator to `40..=300` and denominator to `20..=200` (or explicit clinical context `BP`, `blood pressure`, `mmHg`) so `"over 80 patients"` is never altered. |
| **Visual Acuity** | `"vision 20 over 40"` | `vision 20/40` | Match `20 over (10|15|20|25|30|40|50|60|70|80|100|200|400)`. |
| **Body Temp / Decimal** | `"temp 98 point 6"` / `"37 point 2"` | `temp 98.6` / `37.2` | Only collapse `(\d+) point (\d+)` when both sides are numeric tokens (never `"at this point 2 patients"`). |
| **Dosage & Units** | `"metoprolol 25 m g p o b i d"` | `metoprolol 25 mg PO BID` | Match spaced unit letters only after numbers (`mg`, `mcg`, `mL`, `g`, `kg`, `IU`, `mEq`) and canonical clinical frequency abbreviations (`QD`, `BID`, `TID`, `QID`, `PRN`, `PO`, `IV`, `IM`, `SQ`). |
| **Heart / Resp / SpO2** | `"s p o 2 98 percent on room air"` | `SpO2 98% on room air` | Numeric + `"percent"` → `%`; exact lexicon rules for `SpO2`, `HbA1c`, `EKG`/`ECG`, `CBC`, `BMP`, `CMP`. |
| **Section Headings** | `"assessment colon new line"` | `Assessment:\n` | Chain-aware: punctuation command immediately followed by layout command suppresses redundant spaces and capitalizes the heading/next line. |

---

### 2.2 The Command vs. Content Ambiguity Problem

The hardest engineering problem in voice dictation is **lexical collision** between spoken commands and legitimate narrative words:

| Token | Intended as **Content** (Must Stay Text) | Intended as **Command** (Must Transform) |
| :--- | :--- | :--- |
| **`stop`** | `"Do not stop the medication."` / `"Take this to stop the bleeding."` | `"Patient stable stop new paragraph"` → `Patient stable.\n\n` |
| **`period`** | `"Follow up for a period of two weeks."` / `"Her last menstrual period was May 3."` | `"No acute distress period"` → `No acute distress.` |
| **`colon`** | `"Screening for colon cancer."` / `"Sigmoid colon mass."` | `"Assessment colon hypertension"` → `Assessment: hypertension` |
| **`comma` / `coma`** | `"Patient presented in a coma."` *(phonetic near-collision!)* | `"Fever comma chills comma and cough"` → `Fever, chills, and cough` |
| **`new line`** | `"We are starting a new line of therapy."` | `"Plan colon new line start lisinopril"` → `Plan:\nStart lisinopril` |
| **`scratch that`** | `"Do not scratch that rash."` | `"...prescribe 50 mg scratch that 25 mg"` → `...prescribe 25 mg` |
| **`نقطة` (AR)** | `"وجود نقطة دم في البول"` *(a drop of blood in urine)* | `"المريض مستقر نقطة سطر جديد"` → `المريض مستقر.\n` |
| **`فاصلة` (AR)** | `"الفاصلة العشرية"` *(decimal separator)* | `"حمى فاصلة سعال فاصلة وصداع"` → `حمى، سعال، وصداع` |

Notice how catastrophic a naive `.replace("stop", ".")` or `.replace("colon", ":")` is in clinical speech: `"do not stop the medication"` becomes `"do not. the medication"` and `"colon cancer"` becomes `": cancer"`.

#### Comparative Engineering Analysis of the 3 Disambiguation Architectures

| Dimension | 1. Deterministic Contextual Parser & FSM (Front-End) | 2. Acoustic Pause-Duration & Prosody Gating (Hybrid / Engine-Assisted) | 3. Neural Punctuation / ITN & Local LLM Post-Editing |
| :--- | :--- | :--- | :--- |
| **Mechanism** | Multi-tier token FSM using `DictationMode`, left/right lexical context guards, collocation blocklists, command-chaining rules, and utterance-boundary checks. | Combines deterministic command grammar with word-level timestamps `(start_ms, end_ms)` and Silero VAD silence gaps (`gap_before_ms`, `gap_after_ms`) + optional pitch/energy reset. | Transformer PnC/ITN tagger or local 1B–8B LLM rewriting raw ASR text using full semantic sentence context. |
| **Latency** | **`< 0.2 ms`** (pure CPU string/token pass). | **`< 0.5 ms`** once engine exposes word timestamps. | **`50–800 ms`** (CPU/GPU neural forward pass). |
| **Hallucination Risk** | **Zero.** Purely rule-bound and unit-testable. | **Zero.** Never invents or rewrites non-command words. | **Non-zero.** LLMs can silently drop negations (`"no chest pain"` → `"chest pain"`), alter dosages, or over-edit phrasing without strict verification. |
| **Live Streaming (`LiveTyper`)** | **Fully compatible** (with tail-hold buffer for multi-word triggers like `new paragraph` / `scratch that`). | **Compatible** on committed segments (slight ~200 ms lookahead for post-command pause confirmation). | **Incompatible with live character streaming**; must run as a batch post-pass or sentence-commit rewrite. |
| **Accuracy on Ambiguous Single Words (`stop`, `period`, `colon`)** | **High (~90–95%)** when guarded by strict rules (e.g., disallowing `stop` mid-clause unless chained), but cannot resolve syntactically valid ambiguities like `"Wait period"` vs `"Wait."` spoken fluently. | **Very High (~97–99%)** — matches Dragon Medical One's proven behavior: `"do not stop the medication"` has `< 60 ms` gaps around `"stop"`, whereas `"Patient stable [220ms] stop [180ms]"` cleanly clears the acoustic pause gate. | **Very High (~98%+)** on semantic nuance (`"her period was late"` vs `"done period"`), even with zero pause, when properly constrained. |
| **Primary Failure Modes** | Mid-sentence semantic edge cases not covered by collocation lists; overly aggressive rules if single-word `"stop"` is left unguarded. | **"Thinking Pause" Trap** (pausing before `"colon"` in `"sigmoid ... colon"` can false-trigger if lexical guards are omitted) and **fast speakers** who omit pauses before `"comma"`. | Latency spikes, VRAM/RAM contention with GGUF ASR models, subtle paraphrasing drift, medical liability if unverified. |
| **Dependencies / Footprint** | **0 MB** — pure Rust inside Murmur. | Requires exposing word timestamps from `tinyasr` / `transcribe-cpp` (no extra model weights). | Requires separate neural PnC/ITN model (`50–300 MB`) or local LLM runtime (`2–6 GB` RAM/VRAM via `llama-swap`/Ollama). |

#### Concrete Deterministic Guard Rules (Why Context Beats Naive Replacement)

Even **without** word timestamps (Layer 1, implemented today), a disciplined finite-state contextual parser eliminates >95% of false positives by enforcing five strict invariants:

1. **Command Tiering by Risk:**
   - **Tier A — Low-Ambiguity Multi-Word Commands** (`new line`, `new paragraph`, `question mark`, `exclamation mark`, `full stop`, `scratch that`, `سطر جديد`, `فقرة جديدة`, `علامة استفهام`, `علامة تعجب`): Safe in `Commands` mode almost anywhere, guarded only against exact nominal/verbal idioms (`"new line of"`, `"scratch that itch"`, `"scratch that rash"`).
   - **Tier B — Moderate-Ambiguity Single-Word Punctuation** (`comma`, `semicolon`, `colon`, `period`, `فاصلة`, `نقطة`): Blocked when preceded by English determiners/prepositions/possessives/adjectives (`a`, `an`, `the`, `my`, `her`, `his`, `this`, `that`, `for`, `of`, `in`, `sigmoid`, `ascending`, `descending`, `transverse`, `menstrual`, `grace`, `time`, `probation`) or followed by nominal collocations (`period of`, `colon cancer`, `colonoscopy`, `colon polyp`, `نقطة دم`, `نقطة ضعف`, `نقطة تحول`).
   - **Tier C — High-Ambiguity Tokens (`stop`):** **Never** interpreted as `.` mid-sentence in `Natural` mode. Even in `Commands` mode, `"stop"` triggers `.` **only** when:
     - Preceded by non-imperative/non-auxiliary words (strictly blocked after `do not`, `don't`, `to`, `will`, `can`, `please`, `never`, `bus`, `full`, `pit`, `non`), **AND**
     - Either at the **end of the utterance** OR immediately followed by another structural command (`new line`, `new paragraph`) or an existing sentence-boundary punctuation mark.
2. **Literal Escape Prefix:** Saying `"literal period"` or `"literal comma"` outputs the exact word (`period`, `comma`) and suppresses command firing on the next token.
3. **Duplicate Punctuation Collapse:** Modern ASR engines (`TinyASR`, `Parakeet`, `Cohere`) often auto-punctuate *around* spoken commands, producing `"Patient stable, period."` or `"Assessment, colon:"`. The parser strips redundant ASR-inserted trailing punctuation immediately before an explicit spoken command so `"Patient stable, period."` collapses cleanly to `"Patient stable."` rather than `"Patient stable,.."`.
4. **Bounded `"Scratch That"` Semantics:**
   - Within a single utterance: `"start metoprolol 50 mg scratch that 25 mg"` deletes back to the nearest clause/phrase boundary (last punctuation mark, conjunction, or trailing N words, configurable) so the spoken correction replaces only the mistaken clause rather than wiping an entire paragraph.
   - Standalone utterance (`"scratch that"`): When delivered to Quick Note or an active session, triggers a single-step undo of the immediately preceding utterance (and never fires blindly on `"do not scratch that rash"`).
5. **Post-Command Capitalization & Spacing FSM:**
   - `.`, `?`, `!`, `\n\n` → set `cap_next = true` (for Latin scripts), strip preceding space, insert trailing single space (except before `\n`).
   - `,`, `،`, `;`, `؛`, `:` → `cap_next = false` (except `:` followed by `\n`), strip preceding space, insert trailing single space.
   - `\n`, `\n\n` → strip trailing spaces on the preceding line and leading spaces on the following line.

---

### 2.3 Recommended Hybrid Architecture for Murmur

Rather than choosing one approach, Murmur should combine all three in a clean **3-Layer Progressive Architecture** where each higher layer is strictly additive and optional:

```mermaid
flowchart TD
    RAW["Raw ASR Output<br/>(Text + optional future Word Timestamps)"] --> MODE{"DictationMode"}
    MODE -->|Literal| OUT_LIT["Vocab Fixed/Off Only<br/>(Zero command rewriting)"]
    MODE -->|Natural / Commands| L1["Layer 1: Deterministic Contextual FSM (Now · < 0.2 ms)<br/>• Tiered EN + AR + EU punctuation & layout<br/>• Left/right lexical & clinical collocation guards<br/>• Clinical vitals & dosing (120 over 80 → 120/80)<br/>• Bounded 'scratch that' + duplicate-punct collapse"]
    L1 --> L2{"Layer 2: Word Timestamps +<br/>VAD Pause Metadata Available?<br/>(Future Engine Hook)"}
    L2 -->|Yes| GATE["Acoustic Pause Gate<br/>• Confirm Tier B/C triggers with gap_before ≥ 160 ms<br/>• Suppress mid-fluent collisions automatically<br/>• Preserve lexical guards against thinking pauses"]
    L2 -->|No| L3
    GATE --> L3{"Layer 3: Opt-In Local LLM Polish?<br/>(Future Back-End · Profile/Button)"}
    L3 -->|Off Default| FINAL["LiveTyper / Clipboard / Quick Note / History"]
    L3 -->|Opt-In| LLM["Local OpenAI-Compatible LLM<br/>(llama-swap / Ollama / llama.cpp)"] --> VERIFY["Deterministic Clinical Safety Verifier<br/>• Numeric & unit invariance check<br/>• Negation preservation check<br/>• Max edit-ratio bound"] --> FINAL
```

**Why this hybrid architecture wins:**
- **Today (v0.3.x):** Users get immediate, deterministic, `< 0.2 ms` spoken punctuation (EN + AR), `"scratch that"`, and clinical numeric formatting across **all 7 engine families + BYOM + API**, with `DictationMode` (`Natural` / `Commands` / `Literal`) giving instant user control.
- **Next (Engine Enhancement):** Adding word timestamps to `tinyasr_engine.rs` and `gguf_engine.rs` upgrades Layer 1's Tier B/C triggers with Dragon-style acoustic pause gating **without changing the UI or adding model weight**.
- **Later (Power/Clinical Workflows):** Adding an opt-in local LLM pass (e.g., via `llama-swap`) enables full prose cleanup and SOAP note structuring **only** when explicitly requested and guarded by a deterministic numeric/negation verifier.

---

## Section 3 — Vocabulary & Biasing Strategy Analysis (`Smart` vs `Fixed` vs `Off` + Editable Presets)

### 3.1 How Murmur's Vocabulary Engine Works Today (`src/vocab.rs`)

Murmur already solves the classic ASR hotword cap bottleneck through a **two-stage architecture**:

1. **Stage 1 — Native Decoder Biasing (Top-64 Priority Cap):**
   - `VocabConfig::decoder_priority_phrases(64)` selects the 64 highest-priority active phrases in strict precedence:
     - **Tier 1:** User standalone `custom_terms` and `replacements` targets
     - **Tier 2:** Enabled user custom `VocabPack` entries
     - **Tier 3:** Round-robin rare domain terms (`>= 5` chars) from enabled built-in packs (`medical`, `engineering`, `science`, `finance_legal`, `arabic`, `european`)
   - Feeds directly into:
     - `tinyasr`'s native Aho-Corasick BPE `ContextGraph` (`set_context_phrases`, weight `context_bias_score` clamped `0.5..=4.0`, 64-phrase cap)
     - `transcribe-cpp`'s `RunOptions.vocabulary` (64-phrase cap)
     - OpenAI-compatible API `prompt` field (`api_engine.rs`, up to 48 phrases / ~600 chars)
2. **Stage 2 — Single-Pass `O(N)` Compiled Post-Processor (`CompiledMatcher`):**
   - Lazily compiled and memoized by `VocabConfig::fingerprint()` (`~0.04–0.15 ms` per utterance even with 4,290+ terms and 380+ rules active).
   - Executes in strict token order:
     1. Longest-first exact `spoken → written` phrase rules (1 to 5 adjacent tokens)
     2. Optional filler-word removal (`uh`, `um`, `umm`, `uhh`, `erm`, `hmm`)
     3. 2-word and 3-word **split-compound phonetic rescue** (`"new mo thorax"` → `"pneumothorax"`, `"a torva statin"` → `"atorvastatin"`, `"choly cystectomy"` → `"cholecystectomy"`), requiring ASCII alphabetic tokens, joined length `>= 8`, and **at least one token outside `common_en_shield()`**
     4. Exact **canonical casing** (`"postgresql"` → `"PostgreSQL"`, `"github"` → `"GitHub"`, shielded against common English words)
     5. Single-word **sound-alike phonetic rescue** (`"metaprolol"` → `"metoprolol"`, `"lissinopril"` → `"lisinopril"`), requiring ASCII alphabetic token `>= 6` chars, not already in `exact_terms`, not in `common_en_shield()`, matching `phonetic_skeleton()`, and clearing tight Levenshtein thresholds (`max_dist = clamp(len/5, 1, 2)`, `min_ratio >= 0.78`; compound `max_dist = clamp(len/4, 1, 3)`, `min_ratio >= 0.72`).

---

### 3.2 Deep Comparison: `VocabBiasMode` (`Smart` vs. `Fixed` vs. `Off`)

Exposing a single clear 3-way **`VocabBiasMode`** setting unifies decoder biasing, exact rules, and phonetic rescue into predictable mental models for every user persona:

| Behavior / Pipeline Stage | **`Smart` Mode (Default)** | **`Fixed` (Exact) Mode** | **`Off` Mode** |
| :--- | :---: | :---: | :---: |
| **Top-64 Native Decoder Biasing** (`ContextGraph` / GGUF `vocabulary` / API `prompt`) | **On** (full configured `context_bias_score`) | **Optional / Conservative** (user standalone + custom packs only, or exact-rule targets; prevents domain-pack decoder drift) | **Off** (empty hotword list / empty API prompt) |
| **Exact `spoken → written` Phrase Rules** | **On** (User > Custom > Built-in) | **On** (100% deterministic; zero fuzzy guessing) | **Off** |
| **Canonical Casing** (`postgresql` → `PostgreSQL`) | **On** (shielded) | **On** (shielded) | **Off** |
| **Single-Word Phonetic Rescue** (`metaprolol` → `metoprolol`) | **On** (Common-English-shielded) | **Off** | **Off** |
| **Split-Compound Rescue** (`new mo thorax` → `pneumothorax`) | **On** (Common-English-shielded) | **Off** | **Off** |
| **Filler Removal (`remove_fillers`)** | Independent user toggle | Independent user toggle | Independent user toggle (or bypassed in Literal) |
| **Best Suited For** | Clinical notes, software engineering, scientific writing, daily productivity where ASR splits/misspells rare jargon across all 7 engines. | Legal verbatim transcription, creative writing, uncommon surnames/brands, multilingual code-switching where fuzzy guesses are unacceptable. | ASR model benchmarking, debugging raw model output, or piping raw audio transcripts into an external downstream LLM. |
| **Precision / Recall Profile** | **Max Recall** on rare medical/tech terms; **High Precision** via `common_en_shield` + tight edit ratio. | **100% Precision** (never surprises the user); recall limited to explicit rules & exact decoder hits. | **Baseline ASR** (zero app-layer vocabulary modification). |

#### Edge Cases & Hardening in `Smart` Mode
While `common_en_shield.txt.gz` prevents corrupting everyday English, three subtle edge cases deserve explicit guardrails in `src/vocab.rs`:
1. **Unshielded Proper Nouns & Brand Names:** A rare surname or startup name (not in the common English shield) might share a phonetic skeleton with an enabled 3,000-term Medical pack word (e.g., a proper noun colliding within edit distance 2 of a drug name).
   - *Mitigation:* Never run single-word phonetic rescue on mid-sentence **Capitalized Proper Nouns** (tokens capitalized when not at sentence start) unless the target domain term itself is capitalized; and let users add any word to a personal **Ignore / Shield list** (or drop to `Fixed` mode per-app).
2. **Decoder Over-Biasing (`context_bias_score`):** Setting TinyASR's `ContextGraph` weight too high (`> 3.0`) on short phrases (`< 5` chars) can cause acoustic hallucinations where normal words morph into biased hotwords.
   - *Mitigation:* Murmur already enforces `>= 5` chars for Tier-3 built-in hotwords and clamps `context_bias_score` to `0.5..=4.0` (recommended default `1.8–2.2`, auto-dampened in `Fixed` mode).
3. **Homophone / Context Collisions Across Packs:** When all 6 built-in packs are enabled simultaneously, ambiguous acronyms (e.g., `PE` = Pulmonary Embolism vs. Private Equity vs. Portable Executable) should stay normalized only in form, never expanded unless explicitly configured by the user.

---

### 3.3 Multilingual Vocabulary & Normalization Considerations

A single ASCII-centric phonetic algorithm **cannot** be applied naively across all world scripts. Murmur's architecture should stratify vocabulary normalization by script family:

| Script Family | Why English `phonetic_skeleton()` Fails or Applies | Correct Deterministic Normalization Strategy |
| :--- | :--- | :--- |
| **English & Greek/Latin Technical Loanwords** | Works exceptionally well (`pn→n`, `ph→f`, `ch→k`, vowel collapse) because English clinical/tech ASR errors preserve consonant skeletons while mangling Greek/Latin spelling and word boundaries. | Keep `phonetic_skeleton()` + Levenshtein strictly gated to ASCII alphabetic tokens (`len >= 6`, compound `len >= 8`) outside `common_en_shield()`. |
| **Arabic (`العربية`)** | **Catastrophic if vowel-stripped or naively fuzzy-matched:** Arabic uses consonantal triliteral roots (`ك-ت-ب`, `ع-ل-م`) where short vowel/pattern differences or a 1-consonant swap change words into completely different real words (`قلب` heart vs. `كلب` dog; `سقم` vs. `سلم`). | **Zero fuzzy consonant-skeleton guessing.** Instead use **Arabic Orthographic Key Normalization** during exact `phrase_rules` & `canonical_case` lookup: fold Alef/Hamza forms (`أ`/`إ`/`آ` → `ا`), Taa Marbuta (`ة` → `ه`), Alef Maqsura (`ى` → `ي`), strip Tashkeel (`U+064B..U+065F`) and Tatweel (`ـ`) *only for lookup keys*, and emit the canonical formal Arabic spelling (`إن شاء الله`, `تخطيط القلب`, `ارتفاع ضغط الدم`). |
| **European Languages (ES / FR / DE / IT / PT)** | Diacritics (`é`, `ü`, `ñ`, `ç`, `ã`) are frequently dropped by quantized or English-biased ASR models, yet German compound nouns and French/Spanish short words contain critical minimal pairs (`si` vs. `sí`, `a` vs. `à`, `ou` vs. `où`, `se` vs. `sé`). | Use **Diacritic-Folded Exact Lookup** (`NFD` strip combining marks) **only** for unambiguous terms (`len >= 5`, not in a per-language minimal-pair ambiguity shield) to restore canonical accents (`"munchen"` → `"München"`, `"sao paulo"` → `"São Paulo"`, `"hematologie"` → `"hématologie"`). |
| **CJK (Chinese / Japanese / Korean)** | No whitespace boundaries between words; `split_word_tokens()` yields entire sentences as single tokens, and phonetic homophones (Pinyin / Kana) differ completely in Hanzi/Kanji characters. | Require **character-level Aho-Corasick substring matching** for exact `spoken → written` rules (disjoint from space-delimited Latin matching). True homophone disambiguation (`同音词`) belongs strictly in the **ASR decoder / language model** (Model Layer), not post-hoc edit distance. |

---

### 3.4 Editable, Importable & Exportable Preset Packs Architecture

Murmur currently compiles its 6 built-in packs into compressed gzip assets (`assets/vocab/*.txt.gz`), giving instant `< 2 ms` startup and zero external file breakage — while custom user packs live in `settings.json` (`VocabConfig::packs`). To make **both** built-in and custom packs transparent, editable, and shareable without bloating `settings.json` or losing user edits across app updates:

1. **Non-Destructive Built-In Pack Overrides (`BuiltinPackOverride`):**
   Instead of copying 3,060 medical terms into `settings.json` when a user removes one troublesome word or adds one local drug brand, store compact per-pack deltas in `VocabConfig`:
   ```rust
   pub struct BuiltinPackOverride {
       pub pack_id: String,                    // e.g. "medical"
       pub disabled_terms: Vec<String>,        // Terms suppressed from built-in pack
       pub disabled_rules: Vec<String>,        // Normalized spoken keys suppressed
       pub added_terms: Vec<String>,           // User additions scoped to this pack
       pub added_rules: Vec<ReplacementRule>,  // User rules overriding built-in rules
   }
   ```
   - Supports **Reset to Default** in 1 click.
   - Automatically inherits new terms added in future Murmur updates without clobbering user customizations.
   - Also offer a **"Clone to Custom Pack"** action for users who want a fully standalone editable fork.
2. **Strict Precedence Order (`CompiledMatcher::build`):**
   `User Standalone Terms/Rules` **>** `User Custom Packs` **>** `Built-In Pack Overrides (additions)` **>** `Built-In Pack Defaults (minus disabled entries)`.
3. **Portable Import / Export Formats:**
   - **JSON Pack Format (`.murmur-vocab.json`):** Versioned, schema-validated bundle (`schema_version`, `name`, `language`, `description`, `terms`, `replacements`, `snippets`) for community sharing (e.g., Cardiology, Radiology, Rust/Embedded, Legal).
   - **Plain-Text / TSV Format (`.txt` / `.tsv`):** Matching Murmur's existing `#TERMS` / `#RULES` (`spoken\twritten`) format so clinicians and engineers can import directly from Excel/Google Sheets or Dragon custom word lists.
   - **Import Safety:** Sanitize control characters, deduplicate case-insensitively, reject malformed/oversized payloads cleanly, and recompute `VocabConfig::fingerprint()` so `CompiledMatcher` recompiles in `< 1 ms` with zero restart.

---

## Section 4 — Strict System Boundary: Front-End / App Layer vs. Model / Back-End Layer

A common failure mode in dictation software is blurring responsibilities between deterministic text processing and probabilistic neural inference — leading to sluggish live typing, unpredictable edits, bloated binaries, or unmaintainable hacks. Murmur enforces a **hard architectural boundary**.

### 4.1 Architectural Boundary Diagram

```mermaid
flowchart TB
    subgraph FE["FRONT-END / APP LAYER (Murmur v0.3.x — Implemented Now)"]
        direction LR
        F1["DictationMode<br/>Natural · Commands · Literal"]
        F2["VocabBiasMode<br/>Smart · Fixed · Off"]
        F3["Contextual Spoken Punctuation<br/>EN + AR + 'scratch that'<br/>& Clinical Vitals (120/80)"]
        F4["Editable & Import/Export<br/>Built-In + Custom Packs"]
        F5["Quick Note Scratchpad<br/>Inline History Undo/Redo<br/>Unlimited Storage + Smart Cleanup"]
    end

    subgraph CONTRACT["CLEAN ENGINE CONTRACT (Trait / Struct Boundary)"]
        C1["Input: 16 kHz PCM + Top-K Bias Phrases + Language/ITN Hints"]
        C2["Output: Text + Detected Lang + Latency + (Future) Word Timestamps & Speaker Spans"]
    end

    subgraph BE["ASR MODEL & BACK-END LAYER (Future Work)"]
        direction LR
        B1["Word Timestamps +<br/>VAD Pause-Duration Gating"]
        B2["Unbounded WFST /<br/>Two-Stage Shallow Fusion<br/>(> 64 phrase cap)"]
        B3["Native Model ITN &<br/>Intra-Sentence Bilingual<br/>Code-Switching"]
        B4["Local Speaker Diarization<br/>(pyannote-rs / Sortformer)<br/>+ Loopback Meetings"]
        B5["Opt-In Local LLM Polish<br/>& Clinical SOAP Structuring<br/>(llama-swap / OpenAI API)"]
    end

    FE <--> CONTRACT <--> BE
```

---

### 4.2 Authoritative Separation Matrix

| Feature / Capability | Layer Ownership | Status | Technical Rationale & Exact Murmur Integration Point |
| :--- | :--- | :--- | :--- |
| **`DictationMode` (`Natural`, `Commands`, `Literal`)** | **Front-End / App** | **Implemented (v0.3.x)** | Pure behavioral switch controlling deterministic command parsing (`src/settings.rs`, post-ASR pipeline). Zero model changes required; works uniformly across all 7 engine families + BYOM + API. |
| **`VocabBiasMode` (`Smart`, `Fixed`, `Off`)** | **Front-End / App** | **Implemented (v0.3.x)** | Controls whether `src/vocab.rs` emits Top-64 decoder hints, runs exact `phrase_rules`/`canonical_case`, and enables shielded `phonetic_rescue`. Deterministic, instant (`< 0.15 ms`), zero extra dependencies. |
| **Contextual EN + AR Spoken Punctuation & `"scratch that"`** | **Front-End / App** | **Implemented (v0.3.x)** | Tiered lexical FSM with collocation blocklists, Arabic `ة/ه` & native `،`/`؟`/`؛` handling, duplicate punctuation collapse, and bounded clause deletion. Works even on models with no native punctuation (e.g., Arabic `TinyASR`). |
| **Clinical Numeric Formatting (`120 over 80` → `120/80`, dosing units)** | **Front-End / App** | **Implemented (v0.3.x)** | High-precision bounded regex/token patterns for vitals, decimals, and clinical units (`mg`, `mL`, `mcg`, `BID`, `PO`) with zero hallucination risk. |
| **Editable & Importable / Exportable Built-In & Custom Packs** | **Front-End / App** | **Implemented (v0.3.x)** | Pure UI + JSON/TSV serialization + `BuiltinPackOverride` overlay (`src/vocab.rs`, `src/ui/vocab_view.rs`). Reuses existing `CompiledMatcher` cache fingerprint. |
| **Quick Note Floating Scratchpad** | **Front-End / App** | **Implemented (v0.3.x)** | Native `rust-glass` buffer owned by Murmur (`src/ui/`, `src/coordinator.rs`). Eliminates external `SendInput` compatibility issues in remote/EHR/elevated apps and gives clean multi-turn editing. |
| **Inline History Editor with Undo/Redo** | **Front-End / App** | **Implemented (v0.3.x)** | Local SQLite WAL updates (`HistoryStore::update_text` in `src/history.rs`) paired with an in-memory per-card edit stack in `src/ui/history_view.rs`. Also lays the foundation for the future Self-Learning Correction Loop. |
| **Unlimited Storage + Smart Cleanup Rules** | **Front-End / App** | **Implemented (v0.3.x)** | `RetentionPolicy::KeepForever` alongside count/day limits, starred protection, text-only vs. 4:1 IMA-ADPCM WAV (`AudioStorageMode`), audio-only pruning, and `prune_and_vacuum()` in `src/history.rs`. |
| **Word-Level Timestamps + Acoustic Pause-Duration Gating** | **Model / Back-End** | **Future Work** | Requires acoustic frame alignments `(start_ms, end_ms)` per word from `tinyasr::Word` and `transcribe-cpp` segment outputs, plus Silero VAD silence boundaries. Plain transcript strings do **not** contain pause duration information, so genuine Dragon-style micro-pause command gating cannot be faked purely in text. |
| **Unbounded Contextual Biasing (> 64 Phrase Cap)** | **Model / Back-End** | **Future Work** | Both `tinyasr`'s `ContextGraph` and `transcribe-cpp`'s `RunOptions.vocabulary` currently enforce a **64-phrase decoder cap** (to preserve beam-search speed and prevent acoustic false positives). Scaling true in-decoder biasing to 5,000+ clinical/contact terms requires upstream two-stage retrieval or dynamic WFST shallow fusion inside the ASR runtime. |
| **Native Model-Side ITN & Intra-Sentence Bilingual Code-Switching** | **Model / Back-End** | **Future Work** | Utterance-level `TinyLID` (`src/engine/mod.rs`) routes an entire clip to either an English pack or an Arabic pack; speaking *"Start patient on metoprolol بعد الأكل"* in one sentence requires either a unified multilingual joint-decoder model (e.g., Cohere/Canary/Whisper trained on code-switching) or frame-level acoustic language switching. General multi-language ITN (currencies, complex dates, ordinals) likewise belongs in a WFST engine (NeMo/Sparrowhawk) or model-side ITN head. |
| **Local Speaker Diarization (`pyannote-rs` / NVIDIA Sortformer)** | **Model / Back-End** | **Future Work** | Separating *who spoke when* requires neural speaker-embedding & segmentation models (ONNX Runtime / `ort` + `pyannote-segmentation-3.0` + `CAM++` or Streaming Sortformer AOSC) plus word-level timestamps from the ASR engine to align text spans to speaker labels. |
| **Optional Streaming Local LLM Polish & Clinical SOAP Structuring** | **Model / Back-End** | **Future Work** | Semantic restructuring, disfluency rewriting (*"meet at 2... actually 3"*), tone shifting, and turning encounter transcripts into structured **SOAP** notes inherently require generative language modeling (e.g., via an external local OpenAI-compatible server such as `llama-swap`, Ollama, or `llama.cpp`), **plus** a deterministic front-end verification gate for numbers and clinical negations. |

---

### 4.3 Engineering Principles Governing the Boundary

1. **Sub-Millisecond Front-End Budget:** Everything in the Front-End / App Layer must execute in **`< 1 ms`** on CPU, run identically during live streaming (`LiveTyper`) and finalization, add **`0 MB`** of neural weights, and maintain **100% deterministic unit-test coverage** (`cargo test`).
2. **Never Fake Acoustic or Semantic Signals with Fragile Heuristics:** If a capability fundamentally needs acoustic timing (pause-duration gating), acoustic speaker identity (diarization), or deep world semantics (SOAP note restructuring), Murmur documents it honestly in the Model/Back-End roadmap instead of shipping brittle text regexes that silently corrupt user prose.
3. **Preserve Native Portability & Privacy:** Heavy optional back-end capabilities (ONNX diarization runtimes, local LLMs via `llama-swap` / OpenAI-compatible endpoints) must remain strictly **modular, opt-in, and zero-telemetry** so Murmur's core portable executable stays lean (`~11 MB`), instant-launch, and 100% functional offline on standard Windows laptops without a discrete GPU.
4. **Zero Silent Data Loss & Clinical Safety First:** Every transformation in `Natural` or `Commands` mode must be inspectable, reversible (`Quick Note` / `History` Undo/Redo, `Literal` mode escape hatch), and strictly prohibited from fabricating medical values, mutating dosages, or flipping clinical negations.
