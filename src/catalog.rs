//! Unified open-source speech model catalog across ALL supported engine families,
//! with verified HuggingFace GGUF variants/quantizations, modular TinyASR language packs,
//! and a resumable atomic SHA-256 downloader.
//!
//! Architecture:
//! - **TinyASR:** One pure-Rust streaming engine (~50× RT AVX2, native `ContextGraph`
//!   hotwords, Silero VAD, `TinyLID` 78-language auto-routing) extended with 18 modular
//!   ~30–37 MB **Language Packs** covering 45+ languages.
//! - **GGUF Engine Families (`transcribe-cpp` AVX2):** Every major family (Parakeet,
//!   Cohere Transcribe, Canary, Nemotron, Moonshine, Whisper) exposes its full family of
//!   model sizes, quantizations, and runtime options cleanly in one consistent UI.

use crate::portable::PortablePaths;
use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    TinyAsr,
    TranscribeCpp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelFamily {
    TinyAsr,
    Parakeet,
    Cohere,
    Canary,
    Nemotron,
    Moonshine,
    Whisper,
}

impl ModelFamily {
    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[
        Self::TinyAsr,
        Self::Parakeet,
        Self::Cohere,
        Self::Canary,
        Self::Nemotron,
        Self::Moonshine,
        Self::Whisper,
    ];

    pub const GGUF_FAMILIES: &'static [Self] = &[
        Self::Parakeet,
        Self::Cohere,
        Self::Canary,
        Self::Nemotron,
        Self::Moonshine,
        Self::Whisper,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::TinyAsr => 0,
            Self::Parakeet => 1,
            Self::Cohere => 2,
            Self::Canary => 3,
            Self::Nemotron => 4,
            Self::Moonshine => 5,
            Self::Whisper => 6,
        }
    }
}

pub struct FamilyMeta {
    #[allow(dead_code)]
    pub family: ModelFamily,
    pub name: &'static str,
    pub tagline: &'static str,
    pub description: &'static str,
    pub size_range: &'static str,
    /// Clear, distinct noun so Language Packs (TinyASR) vs Model Variants (GGUF) vs
    /// Vocabulary Packs (Vocabulary tab) are NEVER mixed up!
    pub variant_noun: &'static str,
    pub supports_translate: bool,
    pub supports_language_pin: bool,
    pub supports_pnc: bool,
    pub supports_itn: bool,
    pub supports_transcript_style: bool,
    pub language_choices: &'static [(&'static str, &'static str)],
}

