//! Browsing the guide never changes dictation. Only Use applies a setup.
mod benchmarks;
mod ladder;
use super::{draw_download_progress, start_download};
use crate::catalog::{
    COMPANIONS_ID, DownloadProgress, ModelFamily, ModelSpec, TINYASR_PACKS, WHISPER_LANGS,
    family_meta, find_model, installed_tinyasr_packs, is_lid_installed, is_model_installed,
    language_coverage,
};
use crate::settings::AppSettings;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, hairline, studio_badge, studio_button_id,
    studio_picker_id, studio_row, studio_segment_id, subtle_surface_id,
};
pub(super) use ladder::listing;
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Default)]
pub struct ModelGuide {
    pub view: usize,
    language: Option<usize>,
    switching: usize,
    filter: usize,
    pack_choice: Option<&'static str>,
    /// Full catalog also lists off-frontier variants. Not saved.
    pub show_all: bool,
    pub(super) pending_removal: Option<String>,
    last_setup: Option<(String, String, bool)>,
}

fn languages() -> &'static [(&'static str, &'static str)] {
    static SORTED: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    SORTED.get_or_init(|| {
        let mut list: Vec<_> = WHISPER_LANGS[1..].to_vec();
        list.sort_by(|a, b| a.1.cmp(b.1));
        list
    })
}

fn language_name(code: &str) -> &'static str {
    WHISPER_LANGS
        .iter()
        .find(|&&(c, _)| c == code)
        .map(|&(_, name)| name)
        .unwrap_or("English")
}

fn pack_for(code: &str) -> Option<&'static ModelSpec> {
    TINYASR_PACKS.iter().find(|p| p.lang_codes.contains(&code))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Fixed,
    Auto,
}

