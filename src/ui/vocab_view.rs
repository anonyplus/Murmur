//! Clean, Progressive-Disclosure Vocabulary, Spoken Commands & Unified Pack Studio.
//!
//! - **Decluttered Control Deck:** Permanent prose walls replaced by crisp hover tooltips and
//!   a compact `?` info toggle (`studio_info_button`) + collapsible spoken-commands cheat sheet.
//! - **Aligned 30 px Controls:** Chamfered `studio_search_input` & `studio_text_input` align
//!   pixel-for-pixel with all buttons, segments, and toggles with zero clipped placeholder text.
//! - **Responsive Maximized Grid:** Centered `1320 px` workspace scaling pack cards `2 → 3 → 4`
//!   columns cleanly across compact, standard, and maximized displays.

use crate::catalog::{EngineKind, find_model};
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, anim_tuning, centered_workspace, hairline,
    micro_section_label, murmur_button, murmur_button_min_w, murmur_segment, murmur_slider,
    murmur_toggle, spawn_pick_vocab_export_dialog, spawn_pick_vocab_import_dialog, studio_badge,
    studio_info_button, studio_row, studio_search_input, studio_text_input, subtle_surface_id,
};
use crate::vocab::{
    BUILTIN_PACKS, DictationMode, ExportedVocabPreset, ReplacementRule, STARTER_TEMPLATES,
    VocabBiasMode, VocabPack,
};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;
use std::sync::Arc;

enum PackCardKind {
    Builtin(&'static str),
    Custom(usize),
}

/// Interactive label with a subtle dotted hover cue that reveals `tip` in a tooltip on hover.
fn hover_label(ui: &mut Ui, id_key: impl std::hash::Hash, text: &str, style: TextStyle, col: Color, tip: &str) {
    let layout = ui.layout_text(text, &style);
    let rect = ui.allocate_fixed(vec2(layout.size.x + 2.0, layout.size.y.max(20.0)));
    let id = ui.make_id(("v-tip", id_key));
    let r = ui.interact(id, rect, Sense::Hover);
    if r.hovered && !tip.is_empty() {
        tooltip(ui.ctx, id, rect, tip);
    }
    let text_r = Rect::from_min_size(
        vec2(rect.min.x, rect.center().y - layout.size.y * 0.5),
        layout.size,
    );
    ui.painter().text_centered(text_r, &layout, col, 1.0);
}

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    centered_workspace(ui, 1320.0, |ui| show_inner(app, ui));
}