const CANARY_LANGS: &[(&str, &str)] = &[
    ("auto", "Auto-detect"),
    ("en", "English"),
    ("de", "German"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("it", "Italian (1B v2)"),
    ("pt", "Portuguese (1B v2)"),
    ("nl", "Dutch (1B v2)"),
    ("pl", "Polish (1B v2)"),
    ("ru", "Russian (1B v2)"),
    ("uk", "Ukrainian (1B v2)"),
];

const COHERE_LANGS: &[(&str, &str)] = &[
    ("auto", "Auto-detect (TinyLID)"),
    ("en", "English"),
    ("ar", "Arabic"),
    ("fr", "French"),
    ("de", "German"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("el", "Greek"),
    ("ja", "Japanese"),
    ("zh", "Chinese"),
    ("ko", "Korean"),
    ("vi", "Vietnamese"),
];

// Whisper language tokens. Cantonese requires the v3 tokenizer.
pub const WHISPER_LANGS: &[(&str, &str)] = &[
    ("auto", "Auto-detect"),
    ("af", "Afrikaans"),
    ("sq", "Albanian"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("hy", "Armenian"),
    ("as", "Assamese"),
    ("az", "Azerbaijani"),
    ("ba", "Bashkir"),
    ("eu", "Basque"),
    ("be", "Belarusian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("br", "Breton"),
    ("bg", "Bulgarian"),
    ("my", "Burmese"),
    ("yue", "Cantonese"),
    ("ca", "Catalan"),
    ("zh", "Chinese"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("et", "Estonian"),
    ("fo", "Faroese"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("gl", "Galician"),
    ("ka", "Georgian"),
    ("de", "German"),
    ("el", "Greek"),
    ("gu", "Gujarati"),
    ("ht", "Haitian Creole"),
    ("ha", "Hausa"),
    ("haw", "Hawaiian"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("is", "Icelandic"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("jw", "Javanese"),
    ("kn", "Kannada"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("ko", "Korean"),
    ("lo", "Lao"),
    ("la", "Latin"),
    ("lv", "Latvian"),
    ("ln", "Lingala"),
    ("lt", "Lithuanian"),
    ("lb", "Luxembourgish"),
    ("mk", "Macedonian"),
    ("mg", "Malagasy"),
    ("ms", "Malay"),
    ("ml", "Malayalam"),
    ("mt", "Maltese"),
    ("mi", "Maori"),
    ("mr", "Marathi"),
    ("mn", "Mongolian"),
    ("ne", "Nepali"),
    ("no", "Norwegian"),
    ("nn", "Norwegian Nynorsk"),
    ("oc", "Occitan"),
    ("ps", "Pashto"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pa", "Punjabi"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sa", "Sanskrit"),
    ("sr", "Serbian"),
    ("sn", "Shona"),
    ("sd", "Sindhi"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("so", "Somali"),
    ("es", "Spanish"),
    ("su", "Sundanese"),
    ("sw", "Swahili"),
    ("sv", "Swedish"),
    ("tl", "Tagalog"),
    ("tg", "Tajik"),
    ("ta", "Tamil"),
    ("tt", "Tatar"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("bo", "Tibetan"),
    ("tr", "Turkish"),
    ("tk", "Turkmen"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("uz", "Uzbek"),
    ("vi", "Vietnamese"),
    ("cy", "Welsh"),
    ("yi", "Yiddish"),
    ("yo", "Yoruba"),
];

// The multilingual Nemotron decoder expects a locale, including the region.
pub fn nemotron_locale(code: &str) -> Option<&'static str> {
    match code {
        "ar" => Some("ar-AR"),
        "bg" => Some("bg-BG"),
        "cs" => Some("cs-CZ"),
        "da" => Some("da-DK"),
        "de" => Some("de-DE"),
        "en" => Some("en-US"),
        "es" => Some("es-US"),
        "et" => Some("et-EE"),
        "fi" => Some("fi-FI"),
        "fr" => Some("fr-FR"),
        "hi" => Some("hi-IN"),
        "hr" => Some("hr-HR"),
        "hu" => Some("hu-HU"),
        "it" => Some("it-IT"),
        "ja" => Some("ja-JP"),
        "ko" => Some("ko-KR"),
        "nl" => Some("nl-NL"),
        "no" => Some("nb-NO"),
        "pl" => Some("pl-PL"),
        "pt" => Some("pt-BR"),
        "ro" => Some("ro-RO"),
        "ru" => Some("ru-RU"),
        "sk" => Some("sk-SK"),
        "sv" => Some("sv-SE"),
        "tr" => Some("tr-TR"),
        "uk" => Some("uk-UA"),
        "vi" => Some("vi-VN"),
        "zh" => Some("zh-CN"),
        _ => None,
    }
}

/// True when `model` can transcribe the given ISO language `code`.
pub fn supports_language(model: &ModelSpec, code: &str) -> bool {
    if model.family == ModelFamily::Whisper {
        return code != "auto"
            && WHISPER_LANGS.iter().any(|&(c, _)| c == code)
            && (code != "yue" || model.id.starts_with("whisper-large-v3"));
    }
    if model.id.starts_with("nemotron-3.5-") {
        return nemotron_locale(code).is_some();
    }
    model.lang_codes.contains(&code)
}

/// Language codes the model itself can transcribe when given a TinyLID hint.
pub fn supported_languages(model: &ModelSpec) -> Vec<&'static str> {
    if matches!(model.family, ModelFamily::Whisper) || model.id.starts_with("nemotron-3.5-") {
        return WHISPER_LANGS[1..]
            .iter()
            .map(|&(code, _)| code)
            .filter(|&code| supports_language(model, code))
            .collect();
    }
    model.lang_codes.to_vec()
}

/// Every language reachable through the installed TinyASR packs, without duplicates.
pub fn tinyasr_language_codes() -> Vec<&'static str> {
    let mut codes = Vec::new();
    for pack in TINYASR_PACKS {
        for &code in pack.lang_codes {
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
    }
    codes
}

/// Number of languages advertised for the model family, including languages the
/// quantized runtime detects or selects internally.
pub fn language_count(model: &ModelSpec) -> usize {
    match model.family {
        ModelFamily::TinyAsr => tinyasr_language_codes().len(),
        ModelFamily::Whisper => supported_languages(model).len(),
        _ if model.id.starts_with("nemotron-3.5-") => 32,
        _ if model.id.starts_with("parakeet-tdt-0.6b-v3")
            || model.id.starts_with("canary-1b-v2") =>
        {
            25
        }
        _ => supported_languages(model).len(),
    }
}

/// Short badge shown beside a model in the guide.
pub fn language_coverage(model: &ModelSpec) -> String {
    if model.family == ModelFamily::TinyAsr {
        return "Multilingual · add packs".into();
    }
    let count = language_count(model);
    if count > 1 {
        return format!("Multilingual · {count} languages");
    }
    let code = model
        .lang_codes
        .first()
        .copied()
        .unwrap_or(model.default_lang);
    let name = WHISPER_LANGS
        .iter()
        .find(|&&(c, _)| c == code)
        .map(|&(_, name)| name)
        .unwrap_or("One language");
    if name == "English" {
        "English only".into()
    } else {
        format!("{name} only")
    }
}

pub fn family_meta(family: ModelFamily) -> &'static FamilyMeta {
    match family {
        ModelFamily::TinyAsr => &FamilyMeta {
            family: ModelFamily::TinyAsr,
            name: "TinyASR",
            tagline: "Live streaming  ·  Per-language packs (~31 MB each)  ·  Hotwords",
            description: "Modular streaming engine. Each ~31 MB pack adds offline recognition for its listed languages (no languages are bundled until you download a pack). Install 2+ packs to switch languages automatically.",
            size_range: "30–37 MB / pack",
            variant_noun: "Language Pack",
            supports_translate: false,
            supports_language_pin: false,
            supports_pnc: false,
            supports_itn: false,
            supports_transcript_style: false,
            language_choices: &[],
        },
        ModelFamily::Parakeet => &FamilyMeta {
            family: ModelFamily::Parakeet,
            name: "NVIDIA Parakeet",
            tagline: "English or 25 European languages  ·  Live streaming (Unified)",
            description: "Built-in languages depend on variant: 110M & Unified 0.6B support English natively; TDT v3 includes 25 European languages in one download (no separate language packs needed).",
            size_range: "86–705 MB",
            variant_noun: "Model Variant",
            supports_translate: false,
            supports_language_pin: false,
            supports_pnc: true,
            supports_itn: true,
            supports_transcript_style: false,
            language_choices: &[],
        },
        ModelFamily::Cohere => &FamilyMeta {
            family: ModelFamily::Cohere,
            name: "Cohere Transcribe",
            tagline: "14 languages built in (EN, AR, EU, CJK)  ·  Verbatim / Clean style",
            description: "Built-in support for 14 languages (English, Arabic, French, German, Spanish, Italian, Portuguese, Dutch, Polish, Greek, Japanese, Chinese, Korean, Vietnamese) in one download, plus an Arabic-focused variant.",
            size_range: "319 MB–1.49 GB",
            variant_noun: "Model Variant",
            supports_translate: false,
            supports_language_pin: true,
            supports_pnc: true,
            supports_itn: false,
            supports_transcript_style: true,
            language_choices: COHERE_LANGS,
        },
        ModelFamily::Canary => &FamilyMeta {
            family: ModelFamily::Canary,
            name: "NVIDIA Canary",
            tagline: "4–25 European languages built in  ·  Translate to English",
            description: "Built-in support for 4 languages (180M: EN, DE, ES, FR) or 25 European languages (1B v2) in one file, with optional speech-to-English translation.",
            size_range: "133 MB–1.09 GB",
            variant_noun: "Model Variant",
            supports_translate: true,
            supports_language_pin: true,
            supports_pnc: true,
            supports_itn: true,
            supports_transcript_style: false,
            language_choices: CANARY_LANGS,
        },
        ModelFamily::Nemotron => &FamilyMeta {
            family: ModelFamily::Nemotron,
            name: "NVIDIA Nemotron",
            tagline: "English or 32 languages built in  ·  Live streaming",
            description: "Real-time streaming models with either English-only or 32 built-in languages and automatic language detection in a single file (no extra language packs needed).",
            size_range: "453–716 MB",
            variant_noun: "Model Variant",
            supports_translate: false,
            supports_language_pin: false,
            supports_pnc: true,
            supports_itn: true,
            supports_transcript_style: false,
            language_choices: &[],
        },
        ModelFamily::Moonshine => &FamilyMeta {
            family: ModelFamily::Moonshine,
            name: "Moonshine Streaming",
            tagline: "English built in  ·  Compact live streaming",
            description: "Lightweight English-only streaming models in Tiny (48 MB), Small (189 MB), and Medium (282 MB) sizes.",
            size_range: "48–282 MB",
            variant_noun: "Model Variant",
            supports_translate: false,
            supports_language_pin: false,
            supports_pnc: false,
            supports_itn: false,
            supports_transcript_style: false,
            language_choices: &[],
        },
        ModelFamily::Whisper => &FamilyMeta {
            family: ModelFamily::Whisper,
            name: "OpenAI Whisper",
            tagline: "99 languages built in  ·  Translate to English",
            description: "Single-file multilingual models with 99 built-in languages and speech-to-English translation (no separate language packs needed), from 42 MB Tiny up to Large v3 Turbo.",
            size_range: "42–845 MB",
            variant_noun: "Model Variant",
            supports_translate: true,
            supports_language_pin: true,
            supports_pnc: false,
            supports_itn: false,
            supports_transcript_style: false,
            language_choices: WHISPER_LANGS,
        },
    }
}

#[derive(Clone, Debug)]
pub struct ModelSpec {
    pub id: &'static str,
    pub family: ModelFamily,
    pub name: &'static str,
    /// Concise label rendered on installed chips & compact History badges.
    pub short_chip: &'static str,
    pub subtitle: &'static str,
    pub engine: EngineKind,
    pub filename: &'static str,
    pub download_url: &'static str,
    pub download_bytes: u64,
    pub is_gzip: bool,
    pub sha256: Option<&'static str>,
    pub size_badge: &'static str,
    #[allow(dead_code)]
    pub accuracy_badge: &'static str,
    #[allow(dead_code)]
    pub speed_badge: &'static str,
    pub streaming: bool,
    #[allow(dead_code)]
    pub native_hotwords: bool,
    #[allow(dead_code)]
    pub languages_summary: &'static str,
    /// ISO language codes supported by this model/pack (used by generic TinyLID routing!).
    pub lang_codes: &'static [&'static str],
    pub default_lang: &'static str,
    /// True if the model handles multi-language auto-ID internally or via lang hints.
    pub multilingual_hintable: bool,
}

/// Companion assets shared by TinyASR language packs and generic `TinyLID` auto-detection.
#[derive(Clone, Copy, Debug)]
pub struct CompanionAsset {
    pub filename: &'static str,
    pub url: &'static str,
    pub download_bytes: u64,
}

pub const TINYASR_VAD: CompanionAsset = CompanionAsset {
    filename: "silero_vad.onnx",
    url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/silero_vad.onnx.gz",
    download_bytes: 1_936_861,
};

pub const TINYASR_LID: CompanionAsset = CompanionAsset {
    filename: "tinylid.bin",
    url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/tinylid.bin.gz",
    download_bytes: 3_877_996,
};

pub const TINYASR_PAR: CompanionAsset = CompanionAsset {
    filename: "tinypar.tpar",
    url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/tinypar.tpar.gz",
    download_bytes: 714_826,
};

pub const TINYASR_COMPANIONS: &[CompanionAsset] = &[TINYASR_VAD, TINYASR_LID, TINYASR_PAR];

/// Synthetic download id for installing TinyLID and its shared companion files directly.
pub const COMPANIONS_ID: &str = "companions";

/// Official modular TinyASR language packs (~30–37 MB each) hosted by `TelegramMessenger/TinyASR`.
/// Backwards-compatible IDs (`tinyasr-en`, `tinyasr-ar`) map seamlessly to existing local files!
pub const TINYASR_PACKS: &[ModelSpec] = &[
    ModelSpec {
        id: "tinyasr-en",
        family: ModelFamily::TinyAsr,
        name: "English / Spanish / Italian / Portuguese",
        short_chip: "EN · ES · IT · PT",
        subtitle: "EN, ES, IT, PT · 7.8% EN WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-en-es-it-pt.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/en-es-it-pt.tzf.gz",
        download_bytes: 32_201_841,
        is_gzip: true,
        sha256: None,
        size_badge: "31 MB",
        accuracy_badge: "7.8% EN",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "EN, ES, IT, PT",
        lang_codes: &["en", "es", "it", "pt"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-ar",
        family: ModelFamily::TinyAsr,
        name: "Arabic (MSA & Dialects)",
        short_chip: "AR",
        subtitle: "AR · 5.0% FLEURS WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-ar.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/ar.tzf.gz",
        download_bytes: 31_288_180,
        is_gzip: true,
        sha256: None,
        size_badge: "30 MB",
        accuracy_badge: "5.0% AR",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "AR",
        lang_codes: &["ar"],
        default_lang: "ar",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-fr-de",
        family: ModelFamily::TinyAsr,
        name: "French / German",
        short_chip: "FR · DE",
        subtitle: "FR, DE · 7.7% DE / 8.8% FR",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-fr-de.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/fr-de.tzf.gz",
        download_bytes: 32_274_593,
        is_gzip: true,
        sha256: None,
        size_badge: "31 MB",
        accuracy_badge: "7.7% DE",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "FR, DE",
        lang_codes: &["fr", "de"],
        default_lang: "fr",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-en-ru-uk",
        family: ModelFamily::TinyAsr,
        name: "English / Russian / Ukrainian",
        short_chip: "EN · RU · UK",
        subtitle: "EN, RU, UK · 5.1% RU / 6.5% UK",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-en-ru-uk.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/en-ru-uk.tzf.gz",
        download_bytes: 33_400_935,
        is_gzip: true,
        sha256: None,
        size_badge: "32 MB",
        accuracy_badge: "5.1% RU",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "EN, RU, UK",
        lang_codes: &["en", "ru", "uk"],
        default_lang: "ru",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-zh",
        family: ModelFamily::TinyAsr,
        name: "Chinese (Mandarin)",
        short_chip: "ZH",
        subtitle: "ZH · Simplified & Traditional",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-zh.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/zh.tzf.gz",
        download_bytes: 37_248_428,
        is_gzip: true,
        sha256: None,
        size_badge: "36 MB",
        accuracy_badge: "9.0% CER",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "ZH",
        lang_codes: &["zh"],
        default_lang: "zh",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-ja",
        family: ModelFamily::TinyAsr,
        name: "Japanese",
        short_chip: "JA",
        subtitle: "JA · Kanji + Kana",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-ja.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/ja.tzf.gz",
        download_bytes: 38_764_152,
        is_gzip: true,
        sha256: None,
        size_badge: "37 MB",
        accuracy_badge: "7.7% CER",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "JA",
        lang_codes: &["ja"],
        default_lang: "ja",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-ko",
        family: ModelFamily::TinyAsr,
        name: "Korean",
        short_chip: "KO",
        subtitle: "KO · 5.5% FLEURS CER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-ko.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/ko.tzf.gz",
        download_bytes: 37_771_646,
        is_gzip: true,
        sha256: None,
        size_badge: "36 MB",
        accuracy_badge: "5.5% CER",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "KO",
        lang_codes: &["ko"],
        default_lang: "ko",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-hi-mr-ur",
        family: ModelFamily::TinyAsr,
        name: "Hindi / Urdu / Marathi",
        short_chip: "HI · UR · MR",
        subtitle: "HI, UR, MR · 10.4% HI WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-hi-mr-ur.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/hi-mr-ur.tzf.gz",
        download_bytes: 31_845_582,
        is_gzip: true,
        sha256: None,
        size_badge: "30 MB",
        accuracy_badge: "10.4% HI",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "HI, UR, MR",
        lang_codes: &["hi", "ur", "mr"],
        default_lang: "hi",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-tr-az",
        family: ModelFamily::TinyAsr,
        name: "Turkish / Azerbaijani",
        short_chip: "TR · AZ",
        subtitle: "TR, AZ · 7.5% TR WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-tr-az.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/tr-az.tzf.gz",
        download_bytes: 31_313_496,
        is_gzip: true,
        sha256: None,
        size_badge: "30 MB",
        accuracy_badge: "7.5% TR",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "TR, AZ",
        lang_codes: &["tr", "az"],
        default_lang: "tr",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-nl-nordic",
        family: ModelFamily::TinyAsr,
        name: "Dutch / Swedish / Norwegian / Danish",
        short_chip: "NL · Nordic",
        subtitle: "NL, SV, NO, DA, IS, AF",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-nl-sv-no-da-is-af.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/nl-sv-no-da-is-af.tzf.gz",
        download_bytes: 38_278_216,
        is_gzip: true,
        sha256: None,
        size_badge: "37 MB",
        accuracy_badge: "9.5% NO",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "NL, SV, NO, DA, IS, AF",
        lang_codes: &["nl", "sv", "no", "da", "is", "af"],
        default_lang: "nl",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-pl-cs-sk",
        family: ModelFamily::TinyAsr,
        name: "Polish / Czech / Slovak",
        short_chip: "PL · CS · SK",
        subtitle: "PL, CS, SK · 5.6% SK / 7.0% PL",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-pl-cs-sk.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/pl-cs-sk.tzf.gz",
        download_bytes: 31_813_763,
        is_gzip: true,
        sha256: None,
        size_badge: "30 MB",
        accuracy_badge: "7.0% PL",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "PL, CS, SK",
        lang_codes: &["pl", "cs", "sk"],
        default_lang: "pl",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-id-ms",
        family: ModelFamily::TinyAsr,
        name: "Indonesian / Malay",
        short_chip: "ID · MS",
        subtitle: "ID, MS · 5.9% ID WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-id-ms.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/id-ms.tzf.gz",
        download_bytes: 31_307_736,
        is_gzip: true,
        sha256: None,
        size_badge: "30 MB",
        accuracy_badge: "5.9% ID",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "ID, MS",
        lang_codes: &["id", "ms"],
        default_lang: "id",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-fa",
        family: ModelFamily::TinyAsr,
        name: "Persian (Farsi)",
        short_chip: "FA",
        subtitle: "FA · 5.5% FLEURS WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-fa.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/fa.tzf.gz",
        download_bytes: 35_815_690,
        is_gzip: true,
        sha256: None,
        size_badge: "34 MB",
        accuracy_badge: "5.5% FA",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "FA",
        lang_codes: &["fa"],
        default_lang: "fa",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-vi",
        family: ModelFamily::TinyAsr,
        name: "Vietnamese",
        short_chip: "VI",
        subtitle: "VI · 6.8% FLEURS WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-vi.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/vi.tzf.gz",
        download_bytes: 36_794_068,
        is_gzip: true,
        sha256: None,
        size_badge: "35 MB",
        accuracy_badge: "6.8% VI",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "VI",
        lang_codes: &["vi"],
        default_lang: "vi",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-th-lo",
        family: ModelFamily::TinyAsr,
        name: "Thai / Lao",
        short_chip: "TH · LO",
        subtitle: "TH, LO · 8.7% TH CER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-th-lo.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/th-lo.tzf.gz",
        download_bytes: 36_804_870,
        is_gzip: true,
        sha256: None,
        size_badge: "35 MB",
        accuracy_badge: "8.7% TH",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "TH, LO",
        lang_codes: &["th", "lo"],
        default_lang: "th",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "tinyasr-he",
        family: ModelFamily::TinyAsr,
        name: "Hebrew",
        short_chip: "HE",
        subtitle: "HE · Compact Streaming",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-he.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/he.tzf.gz",
        download_bytes: 37_799_563,
        is_gzip: true,
        sha256: None,
        size_badge: "36 MB",
        accuracy_badge: "16.9% CV",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "HE",
        lang_codes: &["he"],
        default_lang: "he",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-el",
        family: ModelFamily::TinyAsr,
        name: "Greek",
        short_chip: "EL",
        subtitle: "EL · 9.2% CommonVoice",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-el.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/el.tzf.gz",
        download_bytes: 35_845_004,
        is_gzip: true,
        sha256: None,
        size_badge: "34 MB",
        accuracy_badge: "9.2% EL",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "EL",
        lang_codes: &["el"],
        default_lang: "el",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "tinyasr-hu-fi-et",
        family: ModelFamily::TinyAsr,
        name: "Hungarian / Finnish / Estonian",
        short_chip: "HU · FI · ET",
        subtitle: "HU, FI, ET · 9.1% FI WER",
        engine: EngineKind::TinyAsr,
        filename: "tinyasr-hu-fi-et.tzf",
        download_url: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/hu-fi-et.tzf.gz",
        download_bytes: 37_774_766,
        is_gzip: true,
        sha256: None,
        size_badge: "36 MB",
        accuracy_badge: "9.1% FI",
        speed_badge: "~50× RT",
        streaming: true,
        native_hotwords: true,
        languages_summary: "HU, FI, ET",
        lang_codes: &["hu", "fi", "et"],
        default_lang: "fi",
        multilingual_hintable: true,
    },
];

/// Verified official `handy-computer/*` GGUF model variants across all 6 GGUF families.
pub const GGUF_MODELS: &[ModelSpec] = &[
    // --- NVIDIA Parakeet ---
    ModelSpec {
        id: "parakeet-tdt-ctc-110m-q4",
        family: ModelFamily::Parakeet,
        name: "Parakeet TDT-CTC 110M · Q4_K_M",
        short_chip: "110M EN · Q4",
        subtitle: "Compact English · fast on CPU",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-tdt_ctc-110m-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-tdt_ctc-110m-gguf/resolve/main/parakeet-tdt_ctc-110m-Q4_K_M.gguf",
        download_bytes: 89_989_600,
        is_gzip: false,
        sha256: Some("486414fd90185a8c8a4ced7c123cfb133ff4f7958426c6b8bd9049946b56b448"),
        size_badge: "86 MB",
        accuracy_badge: "Fast EN",
        speed_badge: "35× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "parakeet-unified-en-0.6b",
        family: ModelFamily::Parakeet,
        name: "Parakeet Unified EN 0.6B · Q4_K_M",
        short_chip: "Unified EN · Q4",
        subtitle: "3.99% EN · Native Live Streaming",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-unified-en-0.6b-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/parakeet-unified-en-0.6b-Q4_K_M.gguf",
        download_bytes: 477_274_496,
        is_gzip: false,
        sha256: Some("a8bf3de2b393bd14ead5a858c3748d5e3b07a20fdeabdd3b498fba4f463fa929"),
        size_badge: "455 MB",
        accuracy_badge: "3.99% EN",
        speed_badge: "14.0× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "parakeet-unified-en-0.6b-q8",
        family: ModelFamily::Parakeet,
        name: "Parakeet Unified EN 0.6B · Q8_0",
        short_chip: "Unified EN · Q8",
        subtitle: "Higher Precision · Native Live Streaming",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-unified-en-0.6b-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/parakeet-unified-en-0.6b-Q8_0.gguf",
        download_bytes: 731_357_568,
        is_gzip: false,
        sha256: Some("4b50b6dd862bf6e346929aaf4f5eaacec003bfa3f56462d6c874b41ef2f38795"),
        size_badge: "698 MB",
        accuracy_badge: "Max EN",
        speed_badge: "11× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "parakeet-tdt-0.6b-v3-q4",
        family: ModelFamily::Parakeet,
        name: "Parakeet TDT 0.6B v3 (25 EU Langs) · Q4_K_M",
        short_chip: "TDT v3 25-EU · Q4",
        subtitle: "25 European languages · automatic language ID",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-tdt-0.6b-v3-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/main/parakeet-tdt-0.6b-v3-Q4_K_M.gguf",
        download_bytes: 485_425_504,
        is_gzip: false,
        sha256: Some("b68557be1e3c40207fd7c4bd9d63f1d3316b963f15325bfb0cc16a8bb0ffd181"),
        size_badge: "463 MB",
        accuracy_badge: "25 EU",
        speed_badge: "14× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "25 European languages",
        lang_codes: &["en", "de", "es", "fr", "it", "pt", "nl", "pl", "ru", "uk"],
        default_lang: "auto",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "parakeet-tdt-0.6b-v3-q8",
        family: ModelFamily::Parakeet,
        name: "Parakeet TDT 0.6B v3 (25 EU Langs) · Q8_0",
        short_chip: "TDT v3 25-EU · Q8",
        subtitle: "25 European languages · higher precision",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-tdt-0.6b-v3-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/main/parakeet-tdt-0.6b-v3-Q8_0.gguf",
        download_bytes: 739_508_576,
        is_gzip: false,
        sha256: Some("5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7"),
        size_badge: "705 MB",
        accuracy_badge: "25 EU Q8",
        speed_badge: "11× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "25 European languages",
        lang_codes: &["en", "de", "es", "fr", "it", "pt", "nl", "pl", "ru", "uk"],
        default_lang: "auto",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "parakeet-tdt-0.6b-v2-q4",
        family: ModelFamily::Parakeet,
        name: "Parakeet TDT 0.6B v2 (EN) · Q4_K_M",
        short_chip: "TDT v2 EN · Q4",
        subtitle: "High-accuracy English offline TDT",
        engine: EngineKind::TranscribeCpp,
        filename: "parakeet-tdt-0.6b-v2-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/resolve/main/parakeet-tdt-0.6b-v2-Q4_K_M.gguf",
        download_bytes: 475_491_840,
        is_gzip: false,
        sha256: Some("4853f9653f641d376e6f7de65d73c7a34a73677704a606727bf51acc83f999f3"),
        size_badge: "454 MB",
        accuracy_badge: "EN TDT",
        speed_badge: "15× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    // --- Cohere Transcribe ---
    ModelSpec {
        id: "cohere-transcribe-2.0-nano",
        family: ModelFamily::Cohere,
        name: "Cohere Transcribe 2 Nano (14 Langs) · Q4_K_M",
        short_chip: "2 Nano · Q4",
        subtitle: "Compact 14-language transcription",
        engine: EngineKind::TranscribeCpp,
        filename: "cohere-transcribe-2.0-nano-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main/cohere-transcribe-2.0-nano-Q4_K_M.gguf",
        download_bytes: 334_728_224,
        is_gzip: false,
        sha256: Some("96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81"),
        size_badge: "319 MB",
        accuracy_badge: "14-Lang Q4",
        speed_badge: "18.9× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "14 languages (EN, AR, EU, CJK)",
        lang_codes: &[
            "en", "ar", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ja", "zh", "ko", "vi",
        ],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "cohere-transcribe-2.0-nano-q5",
        family: ModelFamily::Cohere,
        name: "Cohere Transcribe 2 Nano (14 Langs) · Q5_K_M",
        short_chip: "2 Nano · Q5",
        subtitle: "Balanced precision · 14 languages",
        engine: EngineKind::TranscribeCpp,
        filename: "cohere-transcribe-2.0-nano-Q5_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main/cohere-transcribe-2.0-nano-Q5_K_M.gguf",
        download_bytes: 385_788_960,
        is_gzip: false,
        sha256: Some("b4777c482d026ef4f9b9df26692e41abf0a214cf4324ebbee86756e97c16286f"),
        size_badge: "368 MB",
        accuracy_badge: "14-Lang Q5",
        speed_badge: "17× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "14 languages (EN, AR, EU, CJK)",
        lang_codes: &[
            "en", "ar", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ja", "zh", "ko", "vi",
        ],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "cohere-transcribe-2.0-nano-q8",
        family: ModelFamily::Cohere,
        name: "Cohere Transcribe 2 Nano (14 Langs) · Q8_0",
        short_chip: "2 Nano · Q8",
        subtitle: "High precision · 14 languages",
        engine: EngineKind::TranscribeCpp,
        filename: "cohere-transcribe-2.0-nano-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main/cohere-transcribe-2.0-nano-Q8_0.gguf",
        download_bytes: 527_797_280,
        is_gzip: false,
        sha256: Some("2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89"),
        size_badge: "503 MB",
        accuracy_badge: "14-Lang Q8",
        speed_badge: "14× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "14 languages (EN, AR, EU, CJK)",
        lang_codes: &[
            "en", "ar", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ja", "zh", "ko", "vi",
        ],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "cohere-transcribe-2.0-q4",
        family: ModelFamily::Cohere,
        name: "Cohere Transcribe 2.0 (2B) · Q4_K_M",
        short_chip: "2.0 2B · Q4",
        subtitle: "2B multilingual accuracy · 14 languages",
        engine: EngineKind::TranscribeCpp,
        filename: "cohere-transcribe-2.0-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/main/cohere-transcribe-2.0-Q4_K_M.gguf",
        download_bytes: 1_404_711_296,
        is_gzip: false,
        sha256: Some("27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890"),
        size_badge: "1.34 GB",
        accuracy_badge: "Flagship",
        speed_badge: "8× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "14 languages (EN, AR, EU, CJK)",
        lang_codes: &[
            "en", "ar", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ja", "zh", "ko", "vi",
        ],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "cohere-transcribe-arabic-q4",
        family: ModelFamily::Cohere,
        name: "Cohere Transcribe Arabic Specialist · Q4_K_M",
        short_chip: "Arabic 2B · Q4",
        subtitle: "Dedicated 2B Arabic & dialects",
        engine: EngineKind::TranscribeCpp,
        filename: "cohere-transcribe-arabic-07-2026-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/cohere-transcribe-arabic-07-2026-gguf/resolve/main/cohere-transcribe-arabic-07-2026-Q4_K_M.gguf",
        download_bytes: 1_558_162_848,
        is_gzip: false,
        sha256: Some("4671080cd10ffc6166e1e1b36216f9b51e1455f170d55c59cff7b81332ad4621"),
        size_badge: "1.49 GB",
        accuracy_badge: "AR Flagship",
        speed_badge: "8× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "Arabic (MSA & Dialects)",
        lang_codes: &["ar"],
        default_lang: "ar",
        multilingual_hintable: false,
    },
    // --- NVIDIA Canary ---
    ModelSpec {
        id: "canary-180m-flash",
        family: ModelFamily::Canary,
        name: "Canary 180M Flash (4 EU Langs) · Q4_K_M",
        short_chip: "180M Flash · Q4",
        subtitle: "EN, DE, ES, FR · 5.98% EN + Translate → EN",
        engine: EngineKind::TranscribeCpp,
        filename: "canary-180m-flash-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/canary-180m-flash-gguf/resolve/main/canary-180m-flash-Q4_K_M.gguf",
        download_bytes: 139_223_840,
        is_gzip: false,
        sha256: Some("0bcbac1d05674625393ac6be663a04d34341e39ea14cd172d4cd35d958343da8"),
        size_badge: "133 MB",
        accuracy_badge: "5.98% EN",
        speed_badge: "21.7× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "EN, DE, ES, FR",
        lang_codes: &["en", "de", "es", "fr"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "canary-180m-flash-q8",
        family: ModelFamily::Canary,
        name: "Canary 180M Flash (4 EU Langs) · Q8_0",
        short_chip: "180M Flash · Q8",
        subtitle: "EN, DE, ES, FR · Higher Precision",
        engine: EngineKind::TranscribeCpp,
        filename: "canary-180m-flash-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/canary-180m-flash-gguf/resolve/main/canary-180m-flash-Q8_0.gguf",
        download_bytes: 218_447_648,
        is_gzip: false,
        sha256: Some("f942ab746040b531a29ab78ca3afc8dc9564efd8e4c942b5541e53644be9c408"),
        size_badge: "208 MB",
        accuracy_badge: "4-EU Q8",
        speed_badge: "17× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "EN, DE, ES, FR",
        lang_codes: &["en", "de", "es", "fr"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "canary-1b-flash-q4",
        family: ModelFamily::Canary,
        name: "Canary 1B Flash (4 EU Langs) · Q4_K_M",
        short_chip: "1B Flash · Q4",
        subtitle: "EN, DE, ES, FR · High Accuracy + Translate → EN",
        engine: EngineKind::TranscribeCpp,
        filename: "canary-1b-flash-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/canary-1b-flash-gguf/resolve/main/canary-1b-flash-Q4_K_M.gguf",
        download_bytes: 677_141_344,
        is_gzip: false,
        sha256: Some("ba671f83391f22e81bb62b5d3a941d38afef7c14e56cbf24fbb455ca7de81f7a"),
        size_badge: "646 MB",
        accuracy_badge: "1B 4-EU",
        speed_badge: "11× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "EN, DE, ES, FR",
        lang_codes: &["en", "de", "es", "fr"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "canary-1b-v2-q4",
        family: ModelFamily::Canary,
        name: "Canary 1B v2 (25 EU Langs) · Q4_K_M",
        short_chip: "1B v2 25-EU · Q4",
        subtitle: "25 European languages + Translate → EN",
        engine: EngineKind::TranscribeCpp,
        filename: "canary-1b-v2-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/canary-1b-v2-gguf/resolve/main/canary-1b-v2-Q4_K_M.gguf",
        download_bytes: 735_476_448,
        is_gzip: false,
        sha256: Some("49e0a67e219bec95a254c2348460b6350e75a7ac6f93a131e48244b4c7cb53b9"),
        size_badge: "701 MB",
        accuracy_badge: "25 EU",
        speed_badge: "10× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "25 European languages",
        lang_codes: &["en", "de", "es", "fr", "it", "pt", "nl", "pl", "ru", "uk"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "canary-1b-v2-q8",
        family: ModelFamily::Canary,
        name: "Canary 1B v2 (25 EU Langs) · Q8_0",
        short_chip: "1B v2 25-EU · Q8",
        subtitle: "25 European languages · High Precision",
        engine: EngineKind::TranscribeCpp,
        filename: "canary-1b-v2-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/canary-1b-v2-gguf/resolve/main/canary-1b-v2-Q8_0.gguf",
        download_bytes: 1_144_290_016,
        is_gzip: false,
        sha256: Some("224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289"),
        size_badge: "1.09 GB",
        accuracy_badge: "25 EU Q8",
        speed_badge: "8× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "25 European languages",
        lang_codes: &["en", "de", "es", "fr", "it", "pt", "nl", "pl", "ru", "uk"],
        default_lang: "en",
        multilingual_hintable: true,
    },
    // --- NVIDIA Nemotron ---
    ModelSpec {
        id: "nemotron-3.5-asr-streaming-0.6b",
        family: ModelFamily::Nemotron,
        name: "Nemotron 3.5 Streaming 0.6B (32 Langs) · Q4_K_M",
        short_chip: "3.5 32-Lang · Q4",
        subtitle: "32 Languages · Native Live Streaming + Auto LID",
        engine: EngineKind::TranscribeCpp,
        filename: "nemotron-3.5-asr-streaming-0.6b-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/resolve/main/nemotron-3.5-asr-streaming-0.6b-Q4_K_M.gguf",
        download_bytes: 495_831_520,
        is_gzip: false,
        sha256: Some("41c99fa5fb6f3d35f68e79adc3e755eca2232a8d921178bd647b71194792b8fd"),
        size_badge: "473 MB",
        accuracy_badge: "32-Lang Live",
        speed_badge: "10.6× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "32 languages (Auto LID)",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "nemotron-3.5-asr-streaming-0.6b-q8",
        family: ModelFamily::Nemotron,
        name: "Nemotron 3.5 Streaming 0.6B (32 Langs) · Q8_0",
        short_chip: "3.5 32-Lang · Q8",
        subtitle: "32 Languages · Higher Precision · Live",
        engine: EngineKind::TranscribeCpp,
        filename: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/resolve/main/nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
        download_bytes: 751_094_240,
        is_gzip: false,
        sha256: Some("b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c"),
        size_badge: "716 MB",
        accuracy_badge: "32-Lang Q8",
        speed_badge: "8.5× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "32 languages (Auto LID)",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "nemotron-speech-en-0.6b-q4",
        family: ModelFamily::Nemotron,
        name: "Nemotron Speech Streaming EN 0.6B · Q4_K_M",
        short_chip: "Speech EN · Q4",
        subtitle: "Low-latency English Live Streaming",
        engine: EngineKind::TranscribeCpp,
        filename: "nemotron-speech-streaming-en-0.6b-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/nemotron-speech-streaming-en-0.6b-gguf/resolve/main/nemotron-speech-streaming-en-0.6b-Q4_K_M.gguf",
        download_bytes: 475_436_032,
        is_gzip: false,
        sha256: Some("dc959ca31499b114e395c44eb4f0778968f20e5cfb03305a08a39925b2da8e1e"),
        size_badge: "453 MB",
        accuracy_badge: "EN Live",
        speed_badge: "13× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "nemotron-speech-en-0.6b-q8",
        family: ModelFamily::Nemotron,
        name: "Nemotron Speech Streaming EN 0.6B · Q8_0",
        short_chip: "Speech EN · Q8",
        subtitle: "English Live Streaming · Higher Precision",
        engine: EngineKind::TranscribeCpp,
        filename: "nemotron-speech-streaming-en-0.6b-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/nemotron-speech-streaming-en-0.6b-gguf/resolve/main/nemotron-speech-streaming-en-0.6b-Q8_0.gguf",
        download_bytes: 729_650_176,
        is_gzip: false,
        sha256: Some("90d8c89714cd31efc88be62a40c6b2bea57e0cc2063af1ffe2c28f1a228ca110"),
        size_badge: "696 MB",
        accuracy_badge: "EN Live Q8",
        speed_badge: "10× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    // --- Moonshine Streaming ---
    ModelSpec {
        id: "moonshine-streaming-tiny-q8",
        family: ModelFamily::Moonshine,
        name: "Moonshine Streaming Tiny · Q8_0",
        short_chip: "Tiny · Q8",
        subtitle: "48 MB · Fast Live Streaming English",
        engine: EngineKind::TranscribeCpp,
        filename: "moonshine-streaming-tiny-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/moonshine-streaming-tiny-gguf/resolve/main/moonshine-streaming-tiny-Q8_0.gguf",
        download_bytes: 50_462_816,
        is_gzip: false,
        sha256: Some("930e4622ad3a24158b91406c30c977fa6a26b34cb32d6ac3e57cfb23383a869e"),
        size_badge: "48 MB",
        accuracy_badge: "Fast Live",
        speed_badge: "40× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "moonshine-streaming-small-q8",
        family: ModelFamily::Moonshine,
        name: "Moonshine Streaming Small · Q8_0",
        short_chip: "Small · Q8",
        subtitle: "189 MB · Balanced Live Streaming English",
        engine: EngineKind::TranscribeCpp,
        filename: "moonshine-streaming-small-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/moonshine-streaming-small-gguf/resolve/main/moonshine-streaming-small-Q8_0.gguf",
        download_bytes: 198_506_848,
        is_gzip: false,
        sha256: Some("d03670f69629b649085d0f44a63d97668b4119117cc9611a4e4ad94341713dfc"),
        size_badge: "189 MB",
        accuracy_badge: "Balanced Live",
        speed_badge: "22× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    ModelSpec {
        id: "moonshine-streaming-medium-q8",
        family: ModelFamily::Moonshine,
        name: "Moonshine Streaming Medium · Q8_0",
        short_chip: "Medium · Q8",
        subtitle: "282 MB · High-Accuracy Live Streaming English",
        engine: EngineKind::TranscribeCpp,
        filename: "moonshine-streaming-medium-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/moonshine-streaming-medium-gguf/resolve/main/moonshine-streaming-medium-Q8_0.gguf",
        download_bytes: 295_793_568,
        is_gzip: false,
        sha256: Some("f7c9564249b508f6012927ec4f9e536087da53a7047f858ca9975bea5f75299e"),
        size_badge: "282 MB",
        accuracy_badge: "High EN Live",
        speed_badge: "16× RT",
        streaming: true,
        native_hotwords: false,
        languages_summary: "English",
        lang_codes: &["en"],
        default_lang: "en",
        multilingual_hintable: false,
    },
    // --- OpenAI Whisper ---
    ModelSpec {
        id: "whisper-tiny-q4",
        family: ModelFamily::Whisper,
        name: "Whisper Tiny (99 Langs) · Q4_K_M",
        short_chip: "Tiny · Q4",
        subtitle: "42 MB · Fastest universal 99-language fallback",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-tiny-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-tiny-gguf/resolve/main/whisper-tiny-Q4_K_M.gguf",
        download_bytes: 43_621_792,
        is_gzip: false,
        sha256: Some("86e1100470df173fa9079f941e33e4d52d11c03923407dd1ec51fd1937d8e609"),
        size_badge: "42 MB",
        accuracy_badge: "99 Langs",
        speed_badge: "25× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "whisper-base-q4",
        family: ModelFamily::Whisper,
        name: "Whisper Base (99 Langs) · Q4_K_M",
        short_chip: "Base · Q4",
        subtitle: "56 MB · Lightweight 99-language transcription",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-base-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-base-gguf/resolve/main/whisper-base-Q4_K_M.gguf",
        download_bytes: 58_870_848,
        is_gzip: false,
        sha256: Some("78bc9a8cb7e16a3354b262a4c71c0ed4892f6a66b681068f474dfada0729c0ae"),
        size_badge: "56 MB",
        accuracy_badge: "99 Langs",
        speed_badge: "18× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "whisper-small-q4",
        family: ModelFamily::Whisper,
        name: "Whisper Small (99 Langs) · Q4_K_M",
        short_chip: "Small · Q4",
        subtitle: "164 MB · Balanced 99-language accuracy",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-small-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-small-gguf/resolve/main/whisper-small-Q4_K_M.gguf",
        download_bytes: 171_630_656,
        is_gzip: false,
        sha256: Some("b204d2005a3e5d4fe6153bd61e5e8b32e757ff7b017ac8f61c6f051c2f80e939"),
        size_badge: "164 MB",
        accuracy_badge: "99 Langs",
        speed_badge: "11× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "whisper-medium-q4",
        family: ModelFamily::Whisper,
        name: "Whisper Medium (99 Langs) · Q4_K_M",
        short_chip: "Medium · Q4",
        subtitle: "481 MB · Strong 99-language transcription",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-medium-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-medium-gguf/resolve/main/whisper-medium-Q4_K_M.gguf",
        download_bytes: 504_102_848,
        is_gzip: false,
        sha256: Some("6c9cad9c41d1fa0fcc624898f7ee3485b66127627878081a5655c6f6f3ce20ab"),
        size_badge: "481 MB",
        accuracy_badge: "99 Langs",
        speed_badge: "6× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "whisper-large-v3-turbo-q4",
        family: ModelFamily::Whisper,
        name: "Whisper Large v3 Turbo (99 Langs) · Q4_K_M",
        short_chip: "Large v3 Turbo · Q4",
        subtitle: "511 MB · Fast 99-language model + Translate → EN",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-large-v3-turbo-Q4_K_M.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-large-v3-turbo-gguf/resolve/main/whisper-large-v3-turbo-Q4_K_M.gguf",
        download_bytes: 536_069_696,
        is_gzip: false,
        sha256: Some("c6e172d0074f0fa9440b88247854b50643cd4bb58b8515c797bbed16d858c7df"),
        size_badge: "511 MB",
        accuracy_badge: "Flagship",
        speed_badge: "9× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
    ModelSpec {
        id: "whisper-large-v3-turbo-q8",
        family: ModelFamily::Whisper,
        name: "Whisper Large v3 Turbo (99 Langs) · Q8_0",
        short_chip: "Large v3 Turbo · Q8",
        subtitle: "845 MB · Maximum precision 99-language flagship",
        engine: EngineKind::TranscribeCpp,
        filename: "whisper-large-v3-turbo-Q8_0.gguf",
        download_url: "https://huggingface.co/handy-computer/whisper-large-v3-turbo-gguf/resolve/main/whisper-large-v3-turbo-Q8_0.gguf",
        download_bytes: 886_381_728,
        is_gzip: false,
        sha256: Some("257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220"),
        size_badge: "845 MB",
        accuracy_badge: "Max Q8",
        speed_badge: "7× RT",
        streaming: false,
        native_hotwords: false,
        languages_summary: "99 languages + Translate → EN",
        lang_codes: &["en"],
        default_lang: "auto",
        multilingual_hintable: true,
    },
];

pub fn all_models() -> impl Iterator<Item = &'static ModelSpec> {
    TINYASR_PACKS.iter().chain(GGUF_MODELS.iter())
}

pub fn models_in_family(family: ModelFamily) -> Vec<&'static ModelSpec> {
    all_models().filter(|m| m.family == family).collect()
}

pub fn installed_in_family(paths: &PortablePaths, family: ModelFamily) -> Vec<&'static ModelSpec> {
    all_models()
        .filter(|m| m.family == family && is_model_installed(paths, m.id))
        .collect()
}

pub fn find_model(id: &str) -> Option<&'static ModelSpec> {
    all_models().find(|m| m.id == id)
}

pub fn short_model_name(id: &str) -> String {
    if let Some(spec) = find_model(id) {
        let fam = match spec.family {
            ModelFamily::TinyAsr => "TinyASR",
            ModelFamily::Parakeet => "Parakeet",
            ModelFamily::Cohere => "Cohere",
            ModelFamily::Canary => "Canary",
            ModelFamily::Nemotron => "Nemotron",
            ModelFamily::Moonshine => "Moonshine",
            ModelFamily::Whisper => "Whisper",
        };
        format!("{fam} {}", spec.short_chip)
    } else if let Some(rest) = id.strip_prefix("custom:") {
        format!("Custom · {rest}")
    } else {
        id.to_string()
    }
}

/// Resolve a custom model path (absolute paths are used as-is; relative paths resolve
/// inside `Data/models/`).
pub fn resolve_custom_model_path(paths: &PortablePaths, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw.trim());
    if p.is_absolute() {
        p
    } else {
        paths.models_dir.join(p)
    }
}

/// Returns `true` when a user-registered custom `.gguf` or `.tzf` model file is present and ready.
pub fn is_custom_model_installed(
    paths: &PortablePaths,
    entry: &crate::settings::CustomModelEntry,
) -> bool {
    let resolved = resolve_custom_model_path(paths, &entry.path);
    let file_ok = resolved
        .metadata()
        .map(|m| m.is_file() && m.len() > 1024 * 64)
        .unwrap_or(false);
    if !file_ok {
        return false;
    }
    if entry.is_tinyasr() {
        companion_path(paths, TINYASR_VAD)
            .metadata()
            .map(|m| m.len() > 1024 * 16)
            .unwrap_or(false)
    } else {
        entry.is_gguf()
    }
}

/// Murmur-owned copies of imported models. Deleting one removes the file.
pub fn custom_models_dir(paths: &PortablePaths) -> PathBuf {
    paths.models_dir.join("custom")
}

/// Files inside `Data/models/` are saved relative to it, so a portable copy of
/// Murmur keeps its imported models when the folder moves.
pub fn portable_model_path(paths: &PortablePaths, file: &Path) -> String {
    file.strip_prefix(&paths.models_dir)
        .unwrap_or(file)
        .to_string_lossy()
        .into_owned()
}

/// True when the entry points at a copy inside `Data/models/custom/`, rather
/// than a file the user keeps somewhere else.
pub fn is_murmur_copy(paths: &PortablePaths, entry: &crate::settings::CustomModelEntry) -> bool {
    let file = resolve_custom_model_path(paths, &entry.path);
    file.parent() == Some(custom_models_dir(paths).as_path())
        && (entry.is_gguf() || entry.is_tinyasr())
}

pub fn unique_custom_id(existing: &[crate::settings::CustomModelEntry], name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = match slug.trim_matches('-') {
        "" => "local-model",
        s => s,
    };
    let mut id = format!("custom:{slug}");
    let mut suffix = 2usize;
    while existing.iter().any(|m| m.id == id) {
        id = format!("custom:{slug}-{suffix}");
        suffix += 1;
    }
    id
}

/// Progress of copying a picked model into `Data/models/custom/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ModelImport {
    #[default]
    Idle,
    Copying(String),
    Done(PathBuf),
    Failed(String),
}

/// Copy a model into `Data/models/custom/`. A file with the same name and contents
/// is treated as the same import. Copies land under a `.part` name first, so
/// the folder scan never registers a half-written model.
pub fn copy_model_into_custom_dir(paths: &PortablePaths, src: &Path) -> Result<PathBuf> {
    let dir = custom_models_dir(paths);
    if src.starts_with(&dir) {
        return Ok(src.to_path_buf());
    }
    fs::create_dir_all(&dir)?;
    let len = src.metadata().context("model file not found")?.len();
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom-model");
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("gguf");
    let mut dest = dir.join(format!("{stem}.{ext}"));
    let mut suffix = 2usize;
    while let Ok(meta) = dest.metadata() {
        if meta.len() == len && sha256_file(src)? == sha256_file(&dest)? {
            return Ok(dest);
        }
        dest = dir.join(format!("{stem}-{suffix}.{ext}"));
        suffix += 1;
    }
    let part = part_path(&dest);
    if let Err(e) = fs::copy(src, &part).and_then(|_| fs::rename(&part, &dest)) {
        let _ = fs::remove_file(&part);
        return Err(e).context("could not copy the model into Murmur's folder");
    }
    Ok(dest)
}

/// Scan `Data/models/custom/` for any `.gguf` or `.tzf` files dropped directly by the user
/// and return synthetic `CustomModelEntry` candidates for any not yet registered.
pub fn discover_dropped_custom_models(
    paths: &PortablePaths,
    existing: &[crate::settings::CustomModelEntry],
) -> Vec<crate::settings::CustomModelEntry> {
    let custom_dir = custom_models_dir(paths);
    let Ok(rd) = fs::read_dir(&custom_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "gguf" && ext != "tzf" {
            continue;
        }
        let p_str = portable_model_path(paths, &p);
        if existing
            .iter()
            .chain(&found)
            .any(|e| resolve_custom_model_path(paths, &e.path) == p)
        {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom-model")
            .to_string();
        let taken: Vec<_> = existing.iter().chain(&found).cloned().collect();
        found.push(crate::settings::CustomModelEntry {
            id: unique_custom_id(&taken, &stem),
            name: stem,
            path: p_str,
            default_lang: "auto".into(),
        });
    }
    found
}

pub fn installed_tinyasr_packs(paths: &PortablePaths) -> Vec<&'static ModelSpec> {
    installed_in_family(paths, ModelFamily::TinyAsr)
}

/// Every language TinyLID should consider for Auto switching: the preferred
/// language, what the installed primary model can handle, and every installed
/// TinyASR language pack. The preferred language stays first as the fallback.
pub fn auto_route_languages(
    paths: &PortablePaths,
    primary: Option<&ModelSpec>,
    preferred: &'static str,
) -> Vec<&'static str> {
    let mut langs: Vec<&'static str> = Vec::new();
    let mut push = |code: &'static str| {
        if !matches!(code, "" | "auto") && !langs.contains(&code) {
            langs.push(code);
        }
    };
    push(preferred);
    if let Some(spec) = primary {
        if spec.multilingual_hintable {
            for code in supported_languages(spec) {
                push(code);
            }
        } else {
            for &code in spec.lang_codes {
                push(code);
            }
        }
    }
    for pack in installed_tinyasr_packs(paths) {
        for &code in pack.lang_codes {
            push(code);
        }
    }
    langs
}

pub fn model_path(paths: &PortablePaths, spec: &ModelSpec) -> PathBuf {
    paths.models_dir.join(spec.filename)
}

pub fn companion_path(paths: &PortablePaths, asset: CompanionAsset) -> PathBuf {
    paths.models_dir.join(asset.filename)
}

pub fn is_model_installed(paths: &PortablePaths, id: &str) -> bool {
    let Some(spec) = find_model(id) else {
        return false;
    };
    let main_ok = model_path(paths, spec)
        .metadata()
        .map(|m| m.len() > 1024 * 64)
        .unwrap_or(false);
    if !main_ok {
        return false;
    }
    if spec.engine == EngineKind::TinyAsr {
        companion_path(paths, TINYASR_VAD)
            .metadata()
            .map(|m| m.len() > 1024 * 16)
            .unwrap_or(false)
    } else {
        true
    }
}

pub fn is_lid_installed(paths: &PortablePaths) -> bool {
    companion_path(paths, TINYASR_LID)
        .metadata()
        .map(|m| m.len() > 1024 * 64)
        .unwrap_or(false)
        && companion_path(paths, TINYASR_VAD)
            .metadata()
            .map(|m| m.len() > 1024 * 16)
            .unwrap_or(false)
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct DownloadProgress {
    pub model_id: String,
    pub stage: String,
    pub downloaded: u64,
    pub total: u64,
    pub bytes_per_sec: f64,
    pub finished: bool,
    pub error: Option<String>,
}

impl DownloadProgress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.downloaded as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

struct ActiveDownload {
    progress: DownloadProgress,
    cancel: Arc<AtomicBool>,
}

pub struct DownloadManager {
    paths: PortablePaths,
    active: Arc<Mutex<HashMap<String, ActiveDownload>>>,
}

impl DownloadManager {
    pub fn new(paths: PortablePaths) -> Self {
        Self {
            paths,
            active: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn has_active_downloads(&self) -> bool {
        self.active.lock().values().any(|a| !a.progress.finished)
    }

    pub fn progress_snapshot(&self) -> HashMap<String, DownloadProgress> {
        self.active
            .lock()
            .iter()
            .map(|(k, v)| (k.clone(), v.progress.clone()))
            .collect()
    }

    pub fn cancel(&self, model_id: &str) {
        if let Some(a) = self.active.lock().get(model_id) {
            a.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn clear_error(&self, model_id: &str) {
        let mut map = self.active.lock();
        if let Some(a) = map.get(model_id)
            && a.progress.finished
        {
            map.remove(model_id);
        }
    }

    pub fn delete_model(&self, model_id: &str) -> Result<()> {
        self.cancel(model_id);
        let Some(spec) = find_model(model_id) else {
            bail!("unknown model {model_id}");
        };
        let p = model_path(&self.paths, spec);
        if p.exists() {
            fs::remove_file(&p)?;
        }
        let part = part_path(&p);
        if part.exists() {
            let _ = fs::remove_file(&part);
        }
        Ok(())
    }

    /// Download TinyLID and the other shared TinyASR companions without
    /// installing a language pack first. Only missing files are fetched.
    pub fn start_companions(&self, on_update: Arc<dyn Fn(Option<String>) + Send + Sync>) {
        let missing: Vec<CompanionAsset> = TINYASR_COMPANIONS
            .iter()
            .copied()
            .filter(|asset| !companion_installed(&self.paths, *asset))
            .collect();
        let total: u64 = missing.iter().map(|asset| asset.download_bytes).sum();
        {
            let mut map = self.active.lock();
            if let Some(existing) = map.get(COMPANIONS_ID)
                && !existing.progress.finished
            {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            map.insert(
                COMPANIONS_ID.to_string(),
                ActiveDownload {
                    progress: DownloadProgress {
                        model_id: COMPANIONS_ID.to_string(),
                        stage: "Connecting...".into(),
                        downloaded: 0,
                        total,
                        bytes_per_sec: 0.0,
                        finished: false,
                        error: None,
                    },
                    cancel,
                },
            );
        }

        let paths = self.paths.clone();
        let active = Arc::clone(&self.active);
        let id = COMPANIONS_ID.to_string();

        std::thread::Builder::new()
            .name("dl-companions".into())
            .spawn(move || {
                let cancel = active
                    .lock()
                    .get(&id)
                    .map(|a| Arc::clone(&a.cancel))
                    .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));

                let result = (|| -> Result<()> {
                    if missing.is_empty() {
                        return Ok(());
                    }
                    let client = download_client()?;
                    let mut done = 0u64;
                    let _guard = COMPANION_DOWNLOAD.lock();
                    for asset in &missing {
                        if companion_installed(&paths, *asset) {
                            done += asset.download_bytes;
                            continue;
                        }
                        if cancel.load(Ordering::SeqCst) {
                            bail!("cancelled");
                        }
                        let dest = companion_path(&paths, *asset);
                        let stage = format!("Fetching {}...", asset.filename);
                        let base = done;
                        let stage_cb = stage.clone();
                        download_and_finalize(
                            &client,
                            asset.url,
                            &dest,
                            true,
                            None,
                            asset.download_bytes,
                            &cancel,
                            |dl, _tot, bps| {
                                let downloaded = (base + dl.min(asset.download_bytes)).min(total);
                                if let Some(entry) = active.lock().get_mut(&id) {
                                    entry.progress.stage = stage_cb.clone();
                                    entry.progress.downloaded = downloaded;
                                    entry.progress.total = total;
                                    entry.progress.bytes_per_sec = bps;
                                }
                                on_update(None);
                            },
                        )?;
                        done += asset.download_bytes;
                    }
                    Ok(())
                })();

                match result {
                    Ok(()) => {
                        active.lock().remove(&id);
                        on_update(Some("TinyLID ready!".into()));
                    }
                    Err(e) => {
                        let msg = if cancel.load(Ordering::SeqCst) {
                            active.lock().remove(&id);
                            Some("Cancelled TinyLID download".into())
                        } else {
                            if let Some(entry) = active.lock().get_mut(&id) {
                                entry.progress.finished = true;
                                entry.progress.error = Some(e.to_string());
                                entry.progress.stage = "Failed".into();
                            }
                            Some(format!("Download failed for TinyLID: {e}"))
                        };
                        on_update(msg);
                    }
                }
            })
            .ok();
    }

    pub fn start_download(
        &self,
        model_id: &str,
        on_update: Arc<dyn Fn(Option<String>) + Send + Sync>,
    ) {
        let Some(spec) = find_model(model_id) else {
            return;
        };
        {
            let mut map = self.active.lock();
            if let Some(existing) = map.get(model_id)
                && !existing.progress.finished
            {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            map.insert(
                model_id.to_string(),
                ActiveDownload {
                    progress: DownloadProgress {
                        model_id: model_id.to_string(),
                        stage: "Connecting...".into(),
                        downloaded: 0,
                        total: spec.download_bytes,
                        bytes_per_sec: 0.0,
                        finished: false,
                        error: None,
                    },
                    cancel,
                },
            );
        }

        let paths = self.paths.clone();
        let active = Arc::clone(&self.active);
        let id = model_id.to_string();

        std::thread::Builder::new()
            .name(format!("dl-{id}"))
            .spawn(move || {
                let cancel = {
                    active
                        .lock()
                        .get(&id)
                        .map(|a| Arc::clone(&a.cancel))
                        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)))
                };

                let result = run_model_download(&paths, spec, &cancel, |stage, dl, tot, bps| {
                    if let Some(entry) = active.lock().get_mut(&id) {
                        entry.progress.stage = stage.to_string();
                        entry.progress.downloaded = dl;
                        entry.progress.total = tot;
                        entry.progress.bytes_per_sec = bps;
                    }
                    on_update(None);
                });

                match result {
                    Ok(()) => {
                        active.lock().remove(&id);
                        on_update(Some(format!("{} ready!", spec.name)));
                    }
                    Err(e) => {
                        let msg = if cancel.load(Ordering::SeqCst) {
                            active.lock().remove(&id);
                            Some(format!("Cancelled {} download", spec.name))
                        } else {
                            if let Some(entry) = active.lock().get_mut(&id) {
                                entry.progress.finished = true;
                                entry.progress.error = Some(e.to_string());
                                entry.progress.stage = "Failed".into();
                            }
                            Some(format!("Download failed for {}: {}", spec.name, e))
                        };
                        on_update(msg);
                    }
                }
            })
            .ok();
    }
}

fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

// Language packs and standalone TinyLID installs share the same temporary files.
// Only their worker threads wait here. Model weights still download independently.
static COMPANION_DOWNLOAD: Mutex<()> = Mutex::new(());

fn companion_installed(paths: &PortablePaths, asset: CompanionAsset) -> bool {
    companion_path(paths, asset)
        .metadata()
        .map(|m| m.len() > 16 * 1024)
        .unwrap_or(false)
}

fn download_client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60 * 30))
        .user_agent(concat!(
            "Murmur/",
            env!("CARGO_PKG_VERSION"),
            " (Local Rust ASR)"
        ))
        .build()?)
}

fn run_model_download(
    paths: &PortablePaths,
    spec: &ModelSpec,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, u64, u64, f64),
) -> Result<()> {
    let client = download_client()?;

    if spec.engine == EngineKind::TinyAsr
        || matches!(spec.family, ModelFamily::Cohere | ModelFamily::Canary)
    {
        let _guard = COMPANION_DOWNLOAD.lock();
        for asset in TINYASR_COMPANIONS {
            let dest = companion_path(paths, *asset);
            if companion_installed(paths, *asset) {
                continue;
            }
            if cancel.load(Ordering::SeqCst) {
                bail!("cancelled");
            }
            let stage = format!("Fetching {}...", asset.filename);
            download_and_finalize(
                &client,
                asset.url,
                &dest,
                true,
                None,
                asset.download_bytes,
                cancel,
                |dl, tot, bps| report(&stage, dl, tot, bps),
            )?;
        }
    }

    let dest = model_path(paths, spec);
    download_and_finalize(
        &client,
        spec.download_url,
        &dest,
        spec.is_gzip,
        spec.sha256,
        spec.download_bytes,
        cancel,
        |dl, tot, bps| report("Downloading...", dl, tot, bps),
    )?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn download_and_finalize(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    is_gzip: bool,
    expected_sha256: Option<&str>,
    fallback_total: u64,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64, f64),
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = part_path(dest);
    let mut existing_len = part.metadata().map(|m| m.len()).unwrap_or(0);

    let mut req = client.get(url);
    if existing_len > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }
    let mut resp = req.send().with_context(|| format!("GET {url}"))?;

    let status = resp.status();
    if status.as_u16() == 416 {
        let _ = fs::remove_file(&part);
        existing_len = 0;
        resp = client
            .get(url)
            .send()
            .with_context(|| format!("GET {url}"))?;
    } else if existing_len > 0 && status.as_u16() == 200 {
        existing_len = 0;
    }

    if !resp.status().is_success() {
        bail!("HTTP {} from server", resp.status());
    }

    let content_len = resp.content_length().unwrap_or(0);
    let total = if content_len > 0 {
        existing_len + content_len
    } else {
        fallback_total.max(existing_len)
    };

    let mut file = if existing_len > 0 {
        OpenOptions::new().create(true).append(true).open(&part)?
    } else {
        File::create(&part)?
    };

    let mut buf = vec![0u8; 64 * 1024];
    let mut downloaded = existing_len;
    let start = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel.load(Ordering::SeqCst) {
            bail!("cancelled");
        }
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        downloaded += n as u64;

        let now = Instant::now();
        if now.duration_since(last_emit) >= Duration::from_millis(120) {
            let elapsed = now.duration_since(start).as_secs_f64().max(0.05);
            let bps = (downloaded.saturating_sub(existing_len)) as f64 / elapsed;
            on_progress(downloaded, total, bps);
            last_emit = now;
        }
    }
    file.flush()?;
    drop(file);
    on_progress(downloaded, total.max(downloaded), 0.0);

    if let Some(expected) = expected_sha256 {
        let actual = sha256_file(&part)?;
        let ok = if expected.len() == 64 {
            actual.eq_ignore_ascii_case(expected)
        } else {
            actual
                .to_ascii_lowercase()
                .starts_with(&expected.to_ascii_lowercase())
        };
        if !ok {
            let _ = fs::remove_file(&part);
            bail!("checksum mismatch (expected {expected}, got {actual})");
        }
    }

    if is_gzip {
        let tmp_raw = dest.with_extension("unpack.tmp");
        let gz_file = File::open(&part)?;
        let mut decoder = GzDecoder::new(gz_file);
        let mut out_file = File::create(&tmp_raw)?;
        if let Err(e) = io::copy(&mut decoder, &mut out_file) {
            let _ = fs::remove_file(&tmp_raw);
            let _ = fs::remove_file(&part);
            return Err(e).context("corrupt gzip stream");
        }
        out_file.flush()?;
        drop(out_file);
        let _ = fs::remove_file(&part);
        atomic_rename(&tmp_raw, dest)?;
    } else {
        atomic_rename(&part, dest)?;
    }

    Ok(())
}

fn atomic_rename(src: &Path, dst: &Path) -> Result<()> {
    if fs::rename(src, dst).is_err() {
        let _ = fs::remove_file(dst);
        fs::rename(src, dst)?;
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

#[cfg(test)]
mod language_tests {
    use super::*;

    #[test]
    fn coverage_badges_describe_multilingual_and_single_language_models() {
        let cases = [
            ("tinyasr-en", "Multilingual · add packs"),
            ("tinyasr-ar", "Multilingual · add packs"),
            ("whisper-tiny-q4", "Multilingual · 99 languages"),
            ("cohere-transcribe-2.0-nano", "Multilingual · 14 languages"),
            ("canary-180m-flash", "Multilingual · 4 languages"),
            ("parakeet-tdt-0.6b-v3-q4", "Multilingual · 25 languages"),
            ("canary-1b-v2-q4", "Multilingual · 25 languages"),
            (
                "nemotron-3.5-asr-streaming-0.6b",
                "Multilingual · 32 languages",
            ),
            ("moonshine-streaming-tiny-q8", "English only"),
            ("parakeet-tdt-ctc-110m-q4", "English only"),
            ("cohere-transcribe-arabic-q4", "Arabic only"),
        ];
        for (id, expected) in cases {
            assert_eq!(language_coverage(find_model(id).unwrap()), expected, "{id}");
        }
        assert!(tinyasr_language_codes().len() >= 35);
        assert!(language_count(find_model("tinyasr-en").unwrap()) > 30);
    }

    #[test]
    fn supported_languages_follow_family_capabilities() {
        let whisper = find_model("whisper-tiny-q4").unwrap();
        let turbo = find_model("whisper-large-v3-turbo-q4").unwrap();
        assert_eq!(supported_languages(whisper).len(), 99);
        assert!(supported_languages(whisper).contains(&"sw"));
        assert!(!supported_languages(whisper).contains(&"yue"));
        assert!(supported_languages(turbo).contains(&"yue"));
        assert_eq!(supported_languages(turbo).len(), 100);
        let nemotron = find_model("nemotron-3.5-asr-streaming-0.6b").unwrap();
        let nemotron_langs = supported_languages(nemotron);
        assert!(nemotron_langs.contains(&"de"));
        assert!(!nemotron_langs.contains(&"sw"));
        let cohere = find_model("cohere-transcribe-2.0-nano").unwrap();
        assert_eq!(supported_languages(cohere).len(), 14);
    }

    #[test]
    fn auto_candidates_cover_primary_and_installed_packs_with_preferred_first() {
        let root = std::env::temp_dir().join(format!(
            "murmur-langs-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        let data = root.join("Data");
        fs::create_dir_all(&data).unwrap();
        let paths = PortablePaths::from_data_dir(root.clone(), data).unwrap();
        let cohere = find_model("cohere-transcribe-2.0-nano").unwrap();
        let empty = auto_route_languages(&paths, Some(cohere), "ar");
        assert_eq!(empty[0], "ar");
        assert!(empty.contains(&"de"));
        assert!(!empty.contains(&"sw"));

        let stub = vec![0u8; 70_000];
        fs::write(companion_path(&paths, TINYASR_VAD), vec![0u8; 20_000]).unwrap();
        let ar_pack = find_model("tinyasr-ar").unwrap();
        fs::write(model_path(&paths, ar_pack), &stub).unwrap();
        let with_pack = auto_route_languages(&paths, Some(cohere), "en");
        assert_eq!(with_pack[0], "en");
        assert!(with_pack.contains(&"ar"));
        let no_primary = auto_route_languages(&paths, None, "");
        assert_eq!(no_primary, ["ar"]);

        let tiny = find_model("tinyasr-en").unwrap();
        let tiny_langs = auto_route_languages(&paths, Some(tiny), "en");
        assert_eq!(&tiny_langs[..4], ["en", "es", "it", "pt"]);
        assert!(tiny_langs.contains(&"ar"));
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;
    use crate::settings::CustomModelEntry;

    #[test]
    fn imported_copies_are_portable_and_deduplicated() {
        let root = std::env::temp_dir().join(format!(
            "murmur-import-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        let data = root.join("Data");
        fs::create_dir_all(&data).unwrap();
        let paths = PortablePaths::from_data_dir(root.clone(), data).unwrap();
        let outside = root.join("Downloads");
        fs::create_dir_all(&outside).unwrap();
        let src = outside.join("my model.gguf");
        fs::write(&src, vec![7u8; 70_000]).unwrap();

        let copy = copy_model_into_custom_dir(&paths, &src).unwrap();
        assert!(copy.starts_with(custom_models_dir(&paths)));
        assert_eq!(fs::read(&copy).unwrap().len(), 70_000);
        assert!(!part_path(&copy).exists());
        assert!(src.exists(), "the original file is never moved");
        assert_eq!(copy_model_into_custom_dir(&paths, &src).unwrap(), copy);
        assert_eq!(copy_model_into_custom_dir(&paths, &copy).unwrap(), copy);

        // A different file with the same name gets its own copy.
        let other = root.join("my model.gguf");
        fs::write(&other, vec![1u8; 70_000]).unwrap();
        let second = copy_model_into_custom_dir(&paths, &other).unwrap();
        assert_ne!(second, copy);

        let stored = portable_model_path(&paths, &copy);
        assert!(PathBuf::from(&stored).is_relative());
        assert_eq!(resolve_custom_model_path(&paths, &stored), copy);
        assert_eq!(portable_model_path(&paths, &src), src.to_string_lossy());

        let owned = CustomModelEntry {
            id: "custom:a".into(),
            name: "a".into(),
            path: stored,
            default_lang: "auto".into(),
        };
        let linked = CustomModelEntry {
            path: src.to_string_lossy().into_owned(),
            ..owned.clone()
        };
        assert!(is_murmur_copy(&paths, &owned));
        assert!(!is_murmur_copy(&paths, &linked));
        let outside = CustomModelEntry {
            path: "custom/../external.gguf".into(),
            ..owned.clone()
        };
        assert!(!is_murmur_copy(&paths, &outside));
        assert!(is_custom_model_installed(&paths, &owned));
        assert_eq!(
            unique_custom_id(std::slice::from_ref(&owned), "a"),
            "custom:a-2"
        );
        assert_eq!(unique_custom_id(&[], "!!!"), "custom:local-model");

        let found = discover_dropped_custom_models(&paths, &[owned]);
        assert_eq!(found.len(), 1, "only the second copy is new");
        assert!(PathBuf::from(&found[0].path).is_relative());
        fs::remove_dir_all(root).unwrap();
    }
}
