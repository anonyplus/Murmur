# Community Vocabulary Store & Plugin Architecture (Design Brainstorm)

> **Status:** Design & documentation proposal only — **no code changes implemented yet**. Open for feedback and collaborator discussion before building.

---

## 1. Community Vocabulary Pack Store (PR-Driven, Lean Default Install)

### Problem
Bundling every specialty lexicon inside `murmur.exe` grows binary size and overwhelms users with packs they don't need. Meanwhile, domain experts (clinicians, lawyers, DevOps engineers, multilingual speakers, researchers) already build high-value terminology lists they could share with everyone.

### Proposed Design: Git-Backed Community Registry

1. **Lean Default Bundle (Ships with Murmur):**
   - Keep only a small, universally useful set of **Recommended Starter Packs** built in (or downloadable on first run), so the base installer stays tiny and clean.
2. **GitHub PR-Submitted Community Packs (`community-packs/`):**
   - Anyone can submit a Pull Request adding or updating a JSON pack under `community-packs/<category>/<pack-id>.json` (using Murmur's existing `ExportedVocabPreset` JSON format!).
   - Example folder structure:
     ```text
     community-packs/
       index.json                  # Auto-generated registry manifest (name, author, version, tags, counts, sha256)
       medical/
         cardiology-en.json
         radiology-en.json
         clinical-ar.json
       engineering/
         kubernetes-devops.json
         rust-systems.json
       languages/
         french-academic.json
         german-legal.json
     ```
3. **Automated GitHub Actions Validation on Every Pack PR:**
   - Validate JSON schema (`name`, `language`, `category`, `license`, `terms[]`, `replacements[]`).
   - Enforce hygiene rules automatically:
     - Deduplicate entries (case-insensitive) and reject common stop-words that could trigger false positives.
     - Reject oversized single packs (e.g., max 15,000 terms) or malformed regex/control characters.
     - Regenerate `community-packs/index.json` with SHA-256 hashes on merge so the client verifies every download.
4. **In-App Community Pack Browser (Future UI):**
   - Inside **Vocabulary → Browse Community Packs**, fetch `index.json` on demand (zero background calls unless opened).
   - Users can **Filter by language / domain**, **Preview terms**, **Download**, **Edit locally** (preserving user overrides across pack updates), **Export JSON**, or **Delete** with one click.
   - Downloaded packs store cleanly in `Data/vocab/community/<pack-id>.json` (portable & backup-friendly).

---

## 2. Plugin & Extension Architecture (Future Brainstorm)

To preserve Murmur's core soul — **pure Rust, low RAM, zero Electron, zero telemetry, safe offline execution** — any future plugin system should stay strictly opt-in, lightweight, and sandboxed.

### Extension Points Worth Supporting

| Extension Type | What It Does | Recommended Mechanism | Safety & Performance |
| --- | --- | --- | --- |
| **1. Declarative Vocab & Command Packs** *(Phase 1)* | Domain terminology, spoken→written rules, custom spoken macros (`"insert signature"` → template) | Pure JSON files (zero executable code!) | 100% safe, `< 0.2 ms` runtime, trivially shareable via GitHub PRs |
| **2. Text Post-Processors** *(Phase 2)* | Custom formatting pipelines (e.g. SOAP clinical note templates, Markdown cleanup, local LLM polish via Ollama / llama.cpp) | HTTP OpenAI-compatible hook OR sandboxed WASM (`wasmtime` / `extism`) | No native DLL crashes, deterministic timeout budget, strictly opt-in |
| **3. Custom Speech Backends** *(Already partially live)* | Connect any local/LAN/cloud ASR server or external diarization worker | Standard `/v1/audio/transcriptions` + optional WebSocket streaming protocol | Zero ABI fragility across Rust compiler versions |
| **4. App-Specific Context Profiles** *(Phase 2)* | Auto-switch active Vocab Pack & Dictation Mode per focused app (e.g., `Commands + Medical` in EHR, `Natural + DevOps` in VS Code, `Arabic` in WhatsApp) | Declarative JSON rules matching process name / window class | Zero external code needed, huge daily productivity boost |

### Why NOT Native Dynamic `.dll` Plugins?
- Rust has no stable ABI; a single `rustc` or struct change breaks every third-party DLL and can crash the host process.
- Security: unsigned DLLs have full user-level OS privileges.
- **Better path:** Start with **declarative JSON packs & app-context profiles** (Phase 1 — zero bloat, zero risk), then evaluate **OpenAI/WebSocket local HTTP adapters** or **sandboxed WASM transforms** (Phase 2) only if real community workflows demand custom code.

---

## 3. Open Questions to Discuss Before Building
1. Should the Community Packs live in a folder inside `anonyplus/Murmur` (`community-packs/`) or in a dedicated lightweight repo (`anonyplus/murmur-packs`) so pack PRs never clutter code commits & CI builds? *(A dedicated `murmur-packs` repo keeps Murmur's git history tiny and lets pack PRs merge in seconds without running a 10-minute Rust/C++ build!)*
2. Which 2–3 packs should remain bundled by default (e.g., concise General Medical + Software & Systems) vs. moved to 1-click Community downloads?
3. Should Community Pack downloads support pinning a version or auto-updating while keeping user edits intact (3-way diff: base pack + user additions/exclusions)?