impl Mode {
    fn current(s: &AppSettings) -> Self {
        if s.auto_bilingual_en_ar {
            Self::Auto
        } else {
            Self::Fixed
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
        s.auto_bilingual_en_ar = self.mode == Mode::Auto;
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
    fn controls(&mut self, ui: &mut Ui, s: &AppSettings) -> (&'static str, Mode) {
        let setup = (
            s.active_model_id.clone(),
            s.guided_language.clone(),
            s.auto_bilingual_en_ar,
        );
        if self.last_setup.as_ref() != Some(&setup) {
            self.language = None;
            self.last_setup = Some(setup);
        }
        let langs = languages();
        let primary = self.language.get_or_insert_with(|| {
            let code = find_model(&s.active_model_id)
                .map(|m| s.primary_language(m))
                .unwrap_or("en");
            self.switching = match Mode::current(s) {
                Mode::Fixed => 0,
                Mode::Auto => 1,
            };
            langs
                .iter()
                .position(|&(c, _)| c == code)
                .unwrap_or_else(|| langs.iter().position(|&(c, _)| c == "en").unwrap_or(0))
        });
        let mut mode = Mode::Fixed;
        studio_row(ui, 32.0, |ui| {
            ui.spacing = 9.0;
            let labels: Vec<_> = langs.iter().map(|&(_, name)| name).collect();
            studio_picker_id(ui, "guide-lang", primary, &labels, 158.0);
            studio_segment_id(
                ui,
                "guide-mode",
                &mut self.switching,
                &["Fixed", "Auto"],
                168.0,
            );
            mode = if self.switching == 1 {
                Mode::Auto
            } else {
                Mode::Fixed
            };
        });
        studio_row(ui, 32.0, |ui| {
            let width = ui.available_width();
            studio_segment_id(
                ui,
                "guide-filter",
                &mut self.filter,
                &["Top picks", "Streaming", "On stop"],
                (width * 0.42).clamp(300.0, 390.0),
            );
        });
        (langs[*primary].0, mode)
    }
}

fn draw_pack_manager(
    ui: &mut Ui,
    app: &mut MurmurApp,
    installed: &[&'static ModelSpec],
    selected_pack: &'static str,
    tiny_downloading: bool,
) {
    let mut missing: Vec<&'static ModelSpec> = TINYASR_PACKS
        .iter()
        .filter(|pack| !is_model_installed(&app.core.paths, pack.id))
        .collect();
    // Put the pack for the language currently being viewed first.
    missing.sort_by_key(|pack| (pack.id != selected_pack, pack.name));
    let installed_summary = installed
        .iter()
        .map(|pack| format!("{} ({})", pack.short_chip, pack.size_badge))
        .collect::<Vec<_>>()
        .join(" · ");
    let summary_w = (ui.available_width() - 500.0).max(120.0);

    studio_row(ui, 30.0, |ui| {
        ui.spacing = 8.0;
        ui.styled_text(
            "Language packs",
            TextStyle::new(12.0).weight(Weight::Semibold),
            ui.surface.text_color(),
        );
        ui.styled_text(
            &format!("Installed: {installed_summary}"),
            TextStyle::new(11.3).truncate(summary_w),
            ui.surface.secondary_color().fade(0.78),
        );
        ui.spacer();
        if missing.is_empty() {
            ui.caption("All language packs installed");
            return;
        }
        let labels: Vec<String> = missing
            .iter()
            .map(|pack| format!("{} · {}", pack.name, pack.size_badge))
            .collect();
        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let mut idx = app
            .model_guide
            .pack_choice
            .and_then(|id| missing.iter().position(|pack| pack.id == id))
            .unwrap_or(0);
        studio_picker_id(ui, "guide-packs", &mut idx, &refs, 250.0);
        let chosen = missing[idx];
        app.model_guide.pack_choice = Some(chosen.id);
        if tiny_downloading {
            ui.caption("Downloading packs…");
        } else if studio_button_id(
            ui,
            "pack-install",
            &format!("Install · {}", chosen.size_badge),
            MurmurBtn::Quiet,
            118.0,
        )
        .clicked()
        {
            start_download(app, chosen.id);
        }
    });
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
        let (code, mode) = app.model_guide.controls(ui, settings);
        let (explanation, steps) = ladder::ladder(code, app.model_guide.filter);
        ui.styled_text(
            explanation,
            TextStyle::new(12.0).wrap(w),
            ui.surface.secondary_color(),
        );

        let tiny_downloading = progress.values().any(|p| {
            !p.finished
                && p.error.is_none()
                && find_model(&p.model_id).is_some_and(|m| m.family == ModelFamily::TinyAsr)
        });
        let companions_busy = progress.values().any(|p| {
            !p.finished
                && p.error.is_none()
                && (p.model_id == COMPANIONS_ID
                    || find_model(&p.model_id).is_some_and(|m| {
                        matches!(
                            m.family,
                            ModelFamily::TinyAsr | ModelFamily::Cohere | ModelFamily::Canary
                        )
                    }))
        });
        let needs_lid = mode == Mode::Auto && !lid_ready;
        if needs_lid {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                ui.caption("Auto switching needs TinyLID (about 6 MB).");
                ui.spacer();
                if progress
                    .get(COMPANIONS_ID)
                    .is_some_and(|p| p.error.is_some())
                {
                    ui.caption("Install failed · retry below");
                } else if companions_busy {
                    ui.caption("Downloading TinyLID…");
                } else if studio_button_id(
                    ui,
                    "lid-install",
                    "Install TinyLID",
                    MurmurBtn::Quiet,
                    118.0,
                )
                .clicked()
                {
                    start_download(app, COMPANIONS_ID);
                }
            });
        }

        let download = |ui: &mut Ui, app: &MurmurApp, m: &'static ModelSpec| {
            if let Some(p) = progress.get(m.id) {
                ui.caption(if p.error.is_some() {
                    "Failed · retry below"
                } else {
                    "Downloading…"
                });
            } else if tiny_downloading && m.family == ModelFamily::TinyAsr {
                ui.caption("Downloading packs…");
            } else if studio_button_id(ui, ("download", m.id), "Download", MurmurBtn::Quiet, 90.0)
                .clicked()
            {
                start_download(app, m.id);
            }
        };
        let installed_packs = installed_tinyasr_packs(&app.core.paths);
        let mut pack_manager_shown = false;

