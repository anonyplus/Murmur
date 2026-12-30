//! Flexible Transcription History — Grid (Bento), List (Editorial), and Compact views.
//!
//! - **Inline Display Switcher (`Grid | List | Compact`)** synced with `02 Appearance` settings
//! - **Search Term Highlighting** (exact case-insensitive + 1-edit typo tolerance like `"clothse"` → `"clothes"`)
//! - **Zero-Glitch Exact-Height Cards** painted onto `Order::Background` after content layout
//! - **Inline Multi-Line Editing (`Ctrl+Z` / `Ctrl+Y` / `Ctrl+S`), RTL detection, Audio Playback, Re-run & Star Protection**

use crate::catalog::short_model_name;
use crate::coordinator::{CoordinatorStage, UiSnapshot};
use crate::history::{HistoryEntry, find_search_match_ranges};
use crate::paste;
use crate::portable::format_bytes;
use crate::settings::{HistoryLayout, RetentionPolicy};
use crate::ui::{
    ConfirmOutcome, MurmurApp, MurmurBtn, Page, accent_secondary, active_palette, anim_tuning,
    centered_workspace, hairline, murmur_button_min_w, studio_button_id,
    studio_collapsible, studio_confirm_bar, studio_row, studio_search_input, studio_segment_id,
    subtle_surface_id,
};
use chrono::{Local, TimeZone};
use rust_glass::context::{Cursor, Sense};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::sync::Arc;

const GRID_PREVIEW_CHAR_LIMIT: usize = 210;
const LIST_PREVIEW_CHAR_LIMIT: usize = 420;

pub fn show(app: &mut MurmurApp, ui: &mut Ui, snap: &UiSnapshot) {
    centered_workspace(ui, 1380.0, |ui| show_inner(app, ui, snap));
}

