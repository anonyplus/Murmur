//! Progressive-Disclosure Vocabulary, Editable Spoken Commands & Unified Pack Studio.
//!
//! - **Control Deck:** Compact Dictation mode (`Natural | Commands | Literal`) & Biasing
//!   (`Smart | Fixed | Off`), hover tooltips, and an on-demand `?` guide.
//! - **Editable Spoken Commands Studio:** Pack-based commands mirroring Vocabulary Packs
//!   (4 editable built-in packs + custom command packs + dynamic `"delete the last N words"`).
//! - **Vocabulary Packs (`2 → 3 → 4` columns):** Built-in & custom packs with keyed spring
//!   toggles, animated `studio_collapsible` editors, `View all` / `Show less` expansion, and
//!   aligned `30 px` chamfered search & inputs.

use crate::catalog::{EngineKind, find_model};
use crate::commands::{
    BUILTIN_COMMAND_PACKS, CommandAction, CustomCommandPack, SpokenCommandRule,
};
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, anim_tuning, centered_workspace, hairline,
    micro_section_label, murmur_button, murmur_button_min_w, spawn_pick_vocab_export_dialog,
    spawn_pick_vocab_import_dialog, studio_badge, studio_button_id, studio_collapsible,
    studio_info_button, studio_picker_id, studio_row, studio_search_input, studio_segment_id,
    studio_slider_id, studio_text_input, studio_toggle_id, subtle_surface_id,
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

