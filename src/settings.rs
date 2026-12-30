//! Persistent portable application settings (`Data/settings.json`).

use crate::portable::PortablePaths;
use crate::vocab::VocabConfig;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationMode {
    /// Tap (<350 ms) toggles recording on/off; Hold (>350 ms) records while held.
    HoldOrToggle,
    /// Hold hotkey to record, release to transcribe.
    PushToTalk,
    /// Press once to start, press again to stop.
    Toggle,
}

impl ActivationMode {
    pub const ALL: &'static [Self] = &[Self::HoldOrToggle, Self::PushToTalk, Self::Toggle];
    pub fn index(self) -> usize {
        match self {
            Self::HoldOrToggle => 0,
            Self::PushToTalk => 1,
            Self::Toggle => 2,
        }
    }
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::HoldOrToggle)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PasteMethod {
    /// Save clipboard -> write text -> Ctrl+V -> restore clipboard.
    CtrlV,
    /// Save clipboard -> write text -> Ctrl+Shift+V (terminals) -> restore.
    CtrlShiftV,
    /// Direct Unicode typing via Win32 `SendInput` (no clipboard touched).
    DirectType,
    /// Copy to clipboard only (no synthetic keystroke).
    ClipboardOnly,
}

impl PasteMethod {
    pub const ALL: &'static [Self] = &[
        Self::CtrlV,
        Self::CtrlShiftV,
        Self::DirectType,
        Self::ClipboardOnly,
    ];
    pub fn index(self) -> usize {
        match self {
            Self::CtrlV => 0,
            Self::CtrlShiftV => 1,
            Self::DirectType => 2,
            Self::ClipboardOnly => 3,
        }
    }
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::CtrlV)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioStorageMode {
    /// 4:1 pure-Rust 16 kHz IMA-ADPCM WAV (~480 KB/min, playable everywhere).
    CompactAdpcm,
    /// Do not save audio files on disk (keep transcript text only; ~0.2 KB/item).
    TextOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::enum_variant_names)]
pub enum RetentionPolicy {
    KeepLast(u32),
    KeepDays(u32),
    KeepForever,
}

impl RetentionPolicy {
    pub fn presets() -> &'static [(Self, &'static str)] {
        &[
            (Self::KeepForever, "Unlimited (Keep all)"),
            (Self::KeepDays(30), "Last 30 days"),
            (Self::KeepDays(14), "Last 14 days"),
            (Self::KeepDays(7), "Last 7 days"),
            (Self::KeepLast(100), "Last 100 recordings"),
            (Self::KeepLast(50), "Last 50 recordings"),
            (Self::KeepLast(30), "Last 30 recordings"),
        ]
    }

    pub fn preset_index(self) -> usize {
        Self::presets()
            .iter()
            .position(|(p, _)| *p == self)
            .unwrap_or(0)
    }

    pub fn from_preset_index(i: usize) -> Self {
        Self::presets()
            .get(i)
            .map(|(p, _)| *p)
            .unwrap_or(Self::KeepForever)
    }

    #[allow(dead_code)]
    pub fn describe(self) -> String {
        match self {
            Self::KeepLast(n) => format!("Last {n} recordings (starred always protected)"),
            Self::KeepDays(d) => format!("Last {d} days (starred always protected)"),
            Self::KeepForever => "Unlimited (starred always protected)".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

impl UpdateChannel {
    pub fn index(self) -> usize {
        match self {
            Self::Stable => 0,
            Self::Nightly => 1,
        }
    }
    pub fn from_index(i: usize) -> Self {
        if i == 1 { Self::Nightly } else { Self::Stable }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoUpdateMode {
    /// Manual update checks only (zero background network checks).
    Off,
    /// Quietly check GitHub Releases on launch and show an in-app install button.
    Notify,
    /// Quietly check, verify SHA-256, and apply updates automatically when idle.
    Auto,
}

impl AutoUpdateMode {
    pub fn index(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Notify => 1,
            Self::Auto => 2,
        }
    }
    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Off,
            2 => Self::Auto,
            _ => Self::Notify,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Automatically follow Windows Light / Dark theme (`AppsUseLightTheme`).
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Dark => 1,
            Self::Light => 2,
        }
    }

    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::System,
            2 => Self::Light,
            _ => Self::Dark,
        }
    }
}

