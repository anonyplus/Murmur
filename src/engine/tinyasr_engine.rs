//! Pure-Rust zero-dependency TinyASR engine wrapper (AVX2 streaming + full-context
//! second pass, Silero VAD, TinyLID 78-language auto-ID, and native Aho-Corasick
//! `ContextGraph` hotword biasing).

use crate::catalog::{TINYASR_LID, TINYASR_PAR, TINYASR_VAD, companion_path, find_model, model_path};
use crate::portable::PortablePaths;
use crate::vocab::VocabConfig;
use anyhow::{Result, bail};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tinyasr::{Event, Models, Options, Session, Transcription, Word};

#[allow(dead_code)]
pub struct LoadedTinyAsr {
    pub model_id: String,
    pub models: Models,
}

impl LoadedTinyAsr {
    pub fn load(paths: &PortablePaths, model_id: &str) -> Result<Self> {
        let Some(spec) = find_model(model_id) else {
            bail!("unknown TinyASR model {model_id}");
        };
        let asr_path = model_path(paths, spec);
        if !asr_path.exists() {
            bail!("{} is not downloaded yet", spec.name);
        }
        Self::load_from_path(paths, model_id, &asr_path, spec.name)
    }

    pub fn load_from_path(
        paths: &PortablePaths,
        model_id: &str,
        asr_path: &Path,
        display_name: &str,
    ) -> Result<Self> {
        let vad_path = companion_path(paths, TINYASR_VAD);
        if !asr_path.exists() {
            bail!("TinyASR file not found: {}", asr_path.display());
        }
        if !vad_path.exists() {
            bail!("Silero VAD asset missing — download any TinyASR Language Pack once to fetch silero_vad.onnx");
        }

        let mut models = Models::load_file(asr_path, &vad_path)
            .map_err(|e| anyhow::anyhow!("TinyASR load failed: {e}"))?;

        let par_path = companion_path(paths, TINYASR_PAR);
        if par_path.exists() {
            let _ = models.set_para_file(Some(&par_path));
        }

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 4))
            .unwrap_or(4);
        models.set_threads(threads);

        log::info!(
            "Loaded TinyASR '{display_name}' (langs={:?}, threads={threads})",
            models.langs()
        );
        Ok(Self {
            model_id: model_id.to_string(),
            models,
        })
    }

    /// Offline full-context transcription with native Aho-Corasick `ContextGraph` biasing.
    pub fn transcribe_batch(
        &self,
        pcm: &[f32],
        lang: &str,
        vocab: &VocabConfig,
        cancel: &AtomicBool,
    ) -> Result<String> {
        let mut tr = Transcription::new(&self.models, lang, tinyasr::DEFAULT_BEAM)
            .map_err(|e| anyhow::anyhow!("TinyASR session failed: {e}"))?;

        let phrases = vocab.decoder_priority_phrases(64);
        if !phrases.is_empty() {
            let refs: Vec<&str> = phrases.iter().map(|s| s.as_str()).collect();
            tr.set_context_phrases(&refs, vocab.context_bias_score.clamp(0.5, 4.0));
        }

        // Push audio in 0.5 s slices so cancellation reacts immediately on long clips.
        for chunk in pcm.chunks(8000) {
            if cancel.load(Ordering::SeqCst) {
                bail!("cancelled");
            }
            tr.push(chunk);
        }
        tr.finish();

        let mut words: Vec<Word> = Vec::new();
        for piece in tr {
            if cancel.load(Ordering::SeqCst) {
                bail!("cancelled");
            }
            words.extend(piece);
        }
        Ok(join_words(&words))
    }

    /// Create a live streaming session (Zipformer2 transducer + full-context sentence re-decodes
    /// + native `ContextGraph` hotword biasing).
    ///
    /// Uses `low_cpu: true` with `beam: DEFAULT_BEAM` (4): mid-sentence live refreshes run greedy
    /// (`beam = 1`, ~3–4× faster!) so long continuous paragraphs NEVER exceed TinyASR's `0.45` RTF
    /// throttle (which would otherwise permanently kill `stream` and stall output for several
    /// seconds), while every sentence commit and final stop still decode at full `beam = 4`!
    pub fn start_stream<'m>(
        &'m self,
        lang: &str,
        vocab: &VocabConfig,
    ) -> Result<TinyAsrLiveSession<'m>> {
        let opts = Options {
            low_cpu: true,
            beam: tinyasr::DEFAULT_BEAM,
            ..Default::default()
        };
        let mut session = Session::new(&self.models, lang, opts)
            .map_err(|e| anyhow::anyhow!("TinyASR live session failed: {e}"))?;

        let phrases = vocab.decoder_priority_phrases(64);
        if !phrases.is_empty() {
            let refs: Vec<&str> = phrases.iter().map(|s| s.as_str()).collect();
            session.set_context_phrases(&refs, vocab.context_bias_score.clamp(0.5, 4.0));
        }

        Ok(TinyAsrLiveSession {
            session,
            committed: Vec::new(),
            partial_open: Vec::new(),
            partial_tail: Vec::new(),
        })
    }
}