        for step in steps {
            let m = step.spec;
            let choice = Choice {
                spec: m,
                language: code,
                mode,
            };
            let installed = is_model_installed(&app.core.paths, m.id);
            let active = installed && !needs_lid && choice.selected(settings);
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
                    TextStyle::new(13.0)
                        .weight(Weight::Semibold)
                        .truncate((w - 500.0).max(105.0)),
                    ui.surface.text_color(),
                );
                let timing = if m.streaming { "Live" } else { "On stop" };
                ui.styled_text(
                    &format!("{timing} · {}", m.size_badge),
                    TextStyle::new(11.5),
                    ui.surface.secondary_color(),
                );
                let coverage = language_coverage(m);
                let tint = if coverage.starts_with("Multilingual") {
                    accent_secondary(ui.ctx)
                } else {
                    ui.surface.secondary_color()
                };
                studio_badge(ui, &coverage, tint);
                ui.spacer();
                if active {
                    ui.styled_text(
                        "Active",
                        TextStyle::new(12.0).weight(Weight::Semibold),
                        accent_secondary(ui.ctx),
                    );
                } else if !installed {
                    download(ui, app, m);
                } else if needs_lid {
                    ui.caption("Needs TinyLID");
                } else if studio_button_id(ui, ("use", m.id), "Use", MurmurBtn::Primary, 70.0)
                    .clicked()
                {
                    choice.apply(settings);
                    changed = true;
                    let target = if mode == Mode::Auto {
                        "Auto".to_string()
                    } else {
                        code.to_uppercase()
                    };
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Using {} · {}", step.title, target),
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
            if m.family == ModelFamily::TinyAsr
                && !installed_packs.is_empty()
                && !pack_manager_shown
            {
                pack_manager_shown = true;
                draw_pack_manager(ui, app, &installed_packs, m.id, tiny_downloading);
            }
        }

        let note = match mode {
            Mode::Fixed => format!("Fixed always transcribes in {}.", language_name(code)),
            Mode::Auto => format!(
                "Auto detects the language as you speak, switches between installed languages, and \
                 falls back to {} when unsure. Add TinyASR language packs to cover more languages.",
                language_name(code)
            ),
        };
        ui.styled_text(
            &format!(
                "{note} Full catalog prioritizes benchmark picks and specialists. \
                 Use Show all for other variants. Installed models stay visible."
            ),
            TextStyle::new(11.5).wrap(w),
            ui.surface.secondary_color(),
        );
        for download in progress.values() {
            if download.model_id == COMPANIONS_ID {
                draw_download_progress(ui, app, COMPANIONS_ID, "TinyLID", download);
            } else if let Some(m) = find_model(&download.model_id) {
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
    fn language_picker_is_sorted_by_display_name() {
        let langs = languages();
        assert_eq!(langs.len(), WHISPER_LANGS.len() - 1);
        assert!(langs.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!(langs[0].1, "Afrikaans");
        assert!(langs.iter().all(|&(code, _)| code != "auto"));
    }

    #[test]
    fn all_tiny_packs_can_be_selected_in_fixed_or_auto_mode() {
        for m in TINYASR_PACKS {
            for &lang in m.lang_codes {
                assert!(WHISPER_LANGS.iter().any(|&(code, _)| code == lang));
                for mode in [Mode::Fixed, Mode::Auto] {
                    let mut s = AppSettings::default();
                    let choice = Choice {
                        spec: m,
                        language: lang,
                        mode,
                    };
                    choice.apply(&mut s);
                    assert!(choice.selected(&s), "{} {lang} {mode:?}", m.id);
                    assert_eq!(s.auto_bilingual_en_ar, mode == Mode::Auto);
                }
            }
        }
    }

    #[test]
    fn fixed_and_auto_choices_survive_reload_and_clear_on_manual_selection() {
        for (id, language, mode) in [
            ("whisper-small-q4", "ta", Mode::Fixed),
            ("cohere-transcribe-2.0-nano", "de", Mode::Auto),
            ("canary-180m-flash", "en", Mode::Auto),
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
            assert!(choice.selected(&saved), "{id} {language} {mode:?}");
            assert_eq!(saved.primary_language(choice.spec), language);
            saved.select_model("tinyasr-en");
            assert!(saved.guided_language.is_empty());
            assert!(
                !serde_json::to_string(&s)
                    .unwrap()
                    .contains("paired_language")
            );
        }
    }

    #[test]
    fn old_settings_keep_automatic_switching_and_ignore_removed_pair_field() {
        let s: AppSettings = serde_json::from_str(
            r#"{"active_model_id":"tinyasr-en","auto_bilingual_en_ar":true,"paired_language":"it"}"#,
        )
        .unwrap();
        assert_eq!(Mode::current(&s), Mode::Auto);
        assert_eq!(s.primary_language(pack_for("en").unwrap()), "en");
        assert_eq!(Mode::current(&AppSettings::default()), Mode::Auto);
    }
}
