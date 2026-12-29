//! Balanced 2-Column Bento Card Grid for Transcription History.
//!
//! Designed for effortless scannability and calm editorial craft:
//! - Balanced 2-column masonry distribution (columns stay visually even)
//! - Optimal reading measure (~400 px per card instead of monotonous full-width lines)
//! - Clean language pill + model chip + relative timestamp header
//! - Automatic RTL alignment for Arabic / Hebrew transcripts
//! - Smooth click-to-expand preview for long monologues + hover-brightened Copy / Play / Re-run / Star / Delete

use crate::catalog::short_model_name;
use crate::coordinator::{CoordinatorStage, UiSnapshot};
use crate::history::HistoryEntry;
use crate::paste;
use crate::portable::format_bytes;
use crate::settings::RetentionPolicy;
use crate::ui::{
    MurmurApp, MurmurBtn, Page, accent_secondary, active_palette, hairline, murmur_button,
    murmur_segment, subtle_surface, subtle_surface_id,
};
use chrono::{Local, TimeZone};
use rust_glass::context::{Cursor, Sense};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::sync::Arc;

const PREVIEW_CHAR_LIMIT: usize = 210;

pub fn show(app: &mut MurmurApp, ui: &mut Ui, snap: &UiSnapshot) {
    let (retention, save_history, storage_warning_mb) = {
        let s = app.core.settings.lock();
        (s.retention, s.save_history, s.storage_warning_mb)
    };

    if !save_history {
        subtle_surface(ui, vec2(14.0, 9.0), |ui| {
            ui.horizontal_centered(|ui| {
                ui.caption(
                    "History saving is turned off in Settings — new dictations are not stored locally.",
                );
                ui.spacer();
                if murmur_button(ui, "Enable", MurmurBtn::Quiet).clicked() {
                    app.core.settings.lock().save_history = true;
                    app.core.save_settings();
                    ui.ctx.toast(Some(Icon::Check), "History saving enabled");
                }
            });
        });
    }

    // Soft Storage Warning & Smart Cleanup Recommendation (when Unlimited storage grows large)
    let total_history_bytes = app.storage_stats.recordings_bytes + app.storage_stats.db_bytes;
    let warn_threshold_bytes = storage_warning_mb as u64 * 1024 * 1024;
    if storage_warning_mb > 0
        && !app.storage_warning_dismissed
        && total_history_bytes >= warn_threshold_bytes
    {
        let (old_count, old_bytes) = app.old_unstarred_30d;
        subtle_surface_id(ui, "hist-storage-warn", vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            ui.horizontal_centered(|ui| {
                ui.spacing = 8.0;
                let dot = ui.allocate_fixed(vec2(8.0, 8.0));
                ui.painter().fill(dot, Corner::Capsule, Color::hex(0xF59E0B));
                let msg = if old_count > 0 {
                    format!(
                        "History storage is {} ({} unstarred notes >30 days · {}). Starred notes always stay protected.",
                        format_bytes(total_history_bytes),
                        old_count,
                        format_bytes(old_bytes),
                    )
                } else {
                    format!(
                        "History storage is {} (above {} MB alert). Clean older unstarred items or switch audio to Text-Only in Privacy.",
                        format_bytes(total_history_bytes),
                        storage_warning_mb,
                    )
                };
                ui.styled_text(
                    &msg,
                    TextStyle::new(11.6).weight(Weight::Medium),
                    ui.surface.text_color().fade(0.92),
                );
                ui.spacer();
                if old_count > 0
                    && murmur_button(ui, "Clean >30d unstarred", MurmurBtn::Primary).clicked()
                {
                    match app
                        .core
                        .history
                        .prune_and_vacuum(RetentionPolicy::KeepDays(30))
                    {
                        Ok(n) => {
                            app.refresh_history();
                            ui.ctx.toast(
                                Some(Icon::Check),
                                format!("Cleaned {n} unstarred notes older than 30d (starred protected)"),
                            );
                        }
                        Err(e) => ui.ctx.toast(Some(Icon::Warning), format!("Clean up error: {e}")),
                    }
                }
                if murmur_button(ui, "Rules", MurmurBtn::Quiet).clicked() {
                    app.page = Page::Settings;
                    app.settings_tab = 2;
                    ui.ctx.request_relayout();
                }
                if murmur_button(ui, "Dismiss", MurmurBtn::Quiet).clicked() {
                    app.storage_warning_dismissed = true;
                    ui.ctx.request_relayout();
                }
            });
        });
    }

    // 1. Live active dictation strip (appears organically ONLY while recording or transcribing!)
    if snap.stage != CoordinatorStage::Idle {
        subtle_surface(ui, vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            ui.horizontal_centered(|ui| {
                let (dot_col, state_label) = match snap.stage {
                    CoordinatorStage::Recording => (
                        Color::hex(0xFF5A5F),
                        format!("Listening · {:.1}s", snap.elapsed_ms as f32 / 1000.0),
                    ),
                    CoordinatorStage::Transcribing => {
                        (Color::hex(0xF59E0B), "Finalizing transcript...".to_string())
                    }
                    CoordinatorStage::Pasting => {
                        (Color::hex(0x34D399), "Delivering...".to_string())
                    }
                    CoordinatorStage::Idle => unreachable!(),
                };
                let dr = ui.allocate_fixed(vec2(8.0, 8.0));
                ui.painter().fill(dr, Corner::Capsule, dot_col);
                ui.styled_text(
                    &state_label,
                    TextStyle::new(12.0).weight(Weight::Semibold),
                    dot_col,
                );
                ui.spacer();
                if snap.stage == CoordinatorStage::Recording {
                    if murmur_button(ui, "Stop & Keep", MurmurBtn::Primary).clicked() {
                        app.core.toggle_manual_recording();
                    }
                    if murmur_button(ui, "Discard", MurmurBtn::Quiet).clicked() {
                        app.core.cancel_active("Discarded");
                    }
                }
            });

            let live = format!(
                "{}{}",
                snap.live_committed,
                if snap.live_committed.is_empty() || snap.live_tentative.is_empty() {
                    snap.live_tentative.clone()
                } else {
                    format!(" {}", snap.live_tentative)
                }
            );
            if !live.trim().is_empty() {
                ui.styled_text(live.trim(), TextStyle::new(13.5), ui.surface.text_color());
            } else if snap.stage == CoordinatorStage::Recording {
                ui.caption("Speak naturally — words stream live into your focused textbox.");
            }
        });
    }

    // 2. Borderless compact utility bar (Search + All/Starred + Quiet stats + Clean up)
    ui.horizontal_centered(|ui| {
        ui.spacing = 10.0;
        let search_w = (ui.available_width() - 340.0).clamp(180.0, 420.0);
        let search_resp = ui.add(
            TextEdit::new(&mut app.history_search)
                .search()
                .hint("Search transcripts...")
                .width(search_w),
        );
        let filter_changed = murmur_segment(ui, &mut app.history_filter, &["All", "Starred"], 144.0);
        if search_resp.changed() || filter_changed {
            app.refresh_history();
        }
        ui.spacer();

        let total_bytes = app.storage_stats.recordings_bytes + app.storage_stats.db_bytes;
        ui.styled_text(
            &format!(
                "{} · {}",
                app.storage_stats.total_entries,
                format_bytes(total_bytes)
            ),
            TextStyle::new(11.5).weight(Weight::Medium),
            ui.surface.secondary_color().fade(0.75),
        );

        let cleanup_resp = murmur_button(ui, "Clean up", MurmurBtn::Quiet);
        if cleanup_resp.hovered {
            let tip = if retention == RetentionPolicy::KeepForever {
                if app.old_unstarred_30d.0 > 0 {
                    format!(
                        "Unlimited mode — removes {} unstarred notes older than 30 days & compacts DB (starred always stay!)",
                        app.old_unstarred_30d.0
                    )
                } else {
                    "Unlimited mode — compacts SQLite & removes orphaned audio (starred always stay!)".into()
                }
            } else {
                format!(
                    "Applies retention ({}) — removes expired unstarred items & compacts storage",
                    retention.describe()
                )
            };
            tooltip(ui.ctx, cleanup_resp.id, cleanup_resp.rect, &tip);
        }
        if cleanup_resp.clicked() {
            let effective_policy = if retention == RetentionPolicy::KeepForever
                && app.old_unstarred_30d.0 > 0
            {
                RetentionPolicy::KeepDays(30)
            } else {
                retention
            };
            match app.core.history.prune_and_vacuum(effective_policy) {
                Ok(n) => {
                    app.refresh_history();
                    ui.ctx.toast(
                        Some(Icon::Check),
                        format!("Cleaned up ({n} expired unstarred removed · starred protected)"),
                    );
                }
                Err(e) => ui.ctx.toast(Some(Icon::Warning), format!("Clean up error: {e}")),
            }
        }
    });

    hairline(ui);

    // 3. Quiet empty state
    if app.history_items.is_empty() {
        ui.space(36.0);
        let hotkey = app.core.settings.lock().hotkey.clone();
        ui.styled_text(
            if app.history_search.trim().is_empty() {
                "No recordings yet"
            } else {
                "No matching transcripts"
            },
            TextStyle::new(14.5).weight(Weight::Medium),
            ui.surface.text_color().fade(0.78),
        );
        ui.caption(&format!(
            "Press {hotkey} anywhere to dictate live — transcripts appear here as cards automatically."
        ));
        return;
    }

    // 4. Responsive Balanced Masonry Bento Card Grid (1..4 cols across compact to full-window!)
    let playing_id = app.core.sound.playing_history_id();
    let dark = ui.ctx.theme.dark;
    let avail_w = ui.available_width();
    let num_cols = if avail_w >= 1560.0 {
        4usize
    } else if avail_w >= 1120.0 {
        3usize
    } else if avail_w >= 660.0 {
        2usize
    } else {
        1usize
    };

    let mut cols_idx: Vec<Vec<usize>> = vec![Vec::new(); num_cols];
    let mut col_weights: Vec<usize> = vec![0; num_cols];

    for (idx, entry) in app.history_items.iter().enumerate() {
        let is_exp = app.expanded_history_ids.contains(&entry.id);
        let chars = entry.text.chars().count();
        let shown_chars = if is_exp {
            chars
        } else {
            chars.min(PREVIEW_CHAR_LIMIT)
        };
        let weight = 85 + (shown_chars / 48) * 20;
        let best_col = col_weights
            .iter()
            .enumerate()
            .min_by_key(|&(_, w)| *w)
            .map(|(c, _)| c)
            .unwrap_or(0);
        col_weights[best_col] += weight;
        cols_idx[best_col].push(idx);
    }

    let mut need_refresh = false;
    let mut toggle_expand_ids: Vec<i64> = Vec::new();
    let mut start_edit_entry: Option<(i64, String)> = None;
    let mut save_edit: Option<(i64, String)> = None;
    let mut cancel_edit = false;
    let mut do_undo = false;
    let mut do_redo = false;
    let editing_id = app.editing_history_id;
    let can_undo = !app.editing_history_undo.is_empty();
    let can_redo = !app.editing_history_redo.is_empty();
    let mut edit_buf = if editing_id.is_some() {
        app.editing_history_buf.clone()
    } else {
        String::new()
    };
    let mut edit_buf_changed = false;

    ui.grid(num_cols, 12.0, |ui, col| {
        ui.spacing = 12.0;
        for &idx in &cols_idx[col] {
            let entry = &app.history_items[idx];
            let is_expanded = app.expanded_history_ids.contains(&entry.id);
            let is_editing = editing_id == Some(entry.id);
            let outcome = draw_bento_card(
                app,
                ui,
                entry,
                playing_id,
                is_expanded,
                is_editing,
                &mut edit_buf,
                can_undo,
                can_redo,
                dark,
            );
            if outcome.refresh {
                need_refresh = true;
            }
            if outcome.toggle_expand {
                toggle_expand_ids.push(entry.id);
            }
            if outcome.start_edit {
                start_edit_entry = Some((entry.id, entry.text.clone()));
            }
            if outcome.save_edit {
                save_edit = Some((entry.id, edit_buf.clone()));
            }
            if outcome.cancel_edit {
                cancel_edit = true;
            }
            if outcome.edit_changed {
                edit_buf_changed = true;
            }
            if outcome.undo_clicked {
                do_undo = true;
            }
            if outcome.redo_clicked {
                do_redo = true;
            }
        }
    });

    if editing_id.is_some() {
        if edit_buf_changed && edit_buf != app.editing_history_last_snap {
            let prev = std::mem::replace(&mut app.editing_history_last_snap, edit_buf.clone());
            app.editing_history_undo.push(prev);
            if app.editing_history_undo.len() > 120 {
                app.editing_history_undo.remove(0);
            }
            app.editing_history_redo.clear();
            app.editing_history_buf = edit_buf;
        }
        if do_undo && let Some(prev) = app.editing_history_undo.pop() {
            let cur = std::mem::replace(&mut app.editing_history_buf, prev.clone());
            app.editing_history_last_snap = prev;
            app.editing_history_redo.push(cur);
        }
        if do_redo && let Some(next) = app.editing_history_redo.pop() {
            let cur = std::mem::replace(&mut app.editing_history_buf, next.clone());
            app.editing_history_last_snap = next;
            app.editing_history_undo.push(cur);
        }
    }

    if let Some((id, txt)) = start_edit_entry {
        app.editing_history_id = Some(id);
        app.editing_history_buf = txt.clone();
        app.editing_history_last_snap = txt;
        app.editing_history_undo.clear();
        app.editing_history_redo.clear();
        app.expanded_history_ids.insert(id);
        ui.ctx.request_relayout();
    }
    if let Some((id, updated)) = save_edit {
        let trimmed = updated.trim().to_string();
        if !trimmed.is_empty() {
            if let Err(e) = app.core.history.update_user_text(id, &trimmed) {
                ui.ctx.toast(Some(Icon::Warning), format!("Save failed: {e}"));
            } else {
                ui.ctx.toast(Some(Icon::Check), "Note updated");
                need_refresh = true;
            }
        }
        app.editing_history_id = None;
        app.editing_history_buf.clear();
        app.editing_history_undo.clear();
        app.editing_history_redo.clear();
        ui.ctx.request_relayout();
    }
    if cancel_edit {
        app.editing_history_id = None;
        app.editing_history_buf.clear();
        app.editing_history_undo.clear();
        app.editing_history_redo.clear();
        ui.ctx.request_relayout();
    }

    if !toggle_expand_ids.is_empty() {
        for id in toggle_expand_ids {
            if !app.expanded_history_ids.remove(&id) {
                app.expanded_history_ids.insert(id);
            }
        }
        ui.ctx.request_relayout();
    }

    if need_refresh {
        app.refresh_history();
    }
}

