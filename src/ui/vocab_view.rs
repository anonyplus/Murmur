//! Open-Source Transparent Vocabulary & User-Creatable Packs Studio.
//!
//! Zero personal packs baked in. Users can create custom packs (or load optional generic
//! starter templates like Engineering / Medical / Finance & Legal), inspect EVERY exact
//! hotword and `spoken -> written` replacement rule inside each pack, toggle packs on/off
//! in one click, and search/manage everything cleanly in a compact 2-column grid.

use crate::catalog::{EngineKind, find_model};
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, fixed_width_label, glass_toggle_chip, hairline,
    micro_section_label, murmur_button, murmur_segment, murmur_slider, murmur_toggle,
    subtle_surface_id,
};
use crate::vocab::{
    BUILTIN_PACKS, ReplacementRule, STARTER_TEMPLATES, VocabPack, builtin_pack_data,
};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut dirty = false;
    let mut slider_changed = false;
    let dark = ui.ctx.theme.dark;

    let eff_model_id = app.core.engines.effective_model_id(&settings);
    let active_engine_banner = match eff_model_id.as_deref() {
        Some(id) if id.starts_with("api:") => {
            "API mode: top-64 terms in prompt + 100% local O(N) & phonetic rescue"
        }
        Some(id) => match find_model(id).map(|s| s.engine) {
            Some(EngineKind::TinyAsr) => {
                "TinyASR: top-64 ContextGraph biasing + 100% local O(N) & phonetic rescue"
            }
            _ => "Local model: top-64 vocabulary hint + 100% local O(N) & phonetic rescue",
        },
        None => "100% local O(N) phrase rules, canonical casing & phonetic rescue",
    };

    let (active_terms, active_rules) = settings.vocab.active_counts();
    let all_builtins_on = settings.vocab.all_builtins_enabled();

    // 1. Massive Built-In Domain & Multilingual Packs (toggle individually or Enable All at once!)
    ui.horizontal_centered(|ui| {
        ui.spacing = 10.0;
        micro_section_label(ui, "Built-in Domain & Language Packs");
        ui.styled_text(
            &format!("{active_terms} active terms · {active_rules} rules"),
            TextStyle::new(11.2).weight(Weight::Medium),
            accent_secondary(ui.ctx),
        );
        ui.spacer();
        let all_lbl = if all_builtins_on {
            "Disable All Built-in"
        } else {
            "Enable All Built-in"
        };
        if murmur_button(
            ui,
            all_lbl,
            if all_builtins_on {
                MurmurBtn::Quiet
            } else {
                MurmurBtn::Primary
            },
        )
        .clicked()
        {
            settings.vocab.set_all_builtins(!all_builtins_on);
            dirty = true;
            ui.ctx.request_relayout();
        }
    });

    ui.styled_text(
        &format!(
            "Enable any combination — or all packs together — with zero lag. {active_engine_banner}."
        ),
        TextStyle::new(11.1),
        ui.surface.secondary_color().fade(0.68),
    );

    // Responsive 3-column (or 2-column on narrow windows) grid for the 6 massive built-in packs
    let pack_cols = if ui.available_width() < 760.0 { 2 } else { 3 };
    ui.grid(pack_cols, 8.0, |ui, col| {
        ui.spacing = 8.0;
        for (i, spec) in BUILTIN_PACKS.iter().enumerate() {
            if i % pack_cols != col {
                continue;
            }
            let data = builtin_pack_data(spec.id);
            let (t_cnt, r_cnt) = data
                .map(|d| (d.terms.len(), d.replacements.len()))
                .unwrap_or((0, 0));
            let mut on = settings.vocab.is_builtin_enabled(spec.id);
            let inspecting = app.vocab_inspect_builtin == Some(spec.id);

            subtle_surface_id(ui, ("builtin-pack", spec.id), vec2(11.0, 9.0), |ui| {
                ui.spacing = 5.0;
                ui.horizontal_centered(|ui| {
                    ui.spacing = 6.0;
                    ui.styled_text(
                        spec.name,
                        TextStyle::new(12.2).weight(Weight::Semibold),
                        ui.surface.text_color(),
                    );
                    ui.spacer();
                    if murmur_toggle(ui, &mut on) {
                        settings.vocab.set_builtin_enabled(spec.id, on);
                        dirty = true;
                    }
                });
                ui.styled_text(
                    spec.description,
                    TextStyle::new(10.5),
                    ui.surface.secondary_color().fade(0.64),
                );
                ui.horizontal_centered(|ui| {
                    ui.styled_text(
                        &format!("{t_cnt} terms · {r_cnt} rules"),
                        TextStyle::new(10.6).weight(Weight::Medium),
                        if on {
                            accent_secondary(ui.ctx)
                        } else {
                            ui.surface.secondary_color().fade(0.58)
                        },
                    );
                    ui.spacer();
                    let insp_lbl = if inspecting { "Hide ▴" } else { "Browse ▾" };
                    if murmur_button(ui, insp_lbl, MurmurBtn::Quiet).clicked() {
                        app.vocab_inspect_builtin = if inspecting { None } else { Some(spec.id) };
                        ui.ctx.request_relayout();
                    }
                });
            });
        }
    });

    // Optional built-in pack inspector drawer (browse/search terms & rules inside any built-in pack!)
    if let Some(insp_id) = app.vocab_inspect_builtin
        && let Some(spec) = BUILTIN_PACKS.iter().find(|s| s.id == insp_id)
        && let Some(data) = builtin_pack_data(insp_id)
    {
        let q_insp = app.vocab_search.trim().to_ascii_lowercase();
        subtle_surface_id(ui, "builtin-pack-inspector", vec2(14.0, 11.0), |ui| {
            ui.spacing = 7.0;
            ui.horizontal_centered(|ui| {
                ui.styled_text(
                    &format!("{} — Dictionary Preview", spec.name),
                    TextStyle::new(12.8).weight(Weight::Semibold),
                    ui.surface.text_color(),
                );
                ui.styled_text(
                    &format!(
                        "{} terms · {} spoken→written rules",
                        data.terms.len(),
                        data.replacements.len()
                    ),
                    TextStyle::new(11.0),
                    ui.surface.secondary_color().fade(0.68),
                );
                ui.spacer();
                if murmur_button(ui, "Close", MurmurBtn::Quiet).clicked() {
                    app.vocab_inspect_builtin = None;
                    ui.ctx.request_relayout();
                }
            });

            let matched_terms: Vec<&str> = data
                .terms
                .iter()
                .filter(|t| q_insp.is_empty() || t.to_ascii_lowercase().contains(&q_insp))
                .map(|s| s.as_str())
                .collect();
            let sample_terms: String = matched_terms
                .iter()
                .take(42)
                .copied()
                .collect::<Vec<_>>()
                .join("  ·  ");
            let suffix = if matched_terms.len() > 42 {
                format!("  (+{} more — use Filter below to search all)", matched_terms.len() - 42)
            } else {
                String::new()
            };
            ui.styled_text(
                &format!("Terms: {sample_terms}{suffix}"),
                TextStyle::new(11.0).wrap(ui.available_width().max(220.0)),
                ui.surface.text_color().fade(0.84),
            );

            if !data.replacements.is_empty() {
                let matched_rules: Vec<String> = data
                    .replacements
                    .iter()
                    .filter(|r| {
                        q_insp.is_empty()
                            || r.spoken.to_ascii_lowercase().contains(&q_insp)
                            || r.written.to_ascii_lowercase().contains(&q_insp)
                    })
                    .take(12)
                    .map(|r| format!("{} → {}", r.spoken, r.written))
                    .collect();
                if !matched_rules.is_empty() {
                    ui.styled_text(
                        &format!("Sample rules: {}", matched_rules.join("  ·  ")),
                        TextStyle::new(10.8).wrap(ui.available_width().max(220.0)),
                        ui.surface.secondary_color().fade(0.74),
                    );
                }
            }
        });
    }

    // 2. Custom User Packs Quick-Toggle Strip
    ui.horizontal_centered(|ui| {
        micro_section_label(ui, "Your Custom Packs");
        ui.spacer();
        if murmur_button(ui, "+ New Vocab Pack", MurmurBtn::Quiet).clicked() {
            app.vocab_tab = 2;
            app.vocab_creating_pack = true;
            ui.ctx.request_relayout();
        }
    });

    if !settings.vocab.packs.is_empty() {
        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            for (i, pack) in settings.vocab.packs.iter_mut().enumerate() {
                let meta = format!("{}w · {}r", pack.terms.len(), pack.replacements.len());
                if glass_toggle_chip(ui, &format!("upack-{i}"), &pack.name, &meta, &mut pack.enabled)
                {
                    dirty = true;
                }
            }
        });
    }

    // 3. Compact Bias, Phonetic Rescue & Filler Strip
    subtle_surface_id(ui, "vocab-bias-bar", vec2(14.0, 10.0), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            fixed_width_label(
                ui,
                &format!("Bias {:.1}", settings.vocab.context_bias_score),
                72.0,
                TextStyle::new(12.2).weight(Weight::Medium),
                ui.surface.text_color().fade(0.88),
            );
            let accent = ui.ctx.theme.accent;
            let slider_w = if ui.available_width() < 680.0 { 108.0 } else { 136.0 };
            if murmur_slider(
                ui,
                &mut settings.vocab.context_bias_score,
                0.5..=4.0,
                slider_w,
                accent,
            ) {
                slider_changed = true;
            }
            ui.spacer();
            ui.styled_text(
                "Phonetic rescue",
                TextStyle::new(12.0),
                ui.surface.secondary_color(),
            );
            if murmur_toggle(ui, &mut settings.vocab.phonetic_rescue) {
                dirty = true;
            }
            ui.space(6.0);
            ui.styled_text(
                "Strip fillers",
                TextStyle::new(12.0),
                ui.surface.secondary_color(),
            );
            if murmur_toggle(ui, &mut settings.vocab.remove_fillers) {
                dirty = true;
            }
        });
    });

    ui.space(2.0);
    hairline(ui);

    // 4. Unified Searchable Lexicon Bar: Replacements | Hotwords | Custom Packs + Filter
    let rep_label = format!("Replacements ({})", settings.vocab.replacements.len());
    let hw_label = format!("Hotwords ({})", settings.vocab.custom_terms.len());
    let pk_label = format!("Custom Packs ({})", settings.vocab.packs.len());

    ui.horizontal_centered(|ui| {
        ui.spacing = 10.0;
        let tabs = [rep_label.as_str(), hw_label.as_str(), pk_label.as_str()];
        let seg_w = if ui.available_width() < 680.0 { 360.0 } else { 412.0 };
        murmur_segment(ui, &mut app.vocab_tab, &tabs, seg_w);
        ui.spacer();
        let fw = ui.available_width().clamp(140.0, 250.0);
        ui.add(
            TextEdit::new(&mut app.vocab_search)
                .search()
                .hint("Filter terms & rules...")
                .width(fw),
        );
    });

    let q = app.vocab_search.trim().to_ascii_lowercase();

    match app.vocab_tab {
        0 => {
            // Standalone Spoken -> Written Replacements
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let half = ((ui.available_width() - 90.0) * 0.5).max(120.0);
                ui.add(
                    TextEdit::new(&mut app.new_rule_spoken)
                        .hint("Spoken phrase (e.g. cube control)")
                        .width(half),
                );
                ui.add(
                    TextEdit::new(&mut app.new_rule_written)
                        .hint("Written form (e.g. kubectl)")
                        .width(half),
                );
                if murmur_button(ui, "Add", MurmurBtn::Primary).clicked() {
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
        1 => {
            // Standalone Priority Hotwords
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 84.0).max(180.0);
                ui.add(
                    TextEdit::new(&mut app.new_term_input)
                        .hint("Add priority hotword (e.g. Kubernetes, PostgreSQL, GraphQL)...")
                        .width(w),
                );
                if murmur_button(ui, "Add", MurmurBtn::Primary).clicked() {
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
        _ => {
            // 2: Transparent Pack Inspector & Creator!
            // Show creator strip when creating OR when no packs exist yet.
            if app.vocab_creating_pack || settings.vocab.packs.is_empty() {
                subtle_surface_id(ui, "vocab-create-pack", vec2(14.0, 12.0), |ui| {
                    ui.spacing = 8.0;
                    ui.horizontal_centered(|ui| {
                        ui.styled_text(
                            "Create a Vocabulary Pack",
                            TextStyle::new(12.5).weight(Weight::Semibold),
                            ui.surface.text_color(),
                        );
                        ui.spacer();
                        if !settings.vocab.packs.is_empty()
                            && murmur_button(ui, "Close", MurmurBtn::Quiet).clicked()
                        {
                            app.vocab_creating_pack = false;
                            ui.ctx.request_relayout();
                        }
                    });

                    ui.styled_text(
                        "Group related hotwords & spoken→written fixes together so you can switch domains (e.g. Engineering, Clinic Notes, Legal) in one click.",
                        TextStyle::new(10.9),
                        ui.surface.secondary_color().fade(0.62),
                    );

                    ui.horizontal_centered(|ui| {
                        ui.spacing = 8.0;
                        let w = (ui.available_width() - 96.0).max(180.0);
                        ui.add(
                            TextEdit::new(&mut app.new_pack_name)
                                .hint("Pack name (e.g. DevOps, Clinic Notes, Legal)...")
                                .width(w),
                        );
                        if murmur_button(ui, "Create", MurmurBtn::Primary).clicked() {
                            let name = app.new_pack_name.trim().to_string();
                            if !name.is_empty() {
                                settings.vocab.packs.push(VocabPack {
                                    name,
                                    enabled: true,
                                    terms: Vec::new(),
                                    replacements: Vec::new(),
                                });
                                app.selected_pack_idx = settings.vocab.packs.len() - 1;
                                app.new_pack_name.clear();
                                app.vocab_creating_pack = false;
                                dirty = true;
                            }
                        }
                    });

                    ui.horizontal_centered(|ui| {
                        ui.spacing = 8.0;
                        ui.caption("Optional starter templates:");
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
                                app.selected_pack_idx = settings.vocab.packs.len() - 1;
                                app.vocab_creating_pack = false;
                                dirty = true;
                            }
                        }
                    });
                });
            }

            if !settings.vocab.packs.is_empty() {
                if app.selected_pack_idx >= settings.vocab.packs.len() {
                    app.selected_pack_idx = settings.vocab.packs.len() - 1;
                }

                // Pack selector pills (choose which pack to inspect & edit!)
                ui.horizontal_centered(|ui| {
                    ui.spacing = 6.0;
                    ui.caption("Inspect & edit:");
                    for (i, pack) in settings.vocab.packs.iter().enumerate() {
                        let sel = i == app.selected_pack_idx;
                        let st = if sel {
                            MurmurBtn::Primary
                        } else {
                            MurmurBtn::Quiet
                        };
                        if murmur_button(ui, &pack.name, st).clicked() {
                            app.selected_pack_idx = i;
                        }
                    }
                    ui.spacer();
                    if murmur_button(ui, "Delete Pack", MurmurBtn::Danger).clicked() {
                        settings.vocab.packs.remove(app.selected_pack_idx);
                        if app.selected_pack_idx > 0
                            && app.selected_pack_idx >= settings.vocab.packs.len()
                        {
                            app.selected_pack_idx -= 1;
                        }
                        dirty = true;
                    }
                });

                if let Some(pack) = settings.vocab.packs.get_mut(app.selected_pack_idx) {
                    subtle_surface_id(ui, ("vocab-edit-pack", app.selected_pack_idx), vec2(14.0, 12.0), |ui| {
                        ui.spacing = 10.0;

                        // Pack header + live status explanation
                        ui.horizontal_centered(|ui| {
                            ui.styled_text(
                                &pack.name,
                                TextStyle::new(13.5).weight(Weight::Semibold),
                                ui.surface.text_color(),
                            );
                            ui.styled_text(
                                &format!(
                                    "{} hotwords · {} replacements",
                                    pack.terms.len(),
                                    pack.replacements.len()
                                ),
                                TextStyle::new(11.5),
                                ui.surface.secondary_color().fade(0.75),
                            );
                            ui.spacer();
                            ui.styled_text(
                                if pack.enabled { "Enabled" } else { "Paused" },
                                TextStyle::new(11.5),
                                ui.surface.secondary_color(),
                            );
                            if murmur_toggle(ui, &mut pack.enabled) {
                                dirty = true;
                            }
                        });

                        hairline(ui);

                        // Pack Hotwords (transparently visible + editable!)
                        micro_section_label(ui, "Pack Hotwords (boosted during decoding)");
                        ui.horizontal_centered(|ui| {
                            ui.spacing = 8.0;
                            let w = (ui.available_width() - 84.0).max(160.0);
                            ui.add(
                                TextEdit::new(&mut app.pack_new_term)
                                    .hint("Add hotword to this pack...")
                                    .width(w),
                            );
                            if murmur_button(ui, "Add", MurmurBtn::Quiet).clicked() {
                                let t = app.pack_new_term.trim().to_string();
                                if !t.is_empty()
                                    && !pack.terms.iter().any(|x| x.eq_ignore_ascii_case(&t))
                                {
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

                        // Pack Exact Replacements (transparently visible + editable!)
                        micro_section_label(ui, "Pack Replacements (exact spoken → written)");
                        ui.horizontal_centered(|ui| {
                            ui.spacing = 8.0;
                            let half = ((ui.available_width() - 90.0) * 0.5).max(110.0);
                            ui.add(
                                TextEdit::new(&mut app.pack_new_spoken)
                                    .hint("Spoken phrase")
                                    .width(half),
                            );
                            ui.add(
                                TextEdit::new(&mut app.pack_new_written)
                                    .hint("Written form")
                                    .width(half),
                            );
                            if murmur_button(ui, "Add", MurmurBtn::Quiet).clicked() {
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
                        if let Some(rm) =
                            draw_rule_grid(ui, "pk-rule", &pack.replacements, &q, dark)
                        {
                            pack.replacements.remove(rm);
                            dirty = true;
                        }
                    });
                }
            }
        }
    }

    if dirty {
        *app.core.settings.lock() = settings;
        app.core.save_settings();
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
    let half_split = filtered.len().div_ceil(2);
    let left_items = &filtered[..half_split];
    let right_items = &filtered[half_split..];

    ui.grid(2, 12.0, |ui, col| {
        ui.spacing = 6.0;
        let slice = if col == 0 { left_items } else { right_items };
        for (orig_idx, rule) in slice {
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
    let h = 34.0;
    let rect = ui.allocate_min(vec2(w, h), vec2(120.0, h));
    let id = ui.make_id((salt, idx));
    let row_hov = ui
        .ctx
        .input
        .pointer
        .map(|pt| rect.contains(pt))
        .unwrap_or(false);
    let ht = ui.ctx.animate_bool(id.with("h"), row_hov, Tuning::SNAP);

    let close_r =
        Rect::from_center_size(vec2(rect.max.x - 17.0, rect.center().y), vec2(22.0, 22.0));
    let cr = ui.interact(id.with("del"), close_r, Sense::Click);
    if cr.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let ch = ui.ctx.animate_bool(id.with("dh"), cr.hovered, Tuning::SNAP);

    let sp_style = TextStyle::new(12.0).weight(Weight::Regular);
    let ar_style = TextStyle::new(11.0).weight(Weight::Regular);
    let wr_style = TextStyle::new(12.5).weight(Weight::Semibold);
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
    p.fill(rect, 9.0, fill);
    p.stroke(rect, 9.0, 1.0, border);

    let cy = rect.center().y;
    let mut x = rect.min.x + 12.0;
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
    let hov = ui.ctx.animate_bool(id.with("h"), r.hovered, Tuning::SNAP);
    let txt_col = ui.surface.text_color();
    let ico_col = ui.surface.secondary_color().lerp(Color::hex(0xF87171), hov);
    let mut p = ui.painter();
    p.fill(
        rect,
        Corner::Capsule,
        if dark {
            Color::WHITE.alpha(0.055 + 0.045 * hov)
        } else {
            Color::BLACK.alpha(0.045 + 0.035 * hov)
        },
    );
    p.stroke(
        rect,
        Corner::Capsule,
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