fn show_inner(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut dirty = false;
    let mut slider_changed = false;
    let dark = ui.ctx.theme.dark;

    // 0. Consume native JSON Import / Export dialog results cleanly on UI thread
    if let Some(import_path) = app.vocab_import_path.lock().take() {
        match std::fs::read_to_string(&import_path)
            .map_err(|e| anyhow::anyhow!("{e}"))
            .and_then(|raw| ExportedVocabPreset::from_json_str(&raw))
        {
            Ok(preset) => {
                let target_builtin = preset
                    .source_builtin_id
                    .as_deref()
                    .filter(|bid| app.vocab_inspect_builtin == Some(*bid));
                if let Some(bid) = target_builtin {
                    settings.vocab.apply_imported_preset_to_builtin(bid, &preset);
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!(
                            "Applied '{}' ({} terms · {} rules)",
                            preset.name,
                            preset.terms.len(),
                            preset.replacements.len()
                        ),
                    );
                } else {
                    let t_cnt = preset.terms.len();
                    let r_cnt = preset.replacements.len();
                    let (name, idx) = settings.vocab.import_preset(preset);
                    app.vocab_inspect_builtin = None;
                    app.vocab_inspect_custom = Some(idx);
                    app.selected_pack_idx = idx;
                    app.vocab_creating_pack = false;
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Imported '{name}' ({t_cnt} terms · {r_cnt} rules)"),
                    );
                }
                ui.ctx.request_relayout();
            }
            Err(e) => {
                ui.ctx
                    .toast(Some(Icon::Warning), format!("Invalid vocabulary JSON: {e}"));
            }
        }
    }

    if let Some(exp) = app.vocab_export_req.lock().take() {
        let preset_opt = if let Some(ref bid) = exp.builtin_id {
            settings.vocab.export_builtin_preset(bid)
        } else if let Some(idx) = exp.custom_pack_idx {
            settings.vocab.export_custom_pack(idx)
        } else {
            None
        };
        if let Some(preset) = preset_opt {
            match preset
                .to_json_pretty()
                .and_then(|json| Ok(std::fs::write(&exp.path, json)?))
            {
                Ok(()) => {
                    let fname = exp
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("preset.json");
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Exported '{}' → {fname}", preset.name),
                    );
                }
                Err(e) => {
                    ui.ctx
                        .toast(Some(Icon::Warning), format!("Export failed: {e}"));
                }
            }
        }
    }

    if let Some(ci) = app.vocab_inspect_custom
        && ci >= settings.vocab.packs.len()
    {
        app.vocab_inspect_custom = None;
    }

    let eff_model_id = app.core.engines.effective_model_id(&settings);
    let active_engine_banner = match eff_model_id.as_deref() {
        Some(id) if id.starts_with("api:") => {
            "API mode: top-64 prompt hotwords + 100% local O(N) & phonetic rescue"
        }
        Some(id) => match find_model(id).map(|s| s.engine) {
            Some(EngineKind::TinyAsr) => {
                "TinyASR: top-64 ContextGraph biasing + 100% local O(N) & phonetic rescue"
            }
            _ => "Local GGUF: top-64 vocabulary hint + 100% local O(N) & phonetic rescue",
        },
        None => "100% local O(N) phrase rules, canonical casing & phonetic rescue",
    };

    let (active_terms, active_rules) = settings.vocab.active_counts();
    let all_builtins_on = settings.vocab.all_builtins_enabled();

    // 1. Compact Dictation Mode & Biasing Control Deck (progressive disclosure via `?` info button!)
    subtle_surface_id(ui, "vocab-modes-deck", vec2(14.0, 11.0), |ui| {
        ui.spacing = 9.0;
        let avail_w = ui.available_width();
        let wide = avail_w >= 860.0;

        if wide {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 10.0;
                hover_label(
                    ui,
                    "dm-lbl",
                    "Dictation mode",
                    TextStyle::new(12.2).weight(Weight::Semibold),
                    ui.surface.text_color(),
                    settings.vocab.dictation_mode.description(),
                );
                let mut dm_idx = settings.vocab.dictation_mode.index();
                if murmur_segment(ui, &mut dm_idx, &["Natural", "Commands", "Literal"], 220.0) {
                    settings.vocab.dictation_mode = DictationMode::from_index(dm_idx);
                    dirty = true;
                }
                if settings.vocab.dictation_mode == DictationMode::Commands {
                    let lbl = if app.vocab_show_commands_help {
                        "Commands ▴"
                    } else {
                        "Commands ▾"
                    };
                    if murmur_button_min_w(ui, lbl, MurmurBtn::Quiet, 94.0).clicked() {
                        app.vocab_show_commands_help = !app.vocab_show_commands_help;
                        ui.ctx.request_relayout();
                    }
                }

                ui.spacer();

                hover_label(
                    ui,
                    "bm-lbl",
                    "Biasing",
                    TextStyle::new(12.2).weight(Weight::Semibold),
                    ui.surface.text_color(),
                    settings.vocab.bias_mode.description(),
                );
                let mut bm_idx = settings.vocab.bias_mode.index();
                if murmur_segment(ui, &mut bm_idx, &["Smart", "Fixed", "Off"], 192.0) {
                    settings.vocab.bias_mode = VocabBiasMode::from_index(bm_idx);
                    dirty = true;
                }

                let help_tip = format!("How vocabulary boosts accuracy · {active_engine_banner}");
                if studio_info_button(ui, "vocab-help", app.vocab_show_help, &help_tip).clicked() {
                    app.vocab_show_help = !app.vocab_show_help;
                    ui.ctx.request_relayout();
                }
            });
        } else {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                hover_label(
                    ui,
                    "dm-lbl-sm",
                    "Dictation mode",
                    TextStyle::new(12.2).weight(Weight::Semibold),
                    ui.surface.text_color(),
                    settings.vocab.dictation_mode.description(),
                );
                ui.spacer();
                if settings.vocab.dictation_mode == DictationMode::Commands {
                    let lbl = if app.vocab_show_commands_help {
                        "Commands ▴"
                    } else {
                        "Commands ▾"
                    };
                    if murmur_button_min_w(ui, lbl, MurmurBtn::Quiet, 92.0).clicked() {
                        app.vocab_show_commands_help = !app.vocab_show_commands_help;
                        ui.ctx.request_relayout();
                    }
                }
                let mut dm_idx = settings.vocab.dictation_mode.index();
                if murmur_segment(ui, &mut dm_idx, &["Natural", "Commands", "Literal"], 220.0) {
                    settings.vocab.dictation_mode = DictationMode::from_index(dm_idx);
                    dirty = true;
                }
                let help_tip = format!("How vocabulary boosts accuracy · {active_engine_banner}");
                if studio_info_button(ui, "vocab-help-sm", app.vocab_show_help, &help_tip).clicked()
                {
                    app.vocab_show_help = !app.vocab_show_help;
                    ui.ctx.request_relayout();
                }
            });
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                hover_label(
                    ui,
                    "bm-lbl-sm",
                    "Vocab biasing",
                    TextStyle::new(12.2).weight(Weight::Semibold),
                    ui.surface.text_color(),
                    settings.vocab.bias_mode.description(),
                );
                ui.spacer();
                let mut bm_idx = settings.vocab.bias_mode.index();
                if murmur_segment(ui, &mut bm_idx, &["Smart", "Fixed", "Off"], 204.0) {
                    settings.vocab.bias_mode = VocabBiasMode::from_index(bm_idx);
                    dirty = true;
                }
            });
        }

        // Collapsible Spoken Commands reference (only shown on demand!)
        if settings.vocab.dictation_mode == DictationMode::Commands && app.vocab_show_commands_help
        {
            ui.styled_text(
                "\"comma\" → ,  ·  \"period\" / \"full stop\" → .  ·  \"new line\" / \"new paragraph\"  ·  \"120 over 80\" → 120/80  ·  \"37 point 5\" → 37.5  ·  \"scratch that\" (undo last clause)  ·  Arabic: \"فاصلة\" / \"نقطة\" / \"سطر جديد\"",
                TextStyle::new(10.8).wrap(ui.available_width().max(240.0)),
                accent_secondary(ui.ctx).fade(0.92),
            );
        }

        hairline(ui);

        studio_row(ui, 28.0, |ui| {
            ui.spacing = 10.0;
            if settings.vocab.bias_mode != VocabBiasMode::Off {
                let lbl = format!("Bias {:.1}", settings.vocab.context_bias_score);
                hover_label(
                    ui,
                    "bias-val",
                    &lbl,
                    TextStyle::new(12.0).weight(Weight::Medium),
                    ui.surface.text_color().fade(0.88),
                    "Decoder hotword priority (0.5 gentle → 2.0 balanced → 4.0 strong)",
                );
                let accent = ui.ctx.theme.accent;
                let slider_w = if avail_w < 680.0 { 110.0 } else { 148.0 };
                if murmur_slider(
                    ui,
                    &mut settings.vocab.context_bias_score,
                    0.5..=4.0,
                    slider_w,
                    accent,
                ) {
                    slider_changed = true;
                }
            } else {
                ui.styled_text(
                    "Vocabulary biasing bypassed (packs & rules stay saved)",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color().fade(0.68),
                );
            }
            ui.spacer();
            if settings.vocab.bias_mode == VocabBiasMode::Smart {
                hover_label(
                    ui,
                    "phon-lbl",
                    "Phonetic rescue",
                    TextStyle::new(11.8),
                    ui.surface.secondary_color(),
                    "Repairs sound-alike rare terms (e.g. \"metaprolol\" → \"metoprolol\") while shielding normal English",
                );
                if murmur_toggle(ui, &mut settings.vocab.phonetic_rescue) {
                    dirty = true;
                }
                ui.space(8.0);
            }
            if settings.vocab.dictation_mode != DictationMode::Literal {
                hover_label(
                    ui,
                    "fill-lbl",
                    "Strip fillers",
                    TextStyle::new(11.8),
                    ui.surface.secondary_color(),
                    "Removes spoken hesitation fillers (\"um\", \"uh\", \"erm\")",
                );
                if murmur_toggle(ui, &mut settings.vocab.remove_fillers) {
                    dirty = true;
                }
            } else {
                ui.styled_text(
                    "Literal preserves fillers",
                    TextStyle::new(11.0),
                    ui.surface.secondary_color().fade(0.55),
                );
            }
        });
    });

    // Optional on-demand "? How Vocabulary Boosts Accuracy" drawer (hidden by default!)
    if app.vocab_show_help {
        subtle_surface_id(ui, "vocab-how-it-works", vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            studio_row(ui, 24.0, |ui| {
                micro_section_label(ui, "How Vocabulary Boosts Accuracy");
                ui.spacer();
                ui.styled_text(
                    active_engine_banner,
                    TextStyle::new(10.6),
                    ui.surface.secondary_color().fade(0.70),
                );
            });
            let guide_cols = if ui.available_width() < 740.0 { 1 } else { 3 };
            ui.grid(guide_cols, 14.0, |ui, col| {
                let (title, body) = match col {
                    0 => (
                        "1. Vocabulary Packs",
                        "Toggle built-in domain lexicons or create your own. Edit any built-in pack non-destructively, clone to a custom copy, export JSON, or restore defaults.",
                    ),
                    1 => (
                        "2. Priority Hotwords",
                        "Top-64 priority terms steer TinyASR ContextGraph, local GGUF hints, and API prompts so rare names, medications, and jargon stay accurate.",
                    ),
                    _ => (
                        "3. Exact Rules (spoken → written)",
                        "Deterministic O(N) word-boundary replacements + shielded phonetic rescue run locally across every engine (e.g. cube control → kubectl).",
                    ),
                };
                ui.spacing = 2.0;
                ui.styled_text(
                    title,
                    TextStyle::new(11.6).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.styled_text(
                    body,
                    TextStyle::new(10.5).wrap(ui.available_width().max(160.0)),
                    ui.surface.secondary_color().fade(0.68),
                );
            });
        });
    }

    // 2. Unified Vocabulary Packs Header + Pixel-Aligned 30 px Chamfered Search Bar
    studio_row(ui, 30.0, |ui| {
        ui.spacing = 8.0;
        hover_label(
            ui,
            "packs-hdr",
            "VOCABULARY PACKS",
            TextStyle::new(10.5).weight(Weight::Semibold),
            ui.ctx
                .theme
                .accent
                .fade(if dark { 0.82 } else { 0.88 }),
            "Toggle built-in packs or create your own. Click Edit to add/remove terms, save as custom, restore defaults, or export JSON.",
        );
        studio_badge(
            ui,
            &format!("{active_terms} terms · {active_rules} rules"),
            accent_secondary(ui.ctx),
        );
        ui.spacer();

        let fw = (ui.available_width() - 340.0).clamp(190.0, 280.0);
        studio_search_input(ui, &mut app.vocab_search, "Filter packs & terms...", fw);

        let new_lbl = if app.vocab_creating_pack {
            "Close New"
        } else {
            "+ New Pack"
        };
        if murmur_button_min_w(ui, new_lbl, MurmurBtn::Quiet, 94.0).clicked() {
            app.vocab_creating_pack = !app.vocab_creating_pack;
            ui.ctx.request_relayout();
        }
        if murmur_button_min_w(ui, "Import JSON", MurmurBtn::Quiet, 94.0).clicked() {
            spawn_pick_vocab_import_dialog(
                app.main_hwnd,
                app.core.paths.data_dir.clone(),
                Arc::clone(&app.vocab_import_path),
                Arc::clone(&app.waker_slot),
            );
        }
        let all_lbl = if all_builtins_on {
            "Disable Built-in"
        } else {
            "Enable All"
        };
        if murmur_button_min_w(
            ui,
            all_lbl,
            if all_builtins_on {
                MurmurBtn::Quiet
            } else {
                MurmurBtn::Primary
            },
            114.0,
        )
        .clicked()
        {
            settings.vocab.set_all_builtins(!all_builtins_on);
            dirty = true;
        }
    });

    // Inline "+ New Pack" Creator Drawer
    if app.vocab_creating_pack {
        subtle_surface_id(ui, "vocab-create-pack", vec2(14.0, 11.0), |ui| {
            ui.spacing = 8.0;
            studio_row(ui, 30.0, |ui| {
                ui.styled_text(
                    "Create a Custom Vocabulary Pack",
                    TextStyle::new(12.5).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.spacer();
                if murmur_button_min_w(ui, "Close", MurmurBtn::Quiet, 64.0).clicked() {
                    app.vocab_creating_pack = false;
                    ui.ctx.request_relayout();
                }
            });

            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 94.0).max(180.0);
                studio_text_input(
                    ui,
                    &mut app.new_pack_name,
                    "Pack name (e.g. Clinic Notes, DevOps, Legal)...",
                    w,
                );
                if murmur_button_min_w(ui, "Create", MurmurBtn::Primary, 84.0).clicked() {
                    let name = app.new_pack_name.trim().to_string();
                    if !name.is_empty() {
                        settings.vocab.packs.push(VocabPack {
                            name,
                            enabled: true,
                            terms: Vec::new(),
                            replacements: Vec::new(),
                        });
                        let idx = settings.vocab.packs.len() - 1;
                        app.selected_pack_idx = idx;
                        app.vocab_inspect_builtin = None;
                        app.vocab_inspect_custom = Some(idx);
                        app.new_pack_name.clear();
                        app.vocab_creating_pack = false;
                        dirty = true;
                    }
                }
            });

            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                ui.caption("Starter templates:");
                for tpl in STARTER_TEMPLATES {
                    let exists = settings
                        .vocab
                        .packs
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(tpl.name));
                    if !exists
                        && murmur_button(
                            ui,
                            &format!(
                                "+ {} ({}w · {}r)",
                                tpl.name,
                                tpl.terms.len(),
                                tpl.replacements.len()
                            ),
                            MurmurBtn::Quiet,
                        )
                        .clicked()
                    {
                        settings.vocab.packs.push(tpl.instantiate());
                        let idx = settings.vocab.packs.len() - 1;
                        app.selected_pack_idx = idx;
                        app.vocab_inspect_builtin = None;
                        app.vocab_inspect_custom = Some(idx);
                        app.vocab_creating_pack = false;
                        dirty = true;
                    }
                }
            });
        });
    }

    let q = app.vocab_search.trim().to_ascii_lowercase();

    // Unified filtered pack list: Custom Packs first, then Built-in Domain & Language Packs
    let mut cards: Vec<(PackCardKind, usize)> = Vec::new();
    for (idx, pack) in settings.vocab.packs.iter().enumerate() {
        if q.is_empty() {
            cards.push((PackCardKind::Custom(idx), 0));
        } else {
            let name_hit = pack.name.to_ascii_lowercase().contains(&q);
            let term_hits = pack
                .terms
                .iter()
                .filter(|t| t.to_ascii_lowercase().contains(&q))
                .count();
            let rule_hits = pack
                .replacements
                .iter()
                .filter(|r| {
                    r.spoken.to_ascii_lowercase().contains(&q)
                        || r.written.to_ascii_lowercase().contains(&q)
                })
                .count();
            let hits = term_hits + rule_hits;
            if name_hit || hits > 0 {
                cards.push((PackCardKind::Custom(idx), hits));
            }
        }
    }
    for spec in BUILTIN_PACKS {
        if q.is_empty() {
            cards.push((PackCardKind::Builtin(spec.id), 0));
        } else {
            let meta_hit = spec.name.to_ascii_lowercase().contains(&q)
                || spec.description.to_ascii_lowercase().contains(&q);
            let eff_terms = settings.vocab.effective_builtin_terms(spec.id);
            let eff_rules = settings.vocab.effective_builtin_rules(spec.id);
            let term_hits = eff_terms
                .iter()
                .filter(|t| t.to_ascii_lowercase().contains(&q))
                .count();
            let rule_hits = eff_rules
                .iter()
                .filter(|r| {
                    r.spoken.to_ascii_lowercase().contains(&q)
                        || r.written.to_ascii_lowercase().contains(&q)
                })
                .count();
            let hits = term_hits + rule_hits;
            if meta_hit || hits > 0 {
                cards.push((PackCardKind::Builtin(spec.id), hits));
            }
        }
    }

    if cards.is_empty() {
        ui.caption("No vocabulary packs match your filter.");
    } else {
        // Responsive 2 → 3 → 4 column grid so maximized windows use width efficiently!
        let avail_w = ui.available_width();
        let pack_cols = if avail_w >= 1100.0 {
            4
        } else if avail_w >= 740.0 {
            3
        } else {
            2
        };
        let mut click_builtin: Option<&'static str> = None;
        let mut click_custom: Option<usize> = None;

        ui.grid(pack_cols, 10.0, |ui, col| {
            ui.spacing = 10.0;
            for (pos, (kind, match_hits)) in cards.iter().enumerate() {
                if pos % pack_cols != col {
                    continue;
                }
                match *kind {
                    PackCardKind::Builtin(bid) => {
                        let Some(spec) = BUILTIN_PACKS.iter().find(|s| s.id == bid) else {
                            continue;
                        };
                        let t_cnt = settings.vocab.effective_builtin_terms(bid).len();
                        let r_cnt = settings.vocab.effective_builtin_rules(bid).len();
                        let customized = settings.vocab.builtin_has_customizations(bid);
                        let mut on = settings.vocab.is_builtin_enabled(bid);
                        let inspecting = app.vocab_inspect_builtin == Some(bid);

                        subtle_surface_id(ui, ("uni-pack-bi", bid), vec2(12.0, 10.0), |ui| {
                            ui.spacing = 6.0;
                            studio_row(ui, 24.0, |ui| {
                                ui.spacing = 6.0;
                                hover_label(
                                    ui,
                                    ("bi-name", bid),
                                    spec.name,
                                    TextStyle::new(12.4).weight(Weight::Semibold),
                                    ui.surface.text_color(),
                                    spec.description,
                                );
                                if customized {
                                    ui.styled_text(
                                        "· Edited",
                                        TextStyle::new(10.2).weight(Weight::Semibold),
                                        ui.ctx.theme.accent,
                                    );
                                }
                                ui.spacer();
                                if murmur_toggle(ui, &mut on) {
                                    settings.vocab.set_builtin_enabled(bid, on);
                                    dirty = true;
                                }
                            });
                            studio_row(ui, 30.0, |ui| {
                                ui.spacing = 6.0;
                                let stat = if !q.is_empty() && *match_hits > 0 {
                                    format!("{match_hits} matches · {t_cnt}w")
                                } else {
                                    format!("{t_cnt} terms · {r_cnt} rules")
                                };
                                ui.styled_text(
                                    &stat,
                                    TextStyle::new(10.8).weight(Weight::Medium),
                                    if !q.is_empty() && *match_hits > 0 {
                                        ui.ctx.theme.accent
                                    } else if on && settings.vocab.bias_mode != VocabBiasMode::Off {
                                        accent_secondary(ui.ctx)
                                    } else {
                                        ui.surface.secondary_color().fade(0.56)
                                    },
                                );
                                ui.spacer();
                                let lbl = if inspecting { "Hide ▴" } else { "Edit ▾" };
                                if murmur_button_min_w(ui, lbl, MurmurBtn::Quiet, 68.0).clicked() {
                                    click_builtin = Some(bid);
                                }
                            });
                        });
                    }
                    PackCardKind::Custom(cidx) => {
                        let Some(pack) = settings.vocab.packs.get_mut(cidx) else {
                            continue;
                        };
                        let name = pack.name.clone();
                        let t_cnt = pack.terms.len();
                        let r_cnt = pack.replacements.len();
                        let inspecting = app.vocab_inspect_custom == Some(cidx);

                        subtle_surface_id(ui, ("uni-pack-cu", cidx), vec2(12.0, 10.0), |ui| {
                            ui.spacing = 6.0;
                            studio_row(ui, 24.0, |ui| {
                                ui.spacing = 6.0;
                                hover_label(
                                    ui,
                                    ("cu-name", cidx),
                                    &name,
                                    TextStyle::new(12.4).weight(Weight::Semibold),
                                    ui.surface.text_color(),
                                    "Custom user vocabulary pack (fully editable & exportable as JSON)",
                                );
                                ui.styled_text(
                                    "· Custom",
                                    TextStyle::new(10.2).weight(Weight::Semibold),
                                    accent_secondary(ui.ctx),
                                );
                                ui.spacer();
                                if murmur_toggle(ui, &mut pack.enabled) {
                                    dirty = true;
                                }
                            });
                            studio_row(ui, 30.0, |ui| {
                                ui.spacing = 6.0;
                                let stat = if !q.is_empty() && *match_hits > 0 {
                                    format!("{match_hits} matches · {t_cnt}w")
                                } else {
                                    format!("{t_cnt} terms · {r_cnt} rules")
                                };
                                ui.styled_text(
                                    &stat,
                                    TextStyle::new(10.8).weight(Weight::Medium),
                                    if !q.is_empty() && *match_hits > 0 {
                                        ui.ctx.theme.accent
                                    } else if pack.enabled
                                        && settings.vocab.bias_mode != VocabBiasMode::Off
                                    {
                                        accent_secondary(ui.ctx)
                                    } else {
                                        ui.surface.secondary_color().fade(0.56)
                                    },
                                );
                                ui.spacer();
                                let lbl = if inspecting { "Hide ▴" } else { "Edit ▾" };
                                if murmur_button_min_w(ui, lbl, MurmurBtn::Quiet, 68.0).clicked() {
                                    click_custom = Some(cidx);
                                }
                            });
                        });
                    }
                }
            }
        });

        if let Some(bid) = click_builtin {
            app.vocab_inspect_custom = None;
            app.vocab_inspect_builtin = if app.vocab_inspect_builtin == Some(bid) {
                None
            } else {
                Some(bid)
            };
            app.vocab_builtin_new_term.clear();
            app.vocab_builtin_new_spoken.clear();
            app.vocab_builtin_new_written.clear();
            ui.ctx.request_relayout();
        }
        if let Some(ci) = click_custom {
            app.vocab_inspect_builtin = None;
            app.vocab_inspect_custom = if app.vocab_inspect_custom == Some(ci) {
                None
            } else {
                Some(ci)
            };
            app.selected_pack_idx = ci;
            app.pack_new_term.clear();
            app.pack_new_spoken.clear();
            app.pack_new_written.clear();
            ui.ctx.request_relayout();
        }
    }

    // 2a. Interactive Built-In Pack Editor Drawer
    if let Some(insp_id) = app.vocab_inspect_builtin
        && let Some(spec) = BUILTIN_PACKS.iter().find(|s| s.id == insp_id)
    {
        let eff_terms = settings.vocab.effective_builtin_terms(insp_id);
        let eff_rules = settings.vocab.effective_builtin_rules(insp_id);
        let is_customized = settings.vocab.builtin_has_customizations(insp_id);

        subtle_surface_id(ui, ("builtin-pack-editor", insp_id), vec2(14.0, 12.0), |ui| {
            ui.spacing = 9.0;
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                ui.styled_text(
                    &format!("{} — Pack Editor", spec.name),
                    TextStyle::new(13.0).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.styled_text(
                    &format!("{} terms · {} rules", eff_terms.len(), eff_rules.len()),
                    TextStyle::new(11.0),
                    ui.surface.secondary_color().fade(0.70),
                );
                ui.spacer();
                if murmur_button_min_w(ui, "Export JSON", MurmurBtn::Quiet, 94.0).clicked() {
                    spawn_pick_vocab_export_dialog(
                        app.main_hwnd,
                        app.core.paths.data_dir.clone(),
                        format!("murmur-vocab-{insp_id}.json"),
                        Some(insp_id.to_string()),
                        None,
                        Arc::clone(&app.vocab_export_req),
                        Arc::clone(&app.waker_slot),
                    );
                }
                if murmur_button_min_w(ui, "Save as Custom", MurmurBtn::Quiet, 114.0).clicked()
                    && let Some(new_idx) = settings.vocab.clone_builtin_to_custom_pack(insp_id)
                {
                    app.selected_pack_idx = new_idx;
                    app.vocab_inspect_builtin = None;
                    app.vocab_inspect_custom = Some(new_idx);
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Saved '{}' as an editable Custom Pack", spec.name),
                    );
                }
                if is_customized
                    && murmur_button_min_w(ui, "Restore Defaults", MurmurBtn::Danger, 116.0)
                        .clicked()
                {
                    settings.vocab.reset_builtin_overrides(insp_id);
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Restored factory defaults for '{}'", spec.name),
                    );
                }
                if murmur_button_min_w(ui, "Close", MurmurBtn::Quiet, 62.0).clicked() {
                    app.vocab_inspect_builtin = None;
                    ui.ctx.request_relayout();
                }
            });

            hairline(ui);

            micro_section_label(ui, "Terms (click × on any term to exclude)");
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 86.0).max(160.0);
                studio_text_input(
                    ui,
                    &mut app.vocab_builtin_new_term,
                    &format!("Add term to {}...", spec.name),
                    w,
                );
                if murmur_button_min_w(ui, "Add", MurmurBtn::Primary, 76.0).clicked() {
                    let term = app.vocab_builtin_new_term.trim().to_string();
                    if !term.is_empty() && settings.vocab.add_builtin_term(insp_id, &term) {
                        app.vocab_builtin_new_term.clear();
                        dirty = true;
                    }
                }
            });

            let matched_terms: Vec<String> = eff_terms
                .iter()
                .filter(|t| q.is_empty() || t.to_ascii_lowercase().contains(&q))
                .cloned()
                .collect();
            let shown_terms: Vec<String> = matched_terms.iter().take(30).cloned().collect();
            if let Some(rm_idx) = draw_term_chips(ui, "bi-hw", &shown_terms, "", dark)
                && let Some(term) = shown_terms.get(rm_idx)
                && settings.vocab.remove_builtin_term(insp_id, term)
            {
                dirty = true;
            }
            if matched_terms.len() > 30 {
                ui.styled_text(
                    &format!(
                        "Showing first 30 of {} matching terms — use Filter above to jump to any term.",
                        matched_terms.len()
                    ),
                    TextStyle::new(10.6),
                    ui.surface.secondary_color().fade(0.62),
                );
            }

            hairline(ui);

            micro_section_label(ui, "Spoken → Written Rules (click × to disable)");
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let half = ((ui.available_width() - 92.0) * 0.5).max(110.0);
                studio_text_input(
                    ui,
                    &mut app.vocab_builtin_new_spoken,
                    "Spoken phrase",
                    half,
                );
                studio_text_input(
                    ui,
                    &mut app.vocab_builtin_new_written,
                    "Written form",
                    half,
                );
                if murmur_button_min_w(ui, "Add", MurmurBtn::Quiet, 76.0).clicked() {
                    let sp = app.vocab_builtin_new_spoken.trim().to_string();
                    let wr = app.vocab_builtin_new_written.trim().to_string();
                    if !sp.is_empty()
                        && !wr.is_empty()
                        && settings.vocab.upsert_builtin_rule(insp_id, &sp, &wr)
                    {
                        app.vocab_builtin_new_spoken.clear();
                        app.vocab_builtin_new_written.clear();
                        dirty = true;
                    }
                }
            });

            let matched_rules: Vec<ReplacementRule> = eff_rules
                .iter()
                .filter(|r| {
                    q.is_empty()
                        || r.spoken.to_ascii_lowercase().contains(&q)
                        || r.written.to_ascii_lowercase().contains(&q)
                })
                .cloned()
                .collect();
            let shown_rules: Vec<ReplacementRule> = matched_rules.iter().take(12).cloned().collect();
            if let Some(rm_idx) = draw_rule_grid(ui, "bi-rule", &shown_rules, "", dark)
                && let Some(rule) = shown_rules.get(rm_idx)
                && settings.vocab.remove_builtin_rule(insp_id, &rule.spoken)
            {
                dirty = true;
            }
            if matched_rules.len() > 12 {
                ui.styled_text(
                    &format!(
                        "Showing first 12 of {} matching rules — type in Filter above to narrow down.",
                        matched_rules.len()
                    ),
                    TextStyle::new(10.6),
                    ui.surface.secondary_color().fade(0.62),
                );
            }
        });
    }

    // 2b. Interactive Custom Pack Editor Drawer
    if let Some(cidx) = app.vocab_inspect_custom
        && let Some(pack) = settings.vocab.packs.get_mut(cidx)
    {
        let mut delete_pack = false;
        let pack_name = pack.name.clone();
        subtle_surface_id(ui, ("custom-pack-editor", cidx), vec2(14.0, 12.0), |ui| {
            ui.spacing = 9.0;
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                ui.styled_text(
                    &format!("{pack_name} — Custom Pack Editor"),
                    TextStyle::new(13.0).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.styled_text(
                    &format!(
                        "{} terms · {} rules",
                        pack.terms.len(),
                        pack.replacements.len()
                    ),
                    TextStyle::new(11.0),
                    ui.surface.secondary_color().fade(0.70),
                );
                ui.spacer();
                if murmur_button_min_w(ui, "Export JSON", MurmurBtn::Quiet, 94.0).clicked() {
                    let slug: String = pack_name
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() {
                                c.to_ascii_lowercase()
                            } else {
                                '-'
                            }
                        })
                        .collect();
                    spawn_pick_vocab_export_dialog(
                        app.main_hwnd,
                        app.core.paths.data_dir.clone(),
                        format!("murmur-vocab-{}.json", slug.trim_matches('-')),
                        None,
                        Some(cidx),
                        Arc::clone(&app.vocab_export_req),
                        Arc::clone(&app.waker_slot),
                    );
                }
                if murmur_button_min_w(ui, "Delete Pack", MurmurBtn::Danger, 96.0).clicked() {
                    delete_pack = true;
                }
                if murmur_button_min_w(ui, "Close", MurmurBtn::Quiet, 62.0).clicked() {
                    app.vocab_inspect_custom = None;
                    ui.ctx.request_relayout();
                }
            });

            hairline(ui);

            micro_section_label(ui, "Pack Hotwords");
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 86.0).max(160.0);
                studio_text_input(ui, &mut app.pack_new_term, "Add hotword to this pack...", w);
                if murmur_button_min_w(ui, "Add", MurmurBtn::Primary, 76.0).clicked() {
                    let t = app.pack_new_term.trim().to_string();
                    if !t.is_empty() && !pack.terms.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                        pack.terms.push(t);
                        app.pack_new_term.clear();
                        dirty = true;
                    }
                }
            });
            if let Some(rm) = draw_term_chips(ui, "pk-hw", &pack.terms, &q, dark) {
                pack.terms.remove(rm);
                dirty = true;
            }

            hairline(ui);

            micro_section_label(ui, "Pack Exact Rules (spoken → written)");
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let half = ((ui.available_width() - 92.0) * 0.5).max(110.0);
                studio_text_input(ui, &mut app.pack_new_spoken, "Spoken phrase", half);
                studio_text_input(ui, &mut app.pack_new_written, "Written form", half);
                if murmur_button_min_w(ui, "Add", MurmurBtn::Quiet, 76.0).clicked() {
                    let sp = app.pack_new_spoken.trim().to_string();
                    let wr = app.pack_new_written.trim().to_string();
                    if !sp.is_empty() && !wr.is_empty() {
                        pack.replacements.push(ReplacementRule {
                            spoken: sp,
                            written: wr,
                        });
                        app.pack_new_spoken.clear();
                        app.pack_new_written.clear();
                        dirty = true;
                    }
                }
            });
            if let Some(rm) = draw_rule_grid(ui, "pk-rule", &pack.replacements, &q, dark) {
                pack.replacements.remove(rm);
                dirty = true;
            }
        });

        if delete_pack {
            settings.vocab.packs.remove(cidx);
            app.vocab_inspect_custom = None;
            dirty = true;
            ui.ctx
                .toast(Some(Icon::Trash), format!("Deleted pack '{pack_name}'"));
        }
    }

    ui.space(2.0);
    hairline(ui);

    // 3. Personal Overrides (Exact Rules | Priority Hotwords — crisp 30 px aligned controls)
    if app.vocab_tab > 1 {
        app.vocab_tab = 0;
    }
    let rep_label = format!("Exact Rules ({})", settings.vocab.replacements.len());
    let hw_label = format!("Priority Hotwords ({})", settings.vocab.custom_terms.len());

    studio_row(ui, 32.0, |ui| {
        ui.spacing = 10.0;
        let tip = if app.vocab_tab == 0 {
            "Personal Exact Rules apply globally on top of all active packs on exact word boundaries."
        } else {
            "Personal Priority Hotwords occupy the top-64 decoder priority slots across TinyASR, GGUF, and API engines."
        };
        hover_label(
            ui,
            "pers-ovr",
            "PERSONAL OVERRIDES",
            TextStyle::new(10.5).weight(Weight::Semibold),
            ui.ctx
                .theme
                .accent
                .fade(if dark { 0.82 } else { 0.88 }),
            tip,
        );
        let tabs = [rep_label.as_str(), hw_label.as_str()];
        let seg_w = if ui.available_width() < 640.0 {
            280.0
        } else {
            336.0
        };
        if murmur_segment(ui, &mut app.vocab_tab, &tabs, seg_w) {
            ui.ctx.request_relayout();
        }
        ui.spacer();
        if !q.is_empty() {
            ui.styled_text(
                &format!("Filtered by \"{q}\""),
                TextStyle::new(10.8),
                ui.ctx.theme.accent,
            );
        }
    });

    match app.vocab_tab {
        0 => {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let half = ((ui.available_width() - 92.0) * 0.5).max(120.0);
                studio_text_input(
                    ui,
                    &mut app.new_rule_spoken,
                    "Spoken phrase (e.g. cube control)",
                    half,
                );
                studio_text_input(
                    ui,
                    &mut app.new_rule_written,
                    "Written form (e.g. kubectl)",
                    half,
                );
                if murmur_button_min_w(ui, "Add", MurmurBtn::Primary, 76.0).clicked() {
                    let sp = app.new_rule_spoken.trim().to_string();
                    let wr = app.new_rule_written.trim().to_string();
                    if !sp.is_empty() && !wr.is_empty() {
                        settings.vocab.replacements.push(ReplacementRule {
                            spoken: sp,
                            written: wr,
                        });
                        app.new_rule_spoken.clear();
                        app.new_rule_written.clear();
                        dirty = true;
                    }
                }
            });

            if let Some(rm) = draw_rule_grid(ui, "std-rule", &settings.vocab.replacements, &q, dark)
            {
                settings.vocab.replacements.remove(rm);
                dirty = true;
            }
        }
        _ => {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 86.0).max(180.0);
                studio_text_input(
                    ui,
                    &mut app.new_term_input,
                    "Add priority hotword (e.g. Kubernetes, PostgreSQL, GraphQL)...",
                    w,
                );
                if murmur_button_min_w(ui, "Add", MurmurBtn::Primary, 76.0).clicked() {
                    let term = app.new_term_input.trim().to_string();
                    if !term.is_empty()
                        && !settings
                            .vocab
                            .custom_terms
                            .iter()
                            .any(|t| t.eq_ignore_ascii_case(&term))
                    {
                        settings.vocab.custom_terms.push(term);
                        app.new_term_input.clear();
                        dirty = true;
                    }
                }
            });

            if let Some(rm) = draw_term_chips(ui, "std-hw", &settings.vocab.custom_terms, &q, dark)
            {
                settings.vocab.custom_terms.remove(rm);
                dirty = true;
            }
        }
    }

    if dirty {
        *app.core.settings.lock() = settings;
        app.core.save_settings();
        ui.ctx.request_relayout();
    } else if slider_changed {
        *app.core.settings.lock() = settings;
        app.schedule_debounced_save(ui.ctx.time);
    }
}