#[derive(Default)]
struct CardOutcome {
    refresh: bool,
    toggle_expand: bool,
    start_edit: bool,
    save_edit: bool,
    cancel_edit: bool,
    edit_changed: bool,
    undo_clicked: bool,
    redo_clicked: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_bento_card(
    app: &MurmurApp,
    ui: &mut Ui,
    entry: &HistoryEntry,
    playing_id: Option<i64>,
    is_expanded: bool,
    is_editing: bool,
    edit_buf: &mut String,
    can_undo: bool,
    can_redo: bool,
    dark: bool,
) -> CardOutcome {
    let mut outcome = CardOutcome::default();

    let card_id = ui.make_id(("hist-card", entry.id));
    let w = ui.available_width();
    let cursor_y0 = ui.cursor.y;
    let default_y_off = if ui.used().height() > 0.0 {
        ui.spacing
    } else {
        0.0
    };
    let (prev_y_off, prev_h) = ui
        .ctx
        .try_get::<(f32, f32)>(card_id.with("geom"))
        .unwrap_or((default_y_off, 112.0));
    let card_rect = Rect::from_min_size(
        vec2(ui.cursor.x, cursor_y0 + prev_y_off),
        vec2(w, prev_h.max(76.0)),
    );
    let pointer_in = ui
        .ctx
        .input
        .pointer
        .map(|pt| card_rect.contains(pt))
        .unwrap_or(false);
    let is_playing = playing_id == Some(entry.id);
    let hover_t = ui
        .ctx
        .animate_bool(card_id.with("hov"), pointer_in, Tuning::new(0.12, 1.0));
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;

    // Architectural studio-glass bento card (10 px crisp chamfer + top specular catchlight)
    {
        let mut p = ui.painter();
        let fill = if is_playing {
            accent.alpha(if dark { 0.11 } else { 0.09 })
        } else {
            pal.surface_tint.alpha(if dark {
                0.032 + 0.024 * hover_t
            } else {
                0.028 + 0.020 * hover_t
            })
        };
        let border = if is_playing {
            accent.alpha(0.50)
        } else if entry.starred {
            accent.alpha(0.32 + 0.18 * hover_t)
        } else {
            pal.border_tint.alpha(if dark {
                0.080 + 0.065 * hover_t
            } else {
                0.080 + 0.055 * hover_t
            })
        };
        p.fill(card_rect, 10.0, fill);
        p.stroke(card_rect, 10.0, 1.0, border);
        let spec_r = Rect::from_min_size(
            vec2(card_rect.min.x + 12.0, card_rect.min.y + 0.5),
            vec2((card_rect.width() - 24.0).max(0.0), 1.0),
        );
        p.fill(
            spec_r,
            0.0,
            if entry.starred {
                accent.alpha(0.28)
            } else {
                pal.spec_tint.alpha(if dark { 0.10 + 0.06 * hover_t } else { 0.55 })
            },
        );
    }

    let (_, used_rect) = ui.scope_id(card_id.with("body"), |ui| {
        ui.padded(vec2(14.0, 12.0), |ui| {
            ui.spacing = 8.0;

            // TOP ROW: Language pill + Short model badge + Timestamp
            ui.horizontal_centered(|ui| {
                ui.spacing = 7.0;
                draw_lang_pill(ui, &entry.language, dark);
                ui.styled_text(
                    &short_model_name(&entry.model_id),
                    TextStyle::new(11.0).weight(Weight::Medium),
                    ui.surface.secondary_color().fade(0.74),
                );
                ui.spacer();
                ui.styled_text(
                    &format_compact_timestamp(entry.timestamp),
                    TextStyle::new(10.8),
                    ui.surface.secondary_color().fade(0.58),
                );
            });

            // BODY: Inline multi-line editor (with Ctrl+Z/Ctrl+Y undo/redo + Save/Cancel) OR readable display!
            if is_editing {
                let text_w = ui.available_width().max(160.0);
                let est_rows = ((edit_buf.chars().count() / 46) + 2).clamp(3, 8);
                let edit_resp = ui.add(
                    TextEdit::new(edit_buf)
                        .rows(est_rows)
                        .width(text_w)
                        .style(TextStyle::new(13.0)),
                );
                if edit_resp.changed() {
                    outcome.edit_changed = true;
                }
                // Ctrl+S saves immediately while editing!
                let ctrl_s = ui
                    .ctx
                    .input
                    .keys
                    .iter()
                    .any(|(k, m)| *k == Key::Char('s') && m.command);
                if ctrl_s {
                    outcome.save_edit = true;
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing = 6.0;
                    if micro_action(
                        ui,
                        card_id.with("undo"),
                        "↶ Undo",
                        None,
                        if can_undo { 0.95 } else { 0.35 },
                        false,
                    ) && can_undo
                    {
                        outcome.undo_clicked = true;
                    }
                    if micro_action(
                        ui,
                        card_id.with("redo"),
                        "↷ Redo",
                        None,
                        if can_redo { 0.95 } else { 0.35 },
                        false,
                    ) && can_redo
                    {
                        outcome.redo_clicked = true;
                    }
                    ui.styled_text(
                        "Ctrl+Z · Ctrl+Y · Ctrl+S",
                        TextStyle::new(10.2),
                        ui.surface.secondary_color().fade(0.55),
                    );
                    ui.spacer();
                    if murmur_button(ui, "Cancel", MurmurBtn::Quiet).clicked() {
                        outcome.cancel_edit = true;
                    }
                    if murmur_button(ui, "Save", MurmurBtn::Primary).clicked() {
                        outcome.save_edit = true;
                    }
                });
            } else {
                let total_chars = entry.text.chars().count();
                let is_long = total_chars > PREVIEW_CHAR_LIMIT + 24;
                let shown_text: String = if is_long && !is_expanded {
                    let mut cut: String = entry.text.chars().take(PREVIEW_CHAR_LIMIT).collect();
                    if let Some(last_sp) = cut.rfind(char::is_whitespace)
                        && last_sp > PREVIEW_CHAR_LIMIT / 2
                    {
                        cut.truncate(last_sp);
                    }
                    cut.push('…');
                    cut
                } else {
                    entry.text.clone()
                };

                let rtl = is_rtl_text(&entry.language, &entry.text);
                let text_w = ui.available_width().max(120.0);
                let mut body_style = TextStyle::new(13.2)
                    .weight(Weight::Regular)
                    .wrap(text_w);
                if rtl {
                    body_style = body_style.align(TextAlign::Right);
                }
                ui.styled_text(&shown_text, body_style, ui.surface.text_color().fade(0.95));

                if is_long {
                    ui.horizontal_centered(|ui| {
                        let toggle_lbl = if is_expanded {
                            "Show less"
                        } else {
                            "Show full transcript"
                        };
                        if micro_action(
                            ui,
                            card_id.with("exp"),
                            toggle_lbl,
                            None,
                            0.72 + 0.28 * hover_t,
                            false,
                        ) {
                            outcome.toggle_expand = true;
                        }
                        ui.spacer();
                    });
                }
            }

            hairline(ui);

            // FOOTER: Compact duration/latency + tactile action buttons
            ui.horizontal_centered(|ui| {
                ui.spacing = 4.0;
                let dur_s = entry.duration_ms as f32 / 1000.0;
                let stats_txt = if entry.audio_bytes > 0 {
                    format!("{dur_s:.1}s · {} ms", entry.latency_ms)
                } else {
                    format!("{dur_s:.1}s · text")
                };
                ui.styled_text(
                    &stats_txt,
                    TextStyle::new(10.8),
                    ui.surface.secondary_color().fade(0.60),
                );

                ui.spacer();

                let action_alpha = if is_playing {
                    1.0
                } else {
                    0.46 + 0.54 * hover_t
                };

                if !is_editing
                    && micro_action(ui, card_id.with("ed"), "Edit", None, action_alpha, false)
                {
                    outcome.start_edit = true;
                }

                if micro_action(ui, card_id.with("cp"), "Copy", None, action_alpha, false)
                    && paste::copy_to_clipboard(&entry.text).is_ok() {
                        ui.ctx.toast(Some(Icon::Check), "Copied");
                    }

                if let Some(ref fname) = entry.audio_file {
                    let play_lbl = if is_playing { "Stop" } else { "Play" };
                    let play_ico = if is_playing { Icon::Pause } else { Icon::Play };
                    if micro_action(
                        ui,
                        card_id.with("pl"),
                        play_lbl,
                        Some(play_ico),
                        if is_playing { 1.0 } else { action_alpha },
                        is_playing,
                    ) {
                        if is_playing {
                            app.core.sound.stop_playback();
                        } else {
                            let path = app.core.history.audio_path(fname);
                            let core = Arc::clone(&app.core);
                            app.core.sound.play_history_file(
                                entry.id,
                                &path,
                                Arc::new(move || core.wake_ui()),
                            );
                        }
                    }

                    if micro_action(ui, card_id.with("re"), "Re-run", None, action_alpha, false) {
                        app.core.retranscribe_entry(entry.clone());
                    }
                }

                let star_alpha = if entry.starred { 1.0 } else { action_alpha };
                if micro_icon_action(
                    ui,
                    card_id.with("st"),
                    Icon::Star,
                    star_alpha,
                    if entry.starred {
                        Some(Color::hex(0xFBBF24))
                    } else {
                        None
                    },
                )
                    && app.core.history.toggle_star(entry.id).is_ok() {
                        outcome.refresh = true;
                    }

                if micro_icon_action(
                    ui,
                    card_id.with("dl"),
                    Icon::Trash,
                    action_alpha * 0.85,
                    None,
                ) {
                    if is_playing {
                        app.core.sound.stop_playback();
                    }
                    if app.core.history.delete(entry.id).is_ok() {
                        outcome.refresh = true;
                        ui.ctx.toast(Some(Icon::Trash), "Deleted");
                    }
                }
            });
        });
    });