/// Read Windows's current `AppsUseLightTheme` registry preference (`0` = Dark, `1` = Light).
#[cfg(windows)]
pub fn detect_system_dark_mode() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut val as *mut u32 as *mut _,
            &mut size,
        )
    };
    if status == 0 {
        val == 0
    } else {
        true
    }
}

#[cfg(not(windows))]
pub fn detect_system_dark_mode() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorTheme {
    /// Warm Obsidian (Dark) / Warm Alabaster (Light) with amber & seafoam accents.
    StudioAmber,
    /// Carbon Slate (Dark) / Cool Porcelain (Light) with emerald & sky accents.
    MineralJade,
    /// Deep Espresso-Plum (Dark) / Soft Linen (Light) with rose & warm gold accents.
    Rosewood,
    /// Pure Graphite (Dark) / Crisp Chalk (Light) monochrome studio palette.
    Monochrome,
}

fn default_auto_lang() -> String {
    "auto".into()
}

/// User-supplied local speech model (any `.gguf` supported by `transcribe-cpp` or any `.tzf`
/// TinyASR checkpoint) registered via Bring Your Own Model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModelEntry {
    /// Unique identifier prefixed with `"custom:"` so it never collides with catalog IDs.
    pub id: String,
    /// Friendly display name shown in Models and History badges.
    pub name: String,
    /// Path to the local `.gguf` or `.tzf` file on disk.
    pub path: String,
    /// Optional default language code (`"auto"` = auto-detect).
    #[serde(default = "default_auto_lang")]
    pub default_lang: String,
}

impl CustomModelEntry {
    pub fn is_tinyasr(&self) -> bool {
        self.path.to_ascii_lowercase().ends_with(".tzf")
    }