fn draw_rule_grid(
    ui: &mut Ui,
    salt: &str,
    rules: &[ReplacementRule],
    q: &str,
    dark: bool,
) -> Option<usize> {
    let filtered: Vec<(usize, ReplacementRule)> = rules
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            q.is_empty()
                || r.spoken.to_ascii_lowercase().contains(q)
                || r.written.to_ascii_lowercase().contains(q)
        })
        .map(|(i, r)| (i, r.clone()))
        .collect();

    if filtered.is_empty() {
        ui.caption(if q.is_empty() {
            "No replacement rules yet."
        } else {
            "No replacement rules match your filter."
        });
        return None;
    }

    let mut remove_idx: Option<usize> = None;
    let cols = if ui.available_width() >= 1060.0 { 3 } else { 2 };
    ui.grid(cols, 10.0, |ui, col| {
        ui.spacing = 6.0;
        for (pos, (orig_idx, rule)) in filtered.iter().enumerate() {
            if pos % cols != col {
                continue;
            }
            if compact_rule_pill(ui, salt, *orig_idx, &rule.spoken, &rule.written, dark) {
                remove_idx = Some(*orig_idx);
            }
        }
    });
    remove_idx
}

fn draw_term_chips(
    ui: &mut Ui,
    salt: &str,
    terms: &[String],
    q: &str,
    dark: bool,
) -> Option<usize> {
    let filtered: Vec<(usize, String)> = terms
        .iter()
        .enumerate()
        .filter(|(_, t)| q.is_empty() || t.to_ascii_lowercase().contains(q))
        .map(|(i, t)| (i, t.clone()))
        .collect();

    if filtered.is_empty() {
        ui.caption(if q.is_empty() {
            "No hotwords yet."
        } else {
            "No hotwords match your filter."
        });
        return None;
    }

    let mut remove_term: Option<usize> = None;
    ui.horizontal(|ui| {
        ui.spacing = 8.0;
        for (orig_idx, term) in &filtered {
            if removable_term_chip(ui, salt, *orig_idx, term, dark) {
                remove_term = Some(*orig_idx);
            }
        }
    });
    remove_term
}

