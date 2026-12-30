//! Unified multi-engine speech manager combining Pure-Rust `TinyASR` (with live
//! streaming, TinyLID auto EN <-> AR detection, and `ContextGraph` hotwords) and
//! AVX2 `transcribe-cpp` GGUF engines, plus automatic idle RAM unloading.

pub mod api_engine;
pub mod gguf_engine;
pub mod tinyasr_engine;

use crate::catalog::{
    EngineKind, all_models, find_model, installed_tinyasr_packs, is_custom_model_installed,
    is_lid_installed, is_model_installed, resolve_custom_model_path,
};
use crate::engine::gguf_engine::LoadedGguf;
use crate::engine::tinyasr_engine::{LoadedTinyAsr, LoadedTinyLid};
use crate::portable::PortablePaths;
use crate::settings::{AppSettings, CustomModelEntry};
use crate::vocab::VocabConfig;
use anyhow::{Result, bail};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct TranscriptionResult {
    pub text: String,
    pub model_id: String,
    pub language: String,
    pub latency_ms: u32,
}

#[derive(Clone, Debug)]
pub struct LivePreview {
    pub committed: String,
    pub tentative: String,
}

struct EngineCache {
    tiny_models: HashMap<String, Arc<LoadedTinyAsr>>,
    tiny_lid: Option<Arc<LoadedTinyLid>>,
    loaded_gguf_id: Option<String>,
    last_used: Instant,
}

impl EngineCache {
    fn new() -> Self {
        Self {
            tiny_models: HashMap::new(),
            tiny_lid: None,
            loaded_gguf_id: None,
            last_used: Instant::now(),
        }
    }
}

pub struct EngineManager {
    paths: PortablePaths,
    cache: Mutex<EngineCache>,
    /// Separate lock for the active C++ GGUF session so UI calls like `loaded_summary()`
    /// NEVER deadlock while a streaming GGUF recording is running!
    gguf: Mutex<Option<LoadedGguf>>,
}

pub type LiveStreamHandle = (
    std::sync::mpsc::Sender<Vec<f32>>,
    std::thread::JoinHandle<Option<TranscriptionResult>>,
);

impl EngineManager {
    pub fn new(paths: PortablePaths) -> Self {
        Self {
            paths,
            cache: Mutex::new(EngineCache::new()),
            gguf: Mutex::new(None),
        }
    }

    pub fn loaded_summary(&self) -> Option<String> {
        let c = self.cache.lock();
        let mut names = Vec::new();
        for id in c.tiny_models.keys() {
            names.push(id.clone());
        }
        if let Some(ref gid) = c.loaded_gguf_id {
            names.push(gid.clone());
        }
        if names.is_empty() {
            None
        } else {
            Some(names.join(" + "))
        }
    }

    pub fn unload_all(&self) {
        let mut c = self.cache.lock();
        let unloaded_gguf = if let Some(mut g) = self.gguf.try_lock() {
            let had = g.take().is_some();
            c.loaded_gguf_id = None;
            had
        } else {
            false
        };
        if !c.tiny_models.is_empty() || unloaded_gguf || c.tiny_lid.is_some() {
            log::info!("Unloading idle speech models to reclaim RAM");
            c.tiny_models.clear();
            c.tiny_lid = None;
        }
    }

    pub fn maybe_unload_idle(&self, idle_minutes: u32) {
        if idle_minutes == 0 {
            return;
        }
        let should_unload = {
            let c = self.cache.lock();
            (!c.tiny_models.is_empty() || c.loaded_gguf_id.is_some())
                && c.last_used.elapsed() >= Duration::from_secs(idle_minutes as u64 * 60)
        };
        if should_unload {
            self.unload_all();
        }
    }

    /// Ensure the active model (and TinyLID + tinyasr-ar if Auto EN<->AR is ready)
    /// is loaded into RAM so dictation starts instantaneously.
    pub fn ensure_tiny(&self, model_id: &str) -> Result<Arc<LoadedTinyAsr>> {
        let mut c = self.cache.lock();
        c.last_used = Instant::now();
        if let Some(m) = c.tiny_models.get(model_id) {
            return Ok(Arc::clone(m));
        }
        // Release lock while loading from disk so UI stays 100% responsive.
        drop(c);
        let loaded = Arc::new(LoadedTinyAsr::load(&self.paths, model_id)?);
        let mut c = self.cache.lock();
        c.tiny_models
            .insert(model_id.to_string(), Arc::clone(&loaded));
        c.last_used = Instant::now();
        Ok(loaded)
    }

    pub fn ensure_custom_tiny(&self, entry: &CustomModelEntry) -> Result<Arc<LoadedTinyAsr>> {
        let mut c = self.cache.lock();
        c.last_used = Instant::now();
        if let Some(m) = c.tiny_models.get(&entry.id) {
            return Ok(Arc::clone(m));
        }
        drop(c);
        let path = resolve_custom_model_path(&self.paths, &entry.path);
        let loaded = Arc::new(LoadedTinyAsr::load_from_path(
            &self.paths,
            &entry.id,
            &path,
            &entry.name,
        )?);
        let mut c = self.cache.lock();
        c.tiny_models.insert(entry.id.clone(), Arc::clone(&loaded));
        c.last_used = Instant::now();
        Ok(loaded)
    }