enum CmdCardKind {
    Builtin(&'static str),
    Custom(usize),
}

const CMD_ACTION_LABELS: &[&str] = &[
    "Insert text",
    "Delete last N words",
    "New line",
    "New paragraph",
    "Delete last clause",
    "Delete last sentence",
];

fn build_command_action(idx: usize, payload: &str) -> Option<CommandAction> {
    match idx {
        0 => {
            let txt = payload.replace("\\n", "\n");
            if txt.is_empty() {
                None
            } else {
                Some(CommandAction::InsertText(txt))
            }
        }
        1 => {
            let n = payload.trim().parse::<u32>().unwrap_or(1).clamp(1, 50);
            Some(CommandAction::DeleteLastWords(n))
        }
        2 => Some(CommandAction::NewLine),
        3 => Some(CommandAction::NewParagraph),
        4 => Some(CommandAction::DeleteLastClause),
        _ => Some(CommandAction::DeleteLastSentence),
    }
}

fn hover_label(
    ui: &mut Ui,
    id_key: impl std::hash::Hash,
    text: &str,
    style: TextStyle,
    col: Color,
    tip: &str,
) {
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
                    app.vocab_last_custom = Some(idx);
                    app.vocab_show_all_terms = false;
                    app.vocab_show_all_rules = false;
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
    if let Some(ci) = app.cmd_inspect_custom
        && ci >= settings.vocab.commands.custom_packs.len()
    {
        app.cmd_inspect_custom = None;
    }

    let eff_model_id = app.core.engines.effective_model_id(&settings);
    let active_engine_banner = match eff_model_id.as_deref() {
        Some(id) if id.starts_with("api:") => {
            "API endpoint: sends top-64 prompt terms and runs local phrase rules after recognition"
        }
        Some(id) => match find_model(id).map(|s| s.engine) {
            Some(EngineKind::TinyAsr) => {
                "TinyASR: top-64 decoder hotwords + local phrase rules and phonetic correction"
            }
            _ => "Local GGUF: top-64 vocabulary hint + local phrase rules and phonetic correction",
        },
        None => "Local phrase rules, canonical casing, and phonetic correction",
    };

    let (active_terms, active_rules) = settings.vocab.active_counts();
    let active_cmd_rules = settings.vocab.commands.active_rule_count();
    let all_builtins_on = settings.vocab.all_builtins_enabled();

    // 1. Compact Dictation Mode & Biasing Control Deck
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
                if studio_segment_id(
                    ui,
                    "vocab-dm",
                    &mut dm_idx,
                    &["Natural", "Commands", "Literal"],
                    220.0,
                ) {
                    settings.vocab.dictation_mode = DictationMode::from_index(dm_idx);
                    if settings.vocab.dictation_mode == DictationMode::Commands {
                        app.vocab_show_commands_help = true;
                    }
                    dirty = true;
                }
                if settings.vocab.dictation_mode == DictationMode::Commands {
                    let lbl = if app.vocab_show_commands_help {
                        format!("Commands ({active_cmd_rules}) ▴")
                    } else {
                        format!("Commands ({active_cmd_rules}) ▾")
                    };
                    if studio_button_id(ui, "vocab-cmd-btn", &lbl, MurmurBtn::Quiet, 126.0)
                        .clicked()
                    {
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
                if studio_segment_id(
                    ui,
                    "vocab-bm",
                    &mut bm_idx,
                    &["Smart", "Fixed", "Off"],
                    192.0,
                ) {
                    settings.vocab.bias_mode = VocabBiasMode::from_index(bm_idx);
                    dirty = true;
                }

                let help_tip = format!("How vocabulary works · {active_engine_banner}");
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
                    if studio_button_id(ui, "vocab-cmd-btn-sm", lbl, MurmurBtn::Quiet, 94.0)
                        .clicked()
                    {
                        app.vocab_show_commands_help = !app.vocab_show_commands_help;
                        ui.ctx.request_relayout();
                    }
                }
                let mut dm_idx = settings.vocab.dictation_mode.index();
                if studio_segment_id(
                    ui,
                    "vocab-dm",
                    &mut dm_idx,
                    &["Natural", "Commands", "Literal"],
                    220.0,
                ) {
                    settings.vocab.dictation_mode = DictationMode::from_index(dm_idx);
                    if settings.vocab.dictation_mode == DictationMode::Commands {
                        app.vocab_show_commands_help = true;
                    }
                    dirty = true;
                }
                let help_tip = format!("How vocabulary works · {active_engine_banner}");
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
                if studio_segment_id(
                    ui,
                    "vocab-bm",
                    &mut bm_idx,
                    &["Smart", "Fixed", "Off"],
                    204.0,
                ) {
                    settings.vocab.bias_mode = VocabBiasMode::from_index(bm_idx);
                    dirty = true;
                }
            });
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
                    "Decoder hotword priority (0.5 gentle to 4.0 strong)",
                );
                let accent = ui.ctx.theme.accent;
                let slider_w = if avail_w < 680.0 { 110.0 } else { 148.0 };
                if studio_slider_id(
                    ui,
                    "vocab-bias-sl",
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
                    "Repairs sound-alike rare terms (e.g. \"metaprolol\" → \"metoprolol\") while shielding everyday English",
                );
                if studio_toggle_id(ui, "vocab-phon", &mut settings.vocab.phonetic_rescue) {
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
                    "Removes hesitation fillers (\"um\", \"uh\", \"erm\")",
                );
                if studio_toggle_id(ui, "vocab-fill", &mut settings.vocab.remove_fillers) {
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

    // Optional on-demand "? How Vocabulary Works" drawer (animated collapsible!)
    studio_collapsible(ui, "vocab-help-col", app.vocab_show_help, |ui| {
        subtle_surface_id(ui, "vocab-how-it-works", vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            studio_row(ui, 24.0, |ui| {
                micro_section_label(ui, "How Vocabulary Works");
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
                        "Toggle built-in domain lexicons or create custom packs. Edit any built-in pack non-destructively, clone to a custom copy, export JSON, or restore defaults.",
                    ),
                    1 => (
                        "2. Priority Hotwords",
                        "Up to 64 priority terms are passed to TinyASR, local GGUF hints, or API prompts to favor names, medications, and technical terms.",
                    ),
                    _ => (
                        "3. Exact Rules & Commands",
                        "Word-boundary replacements (e.g. cube control → kubectl) and editable spoken commands (e.g. \"delete the last two words\") run locally after recognition.",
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
    });

    // 1b. Editable & Expandable Spoken Commands Studio (Pack-Based, mirrors Vocabulary Packs!)
    let show_cmds_studio =
        settings.vocab.dictation_mode == DictationMode::Commands && app.vocab_show_commands_help;
    studio_collapsible(ui, "vocab-cmds-studio-col", show_cmds_studio, |ui| {
        if draw_spoken_commands_studio(app, ui, &mut settings, dark) {
            dirty = true;
        }
    });

    // 2. Unified Vocabulary Packs Header + Aligned 30 px Chamfered Search Bar (responsive 1 or 2 rows!)
    let wide_packs_hdr = ui.available_width() >= 860.0;
    if wide_packs_hdr {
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
                "Toggle built-in packs or create your own. Click Edit to customize terms, export JSON, or restore defaults.",
            );
            studio_badge(
                ui,
                &format!("{active_terms} terms · {active_rules} rules"),
                accent_secondary(ui.ctx),
            );
            ui.spacer();

            let fw = (ui.available_width() - 340.0).clamp(180.0, 280.0);
            studio_search_input(ui, &mut app.vocab_search, "Filter packs & terms...", fw);

            let new_lbl = if app.vocab_creating_pack {
                "Close New"
            } else {
                "+ New Pack"
            };
            if studio_button_id(ui, "vocab-new-pack-btn", new_lbl, MurmurBtn::Quiet, 94.0).clicked()
            {
                app.vocab_creating_pack = !app.vocab_creating_pack;
                ui.ctx.request_relayout();
            }
            if studio_button_id(ui, "vocab-imp-btn", "Import JSON", MurmurBtn::Quiet, 94.0)
                .clicked()
            {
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
            if studio_button_id(
                ui,
                "vocab-toggle-all",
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
    } else {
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
                "Toggle built-in packs or create your own. Click Edit to customize terms, export JSON, or restore defaults.",
            );
            studio_badge(
                ui,
                &format!("{active_terms} terms · {active_rules} rules"),
                accent_secondary(ui.ctx),
            );
            ui.spacer();
            let all_lbl = if all_builtins_on {
                "Disable Built-in"
            } else {
                "Enable All"
            };
            if studio_button_id(
                ui,
                "vocab-toggle-all",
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
        studio_row(ui, 30.0, |ui| {
            ui.spacing = 8.0;
            let fw = (ui.available_width() - 210.0).clamp(160.0, 320.0);
            studio_search_input(ui, &mut app.vocab_search, "Filter packs & terms...", fw);
            ui.spacer();
            let new_lbl = if app.vocab_creating_pack {
                "Close New"
            } else {
                "+ New Pack"
            };
            if studio_button_id(ui, "vocab-new-pack-btn", new_lbl, MurmurBtn::Quiet, 94.0).clicked()
            {
                app.vocab_creating_pack = !app.vocab_creating_pack;
                ui.ctx.request_relayout();
            }
            if studio_button_id(ui, "vocab-imp-btn", "Import JSON", MurmurBtn::Quiet, 94.0)
                .clicked()
            {
                spawn_pick_vocab_import_dialog(
                    app.main_hwnd,
                    app.core.paths.data_dir.clone(),
                    Arc::clone(&app.vocab_import_path),
                    Arc::clone(&app.waker_slot),
                );
            }
        });
    }

    // Inline "+ New Pack" Creator Drawer (animated!)
    studio_collapsible(ui, "vocab-create-col", app.vocab_creating_pack, |ui| {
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
                        app.vocab_inspect_builtin = None;
                        app.vocab_inspect_custom = Some(idx);
                        app.vocab_last_custom = Some(idx);
                        app.vocab_show_all_terms = false;
                        app.vocab_show_all_rules = false;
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
                        app.vocab_inspect_builtin = None;
                        app.vocab_inspect_custom = Some(idx);
                        app.vocab_last_custom = Some(idx);
                        app.vocab_show_all_terms = false;
                        app.vocab_show_all_rules = false;
                        app.vocab_creating_pack = false;
                        dirty = true;
                    }
                }
            });
        });
    });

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
        let avail_w = ui.available_width();
        let pack_cols = if avail_w >= 1120.0 {
            4
        } else if avail_w >= 860.0 {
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
                                let name_max_w = (ui.available_width()
                                    - if customized { 112.0 } else { 62.0 })
                                    .max(90.0);
                                hover_label(
                                    ui,
                                    ("bi-name", bid),
                                    spec.name,
                                    TextStyle::new(12.4)
                                        .weight(Weight::Semibold)
                                        .truncate(name_max_w),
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
                                if studio_toggle_id(ui, ("bi-tog", bid), &mut on) {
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
                                if studio_button_id(
                                    ui,
                                    ("bi-ed", bid),
                                    lbl,
                                    MurmurBtn::Quiet,
                                    68.0,
                                )
                                .clicked()
                                {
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
                                let name_max_w = (ui.available_width() - 118.0).max(80.0);
                                hover_label(
                                    ui,
                                    ("cu-name", cidx),
                                    &name,
                                    TextStyle::new(12.4)
                                        .weight(Weight::Semibold)
                                        .truncate(name_max_w),
                                    ui.surface.text_color(),
                                    "Custom vocabulary pack (editable & exportable as JSON)",
                                );
                                ui.styled_text(
                                    "· Custom",
                                    TextStyle::new(10.2).weight(Weight::Semibold),
                                    accent_secondary(ui.ctx),
                                );
                                ui.spacer();
                                if studio_toggle_id(ui, ("cu-tog", cidx), &mut pack.enabled) {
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
                                if studio_button_id(
                                    ui,
                                    ("cu-ed", cidx),
                                    lbl,
                                    MurmurBtn::Quiet,
                                    68.0,
                                )
                                .clicked()
                                {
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
                app.vocab_last_builtin = Some(bid);
                Some(bid)
            };
            app.vocab_show_all_terms = false;
            app.vocab_show_all_rules = false;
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
                app.vocab_last_custom = Some(ci);
                Some(ci)
            };
            app.vocab_show_all_terms = false;
            app.vocab_show_all_rules = false;
            app.pack_new_term.clear();
            app.pack_new_spoken.clear();
            app.pack_new_written.clear();
            ui.ctx.request_relayout();
        }
    }

    // 2a. Interactive Built-In Pack Editor Drawer (smooth animated close via `vocab_last_builtin`!)
    let has_builtin_ed = app.vocab_inspect_builtin.is_some();
    if app.vocab_inspect_builtin.is_some() {
        app.vocab_last_builtin = app.vocab_inspect_builtin;
    }
    studio_collapsible(ui, "vocab-bi-editor-col", has_builtin_ed, |ui| {
        if let Some(insp_id) = app.vocab_inspect_builtin.or(app.vocab_last_builtin)
            && let Some(spec) = BUILTIN_PACKS.iter().find(|s| s.id == insp_id)
        {
            let eff_terms = settings.vocab.effective_builtin_terms(insp_id);
            let eff_rules = settings.vocab.effective_builtin_rules(insp_id);
            let is_customized = settings.vocab.builtin_has_customizations(insp_id);

            subtle_surface_id(ui, ("builtin-pack-editor", insp_id), vec2(14.0, 12.0), |ui| {
                ui.spacing = 9.0;
                let wide_ed = ui.available_width() >= 760.0;
                let mut do_export = false;
                let mut do_clone = false;
                let mut do_restore = false;
                let mut do_close = false;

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
                    if wide_ed {
                        if studio_button_id(ui, "bi-ed-exp", "Export JSON", MurmurBtn::Quiet, 94.0)
                            .clicked()
                        {
                            do_export = true;
                        }
                        if studio_button_id(
                            ui,
                            "bi-ed-clone",
                            "Save as Custom",
                            MurmurBtn::Quiet,
                            114.0,
                        )
                        .clicked()
                        {
                            do_clone = true;
                        }
                        if is_customized
                            && studio_button_id(
                                ui,
                                "bi-ed-rst",
                                "Restore Defaults",
                                MurmurBtn::Danger,
                                116.0,
                            )
                            .clicked()
                        {
                            do_restore = true;
                        }
                    }
                    if studio_button_id(ui, "bi-ed-cls", "Close", MurmurBtn::Quiet, 62.0).clicked()
                    {
                        do_close = true;
                    }
                });
                if !wide_ed {
                    studio_row(ui, 30.0, |ui| {
                        ui.spacing = 8.0;
                        if studio_button_id(ui, "bi-ed-exp", "Export JSON", MurmurBtn::Quiet, 94.0)
                            .clicked()
                        {
                            do_export = true;
                        }
                        if studio_button_id(
                            ui,
                            "bi-ed-clone",
                            "Save as Custom",
                            MurmurBtn::Quiet,
                            114.0,
                        )
                        .clicked()
                        {
                            do_clone = true;
                        }
                        if is_customized
                            && studio_button_id(
                                ui,
                                "bi-ed-rst",
                                "Restore Defaults",
                                MurmurBtn::Danger,
                                116.0,
                            )
                            .clicked()
                        {
                            do_restore = true;
                        }
                    });
                }

                if do_export {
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
                if do_clone
                    && let Some(new_idx) = settings.vocab.clone_builtin_to_custom_pack(insp_id)
                {
                    app.vocab_inspect_builtin = None;
                    app.vocab_inspect_custom = Some(new_idx);
                    app.vocab_last_custom = Some(new_idx);
                    app.vocab_show_all_terms = false;
                    app.vocab_show_all_rules = false;
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Saved '{}' as an editable Custom Pack", spec.name),
                    );
                }
                if do_restore {
                    settings.vocab.reset_builtin_overrides(insp_id);
                    dirty = true;
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Restored factory defaults for '{}'", spec.name),
                    );
                }
                if do_close {
                    app.vocab_inspect_builtin = None;
                    ui.ctx.request_relayout();
                }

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
                let term_limit = if app.vocab_show_all_terms {
                    matched_terms.len().min(300)
                } else {
                    30
                };
                let shown_terms: Vec<String> =
                    matched_terms.iter().take(term_limit).cloned().collect();
                if let Some(rm_idx) = draw_term_chips(ui, "bi-hw", &shown_terms, "", dark)
                    && let Some(term) = shown_terms.get(rm_idx)
                    && settings.vocab.remove_builtin_term(insp_id, term)
                {
                    dirty = true;
                }
                if matched_terms.len() > 30 {
                    studio_row(ui, 30.0, |ui| {
                        ui.spacing = 8.0;
                        let note = if app.vocab_show_all_terms {
                            if matched_terms.len() > 300 {
                                format!(
                                    "Showing 300 of {} matching terms — use Filter above to narrow further.",
                                    matched_terms.len()
                                )
                            } else {
                                format!("Showing all {} matching terms.", matched_terms.len())
                            }
                        } else {
                            format!(
                                "Showing 30 of {} matching terms — filter above or expand.",
                                matched_terms.len()
                            )
                        };
                        ui.styled_text(
                            &note,
                            TextStyle::new(10.6),
                            ui.surface.secondary_color().fade(0.64),
                        );
                        ui.spacer();
                        let btn_lbl = if app.vocab_show_all_terms {
                            "Show less ▴".to_string()
                        } else if matched_terms.len() > 300 {
                            "Show 300 ▾".to_string()
                        } else {
                            format!("View all ({}) ▾", matched_terms.len())
                        };
                        if studio_button_id(
                            ui,
                            ("bi-view-terms", insp_id),
                            &btn_lbl,
                            MurmurBtn::Quiet,
                            110.0,
                        )
                        .clicked()
                        {
                            app.vocab_show_all_terms = !app.vocab_show_all_terms;
                            ui.ctx.request_relayout();
                        }
                    });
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
                let rule_limit = if app.vocab_show_all_rules {
                    matched_rules.len().min(200)
                } else {
                    12
                };
                let shown_rules: Vec<ReplacementRule> =
                    matched_rules.iter().take(rule_limit).cloned().collect();
                if let Some(rm_idx) = draw_rule_grid(ui, "bi-rule", &shown_rules, "", dark)
                    && let Some(rule) = shown_rules.get(rm_idx)
                    && settings.vocab.remove_builtin_rule(insp_id, &rule.spoken)
                {
                    dirty = true;
                }
                if matched_rules.len() > 12 {
                    studio_row(ui, 30.0, |ui| {
                        ui.spacing = 8.0;
                        let note = if app.vocab_show_all_rules {
                            format!(
                                "Showing {} of {} matching rules.",
                                shown_rules.len(),
                                matched_rules.len()
                            )
                        } else {
                            format!(
                                "Showing 12 of {} matching rules — filter above or expand.",
                                matched_rules.len()
                            )
                        };
                        ui.styled_text(
                            &note,
                            TextStyle::new(10.6),
                            ui.surface.secondary_color().fade(0.64),
                        );
                        ui.spacer();
                        let btn_lbl = if app.vocab_show_all_rules {
                            "Show less ▴".to_string()
                        } else if matched_rules.len() > 200 {
                            "Show 200 ▾".to_string()
                        } else {
                            format!("View all ({}) ▾", matched_rules.len())
                        };
                        if studio_button_id(
                            ui,
                            ("bi-view-rules", insp_id),
                            &btn_lbl,
                            MurmurBtn::Quiet,
                            110.0,
                        )
                        .clicked()
                        {
                            app.vocab_show_all_rules = !app.vocab_show_all_rules;
                            ui.ctx.request_relayout();
                        }
                    });
                }
            });
        }
    });

    // 2b. Interactive Custom Pack Editor Drawer (animated close + paginated for cloned packs!)
    let has_custom_ed = app.vocab_inspect_custom.is_some();
    if app.vocab_inspect_custom.is_some() {
        app.vocab_last_custom = app.vocab_inspect_custom;
    }
    studio_collapsible(ui, "vocab-cu-editor-col", has_custom_ed, |ui| {
        if let Some(cidx) = app.vocab_inspect_custom.or(app.vocab_last_custom)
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
                    if studio_button_id(ui, "cu-ed-exp", "Export JSON", MurmurBtn::Quiet, 94.0)
                        .clicked()
                    {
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
                    if studio_button_id(ui, "cu-ed-del", "Delete Pack", MurmurBtn::Danger, 96.0)
                        .clicked()
                    {
                        delete_pack = true;
                    }
                    if studio_button_id(ui, "cu-ed-cls", "Close", MurmurBtn::Quiet, 62.0).clicked()
                    {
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
                let matched_cu_terms: Vec<(usize, String)> = pack
                    .terms
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| q.is_empty() || t.to_ascii_lowercase().contains(&q))
                    .map(|(i, t)| (i, t.clone()))
                    .collect();
                let cu_term_limit = if app.vocab_show_all_terms {
                    matched_cu_terms.len().min(300)
                } else {
                    30
                };
                let shown_cu_terms: Vec<String> = matched_cu_terms
                    .iter()
                    .take(cu_term_limit)
                    .map(|(_, t)| t.clone())
                    .collect();
                if let Some(rm_pos) = draw_term_chips(ui, "pk-hw", &shown_cu_terms, "", dark)
                    && let Some(&(orig_idx, _)) = matched_cu_terms.get(rm_pos)
                {
                    pack.terms.remove(orig_idx);
                    dirty = true;
                }
                if matched_cu_terms.len() > 30 {
                    studio_row(ui, 30.0, |ui| {
                        ui.spacing = 8.0;
                        let note = if app.vocab_show_all_terms {
                            if matched_cu_terms.len() > 300 {
                                format!(
                                    "Showing 300 of {} matching terms — filter above to narrow further.",
                                    matched_cu_terms.len()
                                )
                            } else {
                                format!("Showing all {} matching terms.", matched_cu_terms.len())
                            }
                        } else {
                            format!(
                                "Showing 30 of {} matching terms — filter above or expand.",
                                matched_cu_terms.len()
                            )
                        };
                        ui.styled_text(
                            &note,
                            TextStyle::new(10.6),
                            ui.surface.secondary_color().fade(0.64),
                        );
                        ui.spacer();
                        let btn_lbl = if app.vocab_show_all_terms {
                            "Show less ▴".to_string()
                        } else if matched_cu_terms.len() > 300 {
                            "Show 300 ▾".to_string()
                        } else {
                            format!("View all ({}) ▾", matched_cu_terms.len())
                        };
                        if studio_button_id(
                            ui,
                            ("cu-view-terms", cidx),
                            &btn_lbl,
                            MurmurBtn::Quiet,
                            110.0,
                        )
                        .clicked()
                        {
                            app.vocab_show_all_terms = !app.vocab_show_all_terms;
                            ui.ctx.request_relayout();
                        }
                    });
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
                let matched_cu_rules: Vec<(usize, ReplacementRule)> = pack
                    .replacements
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| {
                        q.is_empty()
                            || r.spoken.to_ascii_lowercase().contains(&q)
                            || r.written.to_ascii_lowercase().contains(&q)
                    })
                    .map(|(i, r)| (i, r.clone()))
                    .collect();
                let cu_rule_limit = if app.vocab_show_all_rules {
                    matched_cu_rules.len().min(200)
                } else {
                    12
                };
                let shown_cu_rules: Vec<ReplacementRule> = matched_cu_rules
                    .iter()
                    .take(cu_rule_limit)
                    .map(|(_, r)| r.clone())
                    .collect();
                if let Some(rm_pos) = draw_rule_grid(ui, "pk-rule", &shown_cu_rules, "", dark)
                    && let Some(&(orig_idx, _)) = matched_cu_rules.get(rm_pos)
                {
                    pack.replacements.remove(orig_idx);
                    dirty = true;
                }
                if matched_cu_rules.len() > 12 {
                    studio_row(ui, 30.0, |ui| {
                        ui.spacing = 8.0;
                        let note = if app.vocab_show_all_rules {
                            if matched_cu_rules.len() > 200 {
                                format!(
                                    "Showing 200 of {} matching rules — filter above to narrow further.",
                                    matched_cu_rules.len()
                                )
                            } else {
                                format!("Showing all {} matching rules.", matched_cu_rules.len())
                            }
                        } else {
                            format!(
                                "Showing 12 of {} matching rules — filter above or expand.",
                                matched_cu_rules.len()
                            )
                        };
                        ui.styled_text(
                            &note,
                            TextStyle::new(10.6),
                            ui.surface.secondary_color().fade(0.64),
                        );
                        ui.spacer();
                        let btn_lbl = if app.vocab_show_all_rules {
                            "Show less ▴".to_string()
                        } else if matched_cu_rules.len() > 200 {
                            "Show 200 ▾".to_string()
                        } else {
                            format!("View all ({}) ▾", matched_cu_rules.len())
                        };
                        if studio_button_id(
                            ui,
                            ("cu-view-rules", cidx),
                            &btn_lbl,
                            MurmurBtn::Quiet,
                            110.0,
                        )
                        .clicked()
                        {
                            app.vocab_show_all_rules = !app.vocab_show_all_rules;
                            ui.ctx.request_relayout();
                        }
                    });
                }
            });

            if delete_pack {
                settings.vocab.packs.remove(cidx);
                app.vocab_inspect_custom = None;
                app.vocab_last_custom = None;
                dirty = true;
                ui.ctx
                    .toast(Some(Icon::Trash), format!("Deleted pack '{pack_name}'"));
            }
        }
    });

    ui.space(2.0);
    hairline(ui);

    // 3. Personal Overrides (Exact Rules | Priority Hotwords)
    if app.vocab_tab > 1 {
        app.vocab_tab = 0;
    }
    let rep_label = format!("Exact Rules ({})", settings.vocab.replacements.len());
    let hw_label = format!("Priority Hotwords ({})", settings.vocab.custom_terms.len());

    studio_row(ui, 32.0, |ui| {
        ui.spacing = 10.0;
        let tip = if app.vocab_tab == 0 {
            "Personal Exact Rules apply on top of all active packs on exact word boundaries."
        } else {
            "Personal Priority Hotwords occupy the top-64 decoder priority slots across supported engines."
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
        if studio_segment_id(ui, "vocab-pers-seg", &mut app.vocab_tab, &tabs, seg_w) {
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

/// Editable, pack-structured Spoken Commands Studio mirroring Vocabulary Packs.
fn draw_spoken_commands_studio(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    dark: bool,
) -> bool {
    let mut dirty = false;

    subtle_surface_id(ui, "spoken-cmds-studio", vec2(14.0, 11.0), |ui| {
        ui.spacing = 9.0;

        let wide_cmd_hdr = ui.available_width() >= 820.0;
        if wide_cmd_hdr {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                hover_label(
                    ui,
                    "cmd-packs-hdr",
                    "SPOKEN COMMAND PACKS",
                    TextStyle::new(10.5).weight(Weight::Semibold),
                    ui.ctx.theme.accent.fade(if dark { 0.82 } else { 0.88 }),
                    "Toggle built-in command packs, customize individual triggers, or create custom spoken macros.",
                );
                studio_badge(
                    ui,
                    &format!("{} active", settings.vocab.commands.active_rule_count()),
                    accent_secondary(ui.ctx),
                );
                ui.spacer();

                hover_label(
                    ui,
                    "cmd-dyn-del-lbl",
                    "\"Delete last N words\"",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color(),
                    "Say \"delete the last two words\" or \"delete last 4 words\" to erase strictly the N words spoken right before the command.",
                );
                if studio_toggle_id(
                    ui,
                    "cmd-dyn-del",
                    &mut settings.vocab.commands.dynamic_delete_words,
                ) {
                    dirty = true;
                }
                ui.space(6.0);

                hover_label(
                    ui,
                    "cmd-clin-num-lbl",
                    "Clinical numbers",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color(),
                    "Converts \"120 over 80\" → \"120/80\" and \"37 point 5\" → \"37.5\".",
                );
                if studio_toggle_id(
                    ui,
                    "cmd-clin-num",
                    &mut settings.vocab.commands.clinical_numbers,
                ) {
                    dirty = true;
                }
                ui.space(6.0);

                let new_lbl = if app.cmd_creating_pack {
                    "Close New"
                } else {
                    "+ New Pack"
                };
                if studio_button_id(ui, "cmd-new-pack-btn", new_lbl, MurmurBtn::Quiet, 92.0)
                    .clicked()
                {
                    app.cmd_creating_pack = !app.cmd_creating_pack;
                    ui.ctx.request_relayout();
                }
            });
        } else {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                hover_label(
                    ui,
                    "cmd-packs-hdr",
                    "SPOKEN COMMAND PACKS",
                    TextStyle::new(10.5).weight(Weight::Semibold),
                    ui.ctx.theme.accent.fade(if dark { 0.82 } else { 0.88 }),
                    "Toggle built-in command packs, customize individual triggers, or create custom spoken macros.",
                );
                studio_badge(
                    ui,
                    &format!("{} active", settings.vocab.commands.active_rule_count()),
                    accent_secondary(ui.ctx),
                );
                ui.spacer();
                let new_lbl = if app.cmd_creating_pack {
                    "Close New"
                } else {
                    "+ New Pack"
                };
                if studio_button_id(ui, "cmd-new-pack-btn", new_lbl, MurmurBtn::Quiet, 92.0)
                    .clicked()
                {
                    app.cmd_creating_pack = !app.cmd_creating_pack;
                    ui.ctx.request_relayout();
                }
            });
            studio_row(ui, 28.0, |ui| {
                ui.spacing = 8.0;
                hover_label(
                    ui,
                    "cmd-dyn-del-lbl",
                    "\"Delete last N words\"",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color(),
                    "Say \"delete the last two words\" or \"delete last 4 words\" to erase strictly the N words spoken right before the command.",
                );
                if studio_toggle_id(
                    ui,
                    "cmd-dyn-del",
                    &mut settings.vocab.commands.dynamic_delete_words,
                ) {
                    dirty = true;
                }
                ui.space(10.0);
                hover_label(
                    ui,
                    "cmd-clin-num-lbl",
                    "Clinical numbers",
                    TextStyle::new(11.4),
                    ui.surface.secondary_color(),
                    "Converts \"120 over 80\" → \"120/80\" and \"37 point 5\" → \"37.5\".",
                );
                if studio_toggle_id(
                    ui,
                    "cmd-clin-num",
                    &mut settings.vocab.commands.clinical_numbers,
                ) {
                    dirty = true;
                }
            });
        }

        studio_collapsible(ui, "cmd-create-col", app.cmd_creating_pack, |ui| {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                let w = (ui.available_width() - 94.0).max(160.0);
                studio_text_input(
                    ui,
                    &mut app.cmd_new_pack_name,
                    "Command pack name (e.g. Email Snippets, Clinical Macros)...",
                    w,
                );
                if murmur_button_min_w(ui, "Create", MurmurBtn::Primary, 84.0).clicked() {
                    let name = app.cmd_new_pack_name.trim().to_string();
                    if !name.is_empty() {
                        settings.vocab.commands.custom_packs.push(CustomCommandPack {
                            name,
                            enabled: true,
                            rules: Vec::new(),
                        });
                        let idx = settings.vocab.commands.custom_packs.len() - 1;
                        app.cmd_inspect_builtin = None;
                        app.cmd_inspect_custom = Some(idx);
                        app.cmd_new_pack_name.clear();
                        app.cmd_creating_pack = false;
                        dirty = true;
                    }
                }
            });
        });

        let mut cards: Vec<CmdCardKind> = Vec::new();
        for idx in 0..settings.vocab.commands.custom_packs.len() {
            cards.push(CmdCardKind::Custom(idx));
        }
        for spec in BUILTIN_COMMAND_PACKS {
            cards.push(CmdCardKind::Builtin(spec.id));
        }

        let cols = if ui.available_width() >= 980.0 { 4 } else { 2 };
        let mut click_bi: Option<&'static str> = None;
        let mut click_cu: Option<usize> = None;

        ui.grid(cols, 10.0, |ui, col| {
            ui.spacing = 8.0;
            for (pos, kind) in cards.iter().enumerate() {
                if pos % cols != col {
                    continue;
                }
                match *kind {
                    CmdCardKind::Builtin(bid) => {
                        let Some(spec) = BUILTIN_COMMAND_PACKS.iter().find(|s| s.id == bid) else {
                            continue;
                        };
                        let rules = settings.vocab.commands.effective_builtin_rules(bid);
                        let active_cnt = rules.iter().filter(|r| r.enabled).count();
                        let customized = settings.vocab.commands.builtin_has_customizations(bid);
                        let mut on = settings.vocab.commands.is_builtin_enabled(bid);
                        let inspecting = app.cmd_inspect_builtin == Some(bid);

                        subtle_surface_id(ui, ("cmd-pack-bi", bid), vec2(11.0, 9.0), |ui| {
                            ui.spacing = 6.0;
                            studio_row(ui, 24.0, |ui| {
                                ui.spacing = 6.0;
                                hover_label(
                                    ui,
                                    ("cmd-bi-lbl", bid),
                                    spec.name,
                                    TextStyle::new(12.2).weight(Weight::Semibold),
                                    ui.surface.text_color(),
                                    spec.description,
                                );
                                if customized {
                                    ui.styled_text(
                                        "· Edited",
                                        TextStyle::new(10.0).weight(Weight::Semibold),
                                        ui.ctx.theme.accent,
                                    );
                                }
                                ui.spacer();
                                if studio_toggle_id(ui, ("cmd-bi-tog", bid), &mut on) {
                                    settings.vocab.commands.set_builtin_enabled(bid, on);
                                    dirty = true;
                                }
                            });
                            studio_row(ui, 30.0, |ui| {
                                ui.styled_text(
                                    &format!("{active_cnt}/{} commands", rules.len()),
                                    TextStyle::new(10.6),
                                    if on {
                                        accent_secondary(ui.ctx)
                                    } else {
                                        ui.surface.secondary_color().fade(0.55)
                                    },
                                );
                                ui.spacer();
                                let lbl = if inspecting { "Hide ▴" } else { "Edit ▾" };
                                if studio_button_id(
                                    ui,
                                    ("cmd-bi-ed", bid),
                                    lbl,
                                    MurmurBtn::Quiet,
                                    66.0,
                                )
                                .clicked()
                                {
                                    click_bi = Some(bid);
                                }
                            });
                        });
                    }
                    CmdCardKind::Custom(cidx) => {
                        let Some(pack) = settings.vocab.commands.custom_packs.get_mut(cidx) else {
                            continue;
                        };
                        let name = pack.name.clone();
                        let active_cnt = pack.rules.iter().filter(|r| r.enabled).count();
                        let total_cnt = pack.rules.len();
                        let inspecting = app.cmd_inspect_custom == Some(cidx);

                        subtle_surface_id(ui, ("cmd-pack-cu", cidx), vec2(11.0, 9.0), |ui| {
                            ui.spacing = 6.0;
                            studio_row(ui, 24.0, |ui| {
                                ui.spacing = 6.0;
                                ui.styled_text(
                                    &name,
                                    TextStyle::new(12.2).weight(Weight::Semibold),
                                    ui.surface.text_color(),
                                );
                                ui.styled_text(
                                    "· Custom",
                                    TextStyle::new(10.0).weight(Weight::Semibold),
                                    accent_secondary(ui.ctx),
                                );
                                ui.spacer();
                                if studio_toggle_id(ui, ("cmd-cu-tog", cidx), &mut pack.enabled) {
                                    dirty = true;
                                }
                            });
                            studio_row(ui, 30.0, |ui| {
                                ui.styled_text(
                                    &format!("{active_cnt}/{total_cnt} commands"),
                                    TextStyle::new(10.6),
                                    if pack.enabled {
                                        accent_secondary(ui.ctx)
                                    } else {
                                        ui.surface.secondary_color().fade(0.55)
                                    },
                                );
                                ui.spacer();
                                let lbl = if inspecting { "Hide ▴" } else { "Edit ▾" };
                                if studio_button_id(
                                    ui,
                                    ("cmd-cu-ed", cidx),
                                    lbl,
                                    MurmurBtn::Quiet,
                                    66.0,
                                )
                                .clicked()
                                {
                                    click_cu = Some(cidx);
                                }
                            });
                        });
                    }
                }
            }
        });

        if let Some(bid) = click_bi {
            app.cmd_inspect_custom = None;
            app.cmd_inspect_builtin = if app.cmd_inspect_builtin == Some(bid) {
                None
            } else {
                app.cmd_last_builtin = Some(bid);
                Some(bid)
            };
            app.cmd_new_trigger.clear();
            app.cmd_new_output.clear();
            ui.ctx.request_relayout();
        }
        if let Some(ci) = click_cu {
            app.cmd_inspect_builtin = None;
            app.cmd_inspect_custom = if app.cmd_inspect_custom == Some(ci) {
                None
            } else {
                app.cmd_last_custom = Some(ci);
                Some(ci)
            };
            app.cmd_new_trigger.clear();
            app.cmd_new_output.clear();
            ui.ctx.request_relayout();
        }

        // Built-in Command Pack Editor (smooth animated close via `cmd_last_builtin`!)
        let open_bi_cmd = app.cmd_inspect_builtin.is_some();
        if app.cmd_inspect_builtin.is_some() {
            app.cmd_last_builtin = app.cmd_inspect_builtin;
        }
        studio_collapsible(ui, "cmd-bi-editor-col", open_bi_cmd, |ui| {
            if let Some(bid) = app.cmd_inspect_builtin.or(app.cmd_last_builtin)
                && let Some(spec) = BUILTIN_COMMAND_PACKS.iter().find(|s| s.id == bid)
            {
                let rules = settings.vocab.commands.effective_builtin_rules(bid);
                let customized = settings.vocab.commands.builtin_has_customizations(bid);
                hairline(ui);
                studio_row(ui, 30.0, |ui| {
                    ui.spacing = 8.0;
                    ui.styled_text(
                        &format!("{} — Commands", spec.name),
                        TextStyle::new(12.6).weight(Weight::Semibold),
                        ui.surface.text_color(),
                    );
                    ui.spacer();
                    if customized
                        && murmur_button_min_w(ui, "Restore Defaults", MurmurBtn::Danger, 114.0)
                            .clicked()
                    {
                        settings.vocab.commands.reset_builtin_pack(bid);
                        dirty = true;
                    }
                    if murmur_button_min_w(ui, "Close", MurmurBtn::Quiet, 60.0).clicked() {
                        app.cmd_inspect_builtin = None;
                        ui.ctx.request_relayout();
                    }
                });

                // Add custom trigger directly to this pack
                if draw_add_command_row(app, ui, "bi-cmd-add")
                    && let Some(action) =
                        build_command_action(app.cmd_new_action_idx, &app.cmd_new_output)
                    && settings
                        .vocab
                        .commands
                        .add_builtin_rule(bid, &app.cmd_new_trigger, action)
                {
                    app.cmd_new_trigger.clear();
                    app.cmd_new_output.clear();
                    dirty = true;
                }

                // Editable grid of commands with per-rule toggle & remove
                let rcols = if ui.available_width() >= 920.0 { 3 } else { 2 };
                let mut toggles: Vec<(String, bool)> = Vec::new();
                let mut removes: Vec<String> = Vec::new();
                ui.grid(rcols, 8.0, |ui, col| {
                    ui.spacing = 6.0;
                    for (pos, rule) in rules.iter().enumerate() {
                        if pos % rcols != col {
                            continue;
                        }
                        let mut en = rule.enabled;
                        let action_lbl = rule.action.short_label();
                        let (toggled, removed) = draw_command_rule_row(
                            ui,
                            ("bi-cmd-r", bid, &rule.trigger),
                            &rule.trigger,
                            &action_lbl,
                            &mut en,
                            dark,
                        );
                        if toggled {
                            toggles.push((rule.trigger.clone(), en));
                        }
                        if removed {
                            removes.push(rule.trigger.clone());
                        }
                    }
                });
                for (trig, en) in toggles {
                    settings.vocab.commands.toggle_builtin_rule(bid, &trig, en);
                    dirty = true;
                }
                for trig in removes {
                    settings.vocab.commands.remove_builtin_rule(bid, &trig);
                    dirty = true;
                }
            }
        });

        // Custom Command Pack Editor (smooth animated close via `cmd_last_custom`!)
        let open_cu_cmd = app.cmd_inspect_custom.is_some();
        if app.cmd_inspect_custom.is_some() {
            app.cmd_last_custom = app.cmd_inspect_custom;
        }
        studio_collapsible(ui, "cmd-cu-editor-col", open_cu_cmd, |ui| {
            if let Some(cidx) = app.cmd_inspect_custom.or(app.cmd_last_custom)
                && let Some(pack) = settings.vocab.commands.custom_packs.get_mut(cidx)
            {
                let mut delete_pack = false;
                let pname = pack.name.clone();
                hairline(ui);
                studio_row(ui, 30.0, |ui| {
                    ui.spacing = 8.0;
                    ui.styled_text(
                        &format!("{pname} — Custom Commands"),
                        TextStyle::new(12.6).weight(Weight::Semibold),
                        ui.surface.text_color(),
                    );
                    ui.spacer();
                    if murmur_button_min_w(ui, "Delete Pack", MurmurBtn::Danger, 94.0).clicked() {
                        delete_pack = true;
                    }
                    if murmur_button_min_w(ui, "Close", MurmurBtn::Quiet, 60.0).clicked() {
                        app.cmd_inspect_custom = None;
                        ui.ctx.request_relayout();
                    }
                });

                if draw_add_command_row(app, ui, "cu-cmd-add")
                    && let Some(action) =
                        build_command_action(app.cmd_new_action_idx, &app.cmd_new_output)
                {
                    let trig = app.cmd_new_trigger.trim().to_string();
                    if !trig.is_empty() {
                        pack.rules.push(SpokenCommandRule {
                            trigger: trig,
                            action,
                            enabled: true,
                        });
                        app.cmd_new_trigger.clear();
                        app.cmd_new_output.clear();
                        dirty = true;
                    }
                }

                if pack.rules.is_empty() {
                    ui.caption("No custom commands yet — add a spoken phrase and action above.");
                } else {
                    let rcols = if ui.available_width() >= 920.0 { 3 } else { 2 };
                    let mut remove_idx: Option<usize> = None;
                    let mut changed_any = false;
                    ui.grid(rcols, 8.0, |ui, col| {
                        ui.spacing = 6.0;
                        for (pos, rule) in pack.rules.iter_mut().enumerate() {
                            if pos % rcols != col {
                                continue;
                            }
                            let action_lbl = rule.action.short_label();
                            let (toggled, removed) = draw_command_rule_row(
                                ui,
                                ("cu-cmd-r", cidx, &rule.trigger),
                                &rule.trigger,
                                &action_lbl,
                                &mut rule.enabled,
                                dark,
                            );
                            if toggled {
                                changed_any = true;
                            }
                            if removed {
                                remove_idx = Some(pos);
                            }
                        }
                    });
                    if changed_any {
                        dirty = true;
                    }
                    if let Some(rm) = remove_idx {
                        pack.rules.remove(rm);
                        dirty = true;
                    }
                }

                if delete_pack {
                    settings.vocab.commands.custom_packs.remove(cidx);
                    app.cmd_inspect_custom = None;
                    dirty = true;
                    ui.ctx
                        .toast(Some(Icon::Trash), format!("Deleted command pack '{pname}'"));
                }
            }
        });
    });

    dirty
}

