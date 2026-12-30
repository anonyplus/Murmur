//! Simplified Guided Model Picker built on real accuracy-frontier data and `studio-glass` v0.3.
//!
//! - **Simple choices:** Language picker + **Fixed | Auto** switching (no `Pair` mode) +
//!   **Top picks | Streaming | On stop** views.
//! - **Honest qualitative descriptions:** Uses measured accuracy frontiers internally to drop
//!   dominated variants without showing hardware-specific millisecond or CPU claims.
//! - **Clear language capabilities:** Highlights **Multilingual** models vs modular TinyASR
//!   per-language packs (~31 MB each) with keyed animated badges and zero-panic indexing.

use super::{benchmarks, draw_download_progress, start_model_download};
use crate::catalog::{
    DownloadProgress, ModelFamily, ModelSpec, TINYASR_PACKS, WHISPER_LANGS, family_meta,
    find_model, is_lid_installed, is_model_installed, multilingual_badge_label, short_model_name,
    supports_language,
};
use crate::settings::AppSettings;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, hairline, studio_badge, studio_button_id,
    studio_picker_id, studio_row, studio_segment_id, subtle_surface_id,
};
use rust_glass::prelude::*;
use std::collections::HashMap;

pub const VIEW_RECOMMENDED: usize = 0;

const FILTER_TOP_PICKS: usize = 0;
const FILTER_STREAMING: usize = 1;
const FILTER_ON_STOP: usize = 2;

/// Minimum relative error reduction (3%) required for a larger model to earn a frontier step.
const MIN_GAIN_PERCENT: u32 = 97;

const FLEURS_FAMILIES: [&str; 6] = [
    "whisper-tiny-q4",
    "whisper-base-q4",
    "whisper-small-q4",
    "cohere-transcribe-2.0-nano",
    "whisper-large-v3-turbo-q4",
    "cohere-transcribe-2.0-q4",
];

#[derive(Default)]
pub struct ModelGuide {
    /// `0` = Recommended guided picker, `1` = Full catalog.
    pub view: usize,
    language_idx: Option<usize>,
    /// `0` = Fixed language, `1` = Auto switch across installed languages.
    switching: usize,
    /// `0` = Top picks, `1` = Streaming, `2` = On stop.
    filter: usize,
}

#[derive(Clone, Debug)]
struct GuideStep {
    spec: &'static ModelSpec,
    role: &'static str,
    title: String,
    summary: String,
}

fn pack_for(code: &str) -> Option<&'static ModelSpec> {
    TINYASR_PACKS.iter().find(|p| p.lang_codes.contains(&code))
}

fn model_opt(id: &str) -> Option<&'static ModelSpec> {
    find_model(id)
}

fn step_title(spec: &'static ModelSpec) -> String {
    match spec.id {
        "parakeet-tdt-ctc-110m-q4" => "Parakeet 110M · Q4".into(),
        "canary-180m-flash" => "Canary 180M Flash · Q4".into(),
        _ if spec.family == ModelFamily::TinyAsr => {
            format!("TinyASR · {}", spec.short_chip)
        }
        _ => short_model_name(spec.id),
    }
}

