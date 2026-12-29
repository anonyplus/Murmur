# Security & Privacy Policy

## Privacy-by-Design Architecture

Murmur is built as a **100% local, offline-first** dictation studio:

- **Zero Cloud Telemetry:** Microphone audio and transcription history never leave your device.
- **On-Demand Model Downloads Only:** The only network requests Murmur ever makes occur when you explicitly click **Download** in the **Models** view (fetching open-source model weights over HTTPS via `rustls` from Hugging Face).
- **Cryptographic Integrity Checks:** Model downloads are verified against pinned SHA-256 checksums where available in `src/catalog.rs` and written atomically via `.part` temporary files.
- **Local-Only Storage:** All settings, SQLite history, and optional compressed audio clips live strictly inside `Data/` (portable mode) or `%LOCALAPPDATA%\Murmur\Data` (installed mode).

## Reporting a Vulnerability

If you discover a security issue (for example, in model download handling, clipboard restoration, SQLite queries, or Win32 input hook isolation):

1. **Please do not open a public GitHub issue** with exploit details.
2. Instead, report it privately via **GitHub Security Advisories** (`Security` tab → `Report a vulnerability` on `anonyplus/Murmur`).
3. Include a clear description, reproduction steps, Windows/OS version, and Murmur version.

We aim to acknowledge reports within 72 hours and ship a fix promptly.
