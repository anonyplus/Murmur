//! Native AVX2 `transcribe-cpp` GGUF engine wrapper supporting ALL GGUF model families
//! (Parakeet, Cohere Transcribe, Canary, Nemotron, Moonshine, Whisper) and per-family
//! runtime options (Task Translate→EN, Language pin, Punctuation, ITN, Transcript Style).

use crate::catalog::{family_meta, find_model, model_path};
use crate::portable::PortablePaths;
use crate::settings::GgufEngineOptions;
use crate::vocab::VocabConfig;
use anyhow::{Result, bail};
use std::path::Path;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use transcribe_cpp::{
    Backend, CancelToken, Itn, Model, ModelOptions, Pnc, RunOptions, Session, SessionOptions,
    StreamOptions, Task, TranscriptStyle,
};

static INIT_BACKENDS: Once = Once::new();

pub fn ensure_backends_initialized() {
    INIT_BACKENDS.call_once(|| {
        transcribe_cpp::disable_logging();
        if let Err(e) = transcribe_cpp::init_backends_default() {
            log::warn!("transcribe-cpp backend init warning: {e}");
        }
        let count = transcribe_cpp::device_count();
        log::info!("transcribe-cpp initialized ({count} compute backend device(s))");
    });
}

pub struct LoadedGguf {
    pub model_id: String,
    pub _model: Model,
    pub session: Session,
}

impl LoadedGguf {
    pub fn load(paths: &PortablePaths, model_id: &str) -> Result<Self> {
        let Some(spec) = find_model(model_id) else {
            bail!("unknown GGUF model {model_id}");
        };
        let path = model_path(paths, spec);
        if !path.exists() {
            bail!("{} is not downloaded yet", spec.name);
        }
        Self::load_from_path(model_id, &path, spec.name)
    }

