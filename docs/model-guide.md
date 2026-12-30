# Model guide and download frontier

Murmur's **Models → Recommended** page and the built-in download list both follow one rule:
**only offer models on the Pareto frontier.** A model stays on the frontier only if it is the cheapest
way to reach its accuracy: each step up in cost (a larger download, or a slower model) must cut the error
rate by at least 3%. Everything below the curve, where you pay more and get the same or worse accuracy,
is hidden from downloads.

Benchmark snapshot: **30 December 2026**. This list is meant to be updated as new models ship (see
[Updating the guide](#updating-the-guide)).

## What you see in the app

1. **Pick a language.** Every Whisper language is listed. English and Arabic use the same controls as all the others.
2. **Pick how switching works.**
   - **Fixed**: always transcribe in this language.
   - **Pair**: detect one of two languages per recording, such as English + Arabic or French + German.
     The second language uses its TinyASR pack.
   - **Auto**: detect across every installed TinyASR language.
3. **Pick a view.**
   - **Top picks** shows up to three models from the frontier: the smallest, a balanced choice and the lowest-error model.
   - **Streaming** shows models that type while you speak.
   - **On stop** shows models that transcribe the whole recording after you release the key.
4. **Speed / Size** (where scores exist) chooses the frontier's cost axis. One option is "how long will I wait";
   the other is "how much do I download".

Each row is labelled **Fastest / Smallest**, **Balanced**, **Step up** or **Best accuracy / Lowest error**, with the
score and speed it was ranked by. Browsing never changes dictation. Only **Use** applies a setup.

### English picks (measured on a ThinkPad T480, i5-8350U)

| Role | Model | Type | Wait after release | WER (FLEURS sample) |
| --- | --- | --- | ---: | ---: |
| Fastest response | TinyASR | Streaming | 439 ms | 13.86% |
| Balanced | Parakeet 110M Q4 | On stop | 490 ms | 12.38% |
| Best accuracy | Canary 180M Flash Q4 | On stop | 785 ms | 9.90% |

These are small-sample laptop measurements. The **Streaming** and **On stop** views use larger published
benchmarks instead.

## How the frontier is computed

Code: [`src/ui/models_view/guide/ladder.rs`](../src/ui/models_view/guide/ladder.rs) · data:
[`src/ui/models_view/guide/benchmarks.rs`](../src/ui/models_view/guide/benchmarks.rs).

1. Collect every catalog model that supports the language and has a score for it. **Missing scores never
   enter a frontier.** A missing score is not treated as a win.
2. Sort by cost: download size (Size) or CPU real-time factor (Speed). The model cards publish one
   throughput per family, so models with equal speed are ordered by download size.
3. Walk from cheapest to most expensive. Keep a model only if it cuts the error rate by **at least 3%**
   compared with the best cheaper model. This stops a Q8 that differs only by benchmark noise from earning a step.
4. Streaming and on-stop models are ranked separately.

A model is offered for download if it appears on **any** frontier: English streaming, English on stop, or any
language with FLEURS scores, on either axis. All TinyASR packs stay listed because each is the smallest live
model for its languages.

### Specialists

A model can stay listed without winning a measured frontier only with a reason a user can act on.
The list is deliberately short:

| Model | Why it stays |
| --- | --- |
| Nemotron 3.5 Streaming 0.6B Q4 | Live typing in languages that have no TinyASR pack |

### Hidden variants

Examples hidden as of this snapshot include larger quantizations whose scores match their Q4/Q5 version or
improve by less than 3%, Canary 1B v2, Whisper Medium, Whisper Large v3 Turbo Q8, Nemotron Speech EN and
Cohere Transcribe Arabic.

- **Installed models are never hidden.** If you already downloaded one, it stays selectable.
- **Full catalog → Show all** reveals every variant for users who want to experiment.

## Data sources

| Data | Used for | Source |
| --- | --- | --- |
| LibriSpeech test-clean WER per exact GGUF quantization | English streaming and on-stop frontiers | transcribe.cpp / [handy-computer GGUF model cards](https://huggingface.co/handy-computer) |
| FLEURS WER/CER per model family, 60+ languages | Multilingual frontiers | [TinyASR benchmark](https://dkaraush.github.io/tinyasr/benchmark.html) |
| CPU real-time factor on a Ryzen 7 4750U | Speed axis | handy-computer GGUF model cards (one figure per family) |
| T480 wait and WER | English top picks | Local benchmark, 30 Dec 2026 |

FLEURS figures are family references, not per-quantization scores, so quantized results may differ slightly.
CER is used for languages without word boundaries (Chinese, Japanese, Korean, Thai, Khmer, Lao, Burmese, Cantonese).

## Updating the guide

1. Add the model to `src/catalog.rs` as usual.
2. Add its scores to `benchmarks.rs`: `ENGLISH_GGUF` for LibriSpeech, `fleurs()` for per-language scores and
   `speed()` for throughput. Values are integer hundredths of a percent (`253` = 2.53%).
3. Run `cargo test`. The frontier is recomputed automatically. A new model that beats an old one pushes the old one
   off the download list. Tests in `ladder.rs` pin the expected listed and hidden models. Update them when the
   frontier intentionally changes.
4. Only add to `SPECIALISTS` with a concrete user-facing reason.

## Importing your own models

**Models → Full catalog → Custom Local Models → Add Local** accepts any `.gguf` (transcribe.cpp) or TinyASR `.tzf` file.

- **Copy into Murmur (portable)**, which is on by default, copies the file into `Data\models\custom\`. The path is saved
  relative to `Data\models\`, so moving or zipping the Murmur folder keeps the model. The confirmation shows
  where the copy was saved. Removing the model from the list **deletes that copy**.
- **Link in place** (toggle off) uses the file where it is. Removing the model only forgets it, so the original
  file is never touched.
- Files you drop into `Data\models\custom\` yourself are picked up automatically when the page opens or when you
  press **Folder**.

Copies are written under a temporary `.part` name and renamed when complete, so a half-copied file never appears.
Importing the same file twice (same name and size) reuses the existing copy.
