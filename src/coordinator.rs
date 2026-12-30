//! Deterministic dictation coordinator state machine with full edge-case and
//! interruption resilience:
//! - `Idle -> Recording -> Transcribing -> Pasting -> Idle`
//! - Smart `HoldOrToggle` (tap < 350 ms toggles hands-free; hold >= 350 ms push-to-talk)
//! - Instant `Esc` / overlay-click / dashboard-button cancellation via `AtomicBool`
//! - Short accidental-tap (< 260 ms) & silence RMS gating
//! - Auto-pause History playback on record start
//! - Clipboard preservation & History fallback on paste error
//! - Background idle model unloading

use crate::audio::{ActiveRecording, SoundPlayer, TARGET_SR};
use crate::catalog::DownloadManager;
use crate::engine::{EngineManager, LivePreview, TranscriptionResult};
use crate::history::{HistoryEntry, HistoryStore};
use crate::hotkey::GlobalHotkeyService;
use crate::live_typer::{FinalizeOutcome, LiveTyper, combine_live_text};
use crate::overlay::FloatingOverlay;
use crate::paste;
use crate::portable::PortablePaths;
use crate::quick_note::{QuickNoteCallbacks, QuickNoteWindow};
use crate::settings::{ActivationMode, AppSettings, AudioStorageMode, AutoUpdateMode};
use crate::storage_audio;
use crate::tray::TrayStatus;
use crate::updater::{AppUpdater, AvailableUpdate, UpdateCallbacks};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const HOLD_THRESHOLD: Duration = Duration::from_millis(550);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoordinatorStage {
    Idle,
    Recording,
    Transcribing,
    Pasting,
}

#[derive(Clone, Debug)]
pub struct UiSnapshot {
    pub stage: CoordinatorStage,
    pub levels: [f32; 16],
    pub rms: f32,
    pub live_committed: String,
    pub live_tentative: String,
    pub last_notice: Option<(String, bool)>,
    pub elapsed_ms: u32,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            stage: CoordinatorStage::Idle,
            levels: [0.0; 16],
            rms: 0.0,
            live_committed: String::new(),
            live_tentative: String::new(),
            last_notice: None,
            elapsed_ms: 0,
        }
    }
}

/// Pure testable decision logic for press/release handling in HoldOrToggle / PushToTalk / Toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerDecision {
    StartRecording,
    StopAndTranscribe,
    Ignore,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TriggerState {
    pub is_recording: bool,
    pub toggle_latched: bool,
    pub pressed_at: Option<Instant>,
}

impl TriggerState {
    pub fn on_press(&mut self, mode: ActivationMode, busy: bool, now: Instant) -> TriggerDecision {
        if busy {
            return TriggerDecision::Ignore;
        }
        match mode {
            ActivationMode::PushToTalk => {
                if !self.is_recording {
                    self.is_recording = true;
                    self.toggle_latched = false;
                    self.pressed_at = Some(now);
                    TriggerDecision::StartRecording
                } else {
                    TriggerDecision::Ignore
                }
            }
            ActivationMode::Toggle => {
                if !self.is_recording {
                    self.is_recording = true;
                    self.toggle_latched = true;
                    self.pressed_at = Some(now);
                    TriggerDecision::StartRecording
                } else {
                    self.is_recording = false;
                    self.toggle_latched = false;
                    self.pressed_at = None;
                    TriggerDecision::StopAndTranscribe
                }
            }
            ActivationMode::HoldOrToggle => {
                if !self.is_recording {
                    self.is_recording = true;
                    self.toggle_latched = false;
                    self.pressed_at = Some(now);
                    TriggerDecision::StartRecording
                } else {
                    // `handy-keys` suppresses OS key-repeat, so any second `Pressed` while
                    // recording (whether latched or recovering from a missed release across
                    // an elevated window) is an explicit user stop!
                    self.is_recording = false;
                    self.toggle_latched = false;
                    self.pressed_at = None;
                    TriggerDecision::StopAndTranscribe
                }
            }
        }
    }

