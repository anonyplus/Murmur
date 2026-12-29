//! Unified Open-Source Speech Model Manager:
//! - Universal Automatic Language Detection (`TinyLID`) across ANY installed language packs
//! - Consistent modular family cards for ALL 7 speech engine families:
//!   - **TinyASR** (18 modular ~30–37 MB Language Packs)
//!   - **NVIDIA Parakeet**, **Cohere Transcribe**, **NVIDIA Canary**, **NVIDIA Nemotron**,
//!     **Moonshine Streaming**, and **OpenAI Whisper** — EVERY family gets installed variant
//!     chips, a full variant/quantization dropdown, and real per-family engine options!

use crate::catalog::{
    ModelFamily, family_meta, find_model, installed_in_family, is_lid_installed,
    is_model_installed, models_in_family,
};
use crate::portable::format_bytes;
use crate::settings::AppSettings;
use crate::ui::{
    MurmurApp, fixed_width_label, hairline, micro_section_label, pref_row, subtle_surface,
};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut settings_dirty = false;
    let mut slider_changed = false;
    let progress_map = app.core.downloads.progress_snapshot();
    let lid_candidates = app.core.engines.installed_lid_candidates(&settings);
    let auto_ready = app.core.engines.bilingual_auto_ready(&settings);
    let loaded_summary = app.core.engines.loaded_summary();
    let dark = ui.ctx.theme.dark;

    // 1. Universal Automatic Language Detection bar (works across ANY installed Language Packs!)
    subtle_surface(ui, vec2(16.0, 12.0), |ui| {
        ui.spacing = 8.0;
        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            let dot_r = ui.allocate_fixed(vec2(7.0, 7.0));
            let dot_col = if auto_ready {
                Color::hex(0x34D399)
            } else {
                ui.surface.secondary_color().fade(0.45)
            };
            ui.painter().fill(dot_r, Corner::Capsule, dot_col);
            ui.styled_text(
                "Automatic Language Detection",
                TextStyle::new(13.0).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            let status_txt = if auto_ready {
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
                format!("TinyLID (~25 ms) · {langs}{suffix}")
            } else if is_lid_installed(&app.core.paths) {
                "Install 2+ languages to enable auto-switching".to_string()
            } else {
                "Auto-fetches TinyLID (4 MB) with any TinyASR language pack".to_string()
            };
            ui.styled_text(
                &status_txt,
                TextStyle::new(11.5),
                ui.surface.secondary_color().fade(0.72),
            );
            ui.spacer();
            if ui
                .add(Toggle::new(&mut settings.auto_bilingual_en_ar))
                .changed()
            {
                settings_dirty = true;
            }
        });

        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            if settings.auto_bilingual_en_ar {
                fixed_width_label(
                    ui,
                    &format!(
                        "Switch confidence {:.0}%",
                        settings.lid_arabic_threshold * 100.0
                    ),
                    148.0,
                    TextStyle::new(11.5),
                    ui.surface.secondary_color(),
                );
                if ui
                    .add(
                        Slider::new(&mut settings.lid_arabic_threshold, 0.45..=0.85)
                            .width(140.0)
                            .tint(ui.ctx.theme.accent),
                    )
                    .changed()
                {
                    slider_changed = true;
                }
            }

            ui.spacer();

            if let Some(ref loaded) = loaded_summary {
                ui.styled_text(
                    &format!("In RAM: {loaded}"),
                    TextStyle::new(11.5),
                    ui.surface.secondary_color().fade(0.75),
                );
                if ui.add(Button::new("Unload").clear().small()).clicked() {
                    app.core.engines.unload_all();
                    ui.ctx.toast(Some(Icon::Check), "Unloaded models from RAM");
                }
            } else {
                ui.styled_text(
                    "0 MB in RAM (lazy)",
                    TextStyle::new(11.5),
                    ui.surface.secondary_color().fade(0.58),
                );
            }
        });

        if settings.auto_bilingual_en_ar {
            ui.styled_text(
                "Detects which installed Language Pack you're speaking in ~25 ms. Higher confidence stays on your primary language unless speech clearly switches.",
                TextStyle::new(10.8),
                ui.surface.secondary_color().fade(0.58),
            );
        }
    });

    ui.space(4.0);
    micro_section_label(ui, "TinyASR · Modular Streaming Engine & Language Packs");

    // 2. TinyASR Family Card
    if draw_family_card(
        app,
        ui,
        ModelFamily::TinyAsr,
        &mut settings,
        &progress_map,
        dark,
    ) {
        settings_dirty = true;
    }

    ui.space(4.0);
    micro_section_label(ui, "GGUF Engine Families · Variants, Quantizations & Options");

    // 3. ALL 6 GGUF Engine Families with the EXACT same modular dropdown, chips & options treatment!
    for &family in ModelFamily::GGUF_FAMILIES {
        if draw_family_card(app, ui, family, &mut settings, &progress_map, dark) {
            settings_dirty = true;
        }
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

/// Shared modular engine-family card used by TinyASR AND every GGUF family!
/// Returns `true` if `settings` was modified.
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
        .filter(|m| !is_model_installed(&app.core.paths, m.id))
        .collect();

    // Auto-expand TinyASR, any family with an installed model, or any family actively downloading;
    // uninstalled GGUF families stay sleekly folded until clicked so the page is clean & scannable!
    let expanded = app.family_expanded[fam_idx]
        .unwrap_or(family == ModelFamily::TinyAsr || !installed.is_empty() || any_downloading);

    let mut dirty = false;
    let mut toggle_expand = false;

    subtle_surface(ui, vec2(15.0, 11.0), |ui| {
        ui.spacing = 8.0;

        // Header Row (status dot + family name + specs + Active/Use + Expand/Collapse toggle)
        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;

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

            ui.styled_text(
                meta.name,
                TextStyle::new(13.5).weight(Weight::Semibold),
                ui.surface.text_color(),
            );

            let header_sub = if expanded {
                meta.tagline.to_string()
            } else {
                let count = all_in_family.len();
                let noun = if family == ModelFamily::TinyAsr {
                    "languages"
                } else {
                    "variants"
                };
                format!("{}  ·  {count} {noun} ({})", meta.tagline, meta.size_range)
            };
            ui.styled_text(
                &header_sub,
                TextStyle::new(11.3),
                ui.surface.secondary_color().fade(0.72),
            );

            ui.spacer();

            if family_is_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(12.0).weight(Weight::Semibold),
                    Color::hex(0x34D399),
                );
            } else if let Some(first) = installed.first()
                && ui.add(Button::new("Use").prominent().small()).clicked() {
                    settings.active_model_id = first.id.to_string();
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Active: {} ({})", meta.name, first.short_chip),
                    );
                }

            let exp_lbl = if expanded { "Hide ▴" } else { "Options ▾" };
            if ui.add(Button::new(exp_lbl).clear().small()).clicked() {
                toggle_expand = true;
            }
        });

        if expanded {
            ui.styled_text(
                meta.description,
                TextStyle::new(11.2),
                ui.surface.secondary_color().fade(0.66),
            );

            // Installed variant / language chips (click to activate; × to remove!)
            if !installed.is_empty() {
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    for spec in &installed {
                        let is_primary = settings.active_model_id == spec.id;
                        match installed_variant_chip(
                            ui,
                            spec.id,
                            spec.short_chip,
                            is_primary,
                            dark,
                        ) {
                            ChipAction::Select => {
                                settings.active_model_id = spec.id.to_string();
                                dirty = true;
                                ui.ctx.toast(
                                    Some(Icon::Check),
                                    format!("Active: {}", spec.name),
                                );
                            }
                            ChipAction::Delete => {
                                app.core.engines.unload_all();
                                if let Err(e) = app.core.downloads.delete_model(spec.id) {
                                    ui.ctx.toast(
                                        Some(Icon::Warning),
                                        format!("Delete failed: {e}"),
                                    );
                                } else {
                                    app.refresh_history();
                                    ui.ctx.toast(
                                        Some(Icon::Trash),
                                        format!("Removed {}", spec.name),
                                    );
                                }
                            }
                            ChipAction::None => {}
                        }
                    }
                });
            }

            // Modular Dropdown Picker to download any language pack or GGUF variant/quant!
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

                ui.horizontal_centered(|ui| {
                    ui.spacing = 8.0;
                    let picker_w = (ui.available_width() - 220.0).clamp(280.0, 440.0);
                    ComboBox::new(&mut app.family_pickers[fam_idx], &refs)
                        .width(picker_w)
                        .show(ui);
                    let chosen = available[app.family_pickers[fam_idx]];
                    let busy = progress_map.contains_key(chosen.id);
                    let btn_label = format!("Download {} · {}", meta.variant_noun, chosen.size_badge);
                    if !busy && ui.add(Button::new(&btn_label).small()).clicked() {
                        let core = Arc::clone(&app.core);
                        app.core.downloads.start_download(
                            chosen.id,
                            Arc::new(move |msg| {
                                if let Some(m) = msg {
                                    core.set_notice(m, false);
                                } else {
                                    core.wake_ui();
                                }
                            }),
                        );
                    }
                    ui.spacer();
                });

                let chosen_sub = available[app.family_pickers[fam_idx]].subtitle;
                ui.styled_text(
                    &format!("Selected: {chosen_sub}"),
                    TextStyle::new(10.8),
                    ui.surface.secondary_color().fade(0.58),
                );
            }

            // Per-family Engine Runtime Options in a clean 2-column grid (zero overlap at any width!)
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
                let left_opts: Vec<&'static str> =
                    opt_kinds.iter().step_by(2).copied().collect();
                let right_opts: Vec<&'static str> =
                    opt_kinds.iter().skip(1).step_by(2).copied().collect();

                ui.grid(2, 24.0, |ui, col| {
                    ui.spacing = 6.0;
                    let slice = if col == 0 { &left_opts } else { &right_opts };
                    for &opt in slice {
                        match opt {
                            "task" => {
                                pref_row(ui, "Task", |ui| {
                                    let mut task_idx =
                                        if settings.gguf.translate_to_english { 1 } else { 0 };
                                    if ui
                                        .add(
                                            Segmented::new(
                                                &mut task_idx,
                                                &["Transcribe", "Translate → EN"],
                                            )
                                            .width(196.0),
                                        )
                                        .changed()
                                    {
                                        settings.gguf.translate_to_english = task_idx == 1;
                                        dirty = true;
                                    }
                                });
                            }
                            "lang" => {
                                pref_row(ui, "Spoken language", |ui| {
                                    let labels: Vec<&str> = meta
                                        .language_choices
                                        .iter()
                                        .map(|(_, lbl)| *lbl)
                                        .collect();
                                    let mut sel = meta
                                        .language_choices
                                        .iter()
                                        .position(|(code, _)| *code == settings.gguf.language)
                                        .unwrap_or(0);
                                    if ComboBox::new(&mut sel, &labels).width(176.0).show(ui) {
                                        settings.gguf.language =
                                            meta.language_choices[sel].0.to_string();
                                        dirty = true;
                                    }
                                });
                            }
                            "style" => {
                                pref_row(ui, "Transcript style", |ui| {
                                    let mut st_idx =
                                        (settings.gguf.transcript_style as usize).min(2);
                                    if ui
                                        .add(
                                            Segmented::new(
                                                &mut st_idx,
                                                &["Auto", "Verbatim", "Clean"],
                                            )
                                            .width(184.0),
                                        )
                                        .changed()
                                    {
                                        settings.gguf.transcript_style = st_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            "pnc" => {
                                pref_row(ui, "Punctuation", |ui| {
                                    let mut pnc_idx =
                                        (settings.gguf.punctuation_mode as usize).min(2);
                                    if ui
                                        .add(
                                            Segmented::new(&mut pnc_idx, &["Auto", "On", "Off"])
                                                .width(156.0),
                                        )
                                        .changed()
                                    {
                                        settings.gguf.punctuation_mode = pnc_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            "itn" => {
                                pref_row(ui, "Numbers (ITN)", |ui| {
                                    let mut itn_idx = (settings.gguf.itn_mode as usize).min(2);
                                    if ui
                                        .add(
                                            Segmented::new(&mut itn_idx, &["Auto", "On", "Off"])
                                                .width(156.0),
                                        )
                                        .changed()
                                    {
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

            // Show live progress bars for any currently downloading variants in this family!
            for spec in &all_in_family {
                if let Some(prog) = progress_map.get(spec.id) {
                    draw_download_progress(ui, app, spec.id, spec.name, prog);
                }
            }
        }
    });

    if toggle_expand {
        app.family_expanded[fam_idx] = Some(!expanded);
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
    let bh = ui.ctx.animate_bool(id.with("bh"), body_resp.hovered, Tuning::SNAP);
    let dh = ui.ctx.animate_bool(id.with("dh"), del_resp.hovered, Tuning::SNAP);

    let accent = if is_primary {
        Color::hex(0x34D399)
    } else {
        ui.ctx.theme.accent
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
    } else if dark {
        Color::WHITE.alpha(0.055 + 0.04 * bh)
    } else {
        Color::BLACK.alpha(0.045 + 0.035 * bh)
    };
    let border = if is_primary {
        accent.alpha(0.48)
    } else if dark {
        Color::WHITE.alpha(0.11 + 0.08 * bh)
    } else {
        Color::BLACK.alpha(0.10 + 0.06 * bh)
    };
    p.fill(rect, Corner::Capsule, fill);
    p.stroke(rect, Corner::Capsule, 1.0, border);

    let cy = rect.center().y;
    let dot = Rect::from_center_size(vec2(rect.min.x + 12.0, cy), vec2(6.0, 6.0));
    p.fill(dot, Corner::Capsule, accent);

    p.text_centered(
        Rect::from_min_size(vec2(rect.min.x + 21.0, cy - layout.size.y * 0.5), layout.size),
        &layout,
        txt_col,
        1.0,
    );
    if dh > 0.01 {
        p.fill(del_r, Corner::Capsule, Color::hex(0xEF4444).alpha(0.18 * dh));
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

fn draw_download_progress(
    ui: &mut Ui,
    app: &mut MurmurApp,
    model_id: &'static str,
    model_name: &str,
    prog: &crate::catalog::DownloadProgress,
) {
    if let Some(ref err) = prog.error {
        ui.horizontal_centered(|ui| {
            ui.styled_text(
                &format!("{model_name} failed: {err}"),
                TextStyle::new(11.5),
                Color::hex(0xF87171),
            );
            ui.spacer();
            if ui.add(Button::new("Retry").small()).clicked() {
                app.core.downloads.clear_error(model_id);
                let core = Arc::clone(&app.core);
                app.core.downloads.start_download(
                    model_id,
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
    } else {
        ui.add(
            ProgressBar::new(prog.fraction())
                .height(5.0)
                .tint(ui.ctx.theme.accent),
        );
        ui.horizontal_centered(|ui| {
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
            if ui.add(Button::new("Cancel").clear().small()).clicked() {
                app.core.downloads.cancel(model_id);
            }
        });
    }
}