    pub fn ensure_lid(&self) -> Result<Arc<LoadedTinyLid>> {
        let c = self.cache.lock();
        if let Some(ref l) = c.tiny_lid {
            return Ok(Arc::clone(l));
        }
        drop(c);
        let loaded = Arc::new(LoadedTinyLid::load(&self.paths)?);
        let mut c = self.cache.lock();
        c.tiny_lid = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    /// Collect all distinct ISO language codes covered by the installed primary
    /// model and TinyASR language packs so `TinyLID` can route automatically.
    pub fn installed_lid_candidates(&self, settings: &AppSettings) -> Vec<&'static str> {
        let primary = find_model(&settings.active_model_id)
            .filter(|spec| is_model_installed(&self.paths, spec.id));
        let preferred = primary
            .map(|spec| settings.primary_language(spec))
            .unwrap_or("");
        crate::catalog::auto_route_languages(&self.paths, primary, preferred)
    }

    /// True if Automatic Language Detection (`TinyLID`) can actively switch between
    /// 2 or more installed languages right now!
    pub fn bilingual_auto_ready(&self, settings: &AppSettings) -> bool {
        if !settings.auto_bilingual_en_ar || !is_lid_installed(&self.paths) {
            return false;
        }
        self.installed_lid_candidates(settings).len() >= 2
    }

    /// Resolve which installed local model, custom `.gguf`/`.tzf`, or OpenAI-compatible
    /// API endpoint to run.
    pub fn effective_model_id(&self, settings: &AppSettings) -> Option<String> {
        if let Some(ep) = settings
            .api_endpoints
            .iter()
            .find(|e| e.id == settings.active_model_id && !e.base_url.trim().is_empty())
        {
            return Some(ep.id.clone());
        }
        if let Some(entry) = settings
            .custom_models
            .iter()
            .find(|c| c.id == settings.active_model_id)
            && is_custom_model_installed(&self.paths, entry)
        {
            return Some(entry.id.clone());
        }
        if is_model_installed(&self.paths, &settings.active_model_id) {
            return Some(settings.active_model_id.clone());
        }
        for spec in all_models() {
            if is_model_installed(&self.paths, spec.id) {
                return Some(spec.id.to_string());
            }
        }
        for entry in &settings.custom_models {
            if is_custom_model_installed(&self.paths, entry) {
                return Some(entry.id.clone());
            }
        }
        for ep in &settings.api_endpoints {
            if !ep.base_url.trim().is_empty() {
                return Some(ep.id.clone());
            }
        }
        None
    }

    /// Friendly display name for any catalog, custom local, or API model ID.
    pub fn display_name(&self, settings: &AppSettings, model_id: &str) -> String {
        if let Some(ep) = settings.api_endpoints.iter().find(|e| e.id == model_id) {
            return format!("{} (API)", ep.name);
        }
        if let Some(spec) = find_model(model_id) {
            return spec.name.to_string();
        }
        if let Some(entry) = settings.custom_models.iter().find(|c| c.id == model_id) {
            return entry.name.clone();
        }
        crate::catalog::short_model_name(model_id)
    }