    pub fn on_release(&mut self, mode: ActivationMode, now: Instant) -> TriggerDecision {
        if !self.is_recording {
            return TriggerDecision::Ignore;
        }
        match mode {
            ActivationMode::Toggle => TriggerDecision::Ignore,
            ActivationMode::PushToTalk => {
                self.is_recording = false;
                self.toggle_latched = false;
                self.pressed_at = None;
                TriggerDecision::StopAndTranscribe
            }
            ActivationMode::HoldOrToggle => {
                if self.toggle_latched {
                    return TriggerDecision::Ignore;
                }
                let held = self
                    .pressed_at
                    .map(|t| now.duration_since(t))
                    .unwrap_or_default();
                if held < HOLD_THRESHOLD {
                    // Quick tap -> latch into hands-free toggle recording!
                    self.toggle_latched = true;
                    TriggerDecision::Ignore
                } else {
                    self.is_recording = false;
                    self.pressed_at = None;
                    TriggerDecision::StopAndTranscribe
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.is_recording = false;
        self.toggle_latched = false;
        self.pressed_at = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictationTarget {
    /// Stream directly into the currently focused external Windows textbox.
    External,
    /// Stream directly into Murmur's floating Quick Note scratchpad.
    QuickNote,
}

struct ActiveSession {
    session_id: u64,
    target: DictationTarget,
    recording: ActiveRecording,
    live_tx: Option<Sender<Vec<f32>>>,
    live_stop: Arc<AtomicBool>,
    live_join: Option<std::thread::JoinHandle<Option<TranscriptionResult>>>,
    live_typer: Arc<LiveTyper>,
    cancel: Arc<AtomicBool>,
    started_at: Instant,
}

enum ActiveState {
    /// Mic stream is being opened asynchronously on `mic-starter` so the global
    /// hotkey thread NEVER blocks (preventing quick taps from being misclassified
    /// as >550 ms push-to-talk holds!) and the floating indicator appears instantly.
    Starting {
        session_id: u64,
        target: DictationTarget,
        live_stop: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        stop_requested: Arc<AtomicBool>,
        live_typer: Arc<LiveTyper>,
        started_at: Instant,
    },
    Running(Box<ActiveSession>),
}

impl ActiveState {
    fn session_id(&self) -> u64 {
        match self {
            Self::Starting { session_id, .. } => *session_id,
            Self::Running(s) => s.session_id,
        }
    }
    fn target(&self) -> DictationTarget {
        match self {
            Self::Starting { target, .. } => *target,
            Self::Running(s) => s.target,
        }
    }
    fn started_at(&self) -> Instant {
        match self {
            Self::Starting { started_at, .. } => *started_at,
            Self::Running(s) => s.started_at,
        }
    }
    fn live_typer(&self) -> &Arc<LiveTyper> {
        match self {
            Self::Starting { live_typer, .. } => live_typer,
            Self::Running(s) => &s.live_typer,
        }
    }
}

type TrayCallback = Arc<dyn Fn(TrayStatus, String) + Send + Sync>;

pub struct AppCore {
    pub paths: PortablePaths,
    pub settings: Mutex<AppSettings>,
    pub history: Arc<HistoryStore>,
    pub downloads: Arc<DownloadManager>,
    pub engines: Arc<EngineManager>,
    pub sound: Arc<SoundPlayer>,
    pub updater: Arc<AppUpdater>,
    pub overlay: FloatingOverlay,
    pub quick_note: QuickNoteWindow,
    pub main_hwnd: Arc<AtomicIsize>,
    hotkeys: Mutex<Option<Arc<GlobalHotkeyService>>>,
    trigger: Mutex<TriggerState>,
    session_gen: AtomicU64,
    active: Mutex<Option<ActiveState>>,
    inflight_cancel: Mutex<Option<Arc<AtomicBool>>>,
    ui_state: Mutex<UiSnapshot>,
    ui_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    tray_cb: Mutex<Option<TrayCallback>>,
    exit_cb: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    open_models_cb: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    history_dirty: AtomicBool,
}

impl AppCore {
    pub fn new(paths: PortablePaths) -> anyhow::Result<Arc<Self>> {
        Self::new_with_overlay(paths, true)
    }

    pub fn new_with_overlay(paths: PortablePaths, spawn_overlay: bool) -> anyhow::Result<Arc<Self>> {
        let mut settings = AppSettings::load(&paths.settings_path);
        // Sync launch_at_startup toggle with actual OS Registry / Startup state.
        if spawn_overlay {
            settings.launch_at_startup = crate::startup::is_startup_enabled();
        }
        let history = Arc::new(HistoryStore::open(paths.clone())?);
        let downloads = Arc::new(DownloadManager::new(paths.clone()));
        let engines = Arc::new(EngineManager::new(paths.clone()));
        let sound = Arc::new(SoundPlayer::new());
        let updater = Arc::new(AppUpdater::new());

        // Apply retention off the startup critical path so the window opens faster!
        {
            let h_ret = Arc::clone(&history);
            let pol = settings.retention;
            std::thread::Builder::new()
                .name("history-retention".into())
                .spawn(move || {
                    let _ = h_ret.apply_retention(pol);
                })
                .ok();
        }

        let core_weak: Arc<Mutex<Option<std::sync::Weak<AppCore>>>> = Arc::new(Mutex::new(None));
        let stop_weak = Arc::clone(&core_weak);
        let discard_weak = Arc::clone(&core_weak);
        let qn_rec_weak = Arc::clone(&core_weak);
        let qn_star_weak = Arc::clone(&core_weak);
        let qn_edit_weak = Arc::clone(&core_weak);
        let overlay = if spawn_overlay {
            FloatingOverlay::spawn(
                settings.show_overlay,
                settings.overlay_style,
                settings.overlay_scale,
                settings.animation_speed,
                settings.overlay_position,
                settings.overlay_status_chip,
                settings.hide_overlay_from_screenshots,
                // Click indicator body OR hover Stop (`■`): STOP & KEEP transcription cleanly!
                Arc::new(move || {
                    if let Some(c) = stop_weak.lock().as_ref().and_then(|w| w.upgrade()) {
                        log::info!("Overlay stop-and-keep triggered");
                        c.trigger.lock().reset();
                        c.stop_and_transcribe();
                    }
                }),
                // Hover Discard (`×`): EXPLICIT discard (never fires accidentally!).
                Arc::new(move || {
                    if let Some(c) = discard_weak.lock().as_ref().and_then(|w| w.upgrade()) {
                        log::info!("Overlay explicit discard triggered");
                        c.cancel_active("Discarded");
                    }
                }),
            )
        } else {
            FloatingOverlay::disabled()
        };

        let quick_note = if spawn_overlay {
            let dark_init = settings.effective_dark_mode();
            let accent_init = crate::ui::palette_accent_rgb(settings.color_theme, dark_init);
            QuickNoteWindow::spawn(
                dark_init,
                settings.color_theme,
                accent_init,
                settings.quick_note,
                QuickNoteCallbacks {
                    on_toggle_record: Arc::new(move || {
                        if let Some(c) = qn_rec_weak.lock().as_ref().and_then(|w| w.upgrade()) {
                            c.toggle_quick_note_recording();
                        }
                    }),
                    on_toggle_star: Arc::new(move |hist_id, text| {
                        if let Some(c) = qn_star_weak.lock().as_ref().and_then(|w| w.upgrade()) {
                            if let Some(id) = hist_id {
                                match c.history.toggle_star(id) {
                                    Ok(now_starred) => {
                                        c.quick_note.set_starred(Some(id), now_starred);
                                        c.mark_history_dirty();
                                    }
                                    Err(e) => log::warn!("Quick Note toggle_star failed: {e}"),
                                }
                            } else {
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    let retention = c.settings.lock().retention;
                                    match c.history.insert(
                                        trimmed,
                                        "quick-note",
                                        "auto",
                                        0,
                                        0,
                                        &[],
                                        AudioStorageMode::TextOnly,
                                        retention,
                                    ) {
                                        Ok(entry) => {
                                            let _ = c.history.set_starred(entry.id, true);
                                            c.quick_note.set_starred(Some(entry.id), true);
                                            c.mark_history_dirty();
                                        }
                                        Err(e) => {
                                            log::warn!("Quick Note star insert failed: {e}");
                                        }
                                    }
                                }
                            }
                        }
                    }),
                    on_text_edited: Arc::new(move |hist_id, updated_text| {
                        if let Some(c) = qn_edit_weak.lock().as_ref().and_then(|w| w.upgrade())
                            && let Some(id) = hist_id
                        {
                            let trimmed = updated_text.trim();
                            if !trimmed.is_empty() {
                                if let Err(e) = c.history.update_user_text(id, trimmed) {
                                    log::warn!("Quick Note edit sync failed: {e}");
                                } else {
                                    c.mark_history_dirty();
                                }
                            }
                        }
                    }),
                },
            )
        } else {
            QuickNoteWindow::disabled()
        };

        let core = Arc::new(Self {
            paths,
            settings: Mutex::new(settings),
            history,
            downloads,
            engines,
            sound,
            updater,
            overlay,
            quick_note,
            main_hwnd: Arc::new(AtomicIsize::new(0)),
            hotkeys: Mutex::new(None),
            trigger: Mutex::new(TriggerState::default()),
            session_gen: AtomicU64::new(0),
            active: Mutex::new(None),
            inflight_cancel: Mutex::new(None),
            ui_state: Mutex::new(UiSnapshot::default()),
            ui_wake: Mutex::new(None),
            tray_cb: Mutex::new(None),
            exit_cb: Mutex::new(None),
            open_models_cb: Mutex::new(None),
            history_dirty: AtomicBool::new(true),
        });
        *core_weak.lock() = Some(Arc::downgrade(&core));

        // Background pre-warm (~1.2 s after launch so window opens fast, then first
        // dictation streams in <150 ms with zero 3-second cold-load stall!).
        if spawn_overlay {
            let prewarm_weak = Arc::downgrade(&core);
            std::thread::Builder::new()
                .name("asr-prewarm".into())
                .spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    let Some(c) = prewarm_weak.upgrade() else {
                        return;
                    };
                    let s = c.settings.lock().clone();
                    if let Some(id) = c.engines.effective_model_id(&s) {
                        if id.starts_with("tinyasr-") {
                            let _ = c.engines.ensure_tiny(&id);
                        } else if let Some(custom) =
                            s.custom_models.iter().find(|m| m.id == id && m.is_tinyasr())
                        {
                            let _ = c.engines.ensure_custom_tiny(custom);
                        }
                    }
                    if c.engines.bilingual_auto_ready(&s) {
                        let _ = c.engines.ensure_lid();
                    }
                })
                .ok();

            // Quiet delayed GitHub Releases check (6 s after launch, then every 4 hours — 0% CPU!).
            let upd_weak = Arc::downgrade(&core);
            std::thread::Builder::new()
                .name("update-autocheck".into())
                .spawn(move || {
                    std::thread::sleep(Duration::from_secs(6));
                    loop {
                        let Some(c) = upd_weak.upgrade() else {
                            break;
                        };
                        let mode = c.settings.lock().auto_update_mode;
                        if mode != AutoUpdateMode::Off {
                            c.check_for_updates(mode == AutoUpdateMode::Auto, false);
                        }
                        drop(c);
                        // Sleep in 60 s slices so shutdown exits promptly without holding strong ref.
                        for _ in 0..240 {
                            std::thread::sleep(Duration::from_secs(60));
                            if upd_weak.strong_count() == 0 {
                                return;
                            }
                        }
                    }
                })
                .ok();
        }

        // Background idle model-unload monitor (checks once every 30s — 0% CPU).
        let unload_weak = Arc::downgrade(&core);
        std::thread::Builder::new()
            .name("idle-unload".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(30));
                let Some(c) = unload_weak.upgrade() else {
                    break;
                };
                let stage = c.ui_state.lock().stage.clone();
                if stage == CoordinatorStage::Idle {
                    let mins = c.settings.lock().idle_unload_minutes;
                    c.engines.maybe_unload_idle(mins);
                }
            })
            .ok();

        Ok(core)
    }

