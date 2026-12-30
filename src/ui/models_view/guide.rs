//! Browsing the guide never changes dictation. Only Use applies a setup.
mod benchmarks;
mod ladder;
use super::{draw_download_progress, start_download};
use crate::catalog::{
    DownloadProgress, ModelFamily, ModelSpec, TINYASR_PACKS, WHISPER_LANGS, family_meta,
    find_model, is_lid_installed, is_model_installed,
};
use crate::settings::AppSettings;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, hairline, murmur_button, murmur_picker, murmur_segment,
    studio_row, subtle_surface_id,
};
pub(super) use ladder::listing;
use rust_glass::prelude::*;
use std::collections::HashMap;

#[derive(Default)]
pub struct ModelGuide {
    pub view: usize,
    language: Option<usize>,
    switching: usize,
    second: Option<&'static str>,
    filter: usize,
    axis: usize,
    /// Full catalog also lists off-frontier variants. Not saved.
    pub show_all: bool,
}

fn pack_for(code: &str) -> Option<&'static ModelSpec> {
    TINYASR_PACKS.iter().find(|p| p.lang_codes.contains(&code))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Fixed,
    Pair(&'static str),
    Auto,
}

impl Mode {
    fn current(s: &AppSettings) -> Self {
        if !s.auto_bilingual_en_ar {
            Self::Fixed
        } else if let Some(&(code, _)) = WHISPER_LANGS
            .iter()
            .find(|&&(code, _)| code == s.paired_language && pack_for(code).is_some())
        {
            Self::Pair(code)
        } else {
            Self::Auto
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
        let meta = family_meta(self.spec.family);
        (meta.supports_translate && s.gguf.translate_to_english)
            || (meta.supports_language_pin
                && !matches!(s.gguf.language.as_str(), "auto" | "")
                && (s.gguf.language != self.language || self.mode != Mode::Fixed))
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
        if let Mode::Pair(code) = self.mode {
            s.paired_language = code.into();
        }
        s.guided_language = self.language.into();
        if self.needs_gguf_reset(s) {
            s.gguf.language = "auto".into();
            if family_meta(self.spec.family).supports_translate {
                s.gguf.translate_to_english = false;
            }
        }
    }
}

impl ModelGuide {
    fn controls(&mut self, ui: &mut Ui, s: &AppSettings, lid_ready: bool) -> (&'static str, Mode) {
        let languages = &WHISPER_LANGS[1..];
        let primary = self.language.get_or_insert_with(|| {
            let code = find_model(&s.active_model_id)
                .map(|m| s.primary_language(m))
                .unwrap_or("en");
            self.switching = match Mode::current(s) {
                Mode::Fixed => 0,
                Mode::Pair(other) => {
                    self.second = Some(other);
                    1
                }
                Mode::Auto if lid_ready => 2,
                Mode::Auto => 0,
            };
            languages
                .iter()
                .position(|&(c, _)| c == code)
                .unwrap_or_else(|| languages.iter().position(|&(c, _)| c == "en").unwrap())
        });
        let mut mode = Mode::Fixed;
        studio_row(ui, 32.0, |ui| {
            let labels: Vec<_> = languages.iter().map(|&(_, name)| name).collect();
            murmur_picker(ui, primary, &labels, 158.0);
            let lang = languages[*primary].0;
            if pack_for(lang).is_some() {
                murmur_segment(ui, &mut self.switching, &["Fixed", "Pair", "Auto"], 210.0);
                mode = match self.switching {
                    1 => {
                        let mut others = vec![("", "Choose language")];
                        others.extend(
                            languages
                                .iter()
                                .copied()
                                .filter(|&(c, _)| c != lang && pack_for(c).is_some()),
                        );
                        let mut index = others
                            .iter()
                            .position(|&(c, _)| Some(c) == self.second)
                            .unwrap_or_default();
                        let labels: Vec<_> = others.iter().map(|&(_, label)| label).collect();
                        murmur_picker(ui, &mut index, &labels, 150.0);
                        let code = others[index].0;
                        self.second = Some(code);
                        Mode::Pair(code)
                    }
                    2 => Mode::Auto,
                    _ => Mode::Fixed,
                };
            } else {
                ui.caption("Fixed language · no TinyASR pack");
            }
        });
        studio_row(ui, 32.0, |ui| {
            let width = ui.available_width();
            murmur_segment(
                ui,
                &mut self.filter,
                &["Top picks", "Streaming", "On stop"],
                (width - 185.0).clamp(265.0, 390.0),
            );
            if ladder::comparable(languages[*primary].0, self.filter) {
                ui.spacer();
                murmur_segment(ui, &mut self.axis, &["Speed", "Size"], 156.0);
            }
        });
        (languages[*primary].0, mode)
    }
}

pub(super) fn draw_guide(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    progress: &HashMap<String, DownloadProgress>,
) -> bool {
    let mut changed = false;
    subtle_surface_id(ui, "recommended-models", vec2(16.0, 14.0), |ui| {
        ui.spacing = 9.0;
        let w = ui.available_width();
        let lid_ready = is_lid_installed(&app.core.paths);
        let (code, mode) = app.model_guide.controls(ui, settings, lid_ready);
        let axis = if app.model_guide.axis == 0 {
            ladder::Axis::Speed
        } else {
            ladder::Axis::Size
        };
        let (explanation, steps) = ladder::ladder(code, app.model_guide.filter, axis);
        ui.styled_text(
            explanation,
            TextStyle::new(12.0).wrap(w),
            ui.surface.secondary_color(),
        );

        let helper = match mode {
            Mode::Pair(other) => pack_for(other),
            Mode::Auto if !lid_ready => pack_for(code),
            _ => None,
        };
        let needs_helper =
            helper.is_some_and(|p| !lid_ready || !is_model_installed(&app.core.paths, p.id));
        let tiny_downloading = progress.values().any(|p| {
            !p.finished
                && p.error.is_none()
                && find_model(&p.model_id).is_some_and(|m| m.family == ModelFamily::TinyAsr)
        });
        let download = |ui: &mut Ui, app: &MurmurApp, m: &'static ModelSpec| {
            if tiny_downloading && m.family == ModelFamily::TinyAsr {
                ui.caption("Downloading packs…");
            } else if !progress.contains_key(m.id)
                && murmur_button(ui, "Download", MurmurBtn::Quiet).clicked()
            {
                start_download(app, m.id);
            }
        };
        if let Some(pack) = helper {
            studio_row(ui, 30.0, |ui| {
                let title = match mode {
                    Mode::Pair(second) => format!(
                        "{} + {} · TinyASR for {} · {} is the fallback",
                        code.to_uppercase(),
                        second.to_uppercase(),
                        second.to_uppercase(),
                        code.to_uppercase()
                    ),
                    _ => "Download a TinyASR pack to enable automatic detection".into(),
                };
                ui.caption(&title);
                ui.spacer();
                if needs_helper {
                    download(ui, app, pack);
                } else {
                    ui.caption("Ready");
                }
            });
        }
        for step in steps {
            let m = step.spec;
            let choice = Choice {
                spec: m,
                language: code,
                mode,
            };
            let installed = is_model_installed(&app.core.paths, m.id);
            let fixed_only = mode != Mode::Fixed && m.streaming && m.family != ModelFamily::TinyAsr;
            let active = installed && !needs_helper && choice.selected(settings);
            hairline(ui);
            studio_row(ui, 29.0, |ui| {
                ui.spacing = 9.0;
                ui.styled_text(
                    step.role,
                    TextStyle::new(12.0).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
                ui.styled_text(
                    &step.title,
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
                if fixed_only {
                    ui.caption("Select Fixed");
                } else if mode == Mode::Pair("") {
                    ui.caption("Choose pair");
                } else if active {
                    ui.styled_text(
                        "Active",
                        TextStyle::new(12.0).weight(Weight::Semibold),
                        accent_secondary(ui.ctx),
                    );
                } else if !installed && helper.is_none_or(|p| p.id != m.id) {
                    download(ui, app, m);
                } else if needs_helper {
                    ui.caption("Needs pack");
                } else if murmur_button(ui, "Use", MurmurBtn::Primary).clicked() {
                    choice.apply(settings);
                    changed = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Using {} · {}", step.title, code.to_uppercase()),
                    );
                }
            });
            let mut detail = step.detail;
            if choice.needs_gguf_reset(settings) {
                detail.push_str(" Use clears conflicting GGUF language or translation settings.");
            }
            ui.styled_text(
                &detail,
                TextStyle::new(11.5).wrap(w),
                ui.surface.secondary_color().fade(0.85),
            );
        }
        let note = match mode {
            Mode::Fixed => "Fixed keeps one language.",
            Mode::Pair(_) => "Pair detects one of two languages per recording.",
            Mode::Auto => "Auto detects across installed languages.",
        };
        ui.styled_text(
            &format!(
                "{note} Full catalog offers only frontier models and a few labeled specialists. \
                 Off-frontier variants are hidden there, but still selectable once installed."
            ),
            TextStyle::new(11.5).wrap(w),
            ui.surface.secondary_color(),
        );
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
    fn all_tiny_packs_can_be_selected_and_paired() {
        for m in TINYASR_PACKS {
            for &lang in m.lang_codes {
                assert!(WHISPER_LANGS.iter().any(|&(code, _)| code == lang));
                let mut s = AppSettings::default();
                let other = if lang == "it" { "fr" } else { "it" };
                let choice = Choice {
                    spec: m,
                    language: lang,
                    mode: Mode::Pair(other),
                };
                choice.apply(&mut s);
                assert!(choice.selected(&s));
                s.auto_bilingual_en_ar = false;
                assert_eq!(Mode::current(&s), Mode::Fixed);
                s.auto_bilingual_en_ar = true;
                assert!(choice.selected(&s));
            }
        }
    }

    #[test]
    fn fixed_and_paired_choices_survive_reload_and_clear_on_manual_selection() {
        for (id, language, mode) in [
            ("whisper-small-q4", "ta", Mode::Fixed),
            ("cohere-transcribe-2.0-nano", "de", Mode::Pair("es")),
            ("canary-180m-flash", "en", Mode::Pair("ar")),
            ("nemotron-3.5-asr-streaming-0.6b", "fr", Mode::Fixed),
            ("tinyasr-en", "pt", Mode::Auto),
        ] {
            let mut s = AppSettings::default();
            s.gguf.language = "ru".into();
            s.gguf.translate_to_english = true;
            let choice = Choice {
                spec: find_model(id).unwrap(),
                language,
                mode,
            };
            choice.apply(&mut s);
            let mut saved: AppSettings =
                serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
            assert!(choice.selected(&saved));
            assert_eq!(saved.primary_language(choice.spec), language);
            saved.select_model("tinyasr-en");
            assert!(saved.paired_language.is_empty());
            assert!(saved.guided_language.is_empty());
        }
    }

    #[test]
    fn old_settings_keep_unrestricted_detection() {
        let s: AppSettings =
            serde_json::from_str(r#"{"active_model_id":"tinyasr-en","auto_bilingual_en_ar":true}"#)
                .unwrap();
        assert_eq!(Mode::current(&s), Mode::Auto);
        assert_eq!(s.primary_language(pack_for("en").unwrap()), "en");
    }
}