pub struct TinyAsrLiveSession<'m> {
    session: Session<'m>,
    committed: Vec<Word>,
    partial_open: Vec<Word>,
    partial_tail: Vec<Word>,
}

impl<'m> TinyAsrLiveSession<'m> {
    /// Feed 16 kHz PCM samples and return `(committed_text, tentative_text)` if updated.
    pub fn push(&mut self, pcm: &[f32]) -> Option<(String, String)> {
        let events = self.session.push(pcm);
        if events.is_empty() {
            return None;
        }
        let mut changed = false;
        for ev in events {
            match ev {
                Event::Commit(words) => {
                    self.committed.extend(words);
                    self.partial_open.clear();
                    self.partial_tail.clear();
                    changed = true;
                }
                Event::Replace(words) => {
                    self.committed = words;
                    self.partial_open.clear();
                    self.partial_tail.clear();
                    changed = true;
                }
                Event::Partial { open, tail } => {
                    self.partial_open = open;
                    self.partial_tail = tail;
                    changed = true;
                }
                Event::Eou { .. } => {}
            }
        }
        if changed {
            Some(self.snapshot())
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub fn finish(mut self) -> String {
        let events = self.session.finish();
        for ev in events {
            match ev {
                Event::Commit(words) => self.committed.extend(words),
                Event::Replace(words) => self.committed = words,
                Event::Partial { .. } | Event::Eou { .. } => {}
            }
        }
        join_words(&self.committed)
    }

    fn snapshot(&self) -> (String, String) {
        let c = join_words(&self.committed);
        let mut tent_words = Vec::with_capacity(self.partial_open.len() + self.partial_tail.len());
        tent_words.extend_from_slice(&self.partial_open);
        tent_words.extend_from_slice(&self.partial_tail);
        let t = join_words(&tent_words);
        (c, t)
    }
}

pub fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for w in words {
        let txt = w.text.trim();
        if txt.is_empty() {
            continue;
        }
        if !out.is_empty() && !w.join && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(txt);
    }
    out.trim().to_string()
}

/// TinyLID + Silero VAD wrapper for ~25 ms English <-> Arabic auto-detection.
pub struct LoadedTinyLid {
    model: Arc<tinyasr::lid::Model>,
}

impl LoadedTinyLid {
    pub fn load(paths: &PortablePaths) -> Result<Self> {
        let lid_path = companion_path(paths, TINYASR_LID);
        let vad_path = companion_path(paths, TINYASR_VAD);
        if !lid_path.exists() || !vad_path.exists() {
            bail!("TinyLID or Silero VAD asset not downloaded yet");
        }
        let mut model = tinyasr::lid::Model::from_file(&lid_path)
            .map_err(|e| anyhow::anyhow!("TinyLID load failed: {e}"))?;
        let vad_bytes = std::fs::read(&vad_path)?;
        model
            .set_vad(&vad_bytes)
            .map_err(|e| anyhow::anyhow!("TinyLID VAD load failed: {e}"))?;
        model.set_threads(2);
        log::info!("Loaded TinyLID (Silero VAD gated, {} langs)", model.languages().len());
        Ok(Self {
            model: Arc::new(model),
        })
    }

    /// Detect between candidate languages (e.g., `&["en", "ar"]`).
    pub fn detect(&self, pcm: &[f32], candidates: &[&str]) -> Option<(String, f32)> {
        self.model.detect(pcm, candidates)
    }
}