    pub fn attach_hotkeys(&self, hk: Arc<GlobalHotkeyService>) {
        hk.set_overlay_hwnd(self.overlay.hwnd());
        *self.hotkeys.lock() = Some(hk);
    }

    pub fn hotkeys(&self) -> Option<Arc<GlobalHotkeyService>> {
        self.hotkeys.lock().clone()
    }

    /// Forward real physical user typing / mouse clicks to the active `LiveTyper`
    /// so Murmur never backspaces over manual edits or injects into a moved mid-paragraph caret.
    pub fn notify_user_manual_edit(
        &self,
        ended_with_whitespace: bool,
        is_mouse_click: bool,
        is_caret_navigation: bool,
    ) {
        if let Some(ref state) = *self.active.lock() {
            state.live_typer().on_user_manual_edit(
                ended_with_whitespace,
                is_mouse_click,
                is_caret_navigation,
            );
            let hint = state.live_typer().status_hint();
            self.overlay.set_status_text(hint);
        }
    }

    /// Forward `Win+Shift+S` / `PrintScreen` directly to the floating glass pill so it
    /// flips `WDA_NONE` in <0.1 ms BEFORE Windows Snipping Tool captures the screen!
    pub fn notify_screenshot_triggered(&self) {
        self.overlay.prepare_for_screenshot();
    }

