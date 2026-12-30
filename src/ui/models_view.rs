//! Unified Open-Source Speech Model Manager — Responsive Centered & Multi-Column Studio Layout.
//!
//! - **Centered `1320 px` Workspace:** Prevents cards from stretching across ultrawide/maximized screens.
//! - **Responsive 2-Column Grids (`>= 960 px`):** Places BYOM + OpenAI API side-by-side and arranges
//!   all 6 GGUF families in a balanced 2-column matrix when maximized.
//! - **Zero Per-Frame Disk I/O:** Scans `Data/models/custom/` only on page entry or explicit actions.
//! - **Aligned 30 px Controls:** Consistent chamfered inputs, pickers, segments, and zero-glitch rows.

mod guide;
pub use guide::ModelGuide;
use guide::{draw_guide, listing};

use crate::catalog::{
    COMPANIONS_ID, ModelFamily, ModelImport, copy_model_into_custom_dir, custom_models_dir,
    discover_dropped_custom_models, family_meta, find_model, installed_in_family,
    is_custom_model_installed, is_lid_installed, is_model_installed, is_murmur_copy,
    models_in_family, portable_model_path, resolve_custom_model_path, unique_custom_id,
};
use crate::portable::format_bytes;
use crate::settings::{ApiEndpointConfig, AppSettings, CustomModelEntry};
use crate::ui::{
    ConfirmOutcome, MurmurApp, MurmurBtn, accent_secondary, active_palette, anim_tuning,
    centered_workspace, hairline, micro_section_label, murmur_button, murmur_button_min_w,
    pref_row, spawn_pick_local_model_dialog, studio_badge, studio_button_id, studio_collapsible,
    studio_confirm_bar, studio_password_input, studio_picker_id, studio_row, studio_segment_id,
    studio_slider_id, studio_text_input, studio_toggle_id, subtle_surface_id,
};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    centered_workspace(ui, 1320.0, |ui| show_inner(app, ui));
}

fn show_inner(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut settings_dirty = false;
    let mut slider_changed = false;
    let progress_map = app.core.downloads.progress_snapshot();
    let loaded_summary = app.core.engines.loaded_summary();
    let has_any_ready_model = app.core.engines.effective_model_id(&settings).is_some();
    if has_any_ready_model {
        app.show_no_model_banner = false;
    }
    let dark = ui.ctx.theme.dark;

    // Consume any file chosen via the native Windows file picker (`Browse .gguf / .tzf`)!
    let picked = app.picked_model_path.lock().take();
    if let Some(picked) = picked {
        settings_dirty |=
            import_model(app, ui, &mut settings, &picked.to_string_lossy()).unwrap_or(false);
    }
    let finished = {
        let mut state = app.model_import.lock();
        match *state {
            ModelImport::Done(_) | ModelImport::Failed(_) => std::mem::take(&mut *state),
            _ => ModelImport::Idle,
        }
    };
    match finished {
        ModelImport::Done(file) => settings_dirty |= finish_import(app, ui, &mut settings, &file),
        ModelImport::Failed(e) => ui
            .ctx
            .toast(Some(Icon::Warning), format!("Import failed: {e}")),
        _ => {}
    }

    // Scan `Data/models/custom/` only on page entry or explicit refresh (ZERO per-frame disk I/O!).
    if !app.custom_models_scanned {
        app.custom_models_scanned = true;
        let discovered = discover_dropped_custom_models(&app.core.paths, &settings.custom_models);
        if !discovered.is_empty() {
            for item in discovered {
                settings.custom_models.push(item);
            }
            settings_dirty = true;
        }
    }

    // 0. Actionable No-Model Banner when no speech model is installed yet
    let show_missing_banner = !has_any_ready_model || app.show_no_model_banner;
    studio_collapsible(ui, "models-missing-banner", show_missing_banner, |ui| {
        subtle_surface_id(ui, "models-missing-card", vec2(15.0, 11.0), |ui| {
            ui.spacing = 6.0;
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 10.0;
                let dot = ui.allocate_fixed(vec2(8.0, 8.0));
                ui.painter()
                    .fill(dot, Corner::Capsule, Color::hex(0xF59E0B));
                ui.styled_text(
                    "Choose a model to start dictating.",
                    TextStyle::new(12.4).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.spacer();
                let busy_en = progress_map.contains_key("tinyasr-en");
                if !busy_en
                    && studio_button_id(
                        ui,
                        "quick-dl-tiny-en",
                        "Download TinyASR EN (31 MB)",
                        MurmurBtn::Primary,
                        192.0,
                    )
                    .clicked()
                {
                    let core = Arc::clone(&app.core);
                    app.core.downloads.start_download(
                        "tinyasr-en",
                        Arc::new(move |msg| {
                            if let Some(m) = msg {
                                core.set_notice(m, false);
                            } else {
                                core.wake_ui();
                            }
                        }),
                    );
                }
            });
            ui.styled_text(
                "Tip: TinyASR downloads small per-language packs (~31 MB each). Single-file multilingual families (Parakeet v3, Cohere, Canary, Nemotron, Whisper) include their listed languages natively without extra packs.",
                TextStyle::new(11.0).wrap(ui.available_width().max(220.0)),
                ui.surface.secondary_color().fade(0.68),
            );
        });
    });

    studio_row(ui, 32.0, |ui| {
        let width = ui.available_width();
        studio_segment_id(
            ui,
            "models-view-mode",
            &mut app.model_guide.view,
            &["Recommended", "Full catalog"],
            264.0,
        );
        ui.spacer();
        if let Some(id) = app.core.engines.effective_model_id(&settings) {
            let spec = find_model(&id);
            let display = match spec {
                Some(m) if m.family == ModelFamily::TinyAsr => "TinyASR".to_string(),
                _ => app.core.engines.display_name(&settings, &id),
            };
            let name = if settings.auto_bilingual_en_ar {
                format!("{display} · Auto")
            } else if let Some(m) = spec
                && (m.family == ModelFamily::TinyAsr || !settings.guided_language.is_empty())
            {
                format!(
                    "{display} · {}",
                    settings.primary_language(m).to_uppercase()
                )
            } else {
                display
            };
            ui.styled_text(
                &format!("Using {name}"),
                TextStyle::new(11.5).truncate((width - 290.0).max(100.0)),
                accent_secondary(ui.ctx),
            );
        }
    });

    if app.model_guide.view == 0 {
        settings_dirty |= draw_guide(app, ui, &mut settings, &progress_map);
    }
    let lid_candidates = app.core.engines.installed_lid_candidates(&settings);
    let auto_ready = app.core.engines.bilingual_auto_ready(&settings);
    let lid_installed = is_lid_installed(&app.core.paths);
    let primary_code = find_model(&settings.active_model_id)
        .filter(|m| is_model_installed(&app.core.paths, m.id))
        .map(|m| settings.primary_language(m))
        .unwrap_or("en");

    // 1. Read-only language switching status and RAM row
    subtle_surface_id(ui, "models-lid-bar", vec2(15.0, 11.0), |ui| {
        ui.spacing = 8.0;
        studio_row(ui, 28.0, |ui| {
            ui.spacing = 10.0;
            let dot_r = ui.allocate_fixed(vec2(7.0, 7.0));
            let ready = !settings.auto_bilingual_en_ar || auto_ready;
            let dot_col = if ready {
                accent_secondary(ui.ctx)
            } else {
                ui.surface.secondary_color().fade(0.45)
            };
            ui.painter().fill(dot_r, Corner::Capsule, dot_col);
            ui.styled_text(
                "Language switching",
                TextStyle::new(13.0).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            let status_txt = if !settings.auto_bilingual_en_ar {
                format!("Fixed · {}", primary_code.to_uppercase())
            } else if !lid_installed {
                "Auto · TinyLID not installed".to_string()
            } else if lid_candidates.len() < 2 {
                format!(
                    "Auto · only {} installed so far",
                    primary_code.to_uppercase()
                )
            } else {
                let langs = lid_candidates
                    .iter()
                    .take(6)
                    .map(|s| s.to_uppercase())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let suffix = if lid_candidates.len() > 6 {
                    format!(" +{}", lid_candidates.len() - 6)
                } else {
                    String::new()
                };
                format!(
                    "Auto · {langs}{suffix} · fallback {}",
                    primary_code.to_uppercase()
                )
            };
            let remaining = ui.available_width();
            ui.styled_text(
                &status_txt,
                TextStyle::new(11.5).truncate((remaining - 360.0).max(120.0)),
                ui.surface.secondary_color().fade(0.78),
            );
            ui.spacer();

            if let Some(ref loaded) = loaded_summary {
                ui.styled_text(
                    &format!("In RAM: {loaded}"),
                    TextStyle::new(11.4).truncate(170.0),
                    ui.surface.secondary_color().fade(0.75),
                );
                if studio_button_id(ui, "models-unload", "Unload", MurmurBtn::Quiet, 62.0).clicked()
                {
                    app.core.engines.unload_all();
                    ui.ctx.toast(Some(Icon::Check), "Unloaded models from RAM");
                }
            } else {
                ui.styled_text(
                    "Loads on demand",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color().fade(0.58),
                );
            }
        });
    });

    if app.model_guide.view == 1 {
        studio_row(ui, 30.0, |ui| {
            ui.caption("Automatic language switching");
            settings_dirty |=
                studio_toggle_id(ui, "models-auto-lid", &mut settings.auto_bilingual_en_ar);
            if settings.auto_bilingual_en_ar {
                ui.caption(&format!(
                    "Confidence {:.0}%",
                    settings.lid_arabic_threshold * 100.0
                ));
                slider_changed = studio_slider_id(
                    ui,
                    "lid-thresh-sl",
                    &mut settings.lid_arabic_threshold,
                    0.45..=0.85,
                    156.0,
                    ui.ctx.theme.accent,
                );
            }
        });
        settings_dirty |= draw_catalog(app, ui, &mut settings, &progress_map, dark);
    }

    if settings_dirty {
        *app.core.settings.lock() = settings;
        app.core.save_settings();
        app.sync_tray_menu_state();
    } else if slider_changed {
        *app.core.settings.lock() = settings;
        app.schedule_debounced_save(ui.ctx.time);
    }
}