fn show_inner(app: &mut MurmurApp, ui: &mut Ui, snap: &UiSnapshot) {
    let (retention, save_history, storage_warning_mb, mut layout_mode) = {
        let s = app.core.settings.lock();
        (
            s.retention,
            s.save_history,
            s.storage_warning_mb,
            s.history_layout,
        )
    };

    studio_collapsible(ui, "hist-nosave-col", !save_history, |ui| {
        subtle_surface_id(ui, "hist-nosave-card", vec2(14.0, 9.0), |ui| {
            studio_row(ui, 28.0, |ui| {
                ui.caption(
                    "History saving is turned off in Settings — new dictations are not stored locally.",
                );
                ui.spacer();
                if studio_button_id(ui, "hist-en-save", "Enable", MurmurBtn::Quiet, 68.0).clicked() {
                    app.core.settings.lock().save_history = true;
                    app.core.save_settings();
                    ui.ctx.toast(Some(Icon::Check), "History saving enabled");
                    ui.ctx.request_relayout();
                }
            });
        });
    });

    // Soft Storage Warning & Smart Cleanup Recommendation (wrapped in collapsible so utility bar IDs never shift!)
    let total_history_bytes = app.storage_stats.recordings_bytes + app.storage_stats.db_bytes;
    let warn_threshold_bytes = storage_warning_mb as u64 * 1024 * 1024;
    let show_storage_warn = storage_warning_mb > 0
        && !app.storage_warning_dismissed
        && total_history_bytes >= warn_threshold_bytes;
    studio_collapsible(ui, "hist-storage-warn-col", show_storage_warn, |ui| {
        let (old_count, old_bytes) = app.old_unstarred_30d;
        subtle_surface_id(ui, "hist-storage-warn", vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            let wide_warn = ui.available_width() >= 840.0;
            let msg = if old_count > 0 {
                format!(
                    "History storage is {} ({} unstarred >30d · {}). Starred stay protected.",
                    format_bytes(total_history_bytes),
                    old_count,
                    format_bytes(old_bytes),
                )
            } else {
                format!(
                    "History storage is {} (above {} MB alert).",
                    format_bytes(total_history_bytes),
                    storage_warning_mb,
                )
            };
            let mut do_clean = false;
            let mut do_rules = false;
            let mut do_dismiss = false;

            studio_row(ui, 28.0, |ui| {
                ui.spacing = 8.0;
                let dot = ui.allocate_fixed(vec2(8.0, 8.0));
                ui.painter().fill(dot, Corner::Capsule, Color::hex(0xF59E0B));
                let max_msg_w = if wide_warn {
                    (ui.available_width() - 320.0).max(200.0)
                } else {
                    (ui.available_width() - 24.0).max(200.0)
                };
                ui.styled_text(
                    &msg,
                    TextStyle::new(11.6)
                        .weight(Weight::Medium)
                        .truncate(max_msg_w),
                    ui.surface.text_color().fade(0.92),
                );
                if wide_warn {
                    ui.spacer();
                    if old_count > 0
                        && studio_button_id(
                            ui,
                            "hist-clean30",
                            "Clean >30d unstarred",
                            MurmurBtn::Primary,
                            148.0,
                        )
                        .clicked()
                    {
                        do_clean = true;
                    }
                    if studio_button_id(ui, "hist-rules", "Rules", MurmurBtn::Quiet, 56.0).clicked()
                    {
                        do_rules = true;
                    }
                    if studio_button_id(ui, "hist-dismiss", "Dismiss", MurmurBtn::Quiet, 66.0)
                        .clicked()
                    {
                        do_dismiss = true;
                    }
                }
            });
            if !wide_warn {
                studio_row(ui, 28.0, |ui| {
                    ui.spacing = 8.0;
                    if old_count > 0
                        && studio_button_id(
                            ui,
                            "hist-clean30",
                            "Clean >30d unstarred",
                            MurmurBtn::Primary,
                            148.0,
                        )
                        .clicked()
                    {
                        do_clean = true;
                    }
                    if studio_button_id(ui, "hist-rules", "Rules", MurmurBtn::Quiet, 56.0).clicked()
                    {
                        do_rules = true;
                    }
                    if studio_button_id(ui, "hist-dismiss", "Dismiss", MurmurBtn::Quiet, 66.0)
                        .clicked()
                    {
                        do_dismiss = true;
                    }
                });
            }

            if do_clean {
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
            if do_rules {
                app.page = Page::Settings;
                app.settings_tab = 2;
                ui.ctx.request_relayout();
            }
            if do_dismiss {
                app.storage_warning_dismissed = true;
                ui.ctx.request_relayout();
            }
        });
    });

    // 1. Live active dictation strip (collapsible so starting/stopping dictation NEVER shifts search/segment IDs!)
    let is_live = snap.stage != CoordinatorStage::Idle;
    studio_collapsible(ui, "hist-live-strip-col", is_live, |ui| {
        subtle_surface_id(ui, "hist-live-strip", vec2(14.0, 10.0), |ui| {
            ui.spacing = 6.0;
            studio_row(ui, 28.0, |ui| {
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
                    CoordinatorStage::Idle => (Color::hex(0x34D399), "Done".to_string()),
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
                    if studio_button_id(ui, "hist-stop-keep", "Stop & Keep", MurmurBtn::Primary, 96.0)
                        .clicked()
                    {
                        app.core.toggle_manual_recording();
                    }
                    if studio_button_id(ui, "hist-discard", "Discard", MurmurBtn::Quiet, 70.0)
                        .clicked()
                    {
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
    });

    // 2. Borderless compact utility bar (Search + All/Starred + Inline Layout Switcher + Stats + Clean up + Clear all)
    let mut layout_changed = false;
    let mut execute_clear_all = false;
    let unstarred_count = app
        .storage_stats
        .total_entries
        .saturating_sub(app.storage_stats.starred_entries);

    studio_row(ui, 32.0, |ui| {
        ui.spacing = 8.0;
        let narrow = ui.available_width() < 920.0;
        let layout_seg_w = if narrow { 150.0 } else { 180.0 };
        let filter_seg_w = 122.0;
        let reserved = layout_seg_w + filter_seg_w + if narrow { 200.0 } else { 300.0 };
        let search_w = (ui.available_width() - reserved).clamp(160.0, 340.0);

        let search_resp =
            studio_search_input(ui, &mut app.history_search, "Search transcripts...", search_w);
        let filter_changed = studio_segment_id(
            ui,
            "hist-filter",
            &mut app.history_filter,
            &["All", "Starred"],
            filter_seg_w,
        );
        if search_resp.changed() || filter_changed {
            app.refresh_history();
        }

        let mut layout_idx = layout_mode.index();
        if studio_segment_id(
            ui,
            "hist-layout-bar",
            &mut layout_idx,
            &["Grid", "List", "Compact"],
            layout_seg_w,
        ) {
            layout_mode = HistoryLayout::from_index(layout_idx);
            layout_changed = true;
        }

        ui.spacer();

        if !narrow {
            let total_bytes = app.storage_stats.recordings_bytes + app.storage_stats.db_bytes;
            ui.styled_text(
                &format!(
                    "{} · {}",
                    app.storage_stats.total_entries,
                    format_bytes(total_bytes)
                ),
                TextStyle::new(11.3).weight(Weight::Medium),
                ui.surface.secondary_color().fade(0.75),
            );
        }

        let cleanup_resp = murmur_button_min_w(ui, "Clean up", MurmurBtn::Quiet, 76.0);
        if cleanup_resp.hovered {
            let tip = if retention == RetentionPolicy::KeepForever {
                if app.old_unstarred_30d.0 > 0 {
                    format!(
                        "Unlimited mode — removes {} unstarred notes older than 30 days & compacts DB (starred always stay!)",
                        app.old_unstarred_30d.0
                    )
                } else {
                    "Unlimited mode — compacts SQLite & removes orphaned audio (starred always stay!)"
                        .into()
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

        let clear_resp = murmur_button_min_w(
            ui,
            "Clear all",
            if app.confirm_clear_all_history {
                MurmurBtn::Danger
            } else {
                MurmurBtn::Quiet
            },
            76.0,
        );
        if clear_resp.hovered {
            let tip = if unstarred_count == 0 {
                if app.storage_stats.starred_entries > 0 {
                    "All remaining notes are starred and protected".to_string()
                } else {
                    "History is already empty".to_string()
                }
            } else {
                format!(
                    "Clear {unstarred_count} unstarred notes (asks confirmation first · starred stay protected · 5s Undo)"
                )
            };
            tooltip(ui.ctx, clear_resp.id, clear_resp.rect, &tip);
        }
        if clear_resp.clicked() {
            if unstarred_count == 0 {
                let msg = if app.storage_stats.starred_entries > 0 {
                    "All notes are starred — nothing to clear"
                } else {
                    "History is already empty"
                };
                ui.ctx.toast(Some(Icon::Check), msg);
                app.confirm_clear_all_history = false;
            } else {
                app.confirm_clear_all_history = !app.confirm_clear_all_history;
                ui.ctx.request_relayout();
            }
        }
    });

    // Animated inline confirmation bar before executing Clear All (keeps 5-second lossless Undo afterward!)
    let show_clear_confirm = app.confirm_clear_all_history && unstarred_count > 0;
    if app.confirm_clear_all_history && unstarred_count == 0 {
        app.confirm_clear_all_history = false;
    }
    studio_collapsible(ui, "hist-clear-confirm-col", show_clear_confirm, |ui| {
        let noun = if unstarred_count == 1 { "note" } else { "notes" };
        let starred_part = if app.storage_stats.starred_entries > 0 {
            format!(" ({} starred stay protected)", app.storage_stats.starred_entries)
        } else {
            String::new()
        };
        let msg = format!(
            "Are you sure? This removes {unstarred_count} unstarred {noun}{starred_part}. 5s Undo remains available."
        );
        match studio_confirm_bar(ui, "hist-clear-all", &msg, "Clear Unstarred", "Cancel") {
            ConfirmOutcome::Confirm => {
                app.confirm_clear_all_history = false;
                execute_clear_all = true;
            }
            ConfirmOutcome::Cancel => {
                app.confirm_clear_all_history = false;
                ui.ctx.request_relayout();
            }
            ConfirmOutcome::None => {}
        }
    });

    if execute_clear_all {
        match app.core.history.delete_all_unstarred_reversible() {
            Ok(removed) if removed.is_empty() => {
                let msg = if app.storage_stats.starred_entries > 0 {
                    "All notes are starred — nothing cleared"
                } else {
                    "History is already empty"
                };
                ui.ctx.toast(Some(Icon::Check), msg);
            }
            Ok(removed) => {
                if let Some(pid) = app.core.sound.playing_history_id()
                    && removed.iter().any(|e| e.id == pid)
                {
                    app.core.sound.stop_playback();
                }
                let n = removed.len();
                let noun = if n == 1 { "note" } else { "notes" };
                app.push_history_undo(
                    removed,
                    format!("Cleared {n} unstarred {noun} (starred kept)"),
                );
                app.refresh_history();
            }
            Err(e) => ui.ctx.toast(Some(Icon::Warning), format!("Clear failed: {e}")),
        }
    }

    if layout_changed {
        app.core.settings.lock().history_layout = layout_mode;
        app.core.save_settings();
        ui.ctx.request_relayout();
    }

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
            "Press {hotkey} anywhere to dictate live — transcripts appear here automatically."
        ));
        return;
    }

    // 4. Shared edit/expand state across all 3 display layouts (Grid | List | Compact)
    let playing_id = app.core.sound.playing_history_id();
    let dark = ui.ctx.theme.dark;
    let search_q = app.history_search.trim().to_string();

    let mut need_refresh = false;
    let mut deleted_undo_entry: Option<HistoryEntry> = None;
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

    let mut apply_outcome = |entry: &HistoryEntry, outcome: CardOutcome, edit_buf: &str| {
        if outcome.refresh {
            need_refresh = true;
        }
        if let Some(del) = outcome.deleted_entry {
            deleted_undo_entry = Some(del);
        }
        if outcome.toggle_expand {
            toggle_expand_ids.push(entry.id);
        }
        if outcome.start_edit {
            start_edit_entry = Some((entry.id, entry.text.clone()));
        }
        if outcome.save_edit {
            save_edit = Some((entry.id, edit_buf.to_string()));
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
    };

    match layout_mode {
        HistoryLayout::Grid => {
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
                    chars.min(GRID_PREVIEW_CHAR_LIMIT)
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
                        &search_q,
                        GRID_PREVIEW_CHAR_LIMIT,
                        dark,
                    );
                    apply_outcome(entry, outcome, &edit_buf);
                }
            });
        }
        HistoryLayout::List => {
            // Spacious single-column editorial reading layout (centered optimal reading measure)
            let avail_w = ui.available_width();
            let col_w = avail_w.min(880.0);
            let side_pad = ((avail_w - col_w) * 0.5).max(0.0);
            ui.padded(vec2(side_pad, 0.0), |ui| {
                ui.spacing = 10.0;
                for entry in &app.history_items {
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
                        &search_q,
                        LIST_PREVIEW_CHAR_LIMIT,
                        dark,
                    );
                    apply_outcome(entry, outcome, &edit_buf);
                }
            });
        }
        HistoryLayout::Compact => {
            // High-density scannable rows (click a row to expand into full card or edit inline!)
            ui.spacing = 5.0;
            for entry in &app.history_items {
                let is_expanded = app.expanded_history_ids.contains(&entry.id);
                let is_editing = editing_id == Some(entry.id);
                let outcome = if is_expanded || is_editing {
                    draw_bento_card(
                        app,
                        ui,
                        entry,
                        playing_id,
                        true,
                        is_editing,
                        &mut edit_buf,
                        can_undo,
                        can_redo,
                        &search_q,
                        LIST_PREVIEW_CHAR_LIMIT,
                        dark,
                    )
                } else {
                    draw_compact_row(app, ui, entry, playing_id, &search_q, dark)
                };
                apply_outcome(entry, outcome, &edit_buf);
            }
        }
    }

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

    if let Some(del) = deleted_undo_entry {
        app.push_history_undo(vec![del], "Deleted 1 note".to_string());
        need_refresh = true;
    }

    if need_refresh {
        app.refresh_history();
    }
}

#[derive(Default)]
struct CardOutcome {
    refresh: bool,
    deleted_entry: Option<HistoryEntry>,
    toggle_expand: bool,
    start_edit: bool,
    save_edit: bool,
    cancel_edit: bool,
    edit_changed: bool,
    undo_clicked: bool,
    redo_clicked: bool,
}

/// Paint luminous highlight capsules behind every search match in a laid-out text block!
#[allow(clippy::too_many_arguments)]
fn paint_search_highlights(
    p: &mut rust_glass::Painter,
    origin: Vec2,
    max_w: f32,
    text: &str,
    layout: &rust_glass::text::TextLayout,
    query: &str,
    accent: Color,
    dark: bool,
) {
    let spans = find_search_match_ranges(text, query);
    if spans.is_empty() {
        return;
    }
    let fill = accent.alpha(if dark { 0.30 } else { 0.24 });
    let stroke = accent.alpha(if dark { 0.56 } else { 0.48 });
    let approx_char_w = layout.font_size * 0.54;

    for (s, e) in spans {
        if s >= e || e > text.len() {
            continue;
        }
        let (x0, y0, h0) = layout.caret(s);
        let (x1, y1, _) = layout.caret(e);
        if (y0 - y1).abs() < 1.0 && (x1 - x0).abs() > 0.5 {
            let x_l = x0.min(x1);
            let x_r = x0.max(x1);
            let hi = Rect::from_min_size(
                vec2(origin.x + x_l - 2.0, origin.y + y0),
                vec2((x_r - x_l) + 4.0, h0),
            );
            p.fill(hi, 4.0, fill);
            p.stroke(hi, 4.0, 0.85, stroke);
            continue;
        }

        // Wrapped or line-end match: split cleanly per visual line using char carets
        let mut cur_line: Option<(f32, f32, f32, f32)> = None; // (y, h, min_x, max_x)
        let mut emit = |line: (f32, f32, f32, f32)| {
            let (ly, lh, min_x, max_x) = line;
            let w = (max_x - min_x).max(approx_char_w);
            let hi = Rect::from_min_size(vec2(origin.x + min_x - 2.0, origin.y + ly), vec2(w + 4.0, lh));
            p.fill(hi, 4.0, fill);
            p.stroke(hi, 4.0, 0.85, stroke);
        };

        for (rel, ch) in text[s..e].char_indices() {
            let cs = s + rel;
            let ce = cs + ch.len_utf8();
            let (cx0, cy0, ch0) = layout.caret(cs);
            let (cx1, cy1, _) = layout.caret(ce);
            let (seg_l, seg_r) = if (cy0 - cy1).abs() < 1.0 && (cx1 - cx0).abs() > 0.5 {
                (cx0.min(cx1), cx0.max(cx1))
            } else {
                // End of wrapped line: extend cleanly by single-char width
                (cx0, (cx0 + approx_char_w).min(max_w))
            };
            match cur_line {
                Some((ly, lh, min_x, max_x)) if (ly - cy0).abs() < 1.0 => {
                    cur_line = Some((ly, lh.max(ch0), min_x.min(seg_l), max_x.max(seg_r)));
                }
                Some(prev) => {
                    emit(prev);
                    cur_line = Some((cy0, ch0, seg_l, seg_r));
                }
                None => {
                    cur_line = Some((cy0, ch0, seg_l, seg_r));
                }
            }
        }
        if let Some(last) = cur_line {
            emit(last);
        }
    }
}

/// Draw transcript text with crisp search highlight pills underneath matched words.
fn draw_highlighted_text(
    ui: &mut Ui,
    text: &str,
    style: TextStyle,
    text_col: Color,
    search_q: &str,
    max_w: f32,
) {
    if search_q.is_empty() {
        ui.styled_text(text, style, text_col);
        return;
    }
    let layout = ui.layout_text(text, &style);
    let alloc_w = layout.size.x.min(max_w).max(1.0);
    let rect = ui.allocate_min(
        vec2(max_w, layout.size.y),
        vec2(alloc_w, layout.size.y),
    );
    let accent = active_palette(ui.ctx).accent;
    let dark = ui.ctx.theme.dark;
    let mut p = ui.painter();
    paint_search_highlights(&mut p, rect.min, max_w, text, &layout, search_q, accent, dark);
    p.text(rect.min, &layout, text_col);
}

fn draw_compact_row(
    app: &MurmurApp,
    ui: &mut Ui,
    entry: &HistoryEntry,
    playing_id: Option<i64>,
    search_q: &str,
    dark: bool,
) -> CardOutcome {
    let mut outcome = CardOutcome::default();
    let card_id = ui.make_id(("hist-compact", entry.id));
    let w = ui.available_width();
    let h = 38.0f32;
    let rect = ui.allocate_min(vec2(w, h), vec2(w.min(200.0), h));
    let pointer_in = ui
        .ctx
        .input
        .pointer
        .map(|pt| rect.contains(pt))
        .unwrap_or(false);
    let is_playing = playing_id == Some(entry.id);
    let hover_t = ui
        .ctx
        .animate_bool(card_id.with("hov"), pointer_in, anim_tuning(0.11));
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;

    {
        let mut p = ui.painter();
        let fill = if is_playing {
            accent.alpha(if dark { 0.11 } else { 0.09 })
        } else {
            pal.surface_tint.alpha(if dark {
                0.028 + 0.026 * hover_t
            } else {
                0.024 + 0.022 * hover_t
            })
        };
        let border = if is_playing {
            accent.alpha(0.48)
        } else if entry.starred {
            accent.alpha(0.28 + 0.16 * hover_t)
        } else {
            pal.border_tint.alpha(if dark {
                0.072 + 0.06 * hover_t
            } else {
                0.075 + 0.05 * hover_t
            })
        };
        p.fill(rect, 8.0, fill);
        p.stroke(rect, 8.0, 1.0, border);
    }

    let inner = Rect::from_min_size(vec2(rect.min.x + 10.0, rect.min.y), vec2((w - 20.0).max(80.0), h));
    ui.row_in_rect(card_id.with("row"), inner, |ui| {
        ui.spacing = 8.0;
        draw_lang_pill(ui, &entry.language, dark);

        let one_line: String = entry
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let reserved_right = if entry.audio_file.is_some() { 268.0 } else { 216.0 };
        let text_w = (inner.width() - 42.0 - reserved_right).clamp(110.0, 960.0);
        let txt_style = TextStyle::new(12.5)
            .weight(Weight::Regular)
            .truncate(text_w);
        let layout = ui.layout_text(&one_line, &txt_style);
        let txt_rect = ui.allocate_fixed(vec2(text_w, 24.0));
        let txt_hit = ui.interact(card_id.with("open"), txt_rect, Sense::Click);
        if txt_hit.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if txt_hit.clicked {
            outcome.toggle_expand = true;
        }
        let text_origin = vec2(txt_rect.min.x, txt_rect.center().y - layout.size.y * 0.5);
        let txt_col = ui.surface.text_color().fade(0.94);
        {
            let mut p = ui.painter();
            if !search_q.is_empty() {
                paint_search_highlights(
                    &mut p,
                    text_origin,
                    text_w,
                    &one_line,
                    &layout,
                    search_q,
                    accent,
                    dark,
                );
            }
            p.text(text_origin, &layout, txt_col);
        }

        ui.spacer();

        ui.styled_text(
            &format_compact_timestamp(entry.timestamp),
            TextStyle::new(10.5),
            ui.surface.secondary_color().fade(0.56),
        );

        let action_alpha = if is_playing {
            1.0
        } else {
            0.46 + 0.54 * hover_t
        };

        if micro_action(ui, card_id.with("ed"), "Edit", None, action_alpha, false) {
            outcome.start_edit = true;
        }
        if micro_action(ui, card_id.with("cp"), "Copy", None, action_alpha, false)
            && paste::copy_to_clipboard(&entry.text).is_ok()
        {
            ui.ctx.toast(Some(Icon::Check), "Copied");
        }
        if let Some(ref fname) = entry.audio_file {
            let play_ico = if is_playing { Icon::Pause } else { Icon::Play };
            if micro_icon_action(
                ui,
                card_id.with("pl"),
                play_ico,
                if is_playing { 1.0 } else { action_alpha },
                if is_playing { Some(accent) } else { None },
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
        ) && app.core.history.toggle_star(entry.id).is_ok()
        {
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
            if let Ok(Some(del)) = app.core.history.delete_reversible(entry.id) {
                outcome.deleted_entry = Some(del);
            }
        }
    });

    outcome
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
    search_q: &str,
    preview_limit: usize,
    dark: bool,
) -> CardOutcome {
    let mut outcome = CardOutcome::default();

    let card_id = ui.make_id(("hist-card", entry.id));
    let w = ui.available_width();
    let pad = vec2(14.0, 12.0);
    let gap = if ui.used().height() > 0.0 {
        ui.spacing
    } else {
        0.0
    };
    let start = vec2(ui.cursor.x, ui.cursor.y + gap);
    let inner_max = Rect {
        min: start + pad,
        max: vec2((start.x + w - pad.x).max(start.x + pad.x + 1.0), start.y + 1.0e5),
    };
    let is_playing = playing_id == Some(entry.id);
    let prev_hover: f32 = ui.ctx.try_get(card_id.with("hov_val")).unwrap_or(0.0);

    // Lay out content FIRST via `in_rect_sized` so card backing has 100% exact height
    // on this very pass (ZERO 1-frame stale border pop when clicking Edit or Expand!).
    let (_, used) = ui.in_rect_sized(card_id.with("body"), inner_max, |ui| {
        ui.spacing = 8.0;

        // TOP ROW: Language pill + Short model badge + Timestamp
        studio_row(ui, 20.0, |ui| {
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

        // BODY: Inline multi-line editor OR highlighted readable transcript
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
            let ctrl_s = ui
                .ctx
                .input
                .keys
                .iter()
                .any(|(k, m)| *k == Key::Char('s') && m.command);
            let ctrl_z = ui
                .ctx
                .input
                .keys
                .iter()
                .any(|(k, m)| *k == Key::Char('z') && m.command && !m.shift);
            let ctrl_y = ui.ctx.input.keys.iter().any(|(k, m)| {
                (*k == Key::Char('y') && m.command)
                    || (*k == Key::Char('z') && m.command && m.shift)
            });
            if ctrl_z && can_undo {
                outcome.undo_clicked = true;
            }
            if ctrl_y && can_redo {
                outcome.redo_clicked = true;
            }
            if ctrl_s {
                outcome.save_edit = true;
            }
            studio_row(ui, 30.0, |ui| {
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
                if murmur_button_min_w(ui, "Cancel", MurmurBtn::Quiet, 66.0).clicked() {
                    outcome.cancel_edit = true;
                }
                if murmur_button_min_w(ui, "Save", MurmurBtn::Primary, 62.0).clicked() {
                    outcome.save_edit = true;
                }
            });
        } else {
            let total_chars = entry.text.chars().count();
            let is_long = total_chars > preview_limit + 24;
            // If a search query is active and matches deeper in the entry, auto-show full text
            // so the user always sees their highlighted search term immediately!
            let force_show_for_search = !search_q.is_empty() && is_long;
            let shown_text: String = if is_long && !is_expanded && !force_show_for_search {
                let mut cut: String = entry.text.chars().take(preview_limit).collect();
                if let Some(last_sp) = cut.rfind(char::is_whitespace)
                    && last_sp > preview_limit / 2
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
            draw_highlighted_text(
                ui,
                &shown_text,
                body_style,
                ui.surface.text_color().fade(0.95),
                search_q,
                text_w,
            );

            if is_long && !force_show_for_search {
                studio_row(ui, 22.0, |ui| {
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
                        0.72 + 0.28 * prev_hover,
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
        studio_row(ui, 24.0, |ui| {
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
                0.46 + 0.54 * prev_hover
            };

            if !is_editing
                && micro_action(ui, card_id.with("ed"), "Edit", None, action_alpha, false)
            {
                outcome.start_edit = true;
            }

            if micro_action(ui, card_id.with("cp"), "Copy", None, action_alpha, false)
                && paste::copy_to_clipboard(&entry.text).is_ok()
            {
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
            ) && app.core.history.toggle_star(entry.id).is_ok()
            {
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
                if let Ok(Some(del)) = app.core.history.delete_reversible(entry.id) {
                    outcome.deleted_entry = Some(del);
                }
            }
        });
    });

    let total_h = (used.y + pad.y * 2.0).max(72.0);
    let card_rect = ui.allocate_min(vec2(w, total_h), vec2(w.min(140.0), total_h));
    let pointer_in = ui
        .ctx
        .input
        .pointer
        .map(|pt| card_rect.contains(pt))
        .unwrap_or(false);
    let hover_t = ui
        .ctx
        .animate_bool(card_id.with("hov"), pointer_in, anim_tuning(0.12));
    ui.ctx.set(card_id.with("hov_val"), hover_t);

    let pal = active_palette(ui.ctx);
    let accent = pal.accent;
    let bg_layer = ui
        .ctx
        .layer(Id::new("page-card-backings"), rust_glass::context::Order::Background);
    let clip = ui.clip;
    let mask = ui.mask;
    let opacity = ui.opacity;
    {
        let mut p = ui.ctx.painter(bg_layer, clip);
        p.opacity = opacity;
        p.with_mask(mask, |p| {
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
                    pal.spec_tint.alpha(if dark {
                        0.10 + 0.06 * hover_t
                    } else {
                        0.55
                    })
                },
            );
        });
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
    let hov = ui.ctx.animate_bool(id.with("h"), r.hovered, anim_tuning(0.11));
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
    let hov = ui.ctx.animate_bool(id.with("h"), r.hovered, anim_tuning(0.11));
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