fn compact_rule_pill(
    ui: &mut Ui,
    salt: &str,
    idx: usize,
    spoken: &str,
    written: &str,
    dark: bool,
) -> bool {
    let w = ui.available_width();
    let h = 32.0;
    let rect = ui.allocate_min(vec2(w, h), vec2(120.0, h));
    let id = ui.make_id((salt, idx));
    let row_hov = ui
        .ctx
        .input
        .pointer
        .map(|pt| rect.contains(pt))
        .unwrap_or(false);
    let ht = ui.ctx.animate_bool(id.with("h"), row_hov, anim_tuning(0.11));

    let close_r =
        Rect::from_center_size(vec2(rect.max.x - 16.0, rect.center().y), vec2(22.0, 22.0));
    let cr = ui.interact(id.with("del"), close_r, Sense::Click);
    if cr.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let ch = ui
        .ctx
        .animate_bool(id.with("dh"), cr.hovered, anim_tuning(0.11));

    let sp_style = TextStyle::new(12.0).weight(Weight::Regular);
    let ar_style = TextStyle::new(11.0).weight(Weight::Regular);
    let wr_style = TextStyle::new(12.4).weight(Weight::Semibold);
    let max_half = ((w - 64.0) * 0.48).max(40.0);
    let sp_l = ui.layout_text(spoken, &sp_style.truncate(max_half));
    let ar_l = ui.layout_text("→", &ar_style);
    let wr_l = ui.layout_text(written, &wr_style.truncate(max_half));

    let sec_col = ui.surface.secondary_color();
    let txt_col = ui.surface.text_color();

    let mut p = ui.painter();
    let fill = if dark {
        Color::WHITE.alpha(0.030 + 0.025 * ht)
    } else {
        Color::BLACK.alpha(0.026 + 0.022 * ht)
    };
    let border = if dark {
        Color::WHITE.alpha(0.07 + 0.05 * ht)
    } else {
        Color::BLACK.alpha(0.07 + 0.04 * ht)
    };
    p.fill(rect, 6.0, fill);
    p.stroke(rect, 6.0, 1.0, border);

    let cy = rect.center().y;
    let mut x = rect.min.x + 11.0;
    p.text_centered(
        Rect::from_min_size(vec2(x, cy - sp_l.size.y * 0.5), sp_l.size),
        &sp_l,
        sec_col,
        1.0,
    );
    x += sp_l.size.x + 7.0;
    p.text_centered(
        Rect::from_min_size(vec2(x, cy - ar_l.size.y * 0.5), ar_l.size),
        &ar_l,
        sec_col.fade(0.45),
        1.0,
    );
    x += ar_l.size.x + 7.0;
    p.text_centered(
        Rect::from_min_size(vec2(x, cy - wr_l.size.y * 0.5), wr_l.size),
        &wr_l,
        txt_col,
        1.0,
    );

    let x_alpha = (0.18 + 0.82 * ht.max(ch)).clamp(0.0, 1.0);
    if ch > 0.01 {
        p.fill(close_r, Corner::Capsule, Color::hex(0xEF4444).alpha(0.18 * ch));
    }
    let x_col = sec_col.lerp(Color::hex(0xF87171), ch).fade(x_alpha);
    p.icon(close_r.center(), 11.0, Icon::Close, x_col);

    cr.clicked
}