fn draw_catalog(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    progress_map: &HashMap<String, crate::catalog::DownloadProgress>,
    dark: bool,
) -> bool {
    let mut settings_dirty = false;
    ui.space(2.0);
    micro_section_label(ui, "TinyASR · Modular Streaming Engine & Language Packs");

    // 2. TinyASR Primary Family Card
    if draw_family_card(app, ui, ModelFamily::TinyAsr, settings, progress_map, dark) {
        settings_dirty = true;
    }

    let two_col = ui.available_width() >= 960.0;

    // 3. Bring Your Own Model & OpenAI-Compatible API (side-by-side on wide/maximized windows!)
    ui.space(2.0);
    micro_section_label(ui, "Local Custom Weights & OpenAI-Compatible API");
    if two_col {
        ui.grid(2, 12.0, |ui, col| {
            if col == 0 {
                if draw_custom_models_card(app, ui, settings, dark) {
                    settings_dirty = true;
                }
            } else if draw_api_endpoints_card(app, ui, settings, dark) {
                settings_dirty = true;
            }
        });
    } else {
        if draw_custom_models_card(app, ui, settings, dark) {
            settings_dirty = true;
        }
        if draw_api_endpoints_card(app, ui, settings, dark) {
            settings_dirty = true;
        }
    }

    // 4. All 6 GGUF Engine Families — balanced 2-column grid when wide/maximized!
    ui.space(2.0);
    micro_section_label(
        ui,
        "GGUF Engine Families · Variants, Quantizations & Options",
    );
    let hidden = crate::catalog::all_models()
        .filter(|m| listing(m.id).is_none() && !is_model_installed(&app.core.paths, m.id))
        .count();
    if hidden > 0 || app.model_guide.show_all {
        studio_row(ui, 28.0, |ui| {
            let text = if app.model_guide.show_all {
                "Showing every variant, including ones a smaller or faster listed model beats."
                    .to_string()
            } else {
                format!(
                    "Frontier only · {hidden} variants hidden because a smaller or faster model \
                     scores better. Installed models always stay listed."
                )
            };
            ui.styled_text(
                &text,
                TextStyle::new(11.3).truncate((ui.available_width() - 110.0).max(120.0)),
                ui.surface.secondary_color().fade(0.8),
            );
            ui.spacer();
            let label = if app.model_guide.show_all {
                "Frontier only"
            } else {
                "Show all"
            };
            if studio_button_id(ui, "catalog-show-all", label, MurmurBtn::Quiet, 96.0).clicked() {
                app.model_guide.show_all = !app.model_guide.show_all;
                app.family_pickers = Default::default();
            }
        });
    }

    if two_col {
        ui.grid(2, 12.0, |ui, col| {
            ui.spacing = 10.0;
            for (idx, &family) in ModelFamily::GGUF_FAMILIES.iter().enumerate() {
                if idx % 2 != col {
                    continue;
                }
                if draw_family_card(app, ui, family, settings, progress_map, dark) {
                    settings_dirty = true;
                }
            }
        });
    } else {
        for &family in ModelFamily::GGUF_FAMILIES {
            if draw_family_card(app, ui, family, settings, progress_map, dark) {
                settings_dirty = true;
            }
        }
    }

    settings_dirty
}