fn speed_phrase(spec: &'static ModelSpec) -> &'static str {
    if spec.streaming {
        return "Live typing as you speak";
    }
    match benchmarks::speed(spec.id) {
        Some(v) if v >= 1800 => "Very fast on stop",
        Some(v) if v >= 900 => "Fast on stop",
        Some(v) if v >= 450 => "Moderate wait on stop",
        Some(_) => "Slower on stop",
        None => "Transcribes when you stop",
    }
}

fn quality_summary(spec: &'static ModelSpec, role: &'static str) -> String {
    if spec.family == ModelFamily::TinyAsr {
        return "Lightweight live typing with vocabulary hints · add extra ~31 MB packs for more languages."
            .into();
    }
    let speed = speed_phrase(spec);
    let extra = if spec.streaming {
        " · higher accuracy live model"
    } else if role == "Best accuracy" || role == "Highest accuracy" {
        " · highest accuracy for this language"
    } else if role == "Balanced" {
        " · strong balance of speed and accuracy"
    } else {
        " · compact offline batch model"
    };
    format!("{speed}{extra}.")
}

fn frontier_by_size(mut points: Vec<(&'static ModelSpec, u16)>) -> Vec<(&'static ModelSpec, u16)> {
    points.sort_by_key(|(m, err)| (m.download_bytes, *err));
    let mut best = u16::MAX;
    points.retain(|&(_, err)| {
        if err == 0 || u32::from(err) * 100 > u32::from(best) * MIN_GAIN_PERCENT {
            return false;
        }
        best = err;
        true
    });
    points
}

fn fleurs_points(lang: &str, scores: &[u16; 7]) -> Vec<(&'static ModelSpec, u16)> {
    FLEURS_FAMILIES
        .iter()
        .zip(&scores[1..])
        .filter_map(|(id, &score)| model_opt(id).map(|m| (m, score)))
        .filter(|(m, _)| supports_language(m, lang))
        .collect()
}

fn ranked_steps(points: Vec<(&'static ModelSpec, u16)>, compact_picks: bool) -> Vec<GuideStep> {
    let pts = frontier_by_size(points);
    let count = pts.len();
    let mut out = Vec::new();
    for (i, (m, _)) in pts.into_iter().enumerate() {
        if compact_picks && count > 3 && i != 0 && i != count / 2 && i != count - 1 {
            continue;
        }
        let role = if count == 1 {
            "Recommended"
        } else if i == 0 {
            if m.streaming {
                "Fastest · Live"
            } else {
                "Fastest"
            }
        } else if i == count - 1 {
            "Highest accuracy"
        } else if compact_picks || i == count / 2 {
            "Balanced"
        } else {
            "Step up"
        };
        out.push(GuideStep {
            spec: m,
            role,
            title: step_title(m),
            summary: quality_summary(m, role),
        });
    }
    out
}

fn build_recommendations(lang: &str, filter: usize) -> (&'static str, Vec<GuideStep>) {
    let tiny = pack_for(lang);

    if lang == "en" && filter == FILTER_TOP_PICKS {
        let mut steps = Vec::new();
        for (id, role, summary) in [
            (
                "tinyasr-en",
                "Fastest · Live",
                "Instant live typing with vocabulary hints · add extra ~31 MB packs for more languages.",
            ),
            (
                "parakeet-tdt-ctc-110m-q4",
                "Balanced",
                "Very fast on stop with noticeably stronger everyday accuracy.",
            ),
            (
                "canary-180m-flash",
                "Highest accuracy",
                "Stronger accuracy for complex phrasing · slightly longer pause on stop.",
            ),
        ] {
            if let Some(m) = model_opt(id) {
                steps.push(GuideStep {
                    spec: m,
                    role,
                    title: step_title(m),
                    summary: summary.into(),
                });
            }
        }
        return (
            "Top three English picks ordered from fastest live response to highest accuracy.",
            steps,
        );
    }

    if lang == "en" {
        let want_live = filter == FILTER_STREAMING;
        let pts: Vec<_> = benchmarks::ENGLISH_GGUF
            .iter()
            .filter_map(|&(id, score)| model_opt(id).map(|m| (m, score)))
            .filter(|(m, _)| m.streaming == want_live && supports_language(m, lang))
            .collect();
        let mut steps = ranked_steps(pts, false);
        if want_live && let Some(m) = model_opt("tinyasr-en") {
            steps.insert(
                0,
                GuideStep {
                    spec: m,
                    role: "Start here",
                    title: step_title(m),
                    summary: quality_summary(m, "Start here"),
                },
            );
        }
        let caption = if want_live {
            "English streaming models ordered from lightest to highest accuracy."
        } else {
            "English batch models (transcribe on stop) ordered from fastest to highest accuracy."
        };
        return (caption, steps);
    }

    if filter == FILTER_STREAMING {
        let mut steps = Vec::new();
        if let Some(pack) = tiny {
            steps.push(GuideStep {
                spec: pack,
                role: "Start here",
                title: step_title(pack),
                summary: quality_summary(pack, "Start here"),
            });
        }
        if let Some(nemo) = model_opt("nemotron-3.5-asr-streaming-0.6b")
            && supports_language(nemo, lang)
        {
            steps.push(GuideStep {
                spec: nemo,
                role: "Multilingual live",
                title: step_title(nemo),
                summary: "Larger multilingual streaming model · works best with Fixed language selected."
                    .into(),
            });
        }
        let caption = if steps.is_empty() {
            "No streaming model is available for this language yet — switch to On stop for offline batch models."
        } else {
            "Live streaming options for this language."
        };
        return (caption, steps);
    }

    let compact = filter == FILTER_TOP_PICKS;
    if let Some((_, scores)) = benchmarks::fleurs(lang) {
        let mut pts = fleurs_points(lang, &scores);
        if compact && let Some(pack) = tiny {
            pts.push((pack, scores[0]));
        }
        let steps = ranked_steps(pts, compact);
        if !steps.is_empty() {
            let caption = if compact {
                "Recommended models for this language ordered from lightest to highest accuracy."
            } else {
                "Batch models (transcribe on stop) for this language ordered by accuracy tier."
            };
            return (caption, steps);
        }
    }

    let mut steps = Vec::new();
    if compact && let Some(pack) = tiny {
        steps.push(GuideStep {
            spec: pack,
            role: "Live",
            title: step_title(pack),
            summary: quality_summary(pack, "Live"),
        });
    }
    for (id, role, desc) in [
        (
            "whisper-tiny-q4",
            "Fastest",
            "Smallest offline batch model for this language.",
        ),
        (
            "whisper-small-q4",
            "Balanced",
            "Stronger accuracy with a moderate wait on stop.",
        ),
        (
            "whisper-large-v3-turbo-q4",
            "Highest accuracy",
            "Best general multilingual accuracy · larger download.",
        ),
    ] {
        if let Some(m) = model_opt(id)
            && supports_language(m, lang)
        {
            steps.push(GuideStep {
                spec: m,
                role,
                title: step_title(m),
                summary: desc.into(),
            });
        }
    }
    (
        "Compatible models for this language ordered from lightest to largest.",
        steps,
    )
}

fn choice_needs_gguf_reset(spec: &'static ModelSpec, lang: &str, auto_mode: bool, s: &AppSettings) -> bool {
    let meta = family_meta(spec.family);
    (meta.supports_translate && s.gguf.translate_to_english)
        || (meta.supports_language_pin
            && !matches!(s.gguf.language.as_str(), "auto" | "")
            && (s.gguf.language != lang || auto_mode))
}

fn choice_is_active(spec: &'static ModelSpec, lang: &str, auto_mode: bool, s: &AppSettings) -> bool {
    s.active_model_id == spec.id
        && s.primary_language(spec) == lang
        && s.auto_bilingual_en_ar == auto_mode
        && !choice_needs_gguf_reset(spec, lang, auto_mode, s)
}

fn apply_choice(spec: &'static ModelSpec, lang: &str, auto_mode: bool, s: &mut AppSettings) {
    s.select_model(spec.id);
    s.auto_bilingual_en_ar = auto_mode;
    s.guided_language = lang.to_string();
    if choice_needs_gguf_reset(spec, lang, auto_mode, s) {
        s.gguf.language = "auto".into();
        if family_meta(spec.family).supports_translate {
            s.gguf.translate_to_english = false;
        }
    }
}

pub fn show(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    progress_map: &HashMap<String, DownloadProgress>,
    lid_candidates: &[&'static str],
    auto_ready: bool,
) -> bool {
    let mut dirty = false;
    let languages = WHISPER_LANGS.get(1..).unwrap_or(&[]);
    if languages.is_empty() {
        return false;
    }

    let default_idx = languages
        .iter()
        .position(|&(c, _)| c == "en")
        .unwrap_or(0);

    let lang_idx = *app.model_guide.language_idx.get_or_insert_with(|| {
        let code = find_model(&settings.active_model_id)
            .map(|m| settings.primary_language(m))
            .unwrap_or("en");
        app.model_guide.switching = if settings.auto_bilingual_en_ar { 1 } else { 0 };
        languages
            .iter()
            .position(|&(c, _)| c == code)
            .unwrap_or(default_idx)
    });
    let mut sel_lang = lang_idx.min(languages.len() - 1);
    let mut switching = app.model_guide.switching.min(1);
    let mut filter = app.model_guide.filter.min(2);

    // 1. Controls Bar: Language + Fixed / Auto + Top picks / Streaming / On stop
    subtle_surface_id(ui, "guide-controls-card", vec2(15.0, 12.0), |ui| {
        ui.spacing = 8.0;
        let card_w = ui.available_width();
        let wide = card_w >= 760.0;
        let labels: Vec<&str> = languages.iter().map(|&(_, name)| name).collect();

        if wide {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 10.0;
                ui.styled_text(
                    "Language",
                    TextStyle::new(11.8).weight(Weight::Medium),
                    ui.surface.secondary_color(),
                );
                studio_picker_id(ui, "guide-lang-pick", &mut sel_lang, &labels, 168.0);
                studio_segment_id(
                    ui,
                    "guide-switch-seg",
                    &mut switching,
                    &["Fixed", "Auto"],
                    136.0,
                );
                ui.spacer();
                studio_segment_id(
                    ui,
                    "guide-filter-seg",
                    &mut filter,
                    &["Top picks", "Streaming", "On stop"],
                    246.0,
                );
            });
        } else {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                studio_picker_id(ui, "guide-lang-pick", &mut sel_lang, &labels, 160.0);
                studio_segment_id(
                    ui,
                    "guide-switch-seg",
                    &mut switching,
                    &["Fixed", "Auto"],
                    132.0,
                );
                ui.spacer();
            });
            studio_row(ui, 30.0, |ui| {
                studio_segment_id(
                    ui,
                    "guide-filter-seg",
                    &mut filter,
                    &["Top picks", "Streaming", "On stop"],
                    246.0,
                );
                ui.spacer();
            });
        }

        let mode_hint = if switching == 1 {
            if auto_ready {
                let langs = lid_candidates
                    .iter()
                    .take(6)
                    .map(|c| c.to_uppercase())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let more = if lid_candidates.len() > 6 {
                    format!(" +{}", lid_candidates.len() - 6)
                } else {
                    String::new()
                };
                format!("Auto switches across your installed languages ({langs}{more}).")
            } else if is_lid_installed(&app.core.paths) {
                "Auto switches once 2+ languages are installed (download another TinyASR pack or a multilingual model)."
                    .into()
            } else {
                "Auto detects spoken language across installed packs (TinyLID 4 MB downloads automatically)."
                    .into()
            }
        } else {
            let lang_name = languages.get(sel_lang).map(|&(_, n)| n).unwrap_or("English");
            format!("Fixed locks dictation to {lang_name} so accents and loanwords never trigger accidental switches.")
        };
        ui.styled_text(
            &mode_hint,
            TextStyle::new(11.0).wrap(card_w.max(220.0)),
            ui.surface.secondary_color().fade(0.68),
        );
    });

    app.model_guide.language_idx = Some(sel_lang);
    app.model_guide.switching = switching;
    app.model_guide.filter = filter;

    let selected_code = languages.get(sel_lang).map(|&(c, _)| c).unwrap_or("en");
    let auto_mode = switching == 1;
    let (caption, steps) = build_recommendations(selected_code, filter);

    ui.space(2.0);
    ui.styled_text(
        caption,
        TextStyle::new(11.3).wrap(ui.available_width().max(220.0)),
        ui.surface.secondary_color().fade(0.72),
    );

    if steps.is_empty() {
        subtle_surface_id(ui, "guide-empty-card", vec2(15.0, 13.0), |ui| {
            studio_row(ui, 30.0, |ui| {
                ui.styled_text(
                    "No streaming model matches this language — try On stop for offline batch models.",
                    TextStyle::new(12.0),
                    ui.surface.secondary_color(),
                );
                ui.spacer();
                if studio_button_id(ui, "guide-jump-batch", "Show On stop", MurmurBtn::Quiet, 112.0)
                    .clicked()
                {
                    app.model_guide.filter = FILTER_ON_STOP;
                }
            });
        });
        return dirty;
    }

    // 2. Frontier Model Recommendation Cards
    subtle_surface_id(ui, "guide-list-card", vec2(15.0, 10.0), |ui| {
        ui.spacing = 8.0;
        let card_w = ui.available_width();
        let accent = ui.ctx.theme.accent;
        let secondary = accent_secondary(ui.ctx);
        let neutral = ui.surface.secondary_color();

        for (idx, step) in steps.iter().enumerate() {
            if idx > 0 {
                hairline(ui);
            }
            let installed = is_model_installed(&app.core.paths, step.spec.id);
            let active = installed && choice_is_active(step.spec, selected_code, auto_mode, settings);
            let prog = progress_map.get(step.spec.id);
            let busy = prog.is_some_and(|p| p.error.is_none());

            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                ui.styled_text(
                    &step.title,
                    TextStyle::new(13.2).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                studio_badge(ui, step.role, accent);
                studio_badge(
                    ui,
                    if step.spec.streaming { "Live" } else { "On stop" },
                    if step.spec.streaming { secondary } else { neutral },
                );
                if let Some(multi) = multilingual_badge_label(step.spec) {
                    studio_badge(ui, &multi, secondary);
                } else if step.spec.family == ModelFamily::TinyAsr {
                    studio_badge(ui, "Per-lang pack", neutral);
                }

                ui.spacer();

                ui.styled_text(
                    step.spec.size_badge,
                    TextStyle::new(11.3),
                    ui.surface.secondary_color().fade(0.72),
                );

                if active {
                    ui.styled_text(
                        "Active",
                        TextStyle::new(11.8).weight(Weight::Semibold),
                        secondary,
                    );
                } else if installed {
                    if studio_button_id(
                        ui,
                        ("guide-use", step.spec.id),
                        "Use",
                        MurmurBtn::Primary,
                        72.0,
                    )
                    .clicked()
                    {
                        apply_choice(step.spec, selected_code, auto_mode, settings);
                        dirty = true;
                        ui.ctx.toast(
                            Some(Icon::Check),
                            format!("Active: {}", step.title),
                        );
                    }
                } else if !busy {
                    let dl_lbl = if prog.is_some() { "Retry" } else { "Download" };
                    if studio_button_id(
                        ui,
                        ("guide-dl", step.spec.id),
                        dl_lbl,
                        MurmurBtn::Quiet,
                        92.0,
                    )
                    .clicked()
                    {
                        start_model_download(app, step.spec.id);
                    }
                }
            });

            ui.styled_text(
                &step.summary,
                TextStyle::new(11.0).wrap(card_w.max(220.0)),
                ui.surface.secondary_color().fade(0.66),
            );

            if let Some(p) = prog {
                draw_download_progress(ui, app, step.spec.id, step.spec.name, p);
            }
        }
    });

    dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_and_filter_is_compatible_and_panic_free() {
        for &(code, _) in &WHISPER_LANGS[1..] {
            for filter in [FILTER_TOP_PICKS, FILTER_STREAMING, FILTER_ON_STOP] {
                let (_, steps) = build_recommendations(code, filter);
                assert!(filter == FILTER_STREAMING || !steps.is_empty(), "{code}");
                for s in steps {
                    assert!(
                        supports_language(s.spec, code),
                        "Model {} does not support {code}",
                        s.spec.id
                    );
                    assert!(
                        filter == FILTER_TOP_PICKS
                            || s.spec.streaming == (filter == FILTER_STREAMING),
                        "Wrong streaming class for {} under filter {filter}",
                        s.spec.id
                    );
                    // Ensure no hardware-specific ms or CPU claims leak into user copy
                    assert!(!s.summary.contains("ms"), "{}", s.summary);
                    assert!(!s.summary.contains("Ryzen"), "{}", s.summary);
                }
            }
        }
    }

    #[test]
    fn english_and_arabic_recommendations_follow_frontier() {
        let en_ids: Vec<_> = build_recommendations("en", FILTER_TOP_PICKS)
            .1
            .into_iter()
            .map(|s| s.spec.id)
            .collect();
        assert_eq!(
            en_ids,
            ["tinyasr-en", "parakeet-tdt-ctc-110m-q4", "canary-180m-flash"]
        );

        let ar_ids: Vec<_> = build_recommendations("ar", FILTER_TOP_PICKS)
            .1
            .into_iter()
            .map(|s| s.spec.id)
            .collect();
        assert_eq!(
            ar_ids,
            ["tinyasr-ar", "cohere-transcribe-2.0-nano", "cohere-transcribe-2.0-q4"]
        );
    }

    #[test]
    fn apply_choice_sets_fixed_vs_auto_and_guided_language() {
        let mut s = AppSettings::default();
        let cohere = find_model("cohere-transcribe-2.0-nano").unwrap();
        apply_choice(cohere, "ar", false, &mut s);
        assert_eq!(s.active_model_id, cohere.id);
        assert_eq!(s.primary_language(cohere), "ar");
        assert!(!s.auto_bilingual_en_ar);
        assert!(choice_is_active(cohere, "ar", false, &s));
        assert!(!choice_is_active(cohere, "ar", true, &s));

        apply_choice(cohere, "ar", true, &mut s);
        assert!(s.auto_bilingual_en_ar);
        assert!(choice_is_active(cohere, "ar", true, &s));
    }
}