    pub fn is_gguf(&self) -> bool {
        self.path.to_ascii_lowercase().ends_with(".gguf")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HistoryLayout {
    /// Responsive 1–4 column Bento masonry cards (default).
    #[default]
    Grid,
    /// Single-column spacious editorial reading list.
    List,
    /// High-density 1–2 line rows for rapid scanning.
    Compact,
}

impl HistoryLayout {
    pub const ALL: &'static [Self] = &[Self::Grid, Self::List, Self::Compact];

    pub fn index(self) -> usize {
        match self {
            Self::Grid => 0,
            Self::List => 1,
            Self::Compact => 2,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Grid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QuickNoteCorner {
    /// Subtle chamfered 10 px corners matching Murmur's inner cards.
    Crisp,
    /// Smooth 18 px rounded Studio Glass corners (default).
    #[default]
    Rounded,
    /// Extra-rounded 26 px pill-soft floating note corners.
    ExtraRounded,
}

impl QuickNoteCorner {
    pub const ALL: &'static [Self] = &[Self::Crisp, Self::Rounded, Self::ExtraRounded];

    pub fn index(self) -> usize {
        match self {
            Self::Crisp => 0,
            Self::Rounded => 1,
            Self::ExtraRounded => 2,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Rounded)
    }

    pub fn radius_px(self) -> i32 {
        match self {
            Self::Crisp => 10,
            Self::Rounded => 18,
            Self::ExtraRounded => 26,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickNoteAppearance {
    /// Window opacity (`0.68..=1.0`, default `0.92` subtle studio translucency).
    pub opacity: f32,
    /// Outer corner roundness (`Crisp`, `Rounded`, `ExtraRounded`).
    pub corner_style: QuickNoteCorner,
    /// Keep Quick Note floating above other windows (`true` default).
    pub always_on_top: bool,
    /// Editor font size preset: `0` = Compact (13 px), `1` = Normal (15 px), `2` = Large (17 px).
    pub font_size: u8,
}

impl Default for QuickNoteAppearance {
    fn default() -> Self {
        Self {
            opacity: 0.92,
            corner_style: QuickNoteCorner::Rounded,
            always_on_top: true,
            font_size: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl OverlayPosition {
    pub const ALL: &'static [Self] = &[
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::TopLeft => 0,
            Self::TopCenter => 1,
            Self::TopRight => 2,
            Self::BottomLeft => 3,
            Self::BottomCenter => 4,
            Self::BottomRight => 5,
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopCenter | Self::TopRight)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopCenter => "Top Center",
            Self::TopRight => "Top Right",
            Self::BottomLeft => "Bottom Left",
            Self::BottomCenter => "Bottom Center",
            Self::BottomRight => "Bottom Right",
        }
    }
}

/// Configurable compact status chip rendered below (or above when bottom-anchored) the
/// floating dictation indicator to show live working/typing/paused states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OverlayStatusChipMode {
    /// Show status chip automatically when working, typing, or paused (default).
    #[default]
    Auto,
    /// Show status chip during listening as well as working/typing/paused states.
    Always,
    /// Hide the status chip (show only the indicator waveform).
    Off,
}

impl OverlayStatusChipMode {
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Always, Self::Off];

    pub fn index(self) -> usize {
        match self {
            Self::Auto => 0,
            Self::Always => 1,
            Self::Off => 2,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Auto)
    }
}

/// Visual form factor for the floating live dictation status indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OverlayStyle {
    /// Compact rounded floating refractive glass capsule (default).
    #[default]
    Pill,
    /// Ultra-slim luminous spectrum bar that stays out of the way of tabs/titlebars.
    EdgeBar,
    /// Compact top/bottom edge hardware notch anchored flush against the screen bezel.
    Notch,
    /// Tiny draggable floating glass orb that expands on hover for Stop/Discard.
    CompactOrb,
}

impl OverlayStyle {
    pub const ALL: &'static [Self] = &[Self::Pill, Self::EdgeBar, Self::Notch, Self::CompactOrb];

    pub fn index(self) -> usize {
        match self {
            Self::Pill => 0,
            Self::EdgeBar => 1,
            Self::Notch => 2,
            Self::CompactOrb => 3,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Pill)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pill => "Capsule",
            Self::EdgeBar => "Mini Bar",
            Self::Notch => "Notch",
            Self::CompactOrb => "Orb",
        }
    }
}

fn default_api_timeout() -> u64 {
    30
}

/// OpenAI-compatible transcription API endpoint (supports local/LAN servers like
/// `whisper.cpp`, `speaches`, LocalAI, self-hosted Parakeet/TinyASR gateways, as well
/// as OpenAI and Groq `/v1/audio/transcriptions` APIs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiEndpointConfig {
    /// Unique identifier prefixed with `"api:"` so it never collides with local catalog IDs.
    pub id: String,
    /// Friendly display name shown in Models and History badges.
    pub name: String,
    /// Base URL (e.g. `http://127.0.0.1:8000/v1`, `https://api.openai.com/v1`).
    pub base_url: String,
    /// Optional Bearer API key (leave empty for authless local/LAN endpoints).
    #[serde(default)]
    pub api_key: String,
    /// Model identifier sent in the multipart `model` field (e.g. `whisper-1`, `parakeet`).
    pub model: String,
    /// Optional ISO language code (`"auto"` = let server auto-detect).
    #[serde(default = "default_auto_lang")]
    pub language: String,
    /// HTTP timeout in seconds.
    #[serde(default = "default_api_timeout")]
    pub timeout_secs: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GgufEngineOptions {
    /// Spoken language hint for multilingual GGUF models ("auto" = auto-detect / TinyLID).
    pub language: String,
    /// Translate spoken audio directly into English (supported by Canary & Whisper).
    pub translate_to_english: bool,
    /// Punctuation & capitalization: 0 = Model Default, 1 = On, 2 = Off.
    pub punctuation_mode: u8,
    /// Inverse Text Normalization (numbers/dates): 0 = Model Default, 1 = On, 2 = Off.
    pub itn_mode: u8,
    /// Transcript style (Cohere Transcribe 2): 0 = Model Default, 1 = Verbatim, 2 = Clean.
    pub transcript_style: u8,
}

impl Default for GgufEngineOptions {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            translate_to_english: false,
            punctuation_mode: 0,
            itn_mode: 0,
            transcript_style: 0,
        }
    }
}

fn legacy_config_version() -> u32 {
    0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Internal settings schema version for seamless portable migrations.
    #[serde(default = "legacy_config_version")]
    pub config_version: u32,
    /// Active primary model ID (`tinyasr-en`, `parakeet-unified-en-0.6b`, etc.).
    pub active_model_id: String,
    /// Enable TinyLID automatic language switching across installed models/packs.
    pub auto_bilingual_en_ar: bool,
    /// Preferred primary language for the active model (`""` = model default).
    pub guided_language: String,
    /// Minimum TinyLID confidence (0.45..=0.90) to switch away from primary language.
    pub lid_arabic_threshold: f32,
    /// Stream recognized words live directly into the focused textbox while speaking!
    pub live_stream_to_textbox: bool,
    /// Enable real-time live streaming preview (also powers live textbox streaming).
    pub live_streaming_preview: bool,
    /// Global shortcut string parsed by `handy-keys` (e.g. `Ctrl+Space`, `Alt+Space`, `F9`).
    pub hotkey: String,
    /// Global shortcut string for Quick Note scratchpad dictation (default `Ctrl+Alt+Space`).
    pub note_hotkey: String,
    /// Activation mode for the global hotkey.
    pub activation_mode: ActivationMode,
    /// Input microphone device name (`None` = system default).
    pub mic_device: Option<String>,
    /// Minimum utterance duration (ms) to accept; shorter taps are safely ignored.
    pub min_duration_ms: u32,
    /// Minimum RMS speech floor; pure silence clips are discarded gracefully.
    pub silence_rms_threshold: f32,
    /// How transcribed text is delivered to the focused app.
    pub paste_method: PasteMethod,
    /// Restore prior clipboard content (text or image) after Ctrl+V / Ctrl+Shift+V.
    pub restore_clipboard: bool,
    /// Delay (ms) before restoring original clipboard after synthetic paste.
    pub clipboard_restore_delay_ms: u64,
    /// Play harmonic chimes on record start/stop.
    pub sound_chimes: bool,
    /// Chime volume (0.0..=1.0).
    pub sound_volume: f32,
    /// Save completed dictations to the local SQLite History database (turn off for zero-trace mode).
    pub save_history: bool,
    /// Compact 4:1 ADPCM audio vs text-only history storage.
    pub audio_storage: AudioStorageMode,
    /// Automatic history retention policy (starred items are NEVER deleted).
    pub retention: RetentionPolicy,
    /// Soft storage warning threshold in MB (`0` = disabled, default `500` MB). When history +
    /// recordings exceed this size, Murmur gently recommends cleanup rules while protecting starred items.
    pub storage_warning_mb: u32,
    /// Unload speech model weights from RAM after N idle minutes (`0` = keep loaded).
    pub idle_unload_minutes: u32,
    /// Launch Murmur silently in the system tray at Windows sign-in (`HKCU\...\Run`).
    pub launch_at_startup: bool,
    /// GitHub Releases update track (`Stable` vs `Nightly` prereleases).
    pub update_channel: UpdateChannel,
    /// Background update behavior (`Off` = manual only, `Notify`, or `Auto` install).
    pub auto_update_mode: AutoUpdateMode,
    /// Close to tray instead of exiting when clicking the window close (`×`) button.
    pub close_to_tray: bool,
    /// Start hidden in the system tray (for silent background startup).
    pub start_in_tray: bool,
    /// Theme preference: follow Windows system theme, or force Dark / Light mode.
    pub theme_mode: ThemeMode,
    /// Dark canvas (`true`) vs Light canvas (`false`) when forced.
    pub dark_mode: bool,
    /// Curated studio color palette (each provides its own Dark and Light modes).
    pub color_theme: ColorTheme,
    /// System-wide glass transparency (`0.0` crystal clear .. `1.0` frosted/tinted).
    pub glass_tint: f32,
    /// How liquid and stretchy glass droplets/tabs feel (`0.0` rigid .. `1.0` fluid liquid).
    pub liquidity: f32,
    /// Animation speed multiplier across UI springs and the floating indicator (`0.5` relaxed .. `2.0` snappy, default `1.0`).
    pub animation_speed: f32,
    /// Show the floating live status indicator during dictation.
    pub show_overlay: bool,
    /// Visual style for the floating live status indicator (`Pill`, `EdgeBar`, `Notch`, `CompactOrb`).
    pub overlay_style: OverlayStyle,
    /// Proportional size scale for the floating indicator (`0.75..=1.50`, default `1.0`).
    pub overlay_scale: f32,
    /// Floating indicator home anchor (`TopCenter`, `TopLeft`, `TopRight`, `BottomCenter`, etc.).
    /// Dragging during a dictation moves it temporarily for that transcript only; the next
    /// dictation always appears cleanly at this chosen position.
    pub overlay_position: OverlayPosition,
    /// Compact status chip shown below/above the floating indicator (`Auto`, `Always`, `Off`).
    pub overlay_status_chip: OverlayStatusChipMode,
    /// Permanently hide the floating indicator from screenshots, Snipping Tool & screen shares (`WDA_EXCLUDEFROMCAPTURE`).
    pub hide_overlay_from_screenshots: bool,
    /// History display layout (`Grid`, `List`, or `Compact`).
    pub history_layout: HistoryLayout,
    /// Quick Note floating scratchpad visual appearance (translucency, roundness, pin, font size).
    pub quick_note: QuickNoteAppearance,
    /// Domain terminology / hotword specialization & replacement rules.
    pub vocab: VocabConfig,
    /// Per-engine runtime options for GGUF speech families (Canary, Cohere, Parakeet, Nemotron, Whisper).
    pub gguf: GgufEngineOptions,
    /// User-registered local `.gguf` / `.tzf` models ("Bring Your Own Model").
    pub custom_models: Vec<CustomModelEntry>,
    /// Copy imported models into `Data/models/custom/` so a portable copy carries them.
    pub copy_imported_models: bool,
    /// User-configured OpenAI-compatible transcription API endpoints (local LAN or cloud).
    pub api_endpoints: Vec<ApiEndpointConfig>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            config_version: 5,
            active_model_id: "tinyasr-en".into(),
            auto_bilingual_en_ar: true,
            guided_language: String::new(),
            lid_arabic_threshold: 0.58,
            live_stream_to_textbox: true,
            live_streaming_preview: true,
            hotkey: crate::hotkey::RECOMMENDED_DICTATION_HOTKEY.into(),
            note_hotkey: crate::hotkey::RECOMMENDED_NOTE_HOTKEY.into(),
            activation_mode: ActivationMode::HoldOrToggle,
            mic_device: None,
            min_duration_ms: 260,
            silence_rms_threshold: 0.0045,
            paste_method: PasteMethod::CtrlV,
            restore_clipboard: true,
            clipboard_restore_delay_ms: 200,
            sound_chimes: true,
            sound_volume: 0.65,
            save_history: true,
            audio_storage: AudioStorageMode::CompactAdpcm,
            retention: RetentionPolicy::KeepForever,
            storage_warning_mb: 500,
            idle_unload_minutes: 10,
            launch_at_startup: false,
            update_channel: if env!("MURMUR_BUILD_CHANNEL") == "nightly" {
                UpdateChannel::Nightly
            } else {
                UpdateChannel::Stable
            },
            auto_update_mode: AutoUpdateMode::Notify,
            close_to_tray: true,
            start_in_tray: false,
            theme_mode: ThemeMode::System,
            dark_mode: true,
            color_theme: ColorTheme::Monochrome,
            glass_tint: 0.30,
            liquidity: 0.72,
            animation_speed: 1.0,
            show_overlay: true,
            overlay_style: OverlayStyle::Pill,
            overlay_scale: 1.0,
            overlay_position: OverlayPosition::TopCenter,
            overlay_status_chip: OverlayStatusChipMode::Auto,
            hide_overlay_from_screenshots: false,
            history_layout: HistoryLayout::Grid,
            quick_note: QuickNoteAppearance::default(),
            vocab: VocabConfig::default(),
            gguf: GgufEngineOptions::default(),
            custom_models: Vec::new(),
            copy_imported_models: true,
            api_endpoints: Vec::new(),
        }
    }
}

