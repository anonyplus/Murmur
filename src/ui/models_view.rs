//! Unified Open-Source Speech Model Manager:
//! - Universal Automatic Language Detection (`TinyLID`) across ANY installed language packs
//! - Consistent modular family cards for ALL 7 speech engine families:
//!   - **TinyASR** (18 modular ~30–37 MB Language Packs)
//!   - **NVIDIA Parakeet**, **Cohere Transcribe**, **NVIDIA Canary**, **NVIDIA Nemotron**,
//!     **Moonshine Streaming**, and **OpenAI Whisper** — EVERY family gets installed variant
//!     chips, a full variant/quantization dropdown, and real per-family engine options!

use crate::catalog::{
    ModelFamily, discover_dropped_custom_models, family_meta, find_model, installed_in_family,
    is_custom_model_installed, is_lid_installed, is_model_installed, models_in_family,
    resolve_custom_model_path,
};
use crate::portable::format_bytes;
use crate::settings::{ApiEndpointConfig, AppSettings, CustomModelEntry};
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, active_palette, fixed_width_label, hairline,
    micro_section_label, murmur_button, murmur_segment, murmur_slider, murmur_toggle, pref_row,
    spawn_pick_local_model_dialog, subtle_surface_id,
};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut settings_dirty = false;
    let mut slider_changed = false;
    let progress_map = app.core.downloads.progress_snapshot();
    let lid_candidates = app.core.engines.installed_lid_candidates(&settings);
    let auto_ready = app.core.engines.bilingual_auto_ready(&settings);
    let loaded_summary = app.core.engines.loaded_summary();
    let dark = ui.ctx.theme.dark;

    // Consume any file chosen via the native Windows file picker (`Browse .gguf / .tzf`)!
    if let Some(picked) = app.picked_model_path.lock().take() {
        let p_str = picked.to_string_lossy().to_string();
        if let Some(added) = register_custom_model(&app.core.paths, &mut settings, &p_str, "") {
            settings.active_model_id = added.id.clone();
            app.custom_models_expanded = Some(true);
            settings_dirty = true;
            ui.ctx
                .toast(Some(Icon::Check), format!("Added & activated {}", added.name));
        } else {
            ui.ctx.toast(
                Some(Icon::Warning),
                "Unsupported file — pick a local .gguf or .tzf speech model",
            );
        }
    }

    // Auto-discover any `.gguf` or `.tzf` files dropped into `Data/models/custom/`.
    let discovered = discover_dropped_custom_models(&app.core.paths, &settings.custom_models);
    if !discovered.is_empty() {
        for item in discovered {
            settings.custom_models.push(item);
        }
        settings_dirty = true;
    }

    // 1. Universal Automatic Language Detection bar (works across ANY installed Language Packs!)
    subtle_surface_id(ui, "models-lid-bar", vec2(16.0, 12.0), |ui| {
        ui.spacing = 8.0;
        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            let dot_r = ui.allocate_fixed(vec2(7.0, 7.0));
            let dot_col = if auto_ready {
                accent_secondary(ui.ctx)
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
            if murmur_toggle(ui, &mut settings.auto_bilingual_en_ar) {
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
                let accent = ui.ctx.theme.accent;
                if murmur_slider(
                    ui,
                    &mut settings.lid_arabic_threshold,
                    0.45..=0.85,
                    156.0,
                    accent,
                ) {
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
                if murmur_button(ui, "Unload", MurmurBtn::Quiet).clicked() {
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
    micro_section_label(ui, "Bring Your Own Model · Local .gguf & TinyASR .tzf");

    // 3. Bring Your Own Model (Custom Local `.gguf` & `.tzf` weights — immediately discoverable!)
    if draw_custom_models_card(app, ui, &mut settings, dark) {
        settings_dirty = true;
    }

    ui.space(4.0);
    micro_section_label(ui, "OpenAI-Compatible API · Local LAN or Cloud Endpoints");

    // 3b. OpenAI-Compatible Transcription API Endpoints (`/v1/audio/transcriptions`)
    if draw_api_endpoints_card(app, ui, &mut settings, dark) {
        settings_dirty = true;
    }

    ui.space(4.0);
    micro_section_label(ui, "GGUF Engine Families · Variants, Quantizations & Options");

    // 4. ALL 6 GGUF Engine Families with the EXACT same modular dropdown, chips & options treatment!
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

    subtle_surface_id(ui, ("models-fam-card", fam_idx), vec2(15.0, 11.0), |ui| {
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
                    accent_secondary(ui.ctx),
                );
            } else if let Some(first) = installed.first()
                && murmur_button(ui, "Use", MurmurBtn::Primary).clicked()
            {
                settings.active_model_id = first.id.to_string();
                dirty = true;
                ui.ctx.toast(
                    Some(Icon::Check),
                    format!("Active: {} ({})", meta.name, first.short_chip),
                );
            }

            let exp_lbl = if expanded { "Hide ▴" } else { "Options ▾" };
            if murmur_button(ui, exp_lbl, MurmurBtn::Quiet).clicked() {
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
                    if !busy && murmur_button(ui, &btn_label, MurmurBtn::Quiet).clicked() {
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
                                    if murmur_segment(
                                        ui,
                                        &mut task_idx,
                                        &["Transcribe", "Translate → EN"],
                                        200.0,
                                    ) {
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
                                    if murmur_segment(
                                        ui,
                                        &mut st_idx,
                                        &["Auto", "Verbatim", "Clean"],
                                        188.0,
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
                                    if murmur_segment(
                                        ui,
                                        &mut pnc_idx,
                                        &["Auto", "On", "Off"],
                                        160.0,
                                    ) {
                                        settings.gguf.punctuation_mode = pnc_idx as u8;
                                        dirty = true;
                                    }
                                });
                            }
                            "itn" => {
                                pref_row(ui, "Numbers (ITN)", |ui| {
                                    let mut itn_idx = (settings.gguf.itn_mode as usize).min(2);
                                    if murmur_segment(
                                        ui,
                                        &mut itn_idx,
                                        &["Auto", "On", "Off"],
                                        160.0,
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
        .animate_bool(id.with("bh"), body_resp.hovered, Tuning::new(0.12, 1.0));
    let dh = ui
        .ctx
        .animate_bool(id.with("dh"), del_resp.hovered, Tuning::new(0.12, 1.0));

    let pal = active_palette(ui.ctx);
    let accent = if is_primary { pal.secondary } else { pal.accent };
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
            if murmur_button(ui, "Retry", MurmurBtn::Quiet).clicked() {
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
            if murmur_button(ui, "Cancel", MurmurBtn::Quiet).clicked() {
                app.core.downloads.cancel(model_id);
            }
        });
    }
}

fn register_custom_model(
    paths: &crate::portable::PortablePaths,
    settings: &mut AppSettings,
    raw_path: &str,
    custom_name: &str,
) -> Option<CustomModelEntry> {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let resolved = resolve_custom_model_path(paths, trimmed);
    let ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if (ext != "gguf" && ext != "tzf") || !resolved.is_file() {
        return None;
    }

    let name = if !custom_name.trim().is_empty() {
        custom_name.trim().to_string()
    } else {
        resolved
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Local Model")
            .to_string()
    };

    // Deduplicate by resolved path.
    if let Some(existing) = settings
        .custom_models
        .iter()
        .find(|m| resolve_custom_model_path(paths, &m.path) == resolved)
    {
        return Some(existing.clone());
    }

    let base_slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let mut id = format!("custom:{}", base_slug.trim_matches('-'));
    if id == "custom:" {
        id = "custom:local-model".into();
    }
    let mut suffix = 2usize;
    while settings.custom_models.iter().any(|m| m.id == id) {
        id = format!("custom:{}-{suffix}", base_slug.trim_matches('-'));
        suffix += 1;
    }

    let entry = CustomModelEntry {
        id,
        name,
        path: resolved.to_string_lossy().to_string(),
        default_lang: "auto".into(),
    };
    settings.custom_models.push(entry.clone());
    Some(entry)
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

    subtle_surface_id(ui, "models-custom-card", vec2(15.0, 11.0), |ui| {
        ui.spacing = 8.0;

        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            let dot_r = ui.allocate_fixed(vec2(8.0, 8.0));
            let pal = active_palette(ui.ctx);
            let ring_col = ui.surface.secondary_color().fade(0.4);
            {
                let mut p = ui.painter();
                if custom_active {
                    p.shadow(dot_r.expand(2.5), Corner::Capsule, 6.0, pal.secondary.alpha(0.6));
                    p.fill(dot_r, Corner::Capsule, pal.secondary);
                } else if !settings.custom_models.is_empty() {
                    p.fill(dot_r, Corner::Capsule, pal.accent.alpha(0.65));
                } else {
                    p.stroke(dot_r, Corner::Capsule, 1.2, ring_col);
                }
            }

            ui.styled_text(
                "Custom Local Models",
                TextStyle::new(13.5).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            ui.styled_text(
                "Load any local .gguf (Whisper, Parakeet, Canary, Cohere, Moonshine, Nemotron) or TinyASR .tzf",
                TextStyle::new(11.2),
                ui.surface.secondary_color().fade(0.72),
            );
            ui.spacer();
            if custom_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(12.0).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
            }
            let exp_lbl = if expanded { "Hide ▴" } else { "Add Local ▾" };
            if murmur_button(ui, exp_lbl, MurmurBtn::Quiet).clicked() {
                toggle_expand = true;
            }
        });

        if expanded {
            ui.styled_text(
                "Pick any local .gguf or .tzf file from disk (or drop files into Data\\models\\custom\\). Murmur reads capabilities straight from the file without copying weights.",
                TextStyle::new(11.0),
                ui.surface.secondary_color().fade(0.64),
            );

            // Registered custom model chips (click to activate; × removes entry without deleting user's file)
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
                        let chip_lbl = format!("{} · {} ({})", entry.name, kind, sz);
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
                    settings.active_model_id = id;
                    dirty = true;
                    ui.ctx.toast(Some(Icon::Check), format!("Active: {name}"));
                }
                if let Some(rm) = remove_idx {
                    let removed = settings.custom_models.remove(rm);
                    app.core.engines.unload_all();
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Trash),
                        format!("Unregistered {} (file kept on disk)", removed.name),
                    );
                }
            }

            // Native Windows file picker + direct path paste + Open Models Folder
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let path_w = (ui.available_width() - 248.0).clamp(220.0, 560.0);
                ui.add(
                    TextEdit::new(&mut app.custom_model_path_input)
                        .hint("Paste path to local .gguf or .tzf model...")
                        .width(path_w),
                );
                if murmur_button(ui, "Add", MurmurBtn::Primary).clicked() {
                    let raw = app.custom_model_path_input.clone();
                    if let Some(added) =
                        register_custom_model(&app.core.paths, settings, &raw, "")
                    {
                        settings.active_model_id = added.id.clone();
                        app.custom_model_path_input.clear();
                        dirty = true;
                        ui.ctx.toast(
                            Some(Icon::Check),
                            format!("Added & activated {}", added.name),
                        );
                    } else {
                        ui.ctx.toast(
                            Some(Icon::Warning),
                            "File not found or not a .gguf / .tzf model",
                        );
                    }
                }
                if murmur_button(ui, "Browse...", MurmurBtn::Quiet).clicked() {
                    let init_dir = app.core.paths.models_dir.clone();
                    spawn_pick_local_model_dialog(
                        app.main_hwnd,
                        init_dir,
                        Arc::clone(&app.picked_model_path),
                        Arc::clone(&app.waker_slot),
                    );
                }
                if murmur_button(ui, "Open Folder", MurmurBtn::Quiet).clicked() {
                    let custom_dir = app.core.paths.models_dir.join("custom");
                    let _ = std::fs::create_dir_all(&custom_dir);
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(&custom_dir)
                        .spawn();
                }
                ui.spacer();
            });
        }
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

    subtle_surface_id(ui, "models-api-card", vec2(15.0, 11.0), |ui| {
        ui.spacing = 8.0;

        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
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

            ui.styled_text(
                "OpenAI-Compatible API",
                TextStyle::new(13.5).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            ui.styled_text(
                "Connect local/LAN servers (whisper.cpp, speaches, LocalAI) or cloud /v1/audio/transcriptions",
                TextStyle::new(11.2),
                ui.surface.secondary_color().fade(0.72),
            );
            ui.spacer();
            if api_active {
                ui.styled_text(
                    "Active",
                    TextStyle::new(12.0).weight(Weight::Semibold),
                    accent_secondary(ui.ctx),
                );
            }
            let exp_lbl = if expanded { "Hide ▴" } else { "Configure ▾" };
            if murmur_button(ui, exp_lbl, MurmurBtn::Quiet).clicked() {
                toggle_expand = true;
            }
        });

        if expanded {
            ui.styled_text(
                "Audio is uploaded as 16 kHz WAV to your endpoint only when selected as the active model. Vocabulary hotwords are sent in the prompt field and post-processed locally.",
                TextStyle::new(11.0),
                ui.surface.secondary_color().fade(0.64),
            );

            // Configured API endpoint chips (click to activate; × removes endpoint)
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
                    settings.active_model_id = id;
                    dirty = true;
                    ui.ctx
                        .toast(Some(Icon::Check), format!("Active API: {name}"));
                }
                if let Some(rm) = remove_idx {
                    let removed = settings.api_endpoints.remove(rm);
                    if settings.active_model_id == removed.id {
                        settings.active_model_id = "tinyasr-en".into();
                    }
                    dirty = true;
                    ui.ctx
                        .toast(Some(Icon::Trash), format!("Removed API {}", removed.name));
                }
            }

            // Row 1: Base URL + Model name
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let avail = ui.available_width();
                let url_w = ((avail - 12.0) * 0.64).clamp(200.0, 460.0);
                let model_w = (avail - url_w - 8.0).clamp(130.0, 260.0);
                ui.add(
                    TextEdit::new(&mut app.api_url_input)
                        .hint("Base URL (e.g. http://127.0.0.1:8000/v1)")
                        .width(url_w),
                );
                ui.add(
                    TextEdit::new(&mut app.api_model_input)
                        .hint("Model (e.g. whisper-1)")
                        .width(model_w),
                );
            });

            // Row 2: Friendly Name + Optional API Key + Language
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let avail = ui.available_width();
                let lang_w = 84.0;
                let name_w = ((avail - lang_w - 16.0) * 0.44).clamp(130.0, 280.0);
                let key_w = (avail - lang_w - name_w - 16.0).clamp(140.0, 320.0);
                ui.add(
                    TextEdit::new(&mut app.api_name_input)
                        .hint("Label (optional)")
                        .width(name_w),
                );
                ui.add(
                    TextEdit::new(&mut app.api_key_input)
                        .hint("API key (optional for local)")
                        .width(key_w),
                );
                ui.add(
                    TextEdit::new(&mut app.api_lang_input)
                        .hint("auto")
                        .width(lang_w),
                );
            });

            // Row 3: Test Connection + Add Endpoint + Live Status Readout
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let testing = app.api_testing.load(Ordering::Acquire);
                let test_lbl = if testing { "Testing..." } else { "Test" };
                if !testing && murmur_button(ui, test_lbl, MurmurBtn::Quiet).clicked() {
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
                    let _ = murmur_button(ui, test_lbl, MurmurBtn::Quiet);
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
                        settings.active_model_id = added.id.clone();
                        app.api_name_input.clear();
                        app.api_key_input.clear();
                        *app.api_test_status.lock() = None;
                        dirty = true;
                        ui.ctx
                            .toast(Some(Icon::Check), format!("Added & activated {}", added.name));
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
        }
    });

    if toggle_expand {
        app.api_expanded = Some(!expanded);
        ui.ctx.request_relayout();
    }

    dirty
}