    let actual_y_off = used_rect.min.y - cursor_y0;
    if (used_rect.height() - prev_h).abs() > 0.5 || (actual_y_off - prev_y_off).abs() > 0.5 {
        ui.ctx
            .set(card_id.with("geom"), (actual_y_off, used_rect.height()));
        ui.ctx.request_relayout();
    }

    outcome
}

fn draw_lang_pill(ui: &mut Ui, lang: &str, dark: bool) {
    let code = lang.to_uppercase();
    let style = TextStyle::new(10.0).weight(Weight::Semibold);
    let layout = ui.layout_text(&code, &style);
    let rect = ui.allocate_fixed(vec2((layout.size.x + 12.0).max(26.0), 18.0));
    let tint = match lang {
        "ar" | "fa" | "he" | "ur" => accent_secondary(ui.ctx),
        "fr" | "de" | "es" | "it" | "pt" => Color::hex(0xD4A373),
        "ja" | "zh" | "ko" => Color::hex(0xE07A5F),
        _ => ui.ctx.theme.accent,
    };
    let mut p = ui.painter();
    p.fill(rect, 5.0, tint.alpha(if dark { 0.16 } else { 0.14 }));
    p.stroke(rect, 5.0, 0.9, tint.alpha(0.34));
    p.text_centered(rect, &layout, tint, 1.0);
}