    /// Find the best installed model/pack supporting `detected_lang` (preferring the
    /// active primary model if it already supports that language!).
    fn find_installed_model_for_lang(
        &self,
        primary: &'static crate::catalog::ModelSpec,
        lang: &str,
    ) -> Option<&'static crate::catalog::ModelSpec> {
        if primary.lang_codes.contains(&lang) && is_model_installed(&self.paths, primary.id) {
            return Some(primary);
        }
        // Otherwise check all installed TinyASR packs!
        installed_tinyasr_packs(&self.paths)
            .into_iter()
            .find(|&pack| pack.lang_codes.contains(&lang))
            .map(|v| v as _)
    }

    /// Transcribe a recorded 16 kHz mono buffer with optional Auto EN <-> AR TinyLID routing,
    /// native hotword biasing, and vocabulary post-processing.
    pub fn transcribe_pcm(
        &self,
        pcm: &[f32],
        settings: &AppSettings,
        cancel: &AtomicBool,
    ) -> Result<TranscriptionResult> {
        let start = Instant::now();
        let Some(primary_id) = self.effective_model_id(settings) else {
            bail!(
                "No speech model installed yet — open Models tab to download, add a local model, or connect an API"
            );
        };

        // Handle OpenAI-compatible remote/LAN transcription API endpoints.
        if let Some(ep) = settings.api_endpoints.iter().find(|e| e.id == primary_id) {
            let (raw_text, detected_lang) =
                api_engine::transcribe_via_api(ep, pcm, &settings.vocab, cancel)?;
            let processed = settings.vocab.post_process(&raw_text);
            let latency_ms = start.elapsed().as_millis() as u32;
            return Ok(TranscriptionResult {
                text: processed,
                model_id: ep.id.clone(),
                language: detected_lang,
                latency_ms,
            });
        }

        // Handle user-supplied local `.gguf` or `.tzf` models ("Bring Your Own Model").
        if let Some(custom) = settings.custom_models.iter().find(|c| c.id == primary_id) {
            if cancel.load(Ordering::SeqCst) {
                bail!("cancelled");
            }
            let (raw_text, detected_lang) = if custom.is_tinyasr() {
                let model = self.ensure_custom_tiny(custom)?;
                let lang = if custom.default_lang.is_empty() || custom.default_lang == "auto" {
                    model
                        .models
                        .langs()
                        .first()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "en".to_string())
                } else {
                    custom.default_lang.clone()
                };
                let text = model.transcribe_batch(pcm, &lang, &settings.vocab, cancel)?;
                (text, lang)
            } else {
                let resolved = resolve_custom_model_path(&self.paths, &custom.path);
                let mut gslot = self.gguf.lock();
                self.cache.lock().last_used = Instant::now();
                let need_load = gslot
                    .as_ref()
                    .map(|g| g.model_id != custom.id)
                    .unwrap_or(true);
                if need_load {
                    *gslot = None;
                    self.cache.lock().loaded_gguf_id = None;
                    let loaded = LoadedGguf::load_from_path(&custom.id, &resolved, &custom.name)?;
                    self.cache.lock().loaded_gguf_id = Some(custom.id.clone());
                    *gslot = Some(loaded);
                }
                let gguf = gslot.as_mut().unwrap();
                let lang_hint = if custom.default_lang.is_empty() || custom.default_lang == "auto" {
                    None
                } else {
                    Some(custom.default_lang.as_str())
                };
                let (text, det) =
                    gguf.transcribe_batch(pcm, lang_hint, &settings.vocab, &settings.gguf, cancel)?;
                let final_lang = det.unwrap_or_else(|| {
                    if custom.default_lang.is_empty() {
                        "auto".to_string()
                    } else {
                        custom.default_lang.clone()
                    }
                });
                (text, final_lang)
            };
            let processed = settings.vocab.post_process(&raw_text);
            let latency_ms = start.elapsed().as_millis() as u32;
            return Ok(TranscriptionResult {
                text: processed,
                model_id: custom.id.clone(),
                language: detected_lang,
                latency_ms,
            });
        }

        let Some(primary_spec) = find_model(&primary_id) else {
            bail!("Unknown model {primary_id}");
        };

        // Determine target model & language (supporting automatic EN <-> AR switching via TinyLID).
        let (target_id, target_lang) = self.route_language(pcm, primary_spec, settings);

        if cancel.load(Ordering::SeqCst) {
            bail!("cancelled");
        }

        let target_spec = find_model(&target_id).unwrap_or(primary_spec);
        let (raw_text, detected_lang) = match target_spec.engine {
            EngineKind::TinyAsr => {
                let model = self.ensure_tiny(target_spec.id)?;
                let lang = if target_lang == "auto" {
                    target_spec.default_lang
                } else {
                    target_lang.as_str()
                };
                let text = model.transcribe_batch(pcm, lang, &settings.vocab, cancel)?;
                (text, lang.to_string())
            }
            EngineKind::TranscribeCpp => {
                let mut gslot = self.gguf.lock();
                self.cache.lock().last_used = Instant::now();
                let need_load = gslot
                    .as_ref()
                    .map(|g| g.model_id != target_spec.id)
                    .unwrap_or(true);
                if need_load {
                    *gslot = None;
                    self.cache.lock().loaded_gguf_id = None;
                    let loaded = LoadedGguf::load(&self.paths, target_spec.id)?;
                    self.cache.lock().loaded_gguf_id = Some(target_spec.id.to_string());
                    *gslot = Some(loaded);
                }
                let gguf = gslot.as_mut().unwrap();
                let lang_hint = if target_lang == "auto" {
                    None
                } else {
                    Some(target_lang.as_str())
                };
                let (text, det) =
                    gguf.transcribe_batch(pcm, lang_hint, &settings.vocab, &settings.gguf, cancel)?;
                let final_lang = det.unwrap_or_else(|| {
                    if target_lang == "auto" {
                        "auto".to_string()
                    } else {
                        target_lang.clone()
                    }
                });
                (text, final_lang)
            }
        };

        let processed = settings.vocab.post_process(&raw_text);
        let latency_ms = start.elapsed().as_millis() as u32;
        Ok(TranscriptionResult {
            text: processed,
            model_id: target_spec.id.to_string(),
            language: detected_lang,
            latency_ms,
        })
    }

    fn route_language(
        &self,
        pcm: &[f32],
        primary: &'static crate::catalog::ModelSpec,
        settings: &AppSettings,
    ) -> (String, String) {
        let default_lang = settings.primary_language(primary);
        if !self.bilingual_auto_ready(settings) {
            return (primary.id.to_string(), default_lang.to_string());
        }

        let candidates = self.installed_lid_candidates(settings);
        if candidates.len() < 2 {
            return (primary.id.to_string(), default_lang.to_string());
        }

        let Ok(lid) = self.ensure_lid() else {
            return (primary.id.to_string(), default_lang.to_string());
        };

        let Some((lang, prob)) = lid.detect(pcm, &candidates) else {
            return (primary.id.to_string(), default_lang.to_string());
        };

        log::info!(
            "TinyLID auto-route: detected='{lang}' (p={prob:.2}, threshold={:.2}, candidates={candidates:?})",
            settings.lid_arabic_threshold
        );

        let packs = installed_tinyasr_packs(&self.paths);
        pick_route(
            primary,
            default_lang,
            Some((lang.as_str(), prob)),
            settings.lid_arabic_threshold,
            &packs,
        )
    }

    /// Spawn a live streaming worker for `TinyASR` (or streaming GGUF models) with
    /// early bilingual `TinyLID` auto-locking AND **instant streaming finalization**!
    ///
    /// Returns `(pcm_sender, worker_join_handle)` where `worker_join_handle` resolves to
    /// `Option<TranscriptionResult>` directly from `session.finish()` / `stream.finalize()`
    /// (~40–120 ms!) so stopping a streaming recording never re-decodes the entire audio clip!
    pub fn start_live_preview_worker(
        self: &Arc<Self>,
        settings: &AppSettings,
        stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        on_preview: Arc<dyn Fn(LivePreview) + Send + Sync>,
        on_tick: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<LiveStreamHandle> {
        if !settings.live_stream_to_textbox && !settings.live_streaming_preview {
            return None;
        }
        let primary_id = self.effective_model_id(settings)?;

        // API endpoints run cleanly on Stop (avoiding duplicate cloud billing per chunk).
        if settings.api_endpoints.iter().any(|e| e.id == primary_id) {
            return None;
        }

        // User-supplied local `.tzf` / streaming `.gguf` live preview!
        if let Some(custom) = settings.custom_models.iter().find(|c| c.id == primary_id) {
            if custom.is_tinyasr() {
                return self.start_custom_tiny_preview_worker(
                    custom.clone(),
                    settings.vocab.clone(),
                    stop,
                    cancel,
                    on_preview,
                    on_tick,
                );
            }
            return self.start_custom_gguf_preview_worker(
                custom.clone(),
                settings.vocab.clone(),
                settings.gguf.clone(),
                stop,
                cancel,
                on_preview,
                on_tick,
            );
        }

        let spec = find_model(&primary_id)?;
        if !spec.streaming {
            return None;
        }

        if spec.engine == EngineKind::TranscribeCpp {
            return self.start_gguf_preview_worker(
                spec.id,
                settings.primary_language(spec),
                settings.vocab.clone(),
                settings.gguf.clone(),
                stop,
                cancel,
                on_preview,
                on_tick,
            );
        }

        let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
        let mgr = Arc::clone(self);
        let primary_model_id = spec.id.to_string();
        let primary_lang = settings.primary_language(spec).to_string();
        let auto_lid = self.bilingual_auto_ready(settings);
        let lid_candidates = self.installed_lid_candidates(settings);
        let switch_threshold = settings.lid_arabic_threshold;
        let silence_floor = settings.silence_rms_threshold;
        let vocab = settings.vocab.clone();

        let handle = std::thread::Builder::new()
            .name("tinyasr-live".into())
            .spawn(move || -> Option<TranscriptionResult> {
                let Ok(loaded_primary) = mgr.ensure_tiny(&primary_model_id) else {
                    log::warn!("Live stream: failed to load {primary_model_id}");
                    return None;
                };
                let mut active_model_id = primary_model_id.clone();
                let mut active_lang = primary_lang.clone();
                let mut lid_done = !auto_lid || lid_candidates.len() < 2;
                let mut speech_buf: Vec<f32> = Vec::with_capacity(24_000);
                let mut voiced_samples = 0usize;
                let mut updates_emitted = 0u32;
                let mut swap_target: Option<(String, String)> = None;
                let mut finished_raw: Option<(String, u32)> = None;

                {
                    let mut session = match loaded_primary.start_stream(&active_lang, &vocab) {
                        Ok(s) => s,
                        Err(e) => {
                            log::warn!("Live stream init failed: {e}");
                            return None;
                        }
                    };

                    loop {
                        if cancel.load(Ordering::Relaxed) {
                            return None;
                        }
                        let mut chunk = match rx.recv_timeout(Duration::from_millis(25)) {
                            Ok(c) => c,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                on_tick();
                                if stop.load(Ordering::Relaxed) {
                                    // Coalesce any remaining audio tail into ONE push instead of
                                    // running N sequential neural passes!
                                    let mut tail = Vec::new();
                                    while let Ok(rem) = rx.try_recv() {
                                        tail.extend_from_slice(&rem);
                                    }
                                    if !tail.is_empty() {
                                        if !lid_done {
                                            speech_buf.extend_from_slice(&tail);
                                        }
                                        let _ = session.push(&tail);
                                    }
                                    break;
                                }
                                continue;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        // Coalesce any immediately queued audio chunks so CPU hiccups NEVER build
                        // up a multi-second backlog before stop!
                        while let Ok(more) = rx.try_recv() {
                            chunk.extend_from_slice(&more);
                        }
                        on_tick();

                        if !lid_done {
                            speech_buf.extend_from_slice(&chunk);
                            if chunk_rms(&chunk) >= (silence_floor * 1.6).max(0.006) {
                                voiced_samples += chunk.len();
                            }
                            if voiced_samples >= 13_600 {
                                lid_done = true;
                                if let Ok(lid) = mgr.ensure_lid()
                                    && let Some((lang, prob)) =
                                        lid.detect(&speech_buf, &lid_candidates)
                                {
                                    log::info!(
                                        "Live-stream TinyLID: detected='{lang}' (p={prob:.2}, threshold={switch_threshold:.2})"
                                    );
                                    if lang != active_lang
                                        && prob >= switch_threshold
                                        && let Some(target_pack) = mgr.find_installed_model_for_lang(spec, &lang)
                                    {
                                        swap_target = Some((target_pack.id.to_string(), lang));
                                        break;
                                    }
                                }
                                speech_buf.clear();
                            }
                        }

                        if let Some((committed, tentative)) = session.push(&chunk) {
                            // Hold live preview while initial TinyLID is still classifying the
                            // first ~0.85 s of speech so Arabic speech doesn't flash English text!
                            if !auto_lid || lid_done {
                                updates_emitted += 1;
                                let combined = crate::live_typer::combine_live_text(
                                    &committed, &tentative,
                                );
                                on_preview(LivePreview {
                                    committed: vocab.post_process(&combined),
                                    tentative: String::new(),
                                });
                            }
                        }
                    }

                    // If stopped on a brief utterance (<0.85s) before LID ran, verify language
                    // now (~20 ms) before trusting the primary session's finish!
                    if swap_target.is_none()
                        && !cancel.load(Ordering::Relaxed)
                        && !lid_done
                        && speech_buf.len() >= 4800
                        && let Ok(lid) = mgr.ensure_lid()
                        && let Some((lang, prob)) = lid.detect(&speech_buf, &lid_candidates)
                        && lang != active_lang
                        && prob >= switch_threshold
                    {
                        log::info!(
                            "Short-clip TinyLID detected non-primary '{lang}' (p={prob:.2}) -> delegating to full pass"
                        );
                        return None;
                    }

                    if swap_target.is_none() && !cancel.load(Ordering::Relaxed) {
                        let t_fin = Instant::now();
                        let raw = session.finish();
                        finished_raw = Some((raw, t_fin.elapsed().as_millis() as u32));
                    }
                }

                // If Auto Language Detection swapped pack mid-recording, stream & finalize on swapped pack!
                if let Some((swap_id, swap_lang)) = swap_target {
                    active_model_id = swap_id.clone();
                    active_lang = swap_lang.clone();
                    if let Ok(loaded_swap) = mgr.ensure_tiny(&swap_id)
                        && let Ok(mut swap_sess) = loaded_swap.start_stream(&swap_lang, &vocab)
                    {
                        if !speech_buf.is_empty()
                            && !cancel.load(Ordering::Relaxed)
                            && let Some((c, t)) = swap_sess.push(&speech_buf)
                        {
                            updates_emitted += 1;
                            let combined = crate::live_typer::combine_live_text(&c, &t);
                            on_preview(LivePreview {
                                committed: vocab.post_process(&combined),
                                tentative: String::new(),
                            });
                        }
                        loop {
                            if cancel.load(Ordering::Relaxed) {
                                return None;
                            }
                            let mut chunk = match rx.recv_timeout(Duration::from_millis(25)) {
                                Ok(c) => c,
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                    on_tick();
                                    if stop.load(Ordering::Relaxed) {
                                        let mut tail = Vec::new();
                                        while let Ok(rem) = rx.try_recv() {
                                            tail.extend_from_slice(&rem);
                                        }
                                        if !tail.is_empty() {
                                            let _ = swap_sess.push(&tail);
                                        }
                                        break;
                                    }
                                    continue;
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            };
                            while let Ok(more) = rx.try_recv() {
                                chunk.extend_from_slice(&more);
                            }
                            on_tick();
                            if let Some((committed, tentative)) = swap_sess.push(&chunk) {
                                updates_emitted += 1;
                                let combined = crate::live_typer::combine_live_text(
                                    &committed, &tentative,
                                );
                                on_preview(LivePreview {
                                    committed: vocab.post_process(&combined),
                                    tentative: String::new(),
                                });
                            }
                        }
                        if !cancel.load(Ordering::Relaxed) {
                            let t_fin = Instant::now();
                            let raw = swap_sess.finish();
                            finished_raw = Some((raw, t_fin.elapsed().as_millis() as u32));
                        }
                    }
                }

                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let (raw, fin_ms) = finished_raw?;
                let processed = vocab.post_process(&raw);
                log::info!(
                    "Live stream instant-finalized (lang={active_lang}, updates={updates_emitted}, finalize={fin_ms} ms, chars={})",
                    processed.chars().count()
                );
                if processed.is_empty() {
                    return None;
                }
                Some(TranscriptionResult {
                    text: processed,
                    model_id: active_model_id,
                    language: active_lang,
                    latency_ms: fin_ms,
                })
            })
            .ok()?;

        Some((tx, handle))
    }

    #[allow(clippy::too_many_arguments)]
    fn start_gguf_preview_worker(
        self: &Arc<Self>,
        model_id: &'static str,
        language: &'static str,
        vocab: VocabConfig,
        gguf_opts: crate::settings::GgufEngineOptions,
        stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        on_preview: Arc<dyn Fn(LivePreview) + Send + Sync>,
        on_tick: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<LiveStreamHandle> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
        let mgr = Arc::clone(self);
        let default_lang = language.to_string();
        let hint = (language != "auto").then_some(language);

        let handle = std::thread::Builder::new()
            .name("gguf-live".into())
            .spawn(move || -> Option<TranscriptionResult> {
                let mut gslot = mgr.gguf.lock();
                mgr.cache.lock().last_used = Instant::now();
                let need_load = gslot
                    .as_ref()
                    .map(|g| g.model_id != model_id)
                    .unwrap_or(true);
                if need_load {
                    *gslot = None;
                    mgr.cache.lock().loaded_gguf_id = None;
                    match LoadedGguf::load(&mgr.paths, model_id) {
                        Ok(loaded) => {
                            mgr.cache.lock().loaded_gguf_id = Some(model_id.to_string());
                            *gslot = Some(loaded);
                        }
                        Err(e) => {
                            log::warn!("GGUF live preview load skipped: {e}");
                            return None;
                        }
                    }
                }
                let gguf = gslot.as_mut()?;
                let Ok(mut stream) = gguf.begin_stream(hint, &vocab, &gguf_opts) else {
                    return None;
                };
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        stream.reset();
                        return None;
                    }
                    let mut chunk = match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(c) => c,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            on_tick();
                            if stop.load(Ordering::Relaxed) {
                                let mut tail = Vec::new();
                                while let Ok(rem) = rx.try_recv() {
                                    tail.extend_from_slice(&rem);
                                }
                                if !tail.is_empty() {
                                    let _ = stream.feed(&tail);
                                }
                                break;
                            }
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    while let Ok(more) = rx.try_recv() {
                        chunk.extend_from_slice(&more);
                    }
                    on_tick();
                    if let Ok(upd) = stream.feed(&chunk)
                        && upd.result_changed
                    {
                        let txt = stream.text();
                        let combined = crate::live_typer::combine_live_text(
                            &txt.committed,
                            &txt.tentative,
                        );
                        on_preview(LivePreview {
                            committed: vocab.post_process(&combined),
                            tentative: String::new(),
                        });
                    }
                }
                if cancel.load(Ordering::Relaxed) {
                    stream.reset();
                    return None;
                }
                let t_fin = Instant::now();
                let _ = stream.finalize();
                let txt = stream.text();
                let combined = crate::live_typer::combine_live_text(&txt.committed, &txt.tentative);
                stream.reset();
                let processed = vocab.post_process(&combined);
                let fin_ms = t_fin.elapsed().as_millis() as u32;
                if processed.is_empty() {
                    return None;
                }
                log::info!(
                    "GGUF stream instant-finalized (model={model_id}, finalize={fin_ms} ms, chars={})",
                    processed.chars().count()
                );
                Some(TranscriptionResult {
                    text: processed,
                    model_id: model_id.to_string(),
                    language: default_lang,
                    latency_ms: fin_ms,
                })
            })
            .ok()?;

        Some((tx, handle))
    }

    #[allow(clippy::too_many_arguments)]
    fn start_custom_tiny_preview_worker(
        self: &Arc<Self>,
        entry: CustomModelEntry,
        vocab: VocabConfig,
        stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        on_preview: Arc<dyn Fn(LivePreview) + Send + Sync>,
        on_tick: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<LiveStreamHandle> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
        let mgr = Arc::clone(self);

        let handle = std::thread::Builder::new()
            .name("custom-tinyasr-live".into())
            .spawn(move || -> Option<TranscriptionResult> {
                let Ok(loaded) = mgr.ensure_custom_tiny(&entry) else {
                    return None;
                };
                let lang = if entry.default_lang.is_empty() || entry.default_lang == "auto" {
                    loaded
                        .models
                        .langs()
                        .first()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "en".to_string())
                } else {
                    entry.default_lang.clone()
                };
                let Ok(mut session) = loaded.start_stream(&lang, &vocab) else {
                    return None;
                };
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return None;
                    }
                    let mut chunk = match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(c) => c,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            on_tick();
                            if stop.load(Ordering::Relaxed) {
                                let mut tail = Vec::new();
                                while let Ok(rem) = rx.try_recv() {
                                    tail.extend_from_slice(&rem);
                                }
                                if !tail.is_empty() {
                                    let _ = session.push(&tail);
                                }
                                break;
                            }
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    while let Ok(more) = rx.try_recv() {
                        chunk.extend_from_slice(&more);
                    }
                    on_tick();
                    if let Some((committed, tentative)) = session.push(&chunk) {
                        let combined = crate::live_typer::combine_live_text(&committed, &tentative);
                        on_preview(LivePreview {
                            committed: vocab.post_process(&combined),
                            tentative: String::new(),
                        });
                    }
                }
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let t_fin = Instant::now();
                let raw = session.finish();
                let processed = vocab.post_process(&raw);
                if processed.is_empty() {
                    return None;
                }
                Some(TranscriptionResult {
                    text: processed,
                    model_id: entry.id,
                    language: lang,
                    latency_ms: t_fin.elapsed().as_millis() as u32,
                })
            })
            .ok()?;

        Some((tx, handle))
    }

    #[allow(clippy::too_many_arguments)]
    fn start_custom_gguf_preview_worker(
        self: &Arc<Self>,
        entry: CustomModelEntry,
        vocab: VocabConfig,
        gguf_opts: crate::settings::GgufEngineOptions,
        stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        on_preview: Arc<dyn Fn(LivePreview) + Send + Sync>,
        on_tick: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<LiveStreamHandle> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
        let mgr = Arc::clone(self);

        let handle = std::thread::Builder::new()
            .name("custom-gguf-live".into())
            .spawn(move || -> Option<TranscriptionResult> {
                let resolved = resolve_custom_model_path(&mgr.paths, &entry.path);
                let mut gslot = mgr.gguf.lock();
                mgr.cache.lock().last_used = Instant::now();
                let need_load = gslot
                    .as_ref()
                    .map(|g| g.model_id != entry.id)
                    .unwrap_or(true);
                if need_load {
                    *gslot = None;
                    mgr.cache.lock().loaded_gguf_id = None;
                    match LoadedGguf::load_from_path(&entry.id, &resolved, &entry.name) {
                        Ok(loaded) => {
                            mgr.cache.lock().loaded_gguf_id = Some(entry.id.clone());
                            *gslot = Some(loaded);
                        }
                        Err(e) => {
                            log::warn!("Custom GGUF live preview load skipped: {e}");
                            return None;
                        }
                    }
                }
                let gguf = gslot.as_mut()?;
                if !gguf.supports_streaming() {
                    return None;
                }
                let lang_hint = if entry.default_lang.is_empty() || entry.default_lang == "auto" {
                    None
                } else {
                    Some(entry.default_lang.as_str())
                };
                let Ok(mut stream) = gguf.begin_stream(lang_hint, &vocab, &gguf_opts) else {
                    return None;
                };
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        stream.reset();
                        return None;
                    }
                    let mut chunk = match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(c) => c,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            on_tick();
                            if stop.load(Ordering::Relaxed) {
                                let mut tail = Vec::new();
                                while let Ok(rem) = rx.try_recv() {
                                    tail.extend_from_slice(&rem);
                                }
                                if !tail.is_empty() {
                                    let _ = stream.feed(&tail);
                                }
                                break;
                            }
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    while let Ok(more) = rx.try_recv() {
                        chunk.extend_from_slice(&more);
                    }
                    on_tick();
                    if let Ok(upd) = stream.feed(&chunk)
                        && upd.result_changed
                    {
                        let txt = stream.text();
                        let combined =
                            crate::live_typer::combine_live_text(&txt.committed, &txt.tentative);
                        on_preview(LivePreview {
                            committed: vocab.post_process(&combined),
                            tentative: String::new(),
                        });
                    }
                }
                if cancel.load(Ordering::Relaxed) {
                    stream.reset();
                    return None;
                }
                let t_fin = Instant::now();
                let _ = stream.finalize();
                let txt = stream.text();
                let combined = crate::live_typer::combine_live_text(&txt.committed, &txt.tentative);
                stream.reset();
                let processed = vocab.post_process(&combined);
                if processed.is_empty() {
                    return None;
                }
                Some(TranscriptionResult {
                    text: processed,
                    model_id: entry.id,
                    language: entry.default_lang,
                    latency_ms: t_fin.elapsed().as_millis() as u32,
                })
            })
            .ok()?;

        Some((tx, handle))
    }
}