fn removable_term_chip(ui: &mut Ui, salt: &str, idx: usize, term: &str, dark: bool) -> bool {
    let style = TextStyle::new(12.0).weight(Weight::Medium);
    let layout = ui.layout_text(term, &style);
    let rect = ui.allocate_fixed(vec2(layout.size.x + 34.0, 28.0));
    let id = ui.make_id((salt, idx));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered, anim_tuning(0.11));
    let txt_col = ui.surface.text_color();
    let ico_col = ui.surface.secondary_color().lerp(Color::hex(0xF87171), hov);
    let mut p = ui.painter();
    p.fill(
        rect,
        6.0,
        if dark {
            Color::WHITE.alpha(0.055 + 0.045 * hov)
        } else {
            Color::BLACK.alpha(0.045 + 0.035 * hov)
        },
    );
    p.stroke(
        rect,
        6.0,
        1.0,
        if dark {
            Color::WHITE.alpha(0.10 + 0.08 * hov)
        } else {
            Color::BLACK.alpha(0.09 + 0.07 * hov)
        },
    );
    let cy = rect.center().y;
    p.text_centered(
        Rect::from_min_size(vec2(rect.min.x + 11.0, cy - layout.size.y * 0.5), layout.size),
        &layout,
        txt_col,
        1.0,
    );
    p.icon(vec2(rect.max.x - 13.0, cy), 10.5, Icon::Close, ico_col);
    r.clicked
}
