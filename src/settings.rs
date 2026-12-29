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
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::HoldOrToggle => "Smart Hold / Tap",
            Self::PushToTalk => "Push to Talk",
            Self::Toggle => "Toggle",
        }
    }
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
    /// Direct Unicode typing via Enigo (no clipboard touched).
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
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlV => "Ctrl+V (Recommended)",
            Self::CtrlShiftV => "Ctrl+Shift+V (Terminals)",
            Self::DirectType => "Direct Unicode Type",
            Self::ClipboardOnly => "Clipboard Only",
        }
    }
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
            (Self::KeepLast(30), "Last 30 recordings"),
            (Self::KeepLast(50), "Last 50 recordings"),
            (Self::KeepLast(100), "Last 100 recordings"),
            (Self::KeepDays(7), "Last 7 days"),
            (Self::KeepDays(14), "Last 14 days"),
            (Self::KeepDays(30), "Last 30 days"),
            (Self::KeepForever, "Keep forever"),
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
            .unwrap_or(Self::KeepLast(30))
    }

    #[allow(dead_code)]
    pub fn describe(self) -> String {
        match self {
            Self::KeepLast(n) => format!("Last {n} recordings (starred protected)"),
            Self::KeepDays(d) => format!("Last {d} days (starred protected)"),
            Self::KeepForever => "Keep forever".into(),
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

impl ColorTheme {
    pub const ALL: &'static [Self] = &[
        Self::StudioAmber,
        Self::MineralJade,
        Self::Rosewood,
        Self::Monochrome,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::StudioAmber => 0,
            Self::MineralJade => 1,
            Self::Rosewood => 2,
            Self::Monochrome => 3,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::StudioAmber)
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayPosition {
    TopCenter,
    BottomCenter,
}

impl OverlayPosition {
    pub fn index(self) -> usize {
        match self {
            Self::TopCenter => 0,
            Self::BottomCenter => 1,
        }
    }
    pub fn from_index(i: usize) -> Self {
        if i == 1 {
            Self::BottomCenter
        } else {
            Self::TopCenter
        }
    }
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
    /// When true and both an English model & `tinyasr-ar` are installed, TinyLID
    /// automatically detects EN vs AR and routes each utterance without switching!
    pub auto_bilingual_en_ar: bool,
    /// Minimum TinyLID confidence (0.45..=0.90) to route to Arabic.
    pub lid_arabic_threshold: f32,
    /// Stream recognized words live directly into the focused textbox while speaking!
    pub live_stream_to_textbox: bool,
    /// Enable real-time live streaming preview (also powers live textbox streaming).
    pub live_streaming_preview: bool,
    /// Global shortcut string parsed by `handy-keys` (e.g. `Ctrl+Space`, `Alt+Space`, `F9`).
    pub hotkey: String,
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
    /// Play iOS 27 Liquid Glass harmonic chimes on record start/stop.
    pub sound_chimes: bool,
    /// Chime volume (0.0..=1.0).
    pub sound_volume: f32,
    /// Save completed dictations to the local SQLite History database (turn off for zero-trace mode).
    pub save_history: bool,
    /// Compact 4:1 ADPCM audio vs text-only history storage.
    pub audio_storage: AudioStorageMode,
    /// Automatic history retention policy (starred items are NEVER deleted).
    pub retention: RetentionPolicy,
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
    /// Appearance mode: legacy compatibility field (`dark_mode` drives Dark/Light cleanly).
    pub appearance_mode: usize,
    /// Dark Liquid Glass canvas (`true`) vs Light Liquid Glass canvas (`false`).
    pub dark_mode: bool,
    /// Curated Liquid Glass color palette (each provides its own Dark and Light modes).
    pub color_theme: ColorTheme,
    /// System-wide Liquid Glass transparency (`0.0` crystal clear .. `1.0` frosted/tinted).
    pub glass_tint: f32,
    /// How liquid and stretchy glass droplets/tabs feel (`0.0` rigid .. `1.0` fluid liquid).
    pub liquidity: f32,
    /// Legacy refraction field kept for JSON compatibility.
    pub refraction_strength: f32,
    /// Always defaulted to calm reduced motion (kept in JSON only for backwards compatibility).
    pub reduce_motion: bool,
    /// Show the floating Liquid Glass overlay during dictation.
    pub show_overlay: bool,
    /// Floating overlay anchor position.
    pub overlay_position: OverlayPosition,
    /// Domain terminology / hotword specialization & replacement rules.
    pub vocab: VocabConfig,
    /// Per-engine runtime options for GGUF speech families (Canary, Cohere, Parakeet, Nemotron, Whisper).
    pub gguf: GgufEngineOptions,
    /// User-registered local `.gguf` / `.tzf` models ("Bring Your Own Model").
    pub custom_models: Vec<CustomModelEntry>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            config_version: 3,
            active_model_id: "tinyasr-en".into(),
            auto_bilingual_en_ar: true,
            lid_arabic_threshold: 0.58,
            live_stream_to_textbox: true,
            live_streaming_preview: true,
            hotkey: "Ctrl+Space".into(),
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
            retention: RetentionPolicy::KeepLast(30),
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
            appearance_mode: 2,
            dark_mode: true,
            color_theme: ColorTheme::StudioAmber,
            glass_tint: 0.30,
            liquidity: 0.72,
            refraction_strength: 1.0,
            reduce_motion: true,
            show_overlay: true,
            overlay_position: OverlayPosition::TopCenter,
            vocab: VocabConfig::default(),
            gguf: GgufEngineOptions::default(),
            custom_models: Vec::new(),
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let mut s: Self = serde_json::from_str(&raw).unwrap_or_else(|e| {
                    log::warn!("Settings JSON invalid ({e}); falling back to defaults");
                    Self::default()
                });
                if s.config_version < 3 {
                    if s.glass_tint > 0.70 || s.glass_tint < 0.05 {
                        s.glass_tint = 0.30;
                    }
                    s.liquidity = 0.72;
                    s.live_stream_to_textbox = true;
                    s.live_streaming_preview = true;
                    s.config_version = 3;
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
    fn defaults_use_reduced_motion_and_studio_amber() {
        let s = AppSettings::default();
        assert!(s.reduce_motion);
        assert_eq!(s.color_theme, ColorTheme::StudioAmber);
        assert!(s.custom_models.is_empty());
    }

    #[test]
    fn color_theme_index_roundtrip() {
        for &t in ColorTheme::ALL {
            assert_eq!(ColorTheme::from_index(t.index()), t);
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
}