/// Decide which model and language handle a recording in Auto mode.
///
/// The preferred language is the fallback. A detected language only replaces it
/// when TinyLID confidence clears the threshold (unless there is no preferred
/// language, i.e. the primary model defaults to `auto`). The primary model stays
/// in charge whenever it can handle the language; otherwise an installed TinyASR
/// pack for that language takes over; otherwise the fallback runs.
fn pick_route(
    primary: &'static crate::catalog::ModelSpec,
    default_lang: &str,
    detected: Option<(&str, f32)>,
    threshold: f32,
    installed_packs: &[&'static crate::catalog::ModelSpec],
) -> (String, String) {
    let Some((lang, prob)) = detected else {
        return (primary.id.to_string(), default_lang.to_string());
    };
    let is_primary_default = lang == default_lang;
    let should_switch = !is_primary_default && prob >= threshold;
    let chosen = if should_switch || default_lang == "auto" {
        lang
    } else {
        default_lang
    };
    if (primary.multilingual_hintable && crate::catalog::supports_language(primary, chosen))
        || primary.lang_codes.contains(&chosen)
    {
        return (primary.id.to_string(), chosen.to_string());
    }
    if let Some(pack) = installed_packs
        .iter()
        .find(|pack| pack.lang_codes.contains(&chosen))
    {
        return (pack.id.to_string(), chosen.to_string());
    }
    (primary.id.to_string(), default_lang.to_string())
}

fn chunk_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod routing_tests {
    use super::*;
    use crate::catalog::{TINYASR_LID, TINYASR_VAD, companion_path, model_path};
    use std::fs;

    #[test]
    fn auto_candidates_cover_primary_model_and_installed_packs() {
        let dir = std::env::temp_dir().join(format!(
            "murmur-route-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        fs::create_dir(&dir).unwrap();
        let paths = PortablePaths::from_data_dir(dir.clone(), dir.clone()).unwrap();
        let manager = EngineManager::new(paths.clone());
        let mut settings = AppSettings::default();
        let stub = vec![0; 70_000];
        for asset in [TINYASR_LID, TINYASR_VAD] {
            fs::write(companion_path(&paths, asset), &stub).unwrap();
        }
        let en = find_model("tinyasr-en").unwrap();
        fs::write(model_path(&paths, en), &stub).unwrap();
        assert!(manager.bilingual_auto_ready(&settings));
        assert_eq!(
            manager.installed_lid_candidates(&settings),
            ["en", "es", "it", "pt"]
        );

        let ar = find_model("tinyasr-ar").unwrap();
        fs::write(model_path(&paths, ar), &stub).unwrap();
        assert_eq!(
            manager.installed_lid_candidates(&settings),
            ["en", "es", "it", "pt", "ar"]
        );

        let batch = find_model("canary-180m-flash").unwrap();
        fs::write(model_path(&paths, batch), &stub).unwrap();
        settings.active_model_id = batch.id.into();
        assert_eq!(
            manager.installed_lid_candidates(&settings),
            ["en", "de", "es", "fr", "it", "pt", "ar"]
        );
        assert_eq!(
            manager
                .find_installed_model_for_lang(batch, "ar")
                .unwrap()
                .id,
            ar.id
        );
        assert_eq!(
            manager
                .find_installed_model_for_lang(batch, "en")
                .unwrap()
                .id,
            batch.id
        );

        settings.auto_bilingual_en_ar = false;
        assert_eq!(
            manager.route_language(&[], batch, &settings),
            (batch.id.into(), "en".into())
        );

        settings.auto_bilingual_en_ar = true;
        settings.active_model_id = "tinyasr-en".into();
        settings.guided_language = "pt".into();
        assert_eq!(settings.primary_language(en), "pt");
        assert_eq!(
            manager.installed_lid_candidates(&settings),
            ["pt", "en", "es", "it", "ar"]
        );
        assert_eq!(
            manager.route_language(&[], en, &settings),
            (en.id.into(), "pt".into()),
            "without a usable TinyLID the preferred language is the fallback"
        );

        let whisper = find_model("whisper-small-q4").unwrap();
        fs::write(model_path(&paths, whisper), &stub).unwrap();
        settings.active_model_id = whisper.id.into();
        settings.guided_language = "es".into();
        let whisper_langs = manager.installed_lid_candidates(&settings);
        assert_eq!(whisper_langs[0], "es");
        assert!(whisper_langs.contains(&"en"));
        assert!(whisper_langs.contains(&"ja"));
        assert!(whisper_langs.contains(&"ar"));
        settings.auto_bilingual_en_ar = false;
        assert_eq!(
            manager.route_language(&[], whisper, &settings),
            (whisper.id.into(), "es".into())
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auto_routes_to_primary_then_installed_pack_then_fallback() {
        let en = find_model("tinyasr-en").unwrap();
        let batch = find_model("canary-180m-flash").unwrap();
        let ar = find_model("tinyasr-ar").unwrap();

        // Primary handles the detected language through its own hints.
        assert_eq!(
            pick_route(en, "en", Some(("es", 0.9)), 0.58, &[]),
            (en.id.into(), "es".into())
        );
        assert_eq!(
            pick_route(batch, "en", Some(("de", 0.9)), 0.58, &[]),
            (batch.id.into(), "de".into())
        );

        // Outside the primary model, an installed TinyASR pack takes over.
        assert_eq!(
            pick_route(en, "en", Some(("ar", 0.9)), 0.58, &[en, ar]),
            (ar.id.into(), "ar".into())
        );
        assert_eq!(
            pick_route(batch, "en", Some(("ar", 0.9)), 0.58, &[ar]),
            (ar.id.into(), "ar".into())
        );

        // Without a pack for the detected language, fall back to the primary language.
        assert_eq!(
            pick_route(en, "en", Some(("ar", 0.9)), 0.58, &[en]),
            (en.id.into(), "en".into())
        );

        // Low confidence keeps the preferred language and its model.
        assert_eq!(
            pick_route(en, "en", Some(("ar", 0.4)), 0.58, &[en, ar]),
            (en.id.into(), "en".into())
        );
        assert_eq!(
            pick_route(en, "es", Some(("ar", 0.4)), 0.58, &[en, ar]),
            (en.id.into(), "es".into())
        );
    }

    #[test]
    fn auto_switches_models_that_default_to_automatic_detection() {
        let whisper = find_model("whisper-small-q4").unwrap();
        let ar = find_model("tinyasr-ar").unwrap();
        assert_eq!(
            pick_route(whisper, "auto", Some(("ja", 0.2)), 0.58, &[]),
            (whisper.id.into(), "ja".into())
        );
        assert_eq!(
            pick_route(whisper, "auto", Some(("sw", 0.9)), 0.58, &[ar]),
            (whisper.id.into(), "sw".into())
        );

        let nemotron = find_model("nemotron-3.5-asr-streaming-0.6b").unwrap();
        assert_eq!(
            pick_route(nemotron, "auto", Some(("de", 0.9)), 0.58, &[]),
            (nemotron.id.into(), "de".into())
        );
    }
}