/// Shared modular engine-family card used by TinyASR AND every GGUF family.
fn draw_family_card(
    app: &mut MurmurApp,
    ui: &mut Ui,
    family: ModelFamily,
    settings: &mut AppSettings,
    progress_map: &HashMap<String, crate::catalog::DownloadProgress>,
    dark: bool,
) -> bool {
    let meta = family_meta(family);
    let fam_idx = family.index();
    let all_in_family = models_in_family(family);
    let installed = installed_in_family(&app.core.paths, family);
    let active_spec = find_model(&settings.active_model_id);
    let family_is_active = active_spec.map(|s| s.family == family).unwrap_or(false)
        && is_model_installed(&app.core.paths, &settings.active_model_id);
    let any_downloading = all_in_family
        .iter()
        .any(|m| progress_map.contains_key(m.id));
    let available: Vec<&'static crate::catalog::ModelSpec> = all_in_family
        .iter()
        .copied()
        .filter(|m| {
            !is_model_installed(&app.core.paths, m.id)
                && (app.model_guide.show_all || listing(m.id).is_some())
        })
        .collect();

    let expanded = app.family_expanded[fam_idx]
        .unwrap_or(family == ModelFamily::TinyAsr || !installed.is_empty() || any_downloading);

    let mut dirty = false;
    let mut toggle_expand = false;

    subtle_surface_id(ui, ("models-fam-card", fam_idx), vec2(14.0, 11.0), |ui| {
        ui.spacing = 8.0;
        let card_w = ui.available_width();
        let compact_card = card_w < 680.0;

        // Header Row (status dot + name + concise subtitle/hover tooltip + Active/Use + Options)
        studio_row(ui, 30.0, |ui| {
            ui.spacing = 8.0;

            let dot_r = ui.allocate_fixed(vec2(8.0, 8.0));
            let accent = ui.ctx.theme.accent;
            let ring_col = ui.surface.secondary_color().fade(0.4);
            {
                let mut p = ui.painter();
                if family_is_active {
                    let col = Color::hex(0x34D399);
                    p.shadow(dot_r.expand(2.5), Corner::Capsule, 6.0, col.alpha(0.6));
                    p.fill(dot_r, Corner::Capsule, col);
                } else if !installed.is_empty() {
                    p.fill(dot_r, Corner::Capsule, accent.alpha(0.65));
                } else {
                    p.stroke(dot_r, Corner::Capsule, 1.2, ring_col);
                }
            }

            let name_style = TextStyle::new(13.2).weight(Weight::Semibold);
            let name_layout = ui.layout_text(meta.name, &name_style);
            let name_rect = ui.allocate_fixed(vec2(name_layout.size.x + 2.0, 22.0));
            let tip_id = ui.make_id(("fam-tip", fam_idx));
            let nr = ui.interact(tip_id, name_rect, Sense::Hover);
            if nr.hovered {
                let tip = format!("{} — {}", meta.tagline, meta.description);
                tooltip(ui.ctx, tip_id, name_rect, &tip);
            }
            let ntr = Rect::from_min_size(
                vec2(
                    name_rect.min.x,
                    name_rect.center().y - name_layout.size.y * 0.5,
                ),
                name_layout.size,
            );
            let text_col = ui.surface.text_color();
            ui.painter().text_centered(ntr, &name_layout, text_col, 1.0);

            // The active variant can differ from the first model in this family.
            let badge = (!compact_card)
                .then(|| {
                    active_spec
                        .filter(|_| family_is_active)
                        .or_else(|| installed.first().copied())
                        .or_else(|| available.get(app.family_pickers[fam_idx]).copied())
                        .or_else(|| available.first().copied())
                        .map(crate::catalog::language_coverage)
                })
                .flatten();
            let count = installed.len() + available.len();
            let noun = if family == ModelFamily::TinyAsr {
                "packs"
            } else {
                "variants"
            };
            let header_sub = if compact_card {
                format!("{count} {noun} · {}", meta.size_range)
            } else {
                format!("{} · {count} {noun} ({})", meta.tagline, meta.size_range)
            };
            let badge_w = if badge.is_some() { 184.0 } else { 0.0 };
            let sub_max_w = (card_w - name_layout.size.x - 196.0 - badge_w).max(60.0);
            ui.styled_text(
                &header_sub,
                TextStyle::new(11.0).truncate(sub_max_w),
                ui.surface.secondary_color().fade(0.70),
            );

            ui.spacer();

            if family_is_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(11.8).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
            } else if let Some(first) = installed.first()
                && studio_button_id(ui, ("family-use", fam_idx), "Use", MurmurBtn::Primary, 58.0)
                    .clicked()
            {
                settings.select_model(first.id);
                dirty = true;
                ui.ctx.toast(
                    Some(Icon::Check),
                    format!("Active: {} ({})", meta.name, first.short_chip),
                );
            }

            if let Some(label) = &badge {
                studio_badge(ui, label, accent_secondary(ui.ctx));
            }
            let exp_lbl = if expanded {
                "Options ▴"
            } else {
                "Options ▾"
            };
            if studio_button_id(
                ui,
                ("family-options", fam_idx),
                exp_lbl,
                MurmurBtn::Quiet,
                88.0,
            )
            .clicked()
            {
                toggle_expand = true;
            }
        });

        if family == ModelFamily::TinyAsr
            && let Some(prog) = progress_map.get(COMPANIONS_ID)
        {
            draw_download_progress(ui, app, COMPANIONS_ID, "TinyLID", prog);
        }

        studio_collapsible(ui, ("models-fam-col", fam_idx), expanded, |ui| {
            if !compact_card {
                ui.styled_text(
                    meta.description,
                    TextStyle::new(11.0).wrap(card_w.max(220.0)),
                    ui.surface.secondary_color().fade(0.64),
                );
            }

            // Installed variant / language chips
            if !installed.is_empty() {
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    for spec in &installed {
                        let is_primary = settings.active_model_id == spec.id;
                        match installed_variant_chip(ui, spec.id, spec.short_chip, is_primary, dark)
                        {
                            ChipAction::Select => {
                                settings.select_model(spec.id);
                                dirty = true;
                                ui.ctx
                                    .toast(Some(Icon::Check), format!("Active: {}", spec.name));
                            }
                            ChipAction::Delete => {
                                app.core.engines.unload_all();
                                if let Err(e) = app.core.downloads.delete_model(spec.id) {
                                    ui.ctx
                                        .toast(Some(Icon::Warning), format!("Delete failed: {e}"));
                                } else {
                                    app.refresh_history();
                                    ui.ctx
                                        .toast(Some(Icon::Trash), format!("Removed {}", spec.name));
                                }
                            }
                            ChipAction::None => {}
                        }
                    }
                });
            }

            // Download dropdown + aligned 30 px Download button
            if !available.is_empty() {
                if app.family_pickers[fam_idx] >= available.len() {
                    app.family_pickers[fam_idx] = 0;
                }
                let labels: Vec<String> = available
                    .iter()
                    .map(|m| {
                        if family == ModelFamily::TinyAsr {
                            format!("{} ({})", m.name, m.size_badge)
                        } else {
                            format!("{}  ·  {}", m.name, m.size_badge)
                        }
                    })
                    .collect();
                let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();

                studio_row(ui, 30.0, |ui| {
                    ui.spacing = 8.0;
                    let chosen = available[app.family_pickers[fam_idx]];

                    let btn_label = if compact_card {
                        format!("Download · {}", chosen.size_badge)
                    } else {
                        format!("Download {} · {}", meta.variant_noun, chosen.size_badge)
                    };
                    let btn_est = (btn_label.len() as f32 * 6.8 + 28.0).clamp(118.0, 220.0);
                    let picker_w = (card_w - btn_est - 12.0).clamp(180.0, 440.0);
                    studio_picker_id(
                        ui,
                        ("fam-pick", fam_idx),
                        &mut app.family_pickers[fam_idx],
                        &refs,
                        picker_w,
                    );
                    let chosen = available[app.family_pickers[fam_idx]];
                    if !progress_map.contains_key(chosen.id)
                        && studio_button_id(
                            ui,
                            ("download-family", fam_idx),
                            &btn_label,
                            MurmurBtn::Quiet,
                            btn_est,
                        )
                        .clicked()
                    {
                        start_download(app, chosen.id);
                    }
                    ui.spacer();
                });

                let chosen = available[app.family_pickers[fam_idx]];
                let chosen_sub = format!(
                    "{} · {}",
                    listing(chosen.id).unwrap_or("Off frontier · kept for compatibility"),
                    chosen.subtitle
                );
                ui.styled_text(
                    &chosen_sub,
                    TextStyle::new(10.6).truncate(card_w.max(160.0)),
                    ui.surface.secondary_color().fade(0.58),
                );
            }

            // Per-family Engine Runtime Options (2 cols on wide card, 1 col on compact card)
            let mut opt_kinds: Vec<&'static str> = Vec::new();
            if meta.supports_translate {
                opt_kinds.push("task");
            }
            if meta.supports_language_pin && !meta.language_choices.is_empty() {
                opt_kinds.push("lang");
            }
            if meta.supports_transcript_style {
                opt_kinds.push("style");
            }
            if meta.supports_pnc {
                opt_kinds.push("pnc");
            }
            if meta.supports_itn {
                opt_kinds.push("itn");
            }

            if !opt_kinds.is_empty() {
                hairline(ui);
                let opt_cols = if compact_card { 1 } else { 2 };
                ui.grid(opt_cols, 20.0, |ui, col| {
                    ui.spacing = 6.0;
                    for (pos, &opt) in opt_kinds.iter().enumerate() {
                        if pos % opt_cols != col {
                            continue;
                        }
                        match opt {
                            "task" => {
                                pref_row(ui, "Task", |ui| {
                                    let mut task_idx = if settings.gguf.translate_to_english {
                                        1
                                    } else {
                                        0
                                    };
                                    if studio_segment_id(
                                        ui,
                                        ("fam-task", fam_idx),
                                        &mut task_idx,
                                        &["Transcribe", "Translate → EN"],
                                        196.0,
                                    ) {
                                        settings.gguf.translate_to_english = task_idx == 1;
                                        dirty = true;
                                    }
                                });
                            }
                            "lang" => {
                                pref_row(ui, "Spoken language", |ui| {
                                    let labels: Vec<&str> =
                                        meta.language_choices.iter().map(|(_, lbl)| *lbl).collect();
                                    let mut sel = meta
                                        .language_choices
                                        .iter()
                                        .position(|(code, _)| *code == settings.gguf.language)
                                        .unwrap_or(0);
                                    if studio_picker_id(
                                        ui,
                                        ("fam-lang", fam_idx),
                                        &mut sel,
                                        &labels,
                                        172.0,
                                    ) {
                                        settings.gguf.language =
                                            meta.language_choices[sel].0.to_string();
                                        if find_model(&settings.active_model_id)
                                            .is_some_and(|m| m.family == family)
                                        {
                                            settings.guided_language.clear();
                                        }
                                        dirty = true;
                                    }
                                });
                            }
                            "style" => {
                                pref_row(ui, "Transcript style", |ui| {
                                    let mut st_idx =
                                        (settings.gguf.transcript_style as usize).min(2);
                                    if studio_segment_id(
                                        ui,
                                        ("fam-style", fam_idx),
                                        &mut st_idx,
                                        &["Auto", "Verbatim", "Clean"],
                                        184.0,
                                    ) {
                                        settings.gguf.transcript_style = st_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            "pnc" => {
                                pref_row(ui, "Punctuation", |ui| {
                                    let mut pnc_idx =
                                        (settings.gguf.punctuation_mode as usize).min(2);
                                    if studio_segment_id(
                                        ui,
                                        ("fam-pnc", fam_idx),
                                        &mut pnc_idx,
                                        &["Auto", "On", "Off"],
                                        156.0,
                                    ) {
                                        settings.gguf.punctuation_mode = pnc_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            "itn" => {
                                pref_row(ui, "Numbers (ITN)", |ui| {
                                    let mut itn_idx = (settings.gguf.itn_mode as usize).min(2);
                                    if studio_segment_id(
                                        ui,
                                        ("fam-itn", fam_idx),
                                        &mut itn_idx,
                                        &["Auto", "On", "Off"],
                                        156.0,
                                    ) {
                                        settings.gguf.itn_mode = itn_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            _ => {}
                        }
                    }
                });
            }

            for spec in &all_in_family {
                if let Some(prog) = progress_map.get(spec.id) {
                    draw_download_progress(ui, app, spec.id, spec.name, prog);
                }
            }
        });
    });

    if toggle_expand {
        app.family_expanded[fam_idx] = Some(!expanded);
        ui.ctx.request_relayout();
    }

    dirty
}

enum ChipAction {
    None,
    Select,
    Delete,
}

fn installed_variant_chip(
    ui: &mut Ui,
    id_salt: &str,
    label: &str,
    is_primary: bool,
    dark: bool,
) -> ChipAction {
    let style = TextStyle::new(12.0).weight(if is_primary {
        Weight::Semibold
    } else {
        Weight::Medium
    });
    let layout = ui.layout_text(label, &style);
    let rect = ui.allocate_fixed(vec2(layout.size.x + 48.0, 28.0));
    let id = ui.make_id(("inst-var", id_salt));

    let del_r = Rect::from_center_size(vec2(rect.max.x - 14.0, rect.center().y), vec2(20.0, 20.0));
    let del_resp = ui.interact(id.with("del"), del_r, Sense::Click);
    let body_r = Rect {
        min: rect.min,
        max: vec2(del_r.min.x - 2.0, rect.max.y),
    };
    let body_resp = ui.interact(id.with("sel"), body_r, Sense::Click);

    if body_resp.hovered || del_resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let bh = ui
        .ctx
        .animate_bool(id.with("bh"), body_resp.hovered, anim_tuning(0.12));
    let dh = ui
        .ctx
        .animate_bool(id.with("dh"), del_resp.hovered, anim_tuning(0.12));

    let pal = active_palette(ui.ctx);
    let accent = if is_primary {
        pal.secondary
    } else {
        pal.accent
    };
    let txt_col = ui.surface.text_color();
    let del_col = ui
        .surface
        .secondary_color()
        .lerp(Color::hex(0xF87171), dh)
        .fade(0.45 + 0.55 * dh);

    let mut p = ui.painter();
    let fill = if is_primary {
        accent.alpha(if dark { 0.16 } else { 0.14 })
    } else {
        pal.surface_tint.alpha(if dark {
            0.055 + 0.04 * bh
        } else {
            0.045 + 0.035 * bh
        })
    };
    let border = if is_primary {
        accent.alpha(0.48)
    } else {
        pal.border_tint.alpha(if dark {
            0.11 + 0.08 * bh
        } else {
            0.10 + 0.06 * bh
        })
    };
    p.fill(rect, 6.0, fill);
    p.stroke(rect, 6.0, 1.0, border);

    let cy = rect.center().y;
    let dot = Rect::from_center_size(vec2(rect.min.x + 12.0, cy), vec2(6.0, 6.0));
    p.fill(dot, Corner::Capsule, accent);

    p.text_centered(
        Rect::from_min_size(
            vec2(rect.min.x + 21.0, cy - layout.size.y * 0.5),
            layout.size,
        ),
        &layout,
        txt_col,
        1.0,
    );
    if dh > 0.01 {
        p.fill(
            del_r,
            Corner::Capsule,
            Color::hex(0xEF4444).alpha(0.18 * dh),
        );
    }
    p.icon(del_r.center(), 10.0, Icon::Close, del_col);

    if del_resp.clicked {
        ChipAction::Delete
    } else if body_resp.clicked && !is_primary {
        ChipAction::Select
    } else {
        ChipAction::None
    }
}

fn start_download(app: &MurmurApp, model_id: &str) {
    let core = Arc::clone(&app.core);
    let on_update = Arc::new(move |msg| {
        if let Some(m) = msg {
            core.set_notice(m, false);
        } else {
            core.wake_ui();
        }
    });
    if model_id == COMPANIONS_ID {
        app.core.downloads.start_companions(on_update);
    } else {
        app.core.downloads.start_download(model_id, on_update);
    }
}

fn draw_download_progress(
    ui: &mut Ui,
    app: &mut MurmurApp,
    model_id: &'static str,
    model_name: &str,
    prog: &crate::catalog::DownloadProgress,
) {
    if let Some(ref err) = prog.error {
        studio_row(ui, 30.0, |ui| {
            ui.styled_text(
                &format!("{model_name} failed: {err}"),
                TextStyle::new(11.5),
                Color::hex(0xF87171),
            );
            ui.spacer();
            if murmur_button(ui, "Retry", MurmurBtn::Quiet).clicked() {
                app.core.downloads.clear_error(model_id);
                start_download(app, model_id);
            }
        });
    } else {
        ui.add(
            ProgressBar::new(prog.fraction())
                .height(5.0)
                .tint(ui.ctx.theme.accent),
        );
        studio_row(ui, 30.0, |ui| {
            let speed = if prog.bytes_per_sec > 1024.0 {
                format!(" · {}/s", format_bytes(prog.bytes_per_sec as u64))
            } else {
                String::new()
            };
            ui.caption(&format!(
                "{} · {} {} / {} ({:.0}%){}",
                model_name,
                prog.stage,
                format_bytes(prog.downloaded),
                format_bytes(prog.total),
                prog.fraction() * 100.0,
                speed
            ));
            ui.spacer();
            if murmur_button(ui, "Cancel", MurmurBtn::Quiet).clicked() {
                app.core.downloads.cancel(model_id);
            }
        });
    }
}

/// Registers a model file. Files inside `Data/models/` are stored relative to it.
fn register_custom_model(
    paths: &crate::portable::PortablePaths,
    settings: &mut AppSettings,
    file: &std::path::Path,
) -> Option<CustomModelEntry> {
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if (ext != "gguf" && ext != "tzf") || !file.is_file() {
        return None;
    }
    if let Some(existing) = settings
        .custom_models
        .iter()
        .find(|m| resolve_custom_model_path(paths, &m.path) == file)
    {
        return Some(existing.clone());
    }
    let name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Local Model")
        .to_string();
    let entry = CustomModelEntry {
        id: unique_custom_id(&settings.custom_models, &name),
        name,
        path: portable_model_path(paths, file),
        default_lang: "auto".into(),
    };
    settings.custom_models.push(entry.clone());
    Some(entry)
}

/// Imports a typed or picked path. With copying on, files outside Murmur's
/// folder are copied in the background and finished by `finish_import`.
/// Returns `None` for an unusable path, else whether settings changed now.
fn import_model(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    raw: &str,
) -> Option<bool> {
    let trimmed = raw.trim().trim_matches('"');
    let file = resolve_custom_model_path(&app.core.paths, trimmed);
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if trimmed.is_empty() || !matches!(ext.as_str(), "gguf" | "tzf") || !file.is_file() {
        ui.ctx.toast(
            Some(Icon::Warning),
            "File not found or not a .gguf / .tzf speech model",
        );
        return None;
    }
    if !settings.copy_imported_models || file.starts_with(&app.core.paths.models_dir) {
        return Some(finish_import(app, ui, settings, &file));
    }
    if matches!(*app.model_import.lock(), ModelImport::Copying(_)) {
        ui.ctx
            .toast(Some(Icon::Warning), "Wait for the current import to finish");
        return None;
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    *app.model_import.lock() = ModelImport::Copying(name);
    app.custom_models_expanded = Some(true);
    let paths = app.core.paths.clone();
    let state = Arc::clone(&app.model_import);
    let waker = Arc::clone(&app.waker_slot);
    let spawned = std::thread::Builder::new()
        .name("murmur-model-import".into())
        .spawn(move || {
            *state.lock() = match copy_model_into_custom_dir(&paths, &file) {
                Ok(copy) => ModelImport::Done(copy),
                Err(e) => ModelImport::Failed(format!("{e:#}")),
            };
            if let Some(w) = &*waker.lock() {
                w.wake();
            }
        });
    if let Err(e) = spawned {
        *app.model_import.lock() = ModelImport::Failed(e.to_string());
    }
    Some(false)
}

fn finish_import(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    file: &std::path::Path,
) -> bool {
    let Some(added) = register_custom_model(&app.core.paths, settings, file) else {
        ui.ctx.toast(
            Some(Icon::Warning),
            "File not found or not a .gguf / .tzf speech model",
        );
        return false;
    };
    settings.select_model(added.id.clone());
    app.model_guide.view = 1;
    app.custom_models_expanded = Some(true);
    let place = if is_murmur_copy(&app.core.paths, &added) {
        "saved in"
    } else {
        "linked from"
    };
    ui.ctx.toast(
        Some(Icon::Check),
        format!("Using {} · {place} {}", added.name, file.display()),
    );
    true
}

fn draw_custom_models_card(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let custom_active = settings
        .custom_models
        .iter()
        .any(|m| m.id == settings.active_model_id && is_custom_model_installed(&app.core.paths, m));
    let expanded = app
        .custom_models_expanded
        .unwrap_or(!settings.custom_models.is_empty());
    let mut toggle_expand = false;

    subtle_surface_id(ui, "models-custom-card", vec2(14.0, 11.0), |ui| {
        ui.spacing = 8.0;
        let card_w = ui.available_width();

        studio_row(ui, 30.0, |ui| {
            ui.spacing = 8.0;
            let dot_r = ui.allocate_fixed(vec2(8.0, 8.0));
            let pal = active_palette(ui.ctx);
            let ring_col = ui.surface.secondary_color().fade(0.4);
            {
                let mut p = ui.painter();
                if custom_active {
                    p.shadow(
                        dot_r.expand(2.5),
                        Corner::Capsule,
                        6.0,
                        pal.secondary.alpha(0.6),
                    );
                    p.fill(dot_r, Corner::Capsule, pal.secondary);
                } else if !settings.custom_models.is_empty() {
                    p.fill(dot_r, Corner::Capsule, pal.accent.alpha(0.65));
                } else {
                    p.stroke(dot_r, Corner::Capsule, 1.2, ring_col);
                }
            }

            let title = "Custom Local Models";
            let t_style = TextStyle::new(13.2).weight(Weight::Semibold);
            let t_layout = ui.layout_text(title, &t_style);
            let tr = ui.allocate_fixed(vec2(t_layout.size.x + 2.0, 22.0));
            let tip_id = ui.make_id("byom-tip");
            let r = ui.interact(tip_id, tr, Sense::Hover);
            if r.hovered {
                tooltip(
                    ui.ctx,
                    tip_id,
                    tr,
                    "Import any local .gguf or TinyASR .tzf file. With Copy on, Murmur saves its own copy in Data\\models\\custom\\, so moving the Murmur folder keeps the model. Files dropped there are added automatically.",
                );
            }
            let text_col = ui.surface.text_color();
            ui.painter().text_centered(
                Rect::from_min_size(
                    vec2(tr.min.x, tr.center().y - t_layout.size.y * 0.5),
                    t_layout.size,
                ),
                &t_layout,
                text_col,
                1.0,
            );

            let sub_max = (card_w - t_layout.size.x - 196.0).max(50.0);
            ui.styled_text(
                "Local .gguf & .tzf weights",
                TextStyle::new(11.0).truncate(sub_max),
                ui.surface.secondary_color().fade(0.70),
            );
            ui.spacer();
            if custom_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(11.8).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
            }
            let exp_lbl = if expanded {
                "Add Local ▴"
            } else {
                "Add Local ▾"
            };
            if studio_button_id(ui, "custom-options", exp_lbl, MurmurBtn::Quiet, 94.0).clicked() {
                toggle_expand = true;
            }
        });

        studio_collapsible(ui, "models-custom-col", expanded, |ui| {
            if !settings.custom_models.is_empty() {
                let mut remove_idx: Option<usize> = None;
                let mut activate_id: Option<(String, String)> = None;
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    for (idx, entry) in settings.custom_models.iter().enumerate() {
                        let resolved = resolve_custom_model_path(&app.core.paths, &entry.path);
                        let sz = resolved
                            .metadata()
                            .map(|m| format_bytes(m.len()))
                            .unwrap_or_else(|_| "missing".into());
                        let kind = if entry.is_tinyasr() { "TZF" } else { "GGUF" };
                        let place = if is_murmur_copy(&app.core.paths, entry) {
                            "saved in Murmur"
                        } else {
                            "linked"
                        };
                        let chip_lbl = format!("{} · {} ({}) · {place}", entry.name, kind, sz);
                        let is_primary = settings.active_model_id == entry.id;
                        match installed_variant_chip(ui, &entry.id, &chip_lbl, is_primary, dark) {
                            ChipAction::Select => {
                                if is_custom_model_installed(&app.core.paths, entry) {
                                    activate_id = Some((entry.id.clone(), entry.name.clone()));
                                } else {
                                    ui.ctx.toast(
                                        Some(Icon::Warning),
                                        format!("File not ready: {}", entry.path),
                                    );
                                }
                            }
                            ChipAction::Delete => {
                                remove_idx = Some(idx);
                            }
                            ChipAction::None => {}
                        }
                    }
                });
                if let Some((id, name)) = activate_id {
                    settings.select_model(id);
                    dirty = true;
                    ui.ctx.toast(Some(Icon::Check), format!("Active: {name}"));
                }
                if let Some(idx) = remove_idx.take() {
                    let entry = &settings.custom_models[idx];
                    if is_murmur_copy(&app.core.paths, entry) {
                        app.model_guide.pending_removal = Some(entry.id.clone());
                    } else {
                        remove_idx = Some(idx);
                    }
                }
                if let Some(id) = &app.model_guide.pending_removal
                    && let Some(idx) = settings.custom_models.iter().position(|m| &m.id == id)
                {
                    let msg = format!(
                        "Delete {} from Murmur’s model folder?",
                        settings.custom_models[idx].name
                    );
                    match studio_confirm_bar(
                        ui,
                        "confirm-model-delete",
                        &msg,
                        "Delete file",
                        "Cancel",
                    ) {
                        ConfirmOutcome::Confirm => {
                            remove_idx = Some(idx);
                            app.model_guide.pending_removal = None;
                        }
                        ConfirmOutcome::Cancel => app.model_guide.pending_removal = None,
                        ConfirmOutcome::None => {}
                    }
                }
                if let Some(rm) = remove_idx {
                    // Murmur owns copies in Data\models\custom\. Leaving one there
                    // would re-add it on the next folder scan, so delete the file.
                    // Linked files elsewhere are only forgotten.
                    app.core.engines.unload_all();
                    let entry = &settings.custom_models[rm];
                    let file = resolve_custom_model_path(&app.core.paths, &entry.path);
                    let owned = is_murmur_copy(&app.core.paths, entry);
                    let deleted = !owned || !file.exists() || std::fs::remove_file(&file).is_ok();
                    if deleted {
                        let removed = settings.custom_models.remove(rm);
                        if settings.active_model_id == removed.id {
                            settings.select_model("tinyasr-en");
                        }
                        dirty = true;
                        let msg = if owned {
                            format!("Deleted {} from {}", removed.name, file.display())
                        } else {
                            format!(
                                "Removed {} · original file kept at {}",
                                removed.name,
                                file.display()
                            )
                        };
                        ui.ctx.toast(Some(Icon::Trash), msg);
                    } else {
                        ui.ctx.toast(
                            Some(Icon::Warning),
                            format!(
                                "Could not delete {} · close apps using it and try again",
                                file.display()
                            ),
                        );
                    }
                }
            }

            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let path_w = (card_w - 252.0).max(140.0);
                studio_text_input(
                    ui,
                    &mut app.custom_model_path_input,
                    "Path to .gguf or .tzf model...",
                    path_w,
                );
                if murmur_button_min_w(ui, "Add", MurmurBtn::Primary, 58.0).clicked() {
                    let raw = app.custom_model_path_input.clone();
                    if let Some(changed) = import_model(app, ui, settings, &raw) {
                        app.custom_model_path_input.clear();
                        dirty |= changed;
                    }
                }
                if murmur_button_min_w(ui, "Browse...", MurmurBtn::Quiet, 80.0).clicked() {
                    let init_dir = app.core.paths.models_dir.clone();
                    spawn_pick_local_model_dialog(
                        app.main_hwnd,
                        init_dir,
                        Arc::clone(&app.picked_model_path),
                        Arc::clone(&app.waker_slot),
                    );
                }
                if murmur_button_min_w(ui, "Folder", MurmurBtn::Quiet, 66.0).clicked() {
                    app.custom_models_scanned = false;
                    let custom_dir = custom_models_dir(&app.core.paths);
                    let _ = std::fs::create_dir_all(&custom_dir);
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(&custom_dir)
                        .spawn();
                }
            });

            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                if studio_toggle_id(ui, "copy-import", &mut settings.copy_imported_models) {
                    dirty = true;
                }
                let copying = match &*app.model_import.lock() {
                    ModelImport::Copying(name) => Some(name.clone()),
                    _ => None,
                };
                let text = if let Some(name) = copying {
                    format!("Copying {name} into Murmur's folder…")
                } else if settings.copy_imported_models {
                    "Copy into Murmur (portable) · saved in Data/models/custom/ · confirm before deleting a copy".to_string()
                } else {
                    "Link in place · the file stays where it is · removing it keeps the file"
                        .to_string()
                };
                ui.styled_text(
                    &text,
                    TextStyle::new(11.0).truncate(ui.available_width().max(120.0)),
                    ui.surface.secondary_color().fade(0.75),
                );
            });
        });
    });

    if toggle_expand {
        app.custom_models_expanded = Some(!expanded);
        ui.ctx.request_relayout();
    }

    dirty
}

fn register_api_endpoint(
    settings: &mut AppSettings,
    name_raw: &str,
    url_raw: &str,
    key_raw: &str,
    model_raw: &str,
    lang_raw: &str,
) -> Option<ApiEndpointConfig> {
    let base_url = url_raw.trim().trim_end_matches('/').to_string();
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return None;
    }
    let model = if model_raw.trim().is_empty() {
        "whisper-1".to_string()
    } else {
        model_raw.trim().to_string()
    };
    let name = if !name_raw.trim().is_empty() {
        name_raw.trim().to_string()
    } else {
        let host = base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("API");
        format!("{host} ({model})")
    };
    let lang = if lang_raw.trim().is_empty() {
        "auto".to_string()
    } else {
        lang_raw.trim().to_ascii_lowercase()
    };

    let base_slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let clean_slug = base_slug.trim_matches('-');
    let mut id = format!(
        "api:{}",
        if clean_slug.is_empty() {
            "endpoint"
        } else {
            clean_slug
        }
    );
    let mut suffix = 2usize;
    while settings.api_endpoints.iter().any(|e| e.id == id) {
        id = format!("api:{clean_slug}-{suffix}");
        suffix += 1;
    }

    let entry = ApiEndpointConfig {
        id,
        name,
        base_url,
        api_key: key_raw.trim().to_string(),
        model,
        language: lang,
        timeout_secs: 30,
    };
    settings.api_endpoints.push(entry.clone());
    Some(entry)
}

fn draw_api_endpoints_card(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut AppSettings,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let api_active = settings
        .api_endpoints
        .iter()
        .any(|e| e.id == settings.active_model_id);
    let expanded = app
        .api_expanded
        .unwrap_or(!settings.api_endpoints.is_empty());
    let mut toggle_expand = false;

    subtle_surface_id(ui, "models-api-card", vec2(14.0, 11.0), |ui| {
        ui.spacing = 8.0;
        let card_w = ui.available_width();

        studio_row(ui, 30.0, |ui| {
            ui.spacing = 8.0;
            let dot_r = ui.allocate_fixed(vec2(8.0, 8.0));
            let pal = active_palette(ui.ctx);
            let ring_col = ui.surface.secondary_color().fade(0.4);
            {
                let mut p = ui.painter();
                if api_active {
                    p.shadow(
                        dot_r.expand(2.5),
                        Corner::Capsule,
                        6.0,
                        pal.secondary.alpha(0.6),
                    );
                    p.fill(dot_r, Corner::Capsule, pal.secondary);
                } else if !settings.api_endpoints.is_empty() {
                    p.fill(dot_r, Corner::Capsule, pal.accent.alpha(0.65));
                } else {
                    p.stroke(dot_r, Corner::Capsule, 1.2, ring_col);
                }
            }

            let title = "OpenAI-Compatible API";
            let t_style = TextStyle::new(13.2).weight(Weight::Semibold);
            let t_layout = ui.layout_text(title, &t_style);
            let tr = ui.allocate_fixed(vec2(t_layout.size.x + 2.0, 22.0));
            let tip_id = ui.make_id("api-tip");
            let r = ui.interact(tip_id, tr, Sense::Hover);
            if r.hovered {
                tooltip(
                    ui.ctx,
                    tip_id,
                    tr,
                    "Connect local/LAN servers (whisper.cpp, speaches, LocalAI) or cloud /v1/audio/transcriptions. Audio uploads only when active; vocabulary hotwords travel in prompt + post-process locally.",
                );
            }
            let text_col = ui.surface.text_color();
            ui.painter().text_centered(
                Rect::from_min_size(
                    vec2(tr.min.x, tr.center().y - t_layout.size.y * 0.5),
                    t_layout.size,
                ),
                &t_layout,
                text_col,
                1.0,
            );

            let sub_max = (card_w - t_layout.size.x - 196.0).max(50.0);
            ui.styled_text(
                "LAN or cloud /v1/audio/transcriptions",
                TextStyle::new(11.0).truncate(sub_max),
                ui.surface.secondary_color().fade(0.70),
            );
            ui.spacer();
            if api_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(11.8).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
            }
            let exp_lbl = if expanded {
                "Configure ▴"
            } else {
                "Configure ▾"
            };
            if studio_button_id(ui, "api-options", exp_lbl, MurmurBtn::Quiet, 96.0).clicked() {
                toggle_expand = true;
            }
        });

        studio_collapsible(ui, "models-api-col", expanded, |ui| {
            if !settings.api_endpoints.is_empty() {
                let mut remove_idx: Option<usize> = None;
                let mut activate_id: Option<(String, String)> = None;
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    for (idx, ep) in settings.api_endpoints.iter().enumerate() {
                        let chip_lbl = format!("{} · {}", ep.name, ep.model);
                        let is_primary = settings.active_model_id == ep.id;
                        match installed_variant_chip(ui, &ep.id, &chip_lbl, is_primary, dark) {
                            ChipAction::Select => {
                                activate_id = Some((ep.id.clone(), ep.name.clone()));
                            }
                            ChipAction::Delete => {
                                remove_idx = Some(idx);
                            }
                            ChipAction::None => {}
                        }
                    }
                });
                if let Some((id, name)) = activate_id {
                    settings.select_model(id);
                    dirty = true;
                    ui.ctx
                        .toast(Some(Icon::Check), format!("Active API: {name}"));
                }
                if let Some(rm) = remove_idx {
                    let removed = settings.api_endpoints.remove(rm);
                    if settings.active_model_id == removed.id {
                        settings.select_model("tinyasr-en");
                    }
                    dirty = true;
                    ui.ctx
                        .toast(Some(Icon::Trash), format!("Removed API {}", removed.name));
                }
            }

            // Row 1: Base URL + Model name (aligned 30 px chamfered inputs!)
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let url_w = ((card_w - 8.0) * 0.64).max(160.0);
                let model_w = (card_w - url_w - 8.0).max(110.0);
                studio_text_input(
                    ui,
                    &mut app.api_url_input,
                    "Base URL (e.g. http://127.0.0.1:8000/v1)",
                    url_w,
                );
                studio_text_input(
                    ui,
                    &mut app.api_model_input,
                    "Model (e.g. whisper-1)",
                    model_w,
                );
            });

            // Row 2: Friendly Name + Optional API Key (password-masked!) + Language
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let lang_w = 72.0;
                let name_w = ((card_w - lang_w - 16.0) * 0.44).max(100.0);
                let key_w = (card_w - lang_w - name_w - 16.0).max(110.0);
                studio_text_input(ui, &mut app.api_name_input, "Label (optional)", name_w);
                studio_password_input(ui, &mut app.api_key_input, "API key (optional)", key_w);
                studio_text_input(ui, &mut app.api_lang_input, "auto", lang_w);
            });

            // Row 3: Test Connection + Add & Activate + Live Status
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let testing = app.api_testing.load(Ordering::Acquire);
                let test_lbl = if testing { "Testing..." } else { "Test" };
                if !testing && murmur_button_min_w(ui, test_lbl, MurmurBtn::Quiet, 76.0).clicked() {
                    let probe = ApiEndpointConfig {
                        id: "api:probe".into(),
                        name: app.api_name_input.trim().to_string(),
                        base_url: app.api_url_input.trim().to_string(),
                        api_key: app.api_key_input.trim().to_string(),
                        model: if app.api_model_input.trim().is_empty() {
                            "whisper-1".into()
                        } else {
                            app.api_model_input.trim().to_string()
                        },
                        language: app.api_lang_input.trim().to_string(),
                        timeout_secs: 15,
                    };
                    app.api_testing.store(true, Ordering::Release);
                    *app.api_test_status.lock() = None;
                    let slot = Arc::clone(&app.api_test_status);
                    let flag = Arc::clone(&app.api_testing);
                    let waker = Arc::clone(&app.waker_slot);
                    std::thread::Builder::new()
                        .name("murmur-api-test".into())
                        .spawn(move || {
                            let res = crate::engine::api_engine::test_api_connection(&probe);
                            *slot.lock() = Some(match res {
                                Ok(msg) => (msg, false),
                                Err(e) => (e.to_string(), true),
                            });
                            flag.store(false, Ordering::Release);
                            if let Some(ref w) = *waker.lock() {
                                w.wake();
                            }
                        })
                        .ok();
                } else if testing {
                    let _ = murmur_button_min_w(ui, test_lbl, MurmurBtn::Quiet, 76.0);
                }

                if murmur_button(ui, "Add & Activate", MurmurBtn::Primary).clicked() {
                    if let Some(added) = register_api_endpoint(
                        settings,
                        &app.api_name_input,
                        &app.api_url_input,
                        &app.api_key_input,
                        &app.api_model_input,
                        &app.api_lang_input,
                    ) {
                        settings.select_model(added.id.clone());
                        app.api_name_input.clear();
                        app.api_key_input.clear();
                        *app.api_test_status.lock() = None;
                        dirty = true;
                        ui.ctx.toast(
                            Some(Icon::Check),
                            format!("Added & activated {}", added.name),
                        );
                    } else {
                        ui.ctx.toast(
                            Some(Icon::Warning),
                            "Enter a valid http:// or https:// base URL",
                        );
                    }
                }

                if let Some((ref msg, is_err)) = *app.api_test_status.lock() {
                    ui.styled_text(
                        msg,
                        TextStyle::new(11.0).weight(Weight::Medium),
                        if is_err {
                            Color::hex(0xF87171)
                        } else {
                            accent_secondary(ui.ctx)
                        },
                    );
                }
                ui.spacer();
            });
        });
    });

    if toggle_expand {
        app.api_expanded = Some(!expanded);
        ui.ctx.request_relayout();
    }

    dirty
}