    pub fn set_ui_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *self.ui_wake.lock() = Some(waker);
    }

    pub fn set_exit_callback(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.exit_cb.lock() = Some(cb);
    }

    pub fn set_open_models_callback(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.open_models_cb.lock() = Some(cb);
    }

    fn update_callbacks(self: &Arc<Self>) -> UpdateCallbacks {
        let c1 = Arc::clone(self);
        let c2 = Arc::clone(self);
        let c3 = Arc::clone(self);
        let c4 = Arc::clone(self);
        let c5 = Arc::clone(self);
        UpdateCallbacks {
            wake_ui: Arc::new(move || c1.wake_ui()),
            on_notice: Arc::new(move |msg, is_err| c2.set_notice(msg, is_err)),
            on_overlay_alert: Arc::new(move |msg, is_err| {
                if c5.settings.lock().show_overlay {
                    c5.overlay.show_toast(&msg, is_err, 4200);
                }
            }),
            can_auto_install: Arc::new(move || {
                c3.ui_state.lock().stage == CoordinatorStage::Idle
            }),
            on_request_exit: Arc::new(move || {
                if let Some(cb) = c4.exit_cb.lock().clone() {
                    cb();
                }
            }),
        }
    }

    pub fn check_for_updates(self: &Arc<Self>, allow_auto_install: bool, manual: bool) {
        let channel = self.settings.lock().update_channel;
        let cb = self.update_callbacks();
        self.updater
            .check_async(channel, self.paths.clone(), allow_auto_install, manual, cb);
    }

    pub fn open_quick_note(&self) {
        self.quick_note.show();
    }

    pub fn install_available_update(self: &Arc<Self>, avail: AvailableUpdate) {
        let cb = self.update_callbacks();
        self.updater.install_async(avail, self.paths.clone(), cb);
    }

    pub fn set_tray_callback(&self, cb: Arc<dyn Fn(TrayStatus, String) + Send + Sync>) {
        *self.tray_cb.lock() = Some(cb);
    }

    pub fn wake_ui(&self) {
        if let Some(ref w) = *self.ui_wake.lock() {
            w();
        }
    }

    fn update_tray(&self, status: TrayStatus, tip: impl Into<String>) {
        if let Some(ref cb) = *self.tray_cb.lock() {
            cb(status, tip.into());
        }
    }

    pub fn take_history_dirty(&self) -> bool {
        self.history_dirty.swap(false, Ordering::SeqCst)
    }

    pub fn mark_history_dirty(&self) {
        self.history_dirty.store(true, Ordering::SeqCst);
        self.wake_ui();
    }

    pub fn ui_snapshot(&self) -> UiSnapshot {
        let mut snap = self.ui_state.lock().clone();
        if snap.stage == CoordinatorStage::Recording
            && let Some(ref act) = *self.active.lock() {
                snap.elapsed_ms = act.started_at().elapsed().as_millis() as u32;
            }
        snap
    }

    pub fn save_settings(&self) {
        let s = self.settings.lock().clone();
        if let Err(e) = s.save(&self.paths.settings_path) {
            log::error!("Failed to save settings: {e}");
        }
        self.overlay.apply_config(
            s.show_overlay,
            s.overlay_style,
            s.overlay_scale,
            s.animation_speed,
            s.overlay_position,
            s.overlay_status_chip,
            s.hide_overlay_from_screenshots,
        );
        let dark = s.effective_dark_mode();
        self.quick_note.apply_theme(
            dark,
            s.color_theme,
            crate::ui::palette_accent_rgb(s.color_theme, dark),
            s.quick_note,
        );
    }

    pub fn set_notice(&self, msg: impl Into<String>, is_error: bool) {
        let text = msg.into();
        self.ui_state.lock().last_notice = Some((text, is_error));
        self.wake_ui();
    }

    pub fn handle_hotkey_pressed(self: &Arc<Self>, at: Instant) {
        let mode = self.settings.lock().activation_mode;
        let busy = matches!(
            self.ui_state.lock().stage,
            CoordinatorStage::Transcribing | CoordinatorStage::Pasting
        );
        let dec = self.trigger.lock().on_press(mode, busy, at);
        log::info!("Hotkey press (mode={mode:?}, busy={busy}) -> {dec:?}");
        match dec {
            TriggerDecision::StartRecording => self.start_recording_targeted(DictationTarget::External),
            TriggerDecision::StopAndTranscribe => self.stop_and_transcribe(),
            TriggerDecision::Ignore => {}
        }
    }

    pub fn handle_hotkey_released(self: &Arc<Self>, at: Instant) {
        let mode = self.settings.lock().activation_mode;
        let dec = self.trigger.lock().on_release(mode, at);
        log::info!("Hotkey release (mode={mode:?}) -> {dec:?}");
        if dec == TriggerDecision::StopAndTranscribe {
            self.stop_and_transcribe();
        }
    }

    /// Global Quick Note shortcut press (`Ctrl+Alt+Space` default): opens the floating
    /// Quick Note scratchpad and dictates directly into it without injecting into external apps!
    pub fn handle_note_hotkey_pressed(self: &Arc<Self>, at: Instant) {
        let mode = self.settings.lock().activation_mode;
        let busy = matches!(
            self.ui_state.lock().stage,
            CoordinatorStage::Transcribing | CoordinatorStage::Pasting
        );
        let dec = self.trigger.lock().on_press(mode, busy, at);
        log::info!("Quick Note hotkey press (mode={mode:?}, busy={busy}) -> {dec:?}");
        match dec {
            TriggerDecision::StartRecording => {
                self.start_recording_targeted(DictationTarget::QuickNote);
            }
            TriggerDecision::StopAndTranscribe => self.stop_and_transcribe(),
            TriggerDecision::Ignore => {}
        }
    }

    pub fn handle_note_hotkey_released(self: &Arc<Self>, at: Instant) {
        let mode = self.settings.lock().activation_mode;
        let dec = self.trigger.lock().on_release(mode, at);
        log::info!("Quick Note hotkey release (mode={mode:?}) -> {dec:?}");
        if dec == TriggerDecision::StopAndTranscribe {
            self.stop_and_transcribe();
        }
    }

    /// Manual toggle inside Quick Note's own `Rec / Stop` header button.
    pub fn toggle_quick_note_recording(self: &Arc<Self>) {
        let stage = self.ui_state.lock().stage.clone();
        match stage {
            CoordinatorStage::Idle => {
                {
                    let mut tr = self.trigger.lock();
                    tr.is_recording = true;
                    tr.toggle_latched = true;
                    tr.pressed_at = Some(Instant::now());
                }
                self.start_recording_targeted(DictationTarget::QuickNote);
            }
            CoordinatorStage::Recording => {
                self.trigger.lock().reset();
                self.stop_and_transcribe();
            }
            CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                self.cancel_active("Cancelled");
            }
        }
    }

    /// Manual toggle (used by dashboard Start/Stop button & System Tray menu).
    pub fn toggle_manual_recording(self: &Arc<Self>) {
        let stage = self.ui_state.lock().stage.clone();
        match stage {
            CoordinatorStage::Idle => {
                {
                    let mut tr = self.trigger.lock();
                    tr.is_recording = true;
                    tr.toggle_latched = true;
                    tr.pressed_at = Some(Instant::now());
                }
                self.start_recording_targeted(DictationTarget::External);
            }
            CoordinatorStage::Recording => {
                self.trigger.lock().reset();
                self.stop_and_transcribe();
            }
            CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                self.cancel_active("Cancelled");
            }
        }
    }

    pub fn start_recording_targeted(self: &Arc<Self>, target: DictationTarget) {
        if self.active.lock().is_some() {
            return;
        }
        // Ensure a model is installed before recording so user isn't surprised at stop.
        let settings = self.settings.lock().clone();
        let Some(model_id) = self.engines.effective_model_id(&settings) else {
            self.trigger.lock().reset();
            let msg = "No speech model downloaded — choose a model in Models to start dictating";
            self.set_notice(msg, true);
            if target == DictationTarget::QuickNote {
                self.quick_note.show();
                self.quick_note.set_recording_state(false, false, msg);
            } else if settings.show_overlay {
                self.overlay
                    .show_toast("Download a model in Models to start dictating", true, 3800);
            }
            if let Some(cb) = self.open_models_cb.lock().clone() {
                cb();
            }
            return;
        };

        // Auto-pause any playing History audio so mic doesn't record our own playback!
        self.sound.stop_playback();

        if settings.sound_chimes {
            self.sound.play_chime(true, settings.sound_volume);
        }

        let session_id = self.session_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let live_stop = Arc::new(AtomicBool::new(false));
        let stop_requested = Arc::new(AtomicBool::new(false));
        let started_at = Instant::now();
        let badge = build_overlay_badge(
            &settings,
            &model_id,
            self.engines.bilingual_auto_ready(&settings),
        );

        // For Quick Note target: open & focus the floating scratchpad and disable external
        // Win32 SendInput typing so words stream exclusively into the Quick Note!
        let main_hwnd = self.main_hwnd.load(Ordering::Acquire);
        let is_external = target == DictationTarget::External;
        let enable_external_typing = is_external && settings.live_stream_to_textbox;
        let live_typer = Arc::new(LiveTyper::begin_for_target(
            enable_external_typing,
            is_external,
            main_hwnd,
        ));

        if target == DictationTarget::QuickNote {
            self.quick_note.open_for_dictation();
            self.quick_note
                .set_recording_state(true, false, &format!("Listening ({badge})..."));
        }

        if let Some(hk) = self.hotkeys() {
            hk.set_overlay_hwnd(self.overlay.hwnd());
            hk.set_escape_armed(true);
        }

        {
            let mut st = self.ui_state.lock();
            st.stage = CoordinatorStage::Recording;
            st.live_committed.clear();
            st.live_tentative.clear();
            st.elapsed_ms = 0;
        }
        *self.inflight_cancel.lock() = Some(Arc::clone(&cancel));
        *self.active.lock() = Some(ActiveState::Starting {
            session_id,
            target,
            live_stop: Arc::clone(&live_stop),
            cancel: Arc::clone(&cancel),
            stop_requested: Arc::clone(&stop_requested),
            live_typer: Arc::clone(&live_typer),
            started_at,
        });

        // Show budding indicator IMMEDIATELY (<1 ms!) preserving session drag position when
        // resuming inside the same window, without blocking on WASAPI endpoint initialization!
        if settings.show_overlay {
            self.overlay
                .show_recording_for_target(live_typer.target_hwnd());
        }
        self.update_tray(TrayStatus::Recording, format!("Murmur — Listening ({badge})"));
        self.wake_ui();

        let core = Arc::clone(self);
        std::thread::Builder::new()
            .name("mic-starter".into())
            .spawn(move || {
                // Start live streaming worker + off-audio-thread LiveTyper modifier flush tick.
                let live_core = Arc::clone(&core);
                let tick_core = Arc::clone(&core);
                let typer_stream = Arc::clone(&live_typer);
                let typer_tick = Arc::clone(&live_typer);
                let stop_preview = Arc::clone(&live_stop);
                let stop_tick = Arc::clone(&live_stop);
                let (live_tx, live_join) = match core.engines.start_live_preview_worker(
                    &settings,
                    Arc::clone(&live_stop),
                    Arc::clone(&cancel),
                    Arc::new(move |preview: LivePreview| {
                        let full_live = combine_live_text(&preview.committed, &preview.tentative);
                        if target == DictationTarget::QuickNote {
                            live_core.quick_note.update_live_text(&full_live);
                        } else {
                            typer_stream.update_live(&full_live);
                            if !stop_preview.load(Ordering::Relaxed) {
                                live_core
                                    .overlay
                                    .set_status_text(typer_stream.status_hint());
                            }
                        }
                        {
                            let mut st = live_core.ui_state.lock();
                            if st.stage == CoordinatorStage::Recording {
                                st.live_committed = preview.committed;
                                st.live_tentative = preview.tentative;
                            }
                        }
                        live_core.wake_ui();
                    }),
                    Arc::new(move || {
                        typer_tick.flush_if_modifiers_clear();
                        if target == DictationTarget::External
                            && !stop_tick.load(Ordering::Relaxed)
                        {
                            tick_core.overlay.set_status_text(typer_tick.status_hint());
                        }
                    }),
                ) {
                    Some((tx, handle)) => (Some(tx), Some(handle)),
                    None => (None, None),
                };

                // Keep the WASAPI real-time audio callback ultra-lightweight (ZERO SendInput
                // calls on the audio thread -> eliminates Windows buffer overrun errors!).
                let level_core = Arc::clone(&core);
                let recording = match ActiveRecording::start(
                    settings.mic_device.as_deref(),
                    live_tx.clone(),
                    Arc::new(move |bins, rms| {
                        {
                            let mut st = level_core.ui_state.lock();
                            st.levels = bins;
                            st.rms = rms;
                        }
                        level_core.overlay.update_levels(bins, rms);
                        level_core.wake_ui();
                    }),
                ) {
                    Ok(rec) => rec,
                    Err(e) => {
                        live_stop.store(true, Ordering::SeqCst);
                        drop(live_tx);
                        if let Some(j) = live_join {
                            let _ = j.join();
                        }
                        let mut act = core.active.lock();
                        if act.as_ref().map(|a| a.session_id()) == Some(session_id) {
                            *act = None;
                            drop(act);
                            let msg = format!("Mic error: {e}");
                            if target == DictationTarget::QuickNote {
                                core.quick_note.set_recording_state(false, false, &msg);
                            }
                            core.finish_to_idle(Some((msg, true)), settings.show_overlay);
                        }
                        return;
                    }
                };

                if let Some(notice) = recording.fallback_notice() {
                    core.set_notice(notice, false);
                }

                // Atomically promote Starting -> Running unless user cancelled or stopped
                // while WASAPI was still opening!
                let mut act = core.active.lock();
                let still_mine = act.as_ref().map(|a| a.session_id()) == Some(session_id);
                if !still_mine || cancel.load(Ordering::SeqCst) {
                    drop(act);
                    live_stop.store(true, Ordering::SeqCst);
                    let _ = recording.finish();
                    drop(live_tx);
                    if let Some(j) = live_join {
                        let _ = j.join();
                    }
                    return;
                }

                if stop_requested.load(Ordering::SeqCst) {
                    *act = None;
                    drop(act);
                    live_stop.store(true, Ordering::SeqCst);
                    let _ = recording.finish();
                    drop(live_tx);
                    if let Some(j) = live_join {
                        let _ = j.join();
                    }
                    live_typer.undo_on_cancel();
                    if target == DictationTarget::QuickNote {
                        core.quick_note
                            .set_recording_state(false, false, "Too short — tap ignored");
                    }
                    core.finish_to_idle(Some(("Too short — tap ignored".into(), false)), false);
                    return;
                }

                *act = Some(ActiveState::Running(Box::new(ActiveSession {
                    session_id,
                    target,
                    recording,
                    live_tx,
                    live_stop,
                    live_join,
                    live_typer,
                    cancel,
                    started_at,
                })));
            })
            .ok();
    }

    pub fn stop_and_transcribe(self: &Arc<Self>) {
        let session = {
            let mut act = self.active.lock();
            match act.as_ref() {
                None => return,
                Some(ActiveState::Starting {
                    target,
                    live_stop,
                    stop_requested,
                    ..
                }) => {
                    let tgt = *target;
                    // User released push-to-talk or clicked stop while WASAPI is still opening;
                    // flag `mic-starter` to wind down cleanly the instant the stream returns!
                    live_stop.store(true, Ordering::SeqCst);
                    stop_requested.store(true, Ordering::SeqCst);
                    let settings = self.settings.lock().clone();
                    if settings.sound_chimes {
                        self.sound.play_chime(false, settings.sound_volume);
                    }
                    self.ui_state.lock().stage = CoordinatorStage::Transcribing;
                    if tgt == DictationTarget::QuickNote {
                        self.quick_note
                            .set_recording_state(false, true, "Finalizing...");
                    }
                    if settings.show_overlay {
                        self.overlay.show_transcribing();
                    }
                    self.wake_ui();
                    return;
                }
                Some(ActiveState::Running(_)) => match act.take() {
                    Some(ActiveState::Running(s)) => *s,
                    _ => return,
                },
            }
        };

        let target = session.target;
        let settings = self.settings.lock().clone();
        if settings.sound_chimes {
            self.sound.play_chime(false, settings.sound_volume);
        }

        // Immediately flip UI & overlay into Transcribing and return without blocking
        // the calling hotkey or Win32 overlay thread!
        session.live_stop.store(true, Ordering::SeqCst);
        let badge = self
            .engines
            .effective_model_id(&settings)
            .map(|id| self.engines.display_name(&settings, &id))
            .unwrap_or_else(|| "ASR".into());

        self.ui_state.lock().stage = CoordinatorStage::Transcribing;
        if target == DictationTarget::QuickNote {
            self.quick_note
                .set_recording_state(false, true, "Finalizing...");
        }
        if settings.show_overlay {
            self.overlay.show_transcribing();
        }
        self.update_tray(
            TrayStatus::Transcribing,
            format!("Murmur — Transcribing ({badge})"),
        );
        self.wake_ui();

        let core = Arc::clone(self);
        std::thread::Builder::new()
            .name("transcribe-job".into())
            .spawn(move || {
                // CRITICAL ORDER: stop the cpal mic stream FIRST so AudioIngest flushes its
                // final audio tail & drops its cloned `live_tx`, THEN drop `session.live_tx`,
                // THEN join the streaming worker — which calls `session.finish()` / `stream.finalize()`
                // on ONLY the tiny open tail (~40–120 ms!) instead of re-decoding the whole clip!
                let (pcm, peak_rms) = session.recording.finish();
                drop(session.live_tx);
                let streamed_result = session
                    .live_join
                    .and_then(|join| join.join().ok().flatten());

                let audio_ms = ((pcm.len() as f64 / TARGET_SR as f64) * 1000.0) as u32;
                let duration_ms = audio_ms;

                // Edge-case guard 1: accidental micro-tap (< min_duration_ms)
                if duration_ms < settings.min_duration_ms {
                    session.live_typer.undo_on_cancel();
                    if target == DictationTarget::QuickNote {
                        core.quick_note
                            .set_recording_state(false, false, "Too short — tap ignored");
                    }
                    core.finish_to_idle(Some(("Too short — tap ignored".into(), false)), false);
                    return;
                }

                // Edge-case guard 2: dead silence / muted microphone
                if peak_rms < settings.silence_rms_threshold {
                    session.live_typer.undo_on_cancel();
                    if target == DictationTarget::QuickNote {
                        core.quick_note
                            .set_recording_state(false, false, "No speech detected (check mic)");
                    }
                    core.finish_to_idle(
                        Some(("No speech detected (check mic)".into(), true)),
                        settings.show_overlay,
                    );
                    return;
                }

                let cancel = session.cancel;
                let live_typer = session.live_typer;
                let res = if let Some(tr) = streamed_result
                    && !tr.text.trim().is_empty()
                {
                    Ok(tr)
                } else {
                    core.engines.transcribe_pcm(&pcm, &settings, &cancel)
                };
                if cancel.load(Ordering::SeqCst) {
                    live_typer.undo_on_cancel();
                    if target == DictationTarget::QuickNote {
                        core.quick_note
                            .set_recording_state(false, false, "Cancelled");
                    }
                    core.finish_to_idle(Some(("Cancelled".into(), false)), false);
                    return;
                }

                match res {
                    Ok(tr) => {
                        if tr.text.trim().is_empty() {
                            live_typer.undo_on_cancel();
                            if target == DictationTarget::QuickNote {
                                core.quick_note
                                    .set_recording_state(false, false, "No speech recognized");
                            }
                            core.finish_to_idle(Some(("No speech recognized".into(), false)), false);
                            return;
                        }

                        // Save to History FIRST (unless user turned off local history saving)
                        // so even if paste fails, zero words are ever lost!
                        let saved_entry_id = if settings.save_history {
                            match core.history.insert(
                                &tr.text,
                                &tr.model_id,
                                &tr.language,
                                duration_ms,
                                tr.latency_ms,
                                &pcm,
                                settings.audio_storage,
                                settings.retention,
                            ) {
                                Ok(entry) => {
                                    core.mark_history_dirty();
                                    Some(entry.id)
                                }
                                Err(e) => {
                                    log::error!("History insert failed: {e}");
                                    None
                                }
                            }
                        } else {
                            None
                        };

                        // Quick Note target: commit directly into the floating scratchpad (never
                        // inject into background apps or overwrite user's clipboard!).
                        if target == DictationTarget::QuickNote {
                            let status_msg = format!(
                                "Saved · {} · {} ms",
                                tr.language.to_uppercase(),
                                tr.latency_ms
                            );
                            core.quick_note
                                .commit_dictation(&tr.text, saved_entry_id, false, &status_msg);
                            core.finish_to_idle(
                                Some((
                                    format!(
                                        "Quick Note · {} · {} ms",
                                        tr.language.to_uppercase(),
                                        tr.latency_ms
                                    ),
                                    false,
                                )),
                                false,
                            );
                            return;
                        }

                        core.ui_state.lock().stage = CoordinatorStage::Pasting;
                        if settings.show_overlay {
                            core.overlay.show_transcribing_with_status("Typing...");
                        }
                        core.wake_ui();

                        // Keep the indicator visible through ALL final diff typing / pasting AND
                        // a brief queue-drain margin so the pill never hides while text is still
                        // visibly appearing in the target app!
                        let wait_core = Arc::clone(&core);
                        let delivery_res = if live_typer.has_typed() {
                            match live_typer.finalize(
                                &tr.text,
                                settings.paste_method,
                                settings.restore_clipboard,
                                settings.clipboard_restore_delay_ms,
                                move || {
                                    wait_core
                                        .overlay
                                        .show_transcribing_with_status("Release Ctrl/Alt...");
                                },
                            ) {
                                FinalizeOutcome::Delivered { injected_chars } => {
                                    if injected_chars >= 10 {
                                        let drain_ms = (injected_chars as u64 * 4).clamp(80, 380);
                                        std::thread::sleep(Duration::from_millis(drain_ms));
                                    }
                                    Ok(None)
                                }
                                FinalizeOutcome::Detached {
                                    text_to_copy,
                                    reason,
                                } => {
                                    let _ = paste::copy_to_clipboard(&text_to_copy);
                                    Ok(Some(reason))
                                }
                                FinalizeOutcome::NotTyped => Ok(None),
                            }
                        } else {
                            match live_typer.external_target_ready_for_paste() {
                                Err(reason) => {
                                    let _ = paste::copy_to_clipboard(&tr.text);
                                    Ok(Some(reason))
                                }
                                Ok(()) => {
                                    // Avoid sending Ctrl+V into terminal windows (prints ^V); use DirectType there!
                                    let effective_method = if live_typer.target_is_terminal()
                                        && settings.paste_method == crate::settings::PasteMethod::CtrlV
                                    {
                                        crate::settings::PasteMethod::DirectType
                                    } else {
                                        settings.paste_method
                                    };
                                    let focus_guard = || live_typer.external_target_ready_for_paste().is_ok();
                                    match paste::deliver_text_exact_checked(
                                        tr.text.trim(),
                                        effective_method,
                                        settings.restore_clipboard,
                                        settings.clipboard_restore_delay_ms,
                                        Some(&focus_guard),
                                    ) {
                                        Ok(()) => {
                                            let drain_ms = if effective_method
                                                == crate::settings::PasteMethod::DirectType
                                            {
                                                (tr.text.chars().count() as u64 * 4).clamp(60, 380)
                                            } else {
                                                60
                                            };
                                            std::thread::sleep(Duration::from_millis(drain_ms));
                                            Ok(None)
                                        }
                                        Err(e) => Err(e),
                                    }
                                }
                            }
                        };

                        match delivery_res {
                            Ok(None) => {
                                log::info!(
                                    "Transcription delivered (lang={}, chars={}, latency={} ms)",
                                    tr.language,
                                    tr.text.chars().count(),
                                    tr.latency_ms
                                );
                                let info = format!(
                                    "{} · {} ms",
                                    tr.language.to_uppercase(),
                                    tr.latency_ms
                                );
                                core.finish_to_idle(Some((info, false)), false);
                            }
                            Ok(Some(reason)) => {
                                log::info!(
                                    "Transcription copied to clipboard ({reason}; lang={}, chars={}, latency={} ms)",
                                    tr.language,
                                    tr.text.chars().count(),
                                    tr.latency_ms
                                );
                                core.finish_to_idle(
                                    Some((reason.to_string(), false)),
                                    settings.show_overlay,
                                );
                            }
                            Err(e) => {
                                log::warn!("Paste failed ({e}); saved safely in History");
                                let _ = paste::copy_to_clipboard(&tr.text);
                                core.finish_to_idle(
                                    Some((
                                        "Saved in History & copied to clipboard (paste blocked)"
                                            .into(),
                                        true,
                                    )),
                                    settings.show_overlay,
                                );
                            }
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        if msg.contains("cancelled") {
                            live_typer.undo_on_cancel();
                            if target == DictationTarget::QuickNote {
                                core.quick_note
                                    .set_recording_state(false, false, "Cancelled");
                            }
                            core.finish_to_idle(Some(("Cancelled".into(), false)), false);
                        } else {
                            log::error!("Transcription error: {msg}");
                            if target == DictationTarget::QuickNote {
                                core.quick_note.set_recording_state(
                                    false,
                                    false,
                                    &format!("Error: {msg}"),
                                );
                            }
                            core.finish_to_idle(
                                Some((format!("Transcription error: {msg}"), true)),
                                settings.show_overlay,
                            );
                        }
                    }
                }
            })
            .ok();
    }

    pub fn cancel_active(&self, reason: &str) {
        self.trigger.lock().reset();
        if let Some(ref c) = *self.inflight_cancel.lock() {
            c.store(true, Ordering::SeqCst);
        }
        let mut was_note = false;
        if let Some(state) = self.active.lock().take() {
            was_note = state.target() == DictationTarget::QuickNote;
            match state {
                ActiveState::Starting {
                    cancel, live_stop, ..
                } => {
                    cancel.store(true, Ordering::SeqCst);
                    live_stop.store(true, Ordering::SeqCst);
                }
                ActiveState::Running(session) => {
                    session.cancel.store(true, Ordering::SeqCst);
                    session.live_stop.store(true, Ordering::SeqCst);
                    // Stop recording FIRST (drops AudioIngest's live_tx clone!), then drop live_tx,
                    // then join cleanly on a background thread so UI/overlay never blocks!
                    let _ = session.recording.finish();
                    drop(session.live_tx);
                    let typer = session.live_typer;
                    let join = session.live_join;
                    std::thread::Builder::new()
                        .name("cancel-cleanup".into())
                        .spawn(move || {
                            if let Some(j) = join {
                                let _ = j.join();
                            }
                            typer.undo_on_cancel();
                        })
                        .ok();
                }
            }
        }
        if was_note {
            self.quick_note.set_recording_state(false, false, reason);
        }
        self.finish_to_idle(Some((reason.to_string(), false)), false);
    }

    fn finish_to_idle(&self, toast: Option<(String, bool)>, show_overlay_toast: bool) {
        self.trigger.lock().reset();
        *self.inflight_cancel.lock() = None;
        if let Some(hk) = self.hotkeys() {
            hk.set_escape_armed(false);
        }
        {
            let mut st = self.ui_state.lock();
            st.stage = CoordinatorStage::Idle;
            st.levels = [0.0; 16];
            st.rms = 0.0;
            st.live_committed.clear();
            st.live_tentative.clear();
            st.elapsed_ms = 0;
            if let Some((ref msg, is_err)) = toast {
                st.last_notice = Some((msg.clone(), is_err));
            }
        }
        if show_overlay_toast {
            if let Some((ref msg, is_err)) = toast {
                self.overlay.show_toast(msg, is_err, 2200);
            } else {
                self.overlay.hide();
            }
        } else {
            self.overlay.hide();
        }
        self.update_tray(TrayStatus::Idle, "Murmur — Ready");
        self.wake_ui();
    }

    /// Re-transcribe an existing History audio entry using the currently active model!
    pub fn retranscribe_entry(self: &Arc<Self>, entry: HistoryEntry) {
        let Some(fname) = entry.audio_file.clone() else {
            self.set_notice("No saved audio file for this entry", true);
            return;
        };
        let path = self.history.audio_path(&fname);
        if !path.exists() {
            self.set_notice("Audio file not found on disk", true);
            return;
        }
        let settings = self.settings.lock().clone();
        let core = Arc::clone(self);
        self.set_notice("Re-transcribing with active model...", false);
        std::thread::Builder::new()
            .name("retranscribe".into())
            .spawn(move || {
                let cancel = AtomicBool::new(false);
                match storage_audio::read_wav_to_f32(&path)
                    .and_then(|(pcm, _)| core.engines.transcribe_pcm(&pcm, &settings, &cancel))
                {
                    Ok(tr) if !tr.text.is_empty() => {
                        let _ = core.history.update_text(
                            entry.id,
                            &tr.text,
                            &tr.model_id,
                            &tr.language,
                            tr.latency_ms,
                        );
                        core.mark_history_dirty();
                        core.set_notice(
                            format!("Re-transcribed ({} · {} ms)", tr.model_id, tr.latency_ms),
                            false,
                        );
                    }
                    Ok(_) => core.set_notice("Re-transcription returned empty text", true),
                    Err(e) => core.set_notice(format!("Re-transcribe failed: {e}"), true),
                }
            })
            .ok();
    }
}