fn draw_add_command_row(app: &mut MurmurApp, ui: &mut Ui, id_salt: &str) -> bool {
    let mut clicked_add = false;
    let needs_payload = app.cmd_new_action_idx == 0 || app.cmd_new_action_idx == 1;
    studio_row(ui, 30.0, |ui| {
        ui.spacing = 8.0;
        let picker_w = 166.0;
        let btn_w = 72.0;
        let rem = (ui.available_width() - picker_w - btn_w - 24.0).max(160.0);
        let trig_w = if needs_payload {
            (rem * 0.48).max(100.0)
        } else {
            rem
        };
        studio_text_input(
            ui,
            &mut app.cmd_new_trigger,
            "Spoken trigger (e.g. insert signature)",
            trig_w,
        );
        studio_picker_id(
            ui,
            (id_salt, "act"),
            &mut app.cmd_new_action_idx,
            CMD_ACTION_LABELS,
            picker_w,
        );
        if needs_payload {
            let pay_w = (rem - trig_w - 8.0).max(80.0);
            let hint = if app.cmd_new_action_idx == 0 {
                "Text to insert (use \\n for newline)"
            } else {
                "Word count (e.g. 2)"
            };
            studio_text_input(ui, &mut app.cmd_new_output, hint, pay_w);
        }
        if studio_button_id(ui, (id_salt, "add"), "Add", MurmurBtn::Primary, btn_w).clicked() {
            clicked_add = true;
        }
    });
    clicked_add
}

