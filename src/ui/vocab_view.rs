//! Open-Source Transparent Vocabulary & User-Creatable Packs Studio.
//!
//! Zero personal packs baked in. Users can create custom packs (or load optional generic
//! starter templates like Engineering / Medical / Finance & Legal), inspect EVERY exact
//! hotword and `spoken -> written` replacement rule inside each pack, toggle packs on/off
//! in one click, and search/manage everything cleanly in a compact 2-column grid.

use crate::catalog::{EngineKind, find_model};
use crate::ui::{
    MurmurApp, fixed_width_label, glass_toggle_chip, hairline, micro_section_label,
    subtle_surface,
};
use crate::vocab::{ReplacementRule, STARTER_TEMPLATES, VocabPack};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut dirty = false;
    let mut slider_changed = false;

    let active_engine = app
        .core
        .engines
        .effective_model_id(&settings)
        .as_deref()
        .and_then(find_model)
        .map(|s| s.engine);

    // 1. User Vocabulary Packs Quick-Toggle Strip + Crystal-Clear In-App Explanation!
    ui.horizontal_centered(|ui| {
        micro_section_label(ui, "Vocabulary Packs");
        ui.spacer();
        ui.styled_text(
            if active_engine == Some(EngineKind::TinyAsr) {
                "Active engine: native ContextGraph hotword biasing + exact rules"
            } else {
                "Active engine: vocabulary hint + exact post-processing rules"
            },
            TextStyle::new(11.0),
            ui.surface.secondary_color().fade(0.68),
        );
    });

    ui.styled_text(
        "A Vocabulary Pack is a toggleable bundle of Hotwords (names, acronyms, or domain terms the decoder listens harder for) and Replacements (exact spoken → written fixes like \"cube control\" → \"kubectl\"). Unlike Language Packs in Models, they don't add new languages — they tailor spelling for your workflow.",
        TextStyle::new(11.2),
        ui.surface.secondary_color().fade(0.68),
    );

    ui.horizontal(|ui| {
        ui.spacing = 8.0;
        for (i, pack) in settings.vocab.packs.iter_mut().enumerate() {
            let meta = format!("{}w · {}r", pack.terms.len(), pack.replacements.len());
            if glass_toggle_chip(ui, &format!("upack-{i}"), &pack.name, &meta, &mut pack.enabled) {
                dirty = true;
            }
        }
        if ui
            .add(Button::new("+ New Vocab Pack").clear().small())
            .clicked()
        {
            app.vocab_tab = 2;
            app.vocab_creating_pack = true;
        }
        if settings.vocab.packs.is_empty() {
            ui.styled_text(
                "No vocabulary packs yet — create one or pick an optional starter template.",
                TextStyle::new(11.5),
                ui.surface.secondary_color().fade(0.62),
            );
        }
    });

    // 2. Compact Bias & Filler Strip (fixed-width label prevents slider jitter while dragging!)
    subtle_surface(ui, vec2(14.0, 10.0), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing = 10.0;
            fixed_width_label(
                ui,
                &format!("Bias strength {:.1}", settings.vocab.context_bias_score),
                116.0,
                TextStyle::new(12.5).weight(Weight::Medium),
                ui.surface.text_color().fade(0.88),
            );
            if ui
                .add(
                    Slider::new(&mut settings.vocab.context_bias_score, 0.5..=4.0)
                        .width(150.0)
                        .tint(ui.ctx.theme.accent),
                )
                .changed()
            {
                slider_changed = true;
            }
            ui.spacer();
            ui.styled_text(
                "Strip fillers (um, uh, erm)",
                TextStyle::new(12.5),
                ui.surface.secondary_color(),
            );
            if ui.add(Toggle::new(&mut settings.vocab.remove_fillers)).changed() {
                dirty = true;
            }
        });
    });

    ui.space(2.0);
    hairline(ui);

    // 3. Unified Searchable Lexicon Bar: Replacements | Hotwords | Vocab Packs + Filter
    let rep_label = format!("Replacements ({})", settings.vocab.replacements.len());
    let hw_label = format!("Hotwords ({})", settings.vocab.custom_terms.len());
    let pk_label = format!("Vocab Packs ({})", settings.vocab.packs.len());

    ui.horizontal_centered(|ui| {
        ui.spacing = 10.0;
        let tabs = [rep_label.as_str(), hw_label.as_str(), pk_label.as_str()];
        ui.add(Segmented::new(&mut app.vocab_tab, &tabs).width(404.0));
        ui.spacer();
        let fw = ui.available_width().clamp(150.0, 250.0);
        ui.add(
            TextEdit::new(&mut app.vocab_search)
                .search()
                .hint("Filter...")
                .width(fw),
        );
    });

    let q = app.vocab_search.trim().to_ascii_lowercase();
    let dark = ui.ctx.theme.dark;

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
                if ui.add(Button::new("Add").prominent().small()).clicked() {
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
                if ui.add(Button::new("Add").prominent().small()).clicked() {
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
                subtle_surface(ui, vec2(14.0, 12.0), |ui| {
                    ui.spacing = 8.0;
                    ui.horizontal_centered(|ui| {
                        ui.styled_text(
                            "Create a Vocabulary Pack",
                            TextStyle::new(12.5).weight(Weight::Semibold),
                            ui.surface.text_color(),
                        );
                        ui.spacer();
                        if !settings.vocab.packs.is_empty()
                            && ui.add(Button::new("Close").clear().small()).clicked()
                        {
                            app.vocab_creating_pack = false;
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
                        if ui.add(Button::new("Create").prominent().small()).clicked() {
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
                                && ui
                                    .add(
                                        Button::new(&format!(
                                            "+ {} ({}w · {}r)",
                                            tpl.name,
                                            tpl.terms.len(),
                                            tpl.replacements.len()
                                        ))
                                        .clear()
                                        .small(),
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
                        let btn = if sel {
                            Button::new(&pack.name).prominent().small()
                        } else {
                            Button::new(&pack.name).clear().small()
                        };
                        if ui.add(btn).clicked() {
                            app.selected_pack_idx = i;
                        }
                    }
                    ui.spacer();
                    if ui
                        .add(Button::new("Delete Pack").tinted(Color::hex(0xEF4444)).small())
                        .clicked()
                    {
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
                    subtle_surface(ui, vec2(14.0, 12.0), |ui| {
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
                            if ui.add(Toggle::new(&mut pack.enabled)).changed() {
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
                            if ui.add(Button::new("Add").small()).clicked() {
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
                            if ui.add(Button::new("Add").small()).clicked() {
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