fn build_overlay_badge(settings: &AppSettings, model_id: &str, auto_lid: bool) -> String {
    let short = crate::catalog::short_model_name(model_id);
    if auto_lid {
        format!("{short} · Auto Language")
    } else if settings.vocab.has_active_bias() {
        format!("{short} · Custom Vocab")
    } else {
        short.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_or_toggle_handles_tap_and_hold_cleanly() {
        let mut st = TriggerState::default();
        let t0 = Instant::now();

        // Quick tap (< 340 ms) -> starts and latches hands-free
        assert_eq!(
            st.on_press(ActivationMode::HoldOrToggle, false, t0),
            TriggerDecision::StartRecording
        );
        assert_eq!(
            st.on_release(ActivationMode::HoldOrToggle, t0 + Duration::from_millis(120)),
            TriggerDecision::Ignore
        );
        assert!(st.toggle_latched);

        // Second tap ends recording
        assert_eq!(
            st.on_press(ActivationMode::HoldOrToggle, false, t0 + Duration::from_millis(900)),
            TriggerDecision::StopAndTranscribe
        );
        assert!(!st.is_recording);

        // Long hold (> 340 ms) -> stops on release
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(
            st.on_press(ActivationMode::HoldOrToggle, false, t1),
            TriggerDecision::StartRecording
        );
        assert_eq!(
            st.on_release(ActivationMode::HoldOrToggle, t1 + Duration::from_millis(800)),
            TriggerDecision::StopAndTranscribe
        );
        assert!(!st.is_recording);
    }

    #[test]
    fn busy_presses_are_safely_ignored() {
        let mut st = TriggerState::default();
        let now = Instant::now();
        assert_eq!(
            st.on_press(ActivationMode::HoldOrToggle, true, now),
            TriggerDecision::Ignore
        );
        assert!(!st.is_recording);
    }

    #[test]
    fn all_model_families_and_checksums_valid() {
        use crate::catalog::{ModelFamily, all_models, models_in_family};
        use std::collections::HashSet;

        let mut ids = HashSet::new();
        let mut filenames = HashSet::new();
        for fam in ModelFamily::ALL {
            assert!(
                !models_in_family(*fam).is_empty(),
                "family {fam:?} should have variants"
            );
        }
        for spec in all_models() {
            assert!(ids.insert(spec.id), "duplicate model id {}", spec.id);
            assert!(
                filenames.insert(spec.filename),
                "duplicate filename {}",
                spec.filename
            );
            if let Some(sha) = spec.sha256 {
                assert_eq!(sha.len(), 64, "sha256 length mismatch for {}", spec.id);
                assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
            }
        }
    }
}