fn draw_command_rule_row(
    ui: &mut Ui,
    id_key: impl std::hash::Hash + Copy,
    trigger: &str,
    action_lbl: &str,
    enabled: &mut bool,
    dark: bool,
) -> (bool, bool) {
    let mut toggled = false;
    let mut removed = false;
    let w = ui.available_width();
    let h = 32.0;
    let rect = ui.allocate_min(vec2(w, h), vec2(120.0, h));
    let id = ui.make_id(("cmd-rule", id_key));
    let row_hov = ui
        .ctx
        .input
        .pointer
        .map(|pt| rect.contains(pt))
        .unwrap_or(false);
    let ht = ui.ctx.animate_bool(id.with("h"), row_hov, anim_tuning(0.11));

    {
        let mut p = ui.painter();
        p.fill(
            rect,
            6.0,
            if dark {
                Color::WHITE.alpha(0.028 + 0.024 * ht)
            } else {
                Color::BLACK.alpha(0.024 + 0.020 * ht)
            },
        );
        p.stroke(
            rect,
            6.0,
            1.0,
            if dark {
                Color::WHITE.alpha(0.07 + 0.05 * ht)
            } else {
                Color::BLACK.alpha(0.07 + 0.04 * ht)
            },
        );
    }

    let inner = Rect::from_min_size(
        vec2(rect.min.x + 10.0, rect.min.y),
        vec2((rect.width() - 16.0).max(60.0), h),
    );
    ui.row_in_rect(id.with("row"), inner, |ui| {
        ui.spacing = 6.0;
        let max_trig = ((inner.width() - 118.0) * 0.56).max(48.0);
        let max_act = ((inner.width() - 118.0) * 0.44).max(36.0);
        let alpha = if *enabled { 1.0 } else { 0.45 };
        ui.styled_text(
            trigger,
            TextStyle::new(11.6).truncate(max_trig),
            ui.surface.text_color().fade(alpha),
        );
        ui.styled_text("→", TextStyle::new(10.5), ui.surface.secondary_color().fade(0.45));
        ui.styled_text(
            action_lbl,
            TextStyle::new(11.4).weight(Weight::Semibold).truncate(max_act),
            accent_secondary(ui.ctx).fade(alpha),
        );
        ui.spacer();
        if studio_toggle_id(ui, ("cmd-r-tog", id_key), enabled) {
            toggled = true;
        }
        let del_r = ui.allocate_fixed(vec2(20.0, 20.0));
        let dr = ui.interact(id.with("del"), del_r, Sense::Click);
        if dr.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let dh = ui
            .ctx
            .animate_bool(id.with("dh"), dr.hovered, anim_tuning(0.10));
        let col = ui
            .surface
            .secondary_color()
            .lerp(Color::hex(0xF87171), dh)
            .fade((0.25 + 0.75 * ht.max(dh)).clamp(0.0, 1.0));
        ui.painter().icon(del_r.center(), 10.0, Icon::Close, col);
        if dr.clicked {
            removed = true;
        }
    });

    (toggled, removed)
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