    pub fn load_from_path(model_id: &str, path: &Path, display_name: &str) -> Result<Self> {
        ensure_backends_initialized();
        if !path.exists() {
            bail!("Model file not found: {}", path.display());
        }

        let opts = ModelOptions {
            backend: Backend::Cpu,
            no_mmap: false,
            ..Default::default()
        };
        let model = Model::load_with(path, &opts)
            .map_err(|e| anyhow::anyhow!("Failed to load {display_name}: {e}"))?;

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6) as i32)
            .unwrap_or(4);
        let sess_opts = SessionOptions {
            n_threads: threads,
            ..Default::default()
        };
        let session = model
            .session_with(&sess_opts)
            .map_err(|e| anyhow::anyhow!("Failed to open session for {display_name}: {e}"))?;

        log::info!(
            "Loaded GGUF '{display_name}' (arch={}, backend={:?}, threads={threads})",
            model.arch(),
            model.backend()
        );
        Ok(Self {
            model_id: model_id.to_string(),
            _model: model,
            session,
        })
    }

    pub fn supports_streaming(&self) -> bool {
        self._model
            .capabilities()
            .map(|c| c.supports_streaming)
            .unwrap_or(false)
    }

    pub fn build_run_options(
        &self,
        language: Option<&str>,
        vocab: &VocabConfig,
        gguf_opts: &GgufEngineOptions,
    ) -> RunOptions {
        let meta = find_model(&self.model_id).map(|s| family_meta(s.family));
        let custom_caps = if meta.is_none() {
            self._model.capabilities().ok()
        } else {
            None
        };

        let supports_lang_pin = meta
            .map(|m| m.supports_language_pin)
            .unwrap_or(true);
        let pinned_lang = if supports_lang_pin {
            let l = gguf_opts.language.trim();
            if l.is_empty() || l == "auto" {
                None
            } else {
                Some(l.to_string())
            }
        } else {
            None
        };

        let language = if self.model_id.starts_with("nemotron-3.5-") {
            language.and_then(crate::catalog::nemotron_locale)
        } else {
            language
        };
        let lang = pinned_lang.or_else(|| match language {
            Some("auto") | Some("") | None => None,
            Some(l) => Some(l.to_string()),
        });

        let want_translate = meta
            .map(|m| m.supports_translate && gguf_opts.translate_to_english)
            .unwrap_or_else(|| {
                custom_caps
                    .as_ref()
                    .map(|c| c.supports_translate && gguf_opts.translate_to_english)
                    .unwrap_or(false)
            });

        let pnc = if meta.map(|m| m.supports_pnc).unwrap_or(true) {
            match gguf_opts.punctuation_mode {
                1 => Pnc::On,
                2 => Pnc::Off,
                _ => Pnc::Default,
            }
        } else {
            Pnc::Default
        };

        let itn = if meta.map(|m| m.supports_itn).unwrap_or(true) {
            match gguf_opts.itn_mode {
                1 => Itn::On,
                2 => Itn::Off,
                _ => Itn::Default,
            }
        } else {
            Itn::Default
        };

        let transcript_style = if meta.map(|m| m.supports_transcript_style).unwrap_or(true) {
            match gguf_opts.transcript_style {
                1 => TranscriptStyle::Verbatim,
                2 => TranscriptStyle::Clean,
                _ => TranscriptStyle::Default,
            }
        } else {
            TranscriptStyle::Default
        };

        let mut ro = RunOptions {
            task: if want_translate {
                Task::Translate
            } else {
                Task::Transcribe
            },
            language: lang,
            target_language: if want_translate {
                Some("en".to_string())
            } else {
                None
            },
            pnc,
            itn,
            transcript_style,
            ..Default::default()
        };
        let phrases = vocab.decoder_priority_phrases(64);
        if !phrases.is_empty() {
            ro.vocabulary = phrases;
        }
        ro
    }

    pub fn transcribe_batch(
        &mut self,
        pcm: &[f32],
        language: Option<&str>,
        vocab: &VocabConfig,
        gguf_opts: &GgufEngineOptions,
        cancel_flag: &AtomicBool,
    ) -> Result<(String, Option<String>)> {
        if cancel_flag.load(Ordering::SeqCst) {
            bail!("cancelled");
        }
        let token = CancelToken::new();
        self.session.set_cancel_token(&token);

        // Forward external AtomicBool cancel into transcribe-cpp's CancelToken.
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let done_clone = std::sync::Arc::clone(&done);
        let token_clone = token.clone();
        // SAFETY: polling thread only lives until `done` is set right after `run()` returns.
        let ext_cancel_ptr = cancel_flag as *const AtomicBool as usize;
        let watcher = std::thread::spawn(move || {
            let flag = unsafe { &*(ext_cancel_ptr as *const AtomicBool) };
            while !done_clone.load(Ordering::Relaxed) {
                if flag.load(Ordering::Relaxed) {
                    token_clone.cancel();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        });

        let ro = self.build_run_options(language, vocab, gguf_opts);
        let res = self.session.run(pcm, &ro);
        done.store(true, Ordering::Relaxed);
        let _ = watcher.join();
        self.session.clear_cancel_token();

        match res {
            Ok(tr) => Ok((tr.text.trim().to_string(), tr.language)),
            Err(transcribe_cpp::Error::Aborted { .. }) => bail!("cancelled"),
            Err(e) => Err(anyhow::anyhow!("transcribe-cpp failed: {e}")),
        }
    }

    pub fn begin_stream<'s>(
        &'s mut self,
        language: Option<&str>,
        vocab: &VocabConfig,
        gguf_opts: &GgufEngineOptions,
    ) -> Result<transcribe_cpp::Stream<'s>> {
        let ro = self.build_run_options(language, vocab, gguf_opts);
        self.session
            .stream(&ro, &StreamOptions::default())
            .map_err(|e| anyhow::anyhow!("GGUF stream begin failed: {e}"))
    }
}