fn is_rtl_text(lang: &str, text: &str) -> bool {
    if matches!(lang, "ar" | "he" | "fa" | "ur") {
        return true;
    }
    text.chars()
        .find(|c| c.is_alphabetic())
        .map(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF))
        .unwrap_or(false)
}

fn micro_action(
    ui: &mut Ui,
    id: Id,
    label: &str,
    icon: Option<Icon>,
    alpha: f32,
    highlighted: bool,
) -> bool {
    let style = TextStyle::new(11.2).weight(Weight::Medium);
    let layout = ui.layout_text(label, &style);
    let extra_w = if icon.is_some() { 14.0 } else { 0.0 };
    let rect = ui.allocate_fixed(vec2(layout.size.x + extra_w + 12.0, 22.0));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let hov = ui.ctx.animate_bool(id.with("h"), r.hovered, Tuning::SNAP);
    let dark = ui.ctx.theme.dark;
    let accent = ui.ctx.theme.accent;
    let col = if highlighted {
        accent
    } else {
        ui.surface
            .secondary_color()
            .lerp(ui.surface.text_color(), hov)
            .fade(alpha.max(hov))
    };
    let mut p = ui.painter();
    if hov > 0.01 || highlighted {
        let fill = if highlighted {
            accent.alpha(0.18)
        } else if dark {
            Color::WHITE.alpha(0.08 * hov)
        } else {
            Color::BLACK.alpha(0.06 * hov)
        };
        p.fill(rect, Corner::Capsule, fill);
    }
    let cy = rect.center().y;
    let mut tx = rect.min.x + 6.0;
    if let Some(ic) = icon {
        p.icon(vec2(tx + 5.0, cy), 11.0, ic, col);
        tx += 14.0;
    }
    p.text_centered(
        Rect::from_min_size(vec2(tx, cy - layout.size.y * 0.5), layout.size),
        &layout,
        col,
        1.0,
    );
    r.clicked
}

fn micro_icon_action(
    ui: &mut Ui,
    id: Id,
    icon: Icon,
    alpha: f32,
    override_col: Option<Color>,
) -> bool {
    let rect = ui.allocate_fixed(vec2(22.0, 22.0));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let hov = ui.ctx.animate_bool(id.with("h"), r.hovered, Tuning::SNAP);
    let dark = ui.ctx.theme.dark;
    let col = override_col.unwrap_or_else(|| {
        ui.surface
            .secondary_color()
            .lerp(ui.surface.text_color(), hov)
            .fade(alpha.max(hov))
    });
    let mut p = ui.painter();
    if hov > 0.01 {
        p.fill(
            rect,
            Corner::Capsule,
            if dark {
                Color::WHITE.alpha(0.08 * hov)
            } else {
                Color::BLACK.alpha(0.06 * hov)
            },
        );
    }
    p.icon(rect.center(), 12.0, icon, col);
    r.clicked
}

fn format_compact_timestamp(ts: i64) -> String {
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("Today %H:%M").to_string()
    } else if dt.date_naive() + chrono::Duration::days(1) == now.date_naive() {
        dt.format("Yesterday %H:%M").to_string()
    } else {
        dt.format("%b %d · %H:%M").to_string()
    }
}
