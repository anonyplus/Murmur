//! The guide proposes setups, but only an explicit Use action changes dictation.
use super::{draw_download_progress, start_download};
use crate::catalog::{
    DownloadProgress, ModelFamily, ModelSpec, TINYASR_PACKS, find_model, is_lid_installed,
    is_model_installed,
};
use crate::settings::AppSettings;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, hairline, murmur_button, murmur_picker, murmur_segment,
    studio_row, subtle_surface_id,
};
use rust_glass::prelude::*;
use std::collections::HashMap;

#[derive(Default)]
pub struct ModelGuide {
    pub view: usize,
    tab: Option<usize>,
    language: usize,
    switching: usize,
}

const ARABIC: &str = "tinyasr-ar";
const ENGLISH: &str = "tinyasr-en";
const LADDER: [(&str, &str, &str); 3] = [
    (
        ENGLISH,
        "TinyASR",
        "Live typing with vocabulary hints. Start here on a laptop.",
    ),
    (
        "parakeet-tdt-ctc-110m-q4",
        "Parakeet 110M · Q4",
        "Fast English transcription after you stop speaking.",
    ),
    (
        "canary-180m-flash",
        "Canary 180M Flash · Q4",
        "Try for accuracy when you can wait longer after speaking.",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Fixed,
    Pair,
    Installed,
}

impl Mode {
    fn current(settings: &AppSettings) -> Self {
        if !settings.auto_bilingual_en_ar {
            Self::Fixed
        } else if settings.auto_en_ar_only {
            Self::Pair
        } else {
            Self::Installed
        }
    }
}

struct Choice {
    spec: &'static ModelSpec,
    language: &'static str,
    mode: Mode,
}

impl Choice {
    fn needs_gguf_reset(&self, s: &AppSettings) -> bool {
        self.spec.family == ModelFamily::Canary
            && (s.gguf.translate_to_english
                || !matches!(s.gguf.language.as_str(), "en" | "auto" | ""))
    }

    fn selected(&self, s: &AppSettings) -> bool {
        s.active_model_id == self.spec.id
            && s.primary_language(self.spec) == self.language
            && self.mode == Mode::current(s)
            && !self.needs_gguf_reset(s)
    }

    fn apply(&self, s: &mut AppSettings) {
        s.select_model(self.spec.id);
        s.auto_bilingual_en_ar = self.mode != Mode::Fixed;
        s.auto_en_ar_only = self.mode == Mode::Pair;
        if self.spec.family == ModelFamily::TinyAsr {
            s.tiny_language = self.language.into();
        }
        if self.needs_gguf_reset(s) {
            // An old GGUF pin would override the language hint from the router.
            s.gguf.language = "auto".into();
            s.gguf.translate_to_english = false;
        }
    }
}

// An individual language can be pinned even when its pack contains several languages.
const LANGUAGES: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("az", "Azerbaijani"),
    ("zh", "Chinese"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("is", "Icelandic"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("lo", "Lao"),
    ("ms", "Malay"),
    ("mr", "Marathi"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

fn pack_for(code: &str) -> &'static ModelSpec {
    TINYASR_PACKS
        .iter()
        .find(|p| p.lang_codes.contains(&code))
        .expect("language has a TinyASR pack")
}

impl ModelGuide {
    fn init(&mut self, s: &AppSettings) {
        if self.tab.is_some() {
            return;
        }
        let language = find_model(&s.active_model_id)
            .map(|m| s.primary_language(m))
            .unwrap_or("en");
        self.language = LANGUAGES
            .iter()
            .position(|&(code, _)| code == language)
            .unwrap_or_else(|| {
                LANGUAGES
                    .iter()
                    .position(|&(code, _)| code == "en")
                    .unwrap()
            });
        self.switching = usize::from(s.auto_bilingual_en_ar);
        self.tab = Some(match language {
            _ if s.auto_en_ar_only && s.auto_bilingual_en_ar => 2,
            "ar" => 1,
            "en" | "auto" => 0,
            _ => 3,
        });
    }
}

pub(super) fn draw_guide(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    progress: &HashMap<String, DownloadProgress>,
) -> bool {
    app.model_guide.init(settings);
    let mut changed = false;
    subtle_surface_id(ui, "recommended-models", vec2(16.0, 14.0), |ui| {
        ui.spacing = 10.0;
        let w = ui.available_width();
        let mut tab = app.model_guide.tab.unwrap_or_default();
        murmur_segment(
            ui,
            &mut tab,
            &["English", "Arabic", "EN + AR", "More languages"],
            w.min(520.0),
        );
        app.model_guide.tab = Some(tab);
        let explanation = match tab {
            0 => "Choose one English model. Using it turns off automatic switching.",
            1 => "Keep Arabic fixed for every recording, including short phrases.",
            2 => {
                "Choose an English model to pair with TinyASR Arabic. Low confidence defaults to English."
            }
            _ => {
                "Choose a primary language. Auto can switch to any language in your installed TinyASR packs."
            }
        };
        ui.styled_text(
            explanation,
            TextStyle::new(12.0).wrap(w),
            ui.surface.secondary_color(),
        );

        let lid_ready = is_lid_installed(&app.core.paths);
        let arabic_ready = lid_ready && is_model_installed(&app.core.paths, ARABIC);
        // TinyASR packs share the same VAD and language detector downloads.
        let tiny_downloading = progress.values().any(|p| {
            !p.finished
                && p.error.is_none()
                && find_model(&p.model_id).is_some_and(|m| m.family == ModelFamily::TinyAsr)
        });
        let mut row = |ui: &mut Ui, app: &MurmurApp, choice: Choice, title: &str, hint: &str| {
            let m = choice.spec;
            hairline(ui);
            let installed = is_model_installed(&app.core.paths, m.id);
            let missing = choice.mode == Mode::Pair && !arabic_ready
                || choice.mode == Mode::Installed && !lid_ready;
            let active = installed && !missing && choice.selected(settings);
            let hint = if choice.needs_gguf_reset(settings) {
                "Using Canary here sets the GGUF language to auto and turns off translation."
            } else {
                hint
            };
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                ui.styled_text(
                    title,
                    TextStyle::new(13.0).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                let timing = if m.streaming { "Live" } else { "On stop" };
                ui.styled_text(
                    &format!("{timing} · {}", m.size_badge),
                    TextStyle::new(11.5),
                    ui.surface.secondary_color(),
                );
                ui.spacer();
                if active {
                    ui.styled_text(
                        "Active",
                        TextStyle::new(12.0).weight(Weight::Semibold),
                        accent_secondary(ui.ctx),
                    );
                } else if !installed || (choice.mode == Mode::Installed && !lid_ready) {
                    if m.family == ModelFamily::TinyAsr && tiny_downloading {
                        ui.caption("Downloading packs…");
                    } else if !progress.contains_key(m.id)
                        && murmur_button(ui, "Download", MurmurBtn::Quiet).clicked()
                    {
                        start_download(app, m.id);
                    }
                } else if missing {
                    ui.caption("Needs Arabic pack");
                } else if murmur_button(ui, "Use", MurmurBtn::Primary).clicked() {
                    choice.apply(settings);
                    changed = true;
                    ui.ctx.toast(Some(Icon::Check), format!("Using {title}"));
                }
            });
            ui.styled_text(
                hint,
                TextStyle::new(11.5).wrap(w),
                ui.surface.secondary_color().fade(0.8),
            );
        };

        if tab == 3 {
            let labels = LANGUAGES
                .iter()
                .map(|&(_, label)| label)
                .collect::<Vec<_>>();
            studio_row(ui, 32.0, |ui| {
                murmur_picker(ui, &mut app.model_guide.language, &labels, 170.0);
                murmur_segment(
                    ui,
                    &mut app.model_guide.switching,
                    &["Fixed", "Auto"],
                    164.0,
                );
            });
            let (code, name) = LANGUAGES[app.model_guide.language];
            let spec = pack_for(code);
            let mode = if app.model_guide.switching == 0 {
                Mode::Fixed
            } else {
                Mode::Installed
            };
            row(
                ui,
                app,
                Choice {
                    spec,
                    language: code,
                    mode,
                },
                &format!("TinyASR · {name}"),
                &format!("Pack languages · {}", spec.languages_summary),
            );
        } else if tab == 1 {
            row(
                ui,
                app,
                Choice {
                    spec: pack_for("ar"),
                    language: "ar",
                    mode: Mode::Fixed,
                },
                "TinyASR Arabic",
                "Modern Standard Arabic and dialects. Small download with live typing.",
            );
        } else {
            let mode = if tab == 2 { Mode::Pair } else { Mode::Fixed };
            for (id, title, hint) in LADDER {
                let spec = find_model(id).expect("English recommendation exists");
                row(
                    ui,
                    app,
                    Choice {
                        spec,
                        language: "en",
                        mode,
                    },
                    title,
                    hint,
                );
            }
            if tab == 2 {
                hairline(ui);
                studio_row(ui, 30.0, |ui| {
                    let ar = pack_for("ar");
                    ui.styled_text(
                        "Arabic · TinyASR",
                        TextStyle::new(13.0).weight(Weight::Semibold),
                        ui.surface.text_color(),
                    );
                    ui.caption(ar.size_badge);
                    ui.spacer();
                    if arabic_ready {
                        ui.caption("Ready");
                    } else if tiny_downloading {
                        ui.caption("Downloading packs…");
                    } else if !progress.contains_key(ARABIC)
                        && murmur_button(ui, "Download Arabic", MurmurBtn::Quiet).clicked()
                    {
                        start_download(app, ARABIC);
                    }
                });
            }
        }
        for download in progress.values() {
            if let Some(m) = find_model(&download.model_id) {
                draw_download_progress(ui, app, m.id, m.short_chip, download);
            }
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_tracks_the_catalog() {
        for (id, _, _) in LADDER {
            let model = find_model(id).unwrap();
            assert_eq!(model.default_lang, "en");
            assert!(model.lang_codes.contains(&"en"));
        }
        assert_eq!(pack_for("en").id, ENGLISH);
        assert_eq!(pack_for("ar").id, ARABIC);
        for &(code, _) in LANGUAGES {
            assert!(pack_for(code).lang_codes.contains(&code));
        }
        for pack in TINYASR_PACKS {
            for code in pack.lang_codes {
                assert!(LANGUAGES.iter().any(|(lang, _)| lang == code));
            }
        }
    }

    #[test]
    fn fixed_language_survives_reload_and_manual_model_selection_clears_it() {
        let mut settings = AppSettings::default();
        let choice = Choice {
            spec: pack_for("de"),
            language: "de",
            mode: Mode::Fixed,
        };
        choice.apply(&mut settings);
        let mut saved: AppSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(choice.selected(&saved));
        assert!(!saved.auto_bilingual_en_ar);
        assert_eq!(saved.primary_language(choice.spec), "de");
        saved.select_model(ENGLISH);
        assert_eq!(saved.primary_language(pack_for("en")), "en");
        assert!(saved.tiny_language.is_empty());
    }

    #[test]
    fn pairing_works_for_every_english_tier_and_can_be_paused() {
        for (id, _, _) in LADDER {
            let mut s = AppSettings::default();
            s.gguf.language = "fr".into();
            s.gguf.translate_to_english = true;
            let choice = Choice {
                spec: find_model(id).unwrap(),
                language: "en",
                mode: Mode::Pair,
            };
            choice.apply(&mut s);
            assert!(choice.selected(&s));
            assert!(s.auto_en_ar_only);
            assert!(s.auto_bilingual_en_ar);
            if choice.spec.family == ModelFamily::Canary {
                assert_eq!(s.gguf.language, "auto");
                assert!(!s.gguf.translate_to_english);
            }
            s.auto_bilingual_en_ar = false;
            assert!(!choice.selected(&s));
            s.auto_bilingual_en_ar = true;
            assert!(choice.selected(&s));
            s.select_model("whisper-small-q4");
            assert_eq!(Mode::current(&s), Mode::Installed);
        }
    }

    #[test]
    fn old_settings_keep_unrestricted_detection_until_use() {
        let mut s: AppSettings =
            serde_json::from_str(r#"{"active_model_id":"tinyasr-en","auto_bilingual_en_ar":true}"#)
                .unwrap();
        ModelGuide::default().init(&s);
        assert_eq!(Mode::current(&s), Mode::Installed);
        assert_eq!(s.primary_language(pack_for("en")), "en");
        let arabic = Choice {
            spec: pack_for("ar"),
            language: "ar",
            mode: Mode::Fixed,
        };
        arabic.apply(&mut s);
        assert!(arabic.selected(&s));
        assert!(!s.auto_bilingual_en_ar);
    }
}