impl AppSettings {
    /// Select a model directly and restore its own default language behavior.
    pub fn select_model(&mut self, id: impl Into<String>) {
        self.active_model_id = id.into();
        self.guided_language.clear();
    }

    /// Preferred language for `spec` when active, falling back to `spec.default_lang`.
    pub fn primary_language(&self, spec: &crate::catalog::ModelSpec) -> &'static str {
        if spec.id == self.active_model_id
            && !self.guided_language.is_empty()
            && crate::catalog::supports_language(spec, &self.guided_language)
            && let Some(&(lang, _)) = crate::catalog::WHISPER_LANGS
                .iter()
                .find(|&&(code, _)| code == self.guided_language)
        {
            return lang;
        }
        spec.default_lang
    }

    /// Resolve whether Dark Mode is currently active (honoring `ThemeMode::System`).
    pub fn effective_dark_mode(&self) -> bool {
        match self.theme_mode {
            ThemeMode::System => detect_system_dark_mode(),
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        }
    }

    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let mut s: Self = serde_json::from_str(&raw).unwrap_or_else(|e| {
                    log::warn!("Settings JSON invalid ({e}); falling back to defaults");
                    Self::default()
                });
                if s.config_version < 5 {
                    if s.config_version < 3 {
                        if s.glass_tint > 0.70 || s.glass_tint < 0.05 {
                            s.glass_tint = 0.30;
                        }
                        s.liquidity = 0.72;
                        s.live_stream_to_textbox = true;
                        s.live_streaming_preview = true;
                    }
                    // Preserve prior explicit Dark/Light setting on migration to v4
                    if !raw.contains("\"theme_mode\"") {
                        s.theme_mode = if s.dark_mode {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        };
                    }
                    // v5: default to Unlimited storage (with gentle 500 MB cleanup notice) when
                    // migrating from the old default 30-item cap so users never lose notes unexpectedly!
                    if s.config_version < 5 && s.retention == RetentionPolicy::KeepLast(30) {
                        s.retention = RetentionPolicy::KeepForever;
                    }
                    if s.note_hotkey.trim().is_empty() {
                        s.note_hotkey = "Ctrl+Alt+Space".into();
                    }
                    s.config_version = 5;
                    let _ = s.save(path);
                }
                s
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        PortablePaths::atomic_write(path, json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_use_monochrome_and_conflict_free_shortcuts() {
        let s = AppSettings::default();
        assert_eq!(s.color_theme, ColorTheme::Monochrome);
        assert!(s.custom_models.is_empty());
        // Fresh default shortcuts must NEVER trigger Murmur's own conflict warning!
        assert!(
            crate::hotkey::analyze_hotkey_conflict(&s.hotkey, &s.note_hotkey, false).is_none(),
            "Default hotkey '{}' must be conflict-free",
            s.hotkey
        );
        assert!(
            crate::hotkey::analyze_hotkey_conflict(&s.note_hotkey, &s.hotkey, false).is_none(),
            "Default note hotkey '{}' must be conflict-free",
            s.note_hotkey
        );
    }

    #[test]
    fn color_theme_studio_palette_roundtrip() {
        for t in [
            ColorTheme::Monochrome,
            ColorTheme::StudioAmber,
            ColorTheme::MineralJade,
            ColorTheme::Rosewood,
        ] {
            let sp = crate::ui::to_studio_palette(t);
            assert_eq!(crate::ui::from_studio_palette(sp), t);
        }
    }

    #[test]
    fn custom_model_detects_gguf_and_tzf() {
        let g = CustomModelEntry {
            id: "custom:my-whisper".into(),
            name: "My Whisper".into(),
            path: "custom/my-whisper.GGUF".into(),
            default_lang: "auto".into(),
        };
        assert!(g.is_gguf());
        assert!(!g.is_tinyasr());

        let t = CustomModelEntry {
            id: "custom:my-tiny".into(),
            name: "My Tiny".into(),
            path: "custom/my-tiny.tzf".into(),
            default_lang: "en".into(),
        };
        assert!(t.is_tinyasr());
        assert!(!t.is_gguf());
    }

    #[test]
    fn v031_settings_defaults_and_backward_compat_deserialize() {
        let s: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.history_layout, HistoryLayout::Grid);
        assert!((s.overlay_scale - 1.0).abs() < 1e-4);
        assert!((s.animation_speed - 1.0).abs() < 1e-4);
        assert_eq!(s.quick_note.corner_style, QuickNoteCorner::Rounded);
        assert!((s.quick_note.opacity - 0.92).abs() < 1e-4);
        assert!(s.quick_note.always_on_top);
        assert_eq!(s.quick_note.font_size, 1);

        for &hl in HistoryLayout::ALL {
            assert_eq!(HistoryLayout::from_index(hl.index()), hl);
        }
        for &qc in QuickNoteCorner::ALL {
            assert_eq!(QuickNoteCorner::from_index(qc.index()), qc);
        }
    }
}
