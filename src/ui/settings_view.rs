//! Murmur Architectural Split-Rail Preferences — Monochrome Studio Glass.
//!
//! - **Left Index Rail (`196 px`):** Numbered sections (`01 Dictation`, `02 Appearance`,
//!   `03 Privacy`, `04 System`) with build metadata.
//! - **Right Editorial Canvas:** Keyed `studio-glass` v0.3 controls (`studio_toggle_id`,
//!   `studio_segment_id`, `studio_anchor_grid`, `studio_collapsible`) so every switch and
//!   expandable section animates cleanly even when sibling controls appear or disappear.
//! - **Real Live Indicator Preview:** Renders `overlay::render_morphing_pill_bgra` directly
//!   into a live `rust_glass::ImageId` texture over a studio backdrop — identical pixels to
//!   the live desktop indicator.

use crate::audio;
use crate::hotkey::{
    ConflictSeverity, RECOMMENDED_DICTATION_HOTKEY, RECOMMENDED_NOTE_HOTKEY,
    analyze_hotkey_conflict, parse_and_normalize_hotkey,
};
use crate::overlay::{self, CANVAS_H, CANVAS_W, PillRenderParams};
use crate::pill_capture::BackdropCrop;
use crate::portable::format_bytes;
use crate::settings::{
    ActivationMode, AudioStorageMode, AutoUpdateMode, ColorTheme, HistoryLayout, OverlayPosition,
    OverlayStatusChipMode, OverlayStyle, PasteMethod, QuickNoteCorner, RetentionPolicy, ThemeMode,
    UpdateChannel,
};
use crate::startup;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, active_palette, anim_tuning, fixed_width_label,
    from_studio_palette, hairline, micro_section_label, murmur_button, pref_row, pref_row_h, split_rail_item, studio_anchor_grid, studio_badge, studio_button_id,
    studio_collapsible, studio_palette_swatches, studio_picker_id, studio_row, studio_segment_id,
    studio_slider_id, studio_text_input, studio_toggle_id, subtle_surface_id, to_studio_palette,
};
use crate::updater::{BUILD_CHANNEL, UpdateStatus, current_build_label};
use rust_glass::context::{Cursor, Sense};
use rust_glass::prelude::*;
use std::sync::Arc;

fn setting_hint(ui: &mut Ui, text: &str) {
    ui.styled_text(
        text,
        TextStyle::new(11.1).wrap(ui.available_width().max(200.0)),
        ui.surface.secondary_color().fade(0.60),
    );
}

fn chip_badge(ui: &mut Ui, text: &str, tint: Color) {
    studio_badge(ui, text, tint);
}

fn pane_header(ui: &mut Ui, index_num: &str, title: &str, subtitle: &str) {
    let accent = ui.ctx.theme.accent;
    studio_row(ui, 26.0, |ui| {
        ui.spacing = 10.0;
        ui.styled_text(
            index_num,
            TextStyle::new(12.5).weight(Weight::Semibold),
            accent.fade(0.85),
        );
        ui.styled_text(
            title,
            TextStyle::new(18.5).weight(Weight::Semibold),
            ui.surface.text_color(),
        );
        ui.spacer();
    });
    ui.styled_text(
        subtitle,
        TextStyle::new(11.6).wrap(ui.available_width().max(220.0)),
        ui.surface.secondary_color().fade(0.66),
    );
    ui.space(4.0);
    hairline(ui);
    ui.space(2.0);
}

fn rail_nav_item(
    ui: &mut Ui,
    idx: usize,
    num: &str,
    label: &str,
    selected: &mut usize,
    badge_dot: bool,
) {
    let _ = split_rail_item(ui, "settings-rail", idx, num, label, selected, badge_dot);
}

pub fn show(app: &mut MurmurApp, ui: &mut Ui) {
    let mut settings = app.core.settings.lock().clone();
    let mut dirty = false;
    let mut slider_changed = false;
    let is_capturing = app
        .core
        .hotkeys()
        .map(|h| h.is_capturing())
        .unwrap_or(false);

    let upd_status = app.core.updater.status();
    let has_update = matches!(upd_status, UpdateStatus::Available(_));
    let total_data_bytes = app.storage_stats.recordings_bytes
        + app.storage_stats.models_bytes
        + app.storage_stats.db_bytes;

    let avail_w = ui.available_width();
    let total_w = avail_w.min(1120.0);
    let side_pad = ((avail_w - total_w) * 0.5).max(0.0);
    let rail_w = if total_w < 780.0 { 164.0f32 } else { 196.0f32 };
    let gutter = if total_w < 780.0 { 20.0f32 } else { 28.0f32 };
    let pane_w = (total_w - rail_w - gutter).max(340.0);
    let min_h = (ui.ctx.screen.height() - 116.0).max(500.0);

    if app.settings_tab != app.last_settings_tab {
        if app.last_settings_tab == 0 {
            if let Some(hk) = app.core.hotkeys() {
                hk.cancel_capture();
                hk.set_suspended(false);
            }
            app.hotkey_editing_main = false;
            app.hotkey_editing_note = false;
        }
        app.last_settings_tab = app.settings_tab;
        app.settings_pane_reveal = Spring::new(0.0);
    }
    if let Some(hk) = app.core.hotkeys() {
        hk.set_suspended(app.hotkey_editing_main || app.hotkey_editing_note);
    }
    if app
        .settings_pane_reveal
        .step_within(1.0, anim_tuning(0.13), ui.ctx.dt, 0.005)
    {
        ui.ctx.request_repaint();
    }
    let pane_alpha = 0.65 + 0.35 * app.settings_pane_reveal.value.clamp(0.0, 1.0);

    ui.padded(vec2(side_pad, 4.0), |ui| {
        let origin = ui.cursor;
        let pal = active_palette(ui.ctx);

        let pane_max = Rect::from_min_size(
            vec2(origin.x + rail_w + gutter, origin.y),
            vec2(pane_w, 1.0e5),
        );
        let (_, pane_used) = ui.in_rect_sized(ui.make_id("settings-pane-col"), pane_max, |ui| {
            ui.opacity *= pane_alpha;
            ui.spacing = 7.0;
            match app.settings_tab {
                0 => show_dictation_pane(app, ui, &mut settings, is_capturing, &mut dirty),
                1 => show_glass_sound_pane(app, ui, &mut settings, &mut dirty, &mut slider_changed),
                2 => show_privacy_pane(app, ui, &mut settings, total_data_bytes, &mut dirty),
                _ => show_system_pane(app, ui, &mut settings, &upd_status, &mut dirty),
            }
            ui.space(8.0);
        });

        let workspace_h = pane_used.y.max(min_h);
        let full_rect = ui.allocate_fixed(vec2(total_w, workspace_h));

        let sep_x = origin.x + rail_w + gutter * 0.45;
        let sep_r = Rect::from_min_size(
            vec2(sep_x, full_rect.min.y + 4.0),
            vec2(1.0, (workspace_h - 8.0).max(20.0)),
        );
        ui.painter().fill(sep_r, 0.0, pal.border_tint.alpha(0.08));

        let rail_rect = Rect::from_min_size(full_rect.min, vec2(rail_w, workspace_h));
        ui.in_rect("settings-rail-col", rail_rect, |ui| {
            ui.spacing = 6.0;
            micro_section_label(ui, "Preferences");
            ui.space(2.0);

            rail_nav_item(ui, 0, "01", "Dictation", &mut app.settings_tab, false);
            rail_nav_item(ui, 1, "02", "Appearance", &mut app.settings_tab, false);
            rail_nav_item(ui, 2, "03", "Privacy", &mut app.settings_tab, false);
            rail_nav_item(ui, 3, "04", "System", &mut app.settings_tab, has_update);

            ui.space(18.0);
            hairline(ui);
            ui.space(6.0);

            ui.styled_text(
                &format!(
                    "Murmur {} · {}",
                    current_build_label(),
                    if app.core.paths.is_portable {
                        "Portable"
                    } else {
                        "Installed"
                    }
                ),
                TextStyle::new(10.8).weight(Weight::Medium),
                ui.surface.secondary_color().fade(0.64),
            );
            ui.styled_text(
                "Ctrl+Q to quit · ⋯ menu for tray",
                TextStyle::new(10.2).wrap(rail_w - 4.0),
                ui.surface.secondary_color().fade(0.46),
            );
        });
    });

    if dirty {
        *app.core.settings.lock() = settings;
        app.core.save_settings();
        app.sync_tray_menu_state();
        ui.ctx.request_relayout();
    } else if slider_changed {
        *app.core.settings.lock() = settings;
        app.schedule_debounced_save(ui.ctx.time);
    }
}

/// Interactive fixed-width glass keycap readout — click to switch into direct typing mode.
fn draw_shortcut_keycap(
    ui: &mut Ui,
    id_key: &str,
    text: &str,
    recording: bool,
    disabled: bool,
) -> Response {
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;
    let w = 152.0f32;
    let h = 30.0f32;
    let id = ui.make_id(("shortcut-keycap", id_key));
    let rect = ui.allocate_fixed(vec2(w, h));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered && !recording {
        ui.ctx.cursor = Cursor::Pointer;
        tooltip(ui.ctx, id, rect, "Click to type a custom shortcut directly");
    }
    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered && !recording, anim_tuning(0.11));

    let style = TextStyle::new(12.0)
        .weight(if disabled {
            Weight::Regular
        } else {
            Weight::Semibold
        })
        .truncate(w - 18.0);
    let layout = ui.layout_text(text, &style);
    let txt_col = if recording {
        accent
    } else if disabled {
        ui.surface.secondary_color().fade(0.55)
    } else {
        ui.surface.text_color()
    };

    let mut p = ui.painter();
    let fill = if recording {
        accent.alpha(if dark { 0.16 } else { 0.12 })
    } else {
        pal.surface_tint.alpha(if dark {
            0.055 + 0.03 * hov
        } else {
            0.050 + 0.025 * hov
        })
    };
    let border = if recording {
        accent.alpha(0.75)
    } else {
        pal.border_tint.alpha(if dark {
            0.14 + 0.10 * hov
        } else {
            0.15 + 0.10 * hov
        })
    };
    p.fill(rect, 6.0, fill);
    p.stroke(rect, 6.0, if recording { 1.3 } else { 1.0 }, border);
    let spec = Rect::from_min_size(
        vec2(rect.min.x + 8.0, rect.min.y + 0.6),
        vec2(rect.width() - 16.0, 1.0),
    );
    p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.14 } else { 0.65 }));
    p.text_centered(rect, &layout, txt_col, 1.0);
    r
}

/// Apply a user-recorded or user-typed shortcut, normalizing aliases and probing for OS clashes.
#[allow(clippy::too_many_arguments)]
fn apply_shortcut_binding(
    app: &MurmurApp,
    ui: &mut Ui,
    label: &str,
    raw_input: &str,
    other_binding: &str,
    is_note: bool,
    current: &mut String,
    dirty: &mut bool,
) -> bool {
    let Some(hk) = app.core.hotkeys() else {
        return false;
    };
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        if !is_note {
            ui.ctx
                .toast(Some(Icon::Warning), "Global dictation shortcut cannot be empty");
            return false;
        }
        match hk.set_note_hotkey("") {
            Ok(()) => {
                *current = String::new();
                *dirty = true;
                ui.ctx.toast(Some(Icon::Check), "Quick Note shortcut disabled");
                return true;
            }
            Err(e) => {
                ui.ctx.toast(Some(Icon::Warning), e.to_string());
                return false;
            }
        }
    }

    let (_, canon) = match parse_and_normalize_hotkey(trimmed) {
        Ok(v) => v,
        Err(e) => {
            ui.ctx.toast(Some(Icon::Warning), e.to_string());
            return false;
        }
    };

    if let Some(conflict) = analyze_hotkey_conflict(&canon, other_binding, true)
        && conflict.severity == ConflictSeverity::High
    {
        ui.ctx.toast(Some(Icon::Warning), conflict.message);
        return false;
    }

    let res = if is_note {
        hk.set_note_hotkey(&canon)
    } else {
        hk.set_dictation_hotkey(&canon)
    };
    match res {
        Ok(()) => {
            *current = canon.clone();
            *dirty = true;
            if let Some(warn) = analyze_hotkey_conflict(&canon, other_binding, true) {
                ui.ctx.toast(
                    Some(Icon::Warning),
                    format!("{label}: {canon} — {}", warn.message),
                );
            } else {
                ui.ctx.toast(Some(Icon::Check), format!("{label}: {canon}"));
            }
            true
        }
        Err(e) => {
            ui.ctx.toast(Some(Icon::Warning), e.to_string());
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shortcut_recorder_row(
    app: &mut MurmurApp,
    ui: &mut Ui,
    id_key: &str,
    label: &str,
    recommended: &str,
    current: &mut String,
    other_binding: &str,
    is_note: bool,
    is_capturing: bool,
    dirty: &mut bool,
) {
    let capturing_this = is_capturing && (app.capturing_note_hotkey == is_note);
    let editing_this = if is_note {
        app.hotkey_editing_note
    } else {
        app.hotkey_editing_main
    };
    let live_preview = if capturing_this {
        app.core
            .hotkeys()
            .map(|h| h.capture_preview_text())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let keycap_text = if capturing_this {
        if live_preview.is_empty() {
            "Press keys... (Esc)".to_string()
        } else {
            live_preview
        }
    } else if current.trim().is_empty() {
        "Disabled".to_string()
    } else {
        current.clone()
    };

    let mut want_apply_typed: Option<String> = None;
    let mut want_reset = false;
    let mut want_disable = false;

    pref_row(ui, label, |ui| {
        ui.spacing = 6.0;

        if editing_this && !is_capturing {
            let buf = if is_note {
                &mut app.note_hotkey_text_buf
            } else {
                &mut app.hotkey_text_buf
            };
            studio_text_input(ui, buf, "e.g. Ctrl+Shift+Space, AltRight, F8", 172.0);
            let enter_hit = ui
                .ctx
                .input
                .take_key(rust_glass::input::Key::Enter);
            let esc_hit = ui
                .ctx
                .input
                .take_key(rust_glass::input::Key::Escape);
            if enter_hit
                || studio_button_id(ui, (id_key, "apply"), "Apply", MurmurBtn::Primary, 58.0)
                    .clicked()
            {
                want_apply_typed = Some(buf.clone());
            }
            if esc_hit
                || studio_button_id(ui, (id_key, "cancel-ed"), "Cancel", MurmurBtn::Quiet, 58.0)
                    .clicked()
            {
                if is_note {
                    app.hotkey_editing_note = false;
                } else {
                    app.hotkey_editing_main = false;
                }
                ui.ctx.request_relayout();
            }
        } else {
            if draw_shortcut_keycap(
                ui,
                id_key,
                &keycap_text,
                capturing_this,
                !capturing_this && current.trim().is_empty(),
            )
            .clicked()
                && !is_capturing
            {
                if is_note {
                    app.note_hotkey_text_buf = current.clone();
                    app.hotkey_editing_note = true;
                } else {
                    app.hotkey_text_buf = current.clone();
                    app.hotkey_editing_main = true;
                }
                ui.ctx.request_relayout();
            }

            let rec_lbl = if capturing_this { "Cancel" } else { "Record" };
            let rec_style = if capturing_this {
                MurmurBtn::Danger
            } else {
                MurmurBtn::Primary
            };
            if studio_button_id(ui, (id_key, "rec"), rec_lbl, rec_style, 68.0).clicked()
                && let Some(hk) = app.core.hotkeys()
            {
                if capturing_this {
                    hk.cancel_capture();
                    ui.ctx.request_repaint();
                } else if !is_capturing {
                    app.capturing_note_hotkey = is_note;
                    let core = Arc::clone(&app.core);
                    let hk_clone = Arc::clone(&hk);
                    let core_prog = Arc::clone(&app.core);
                    hk.capture_next_hotkey(
                        Arc::new(move || core_prog.wake_ui()),
                        Arc::new(move |captured| {
                            if let Some(combo) = captured {
                                let other = {
                                    let s = core.settings.lock();
                                    if is_note {
                                        s.hotkey.clone()
                                    } else {
                                        s.note_hotkey.clone()
                                    }
                                };
                                if let Some(conflict) =
                                    analyze_hotkey_conflict(&combo, &other, true)
                                    && conflict.severity == ConflictSeverity::High
                                {
                                    core.set_notice(conflict.message, true);
                                    return;
                                }
                                let res = if is_note {
                                    hk_clone.set_note_hotkey(&combo)
                                } else {
                                    hk_clone.set_dictation_hotkey(&combo)
                                };
                                match res {
                                    Ok(()) => {
                                        {
                                            let mut s = core.settings.lock();
                                            if is_note {
                                                s.note_hotkey = combo.clone();
                                            } else {
                                                s.hotkey = combo.clone();
                                            }
                                        }
                                        core.save_settings();
                                        let kind = if is_note {
                                            "Quick Note shortcut"
                                        } else {
                                            "Dictation shortcut"
                                        };
                                        if let Some(warn) =
                                            analyze_hotkey_conflict(&combo, &other, true)
                                        {
                                            core.set_notice(
                                                format!("{kind} set to {combo} ({})", warn.message),
                                                false,
                                            );
                                        } else {
                                            core.set_notice(format!("{kind} set to {combo}"), false);
                                        }
                                    }
                                    Err(e) => core.set_notice(e.to_string(), true),
                                }
                            } else {
                                core.wake_ui();
                            }
                        }),
                    );
                }
            }

            if studio_button_id(ui, (id_key, "type"), "Type", MurmurBtn::Quiet, 52.0).clicked()
                && !is_capturing
            {
                if is_note {
                    app.note_hotkey_text_buf = current.clone();
                    app.hotkey_editing_note = true;
                } else {
                    app.hotkey_text_buf = current.clone();
                    app.hotkey_editing_main = true;
                }
                ui.ctx.request_relayout();
            }

            if !current.eq_ignore_ascii_case(recommended)
                && studio_button_id(ui, (id_key, "reset"), "Default", MurmurBtn::Quiet, 62.0)
                    .clicked()
            {
                want_reset = true;
            }

            if is_note
                && !current.trim().is_empty()
                && studio_button_id(ui, (id_key, "off"), "Off", MurmurBtn::Quiet, 44.0).clicked()
            {
                want_disable = true;
            }
        }
    });

    if let Some(typed) = want_apply_typed
        && apply_shortcut_binding(
            app,
            ui,
            label,
            &typed,
            other_binding,
            is_note,
            current,
            dirty,
        )
    {
        if is_note {
            app.hotkey_editing_note = false;
        } else {
            app.hotkey_editing_main = false;
        }
    }
    if want_reset {
        let _ = apply_shortcut_binding(
            app,
            ui,
            label,
            recommended,
            other_binding,
            is_note,
            current,
            dirty,
        );
    }
    if want_disable {
        let _ = apply_shortcut_binding(app, ui, label, "", other_binding, true, current, dirty);
    }

    // Inline clash warning when the current binding collides with OS/app/Murmur shortcuts
    if let Some(conflict) = analyze_hotkey_conflict(current, other_binding, false) {
        let col = if conflict.severity == ConflictSeverity::High {
            Color::hex(0xF87171)
        } else {
            Color::hex(0xF59E0B)
        };
        ui.styled_text(
            &format!("Conflict notice: {} (Recommended: {recommended})", conflict.message),
            TextStyle::new(10.8).wrap(ui.available_width().max(220.0)),
            col,
        );
    }
}

fn show_dictation_pane(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    is_capturing: bool,
    dirty: &mut bool,
) {
    pane_header(
        ui,
        "01",
        "Dictation",
        "Custom keyboard or mouse shortcuts, microphone selection, and textbox delivery.",
    );

    micro_section_label(ui, "Shortcuts & Trigger");

    let note_other = settings.note_hotkey.clone();
    shortcut_recorder_row(
        app,
        ui,
        "dict-hk",
        "Dictation shortcut",
        RECOMMENDED_DICTATION_HOTKEY,
        &mut settings.hotkey,
        &note_other,
        false,
        is_capturing,
        dirty,
    );

    hairline(ui);

    let main_other = settings.hotkey.clone();
    shortcut_recorder_row(
        app,
        ui,
        "note-hk",
        "Quick Note shortcut",
        RECOMMENDED_NOTE_HOTKEY,
        &mut settings.note_hotkey,
        &main_other,
        true,
        is_capturing,
        dirty,
    );
    setting_hint(
        ui,
        "Click Record to press any combo (up to 4 modifiers + 1 key, modifier-only like AltRight/Ctrl+Win, F-keys, or MouseX1/X2) — or click Type to enter key names directly. Recommended conflict-free defaults: Ctrl+Shift+Space and Ctrl+Alt+Space.",
    );

    hairline(ui);

    pref_row(ui, "Trigger mode", |ui| {
        let mut idx = settings.activation_mode.index();
        if studio_segment_id(
            ui,
            "act-mode",
            &mut idx,
            &["Smart", "Hold", "Toggle"],
            224.0,
        ) {
            settings.activation_mode = ActivationMode::from_index(idx);
            *dirty = true;
        }
    });
    let mode_hint = match settings.activation_mode {
        ActivationMode::HoldOrToggle => format!(
            "Tap {} to start and tap again to stop, or hold >0.55 s for push-to-talk.",
            settings.hotkey
        ),
        ActivationMode::PushToTalk => {
            format!("Hold {} while speaking and release to stop.", settings.hotkey)
        }
        ActivationMode::Toggle => format!(
            "Press {} once to start and again (or click the indicator) to stop.",
            settings.hotkey
        ),
    };
    setting_hint(ui, &mode_hint);

    hairline(ui);

    pref_row(ui, "Microphone", |ui| {
        let mut opts: Vec<String> = vec!["System Default".into()];
        opts.extend(app.mic_devices.iter().cloned());
        let refs: Vec<&str> = opts.iter().map(|s| s.as_str()).collect();
        let mut selected = settings
            .mic_device
            .as_deref()
            .and_then(|name| opts.iter().position(|o| o == name))
            .unwrap_or(0);
        if studio_picker_id(ui, "mic-pick", &mut selected, &refs, 300.0) {
            settings.mic_device = if selected == 0 {
                None
            } else {
                Some(opts[selected].clone())
            };
            *dirty = true;
        }
        if studio_button_id(ui, "mic-refresh", "↻", MurmurBtn::Quiet, 34.0).clicked() {
            app.mic_devices = audio::list_input_devices();
            ui.ctx.toast(Some(Icon::Check), "Refreshed microphones");
        }
    });

    ui.space(10.0);
    micro_section_label(ui, "Textbox Delivery");

    pref_row(ui, "Stream words live into textbox", |ui| {
        if studio_toggle_id(ui, "live-stream", &mut settings.live_stream_to_textbox) {
            settings.live_streaming_preview = settings.live_stream_to_textbox;
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Locks onto the active window, tab, and textbox — pauses automatically if you switch tabs, click outside a textbox, hold Ctrl/Alt, or move the cursor mid-paragraph.",
    );

    hairline(ui);

    pref_row(ui, "Fallback paste method", |ui| {
        let labels = ["Ctrl+V", "Ctrl+Shift+V", "Direct Unicode", "Clipboard Only"];
        let mut idx = settings.paste_method.index();
        if studio_picker_id(ui, "paste-pick", &mut idx, &labels, 204.0) {
            settings.paste_method = PasteMethod::from_index(idx);
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Restore clipboard after paste", |ui| {
        if studio_toggle_id(ui, "restore-cb", &mut settings.restore_clipboard) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Restores prior clipboard text or images after pasting.",
    );
}

fn color_palette_picker(ui: &mut Ui, selected: &mut ColorTheme, dark: bool) -> bool {
    let mut sp = to_studio_palette(*selected);
    if studio_palette_swatches(ui, &mut sp, dark) {
        *selected = from_studio_palette(sp);
        true
    } else {
        false
    }
}

/// Build a clean high-contrast monochrome studio desktop backdrop for the real floating
/// indicator renderer inside `02 Appearance` (so users see true pixel-exact refraction!).
fn build_preview_backdrop(w: usize, h: usize, dark: bool) -> BackdropCrop {
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let base = if dark {
                16.0 + fy * 14.0 + (fx * std::f32::consts::PI).sin() * 8.0
            } else {
                232.0 - fy * 14.0 + (fx * std::f32::consts::PI).sin() * 6.0
            };
            // Subtle mock app window lines behind the refractive glass so refraction bends real detail!
            let in_win = x >= 22 && x + 22 < w && y >= 18 && y + 14 < h;
            let line_band = in_win
                && (((34..=39).contains(&y) && x >= 38 && x + 52 < w)
                    || ((50..=55).contains(&y) && x >= 38 && x + 88 < w)
                    || ((66..=71).contains(&y) && x >= 38 && x + 110 < w)
                    || ((82..=87).contains(&y) && x >= 38 && x + 76 < w));
            let win_edge = in_win && (x == 22 || x + 23 == w || y == 18 || y + 15 == h);
            let lum = if line_band {
                if dark { base + 34.0 } else { base - 36.0 }
            } else if win_edge {
                if dark { base + 22.0 } else { base - 24.0 }
            } else if in_win {
                if dark { base + 10.0 } else { base + 12.0 }
            } else {
                base
            }
            .clamp(0.0, 255.0) as u8;
            let i = (y * w + x) * 4;
            rgba[i] = lum;
            rgba[i + 1] = lum;
            rgba[i + 2] = lum.saturating_add(if dark { 4 } else { 0 });
            rgba[i + 3] = 255;
        }
    }
    BackdropCrop {
        origin_x: 0,
        origin_y: 0,
        width: w as u32,
        height: h as u32,
        rgba,
        mean_luma: if dark { 0.14 } else { 0.86 },
    }
}

/// Render the **ACTUAL** `overlay::render_morphing_pill_bgra` frame into an RGBA buffer
/// composited over a cached synthetic desktop backdrop.
/// Uses a constant `186 px` (`1.5× CANVAS_H`) logical height so dragging Indicator Size
/// from `75% → 100% → 150%` visibly scales the indicator across the entire range, and shifts
/// horizontally to reflect Left / Center / Right anchor positions!
fn render_real_indicator_preview_rgba(
    app: &mut MurmurApp,
    settings: &crate::settings::AppSettings,
    dark: bool,
    t: f32,
    aspect: f32,
) -> (u32, u32, Vec<u8>) {
    let ov_scale = settings.overlay_scale.clamp(0.75, 1.50);
    // Fixed 1.5× height so 75%..150% size slider visually scales the real indicator cleanly!
    let h = ((CANVAS_H as f32 * 1.50).ceil() as usize).max(CANVAS_H as usize);
    let min_w = ((CANVAS_W as f32 * 1.50).ceil() as usize).max(CANVAS_W as usize);
    let w = ((h as f32 * aspect.clamp(1.6, 4.5)).round() as usize)
        .max(min_w)
        .min(640);

    // Cache the synthetic backdrop per (w, h, dark) so 30 Hz preview does ZERO backdrop allocs!
    let crop_key = (w, h, dark);
    if app
        .indicator_preview_backdrop
        .as_ref()
        .is_none_or(|(k, _)| *k != crop_key)
    {
        app.indicator_preview_backdrop = Some((crop_key, build_preview_backdrop(w, h, dark)));
    }
    let crop = &app.indicator_preview_backdrop.as_ref().unwrap().1;
    let from_top = settings.overlay_position.is_top();

    let (bw, bh, cy) =
        overlay::scaled_style_metrics(settings.overlay_style, false, from_top, h as f32, ov_scale);
    let neck_k = if settings.overlay_style == OverlayStyle::Notch {
        14.0 * ov_scale
    } else {
        0.0
    };

    let speech = 0.50 + 0.36 * (t * 2.8).sin().abs() + 0.14 * (t * 5.2 + 0.7).cos().abs();
    let mut bins = [0.0f32; 16];
    for (bi, slot) in bins.iter_mut().enumerate() {
        let bf = bi as f32 / 15.0;
        let env = (1.0 - ((bf - 0.48) * 1.85).powi(2)).max(0.18);
        let ripple = 0.60 + 0.40 * (t * 4.2 + bi as f32 * 0.62).sin().abs();
        *slot = (env * ripple * speech).clamp(0.10, 1.0);
    }

    let mut bgra = vec![0u8; w * h * 4];
    let params = PillRenderParams {
        win_x: 0,
        win_y: 0,
        w,
        h,
        t,
        style: settings.overlay_style,
        body_w: bw,
        body_h: bh,
        center_y: cy,
        neck_k,
        from_top,
        opacity: 1.0,
        hover_alpha: 0.0,
        hover_stop_hot: false,
        hover_discard_hot: false,
        levels: &bins,
        rms: 0.024 * speech,
        is_recording: true,
        is_transcribing: false,
        is_error_toast: false,
        backdrop: Some(crop),
    };
    overlay::render_morphing_pill_bgra(&params, &mut bgra);

    // Shift indicator horizontally to mirror Left / Center / Right home anchor selection!
    let max_shift = (((w as f32 - bw) * 0.5) - 24.0).max(0.0) as i32;
    let x_shift: i32 = match settings.overlay_position {
        OverlayPosition::TopLeft | OverlayPosition::BottomLeft => -max_shift,
        OverlayPosition::TopRight | OverlayPosition::BottomRight => max_shift,
        OverlayPosition::TopCenter | OverlayPosition::BottomCenter => 0,
    };

    let mut out_rgba = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let dst_i = (y * w + x) * 4;
            let dr = crop.rgba[dst_i] as f32;
            let dg = crop.rgba[dst_i + 1] as f32;
            let db = crop.rgba[dst_i + 2] as f32;
            let src_x = x as i32 - x_shift;
            if src_x >= 0 && (src_x as usize) < w {
                let src_i = (y * w + src_x as usize) * 4;
                let a = bgra[src_i + 3] as f32 / 255.0;
                let inv = 1.0 - a;
                out_rgba[dst_i] = (bgra[src_i + 2] as f32 + dr * inv).clamp(0.0, 255.0) as u8;
                out_rgba[dst_i + 1] = (bgra[src_i + 1] as f32 + dg * inv).clamp(0.0, 255.0) as u8;
                out_rgba[dst_i + 2] = (bgra[src_i] as f32 + db * inv).clamp(0.0, 255.0) as u8;
            } else {
                out_rgba[dst_i] = dr as u8;
                out_rgba[dst_i + 1] = dg as u8;
                out_rgba[dst_i + 2] = db as u8;
            }
            out_rgba[dst_i + 3] = 255;
        }
    }

    (w as u32, h as u32, out_rgba)
}

/// Live interactive Appearance preview inside `02 Appearance`:
/// Left pane = live GPU `studio-glass` lens; Right pane = ACTUAL pixel-exact floating indicator!
fn draw_live_appearance_preview(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &crate::settings::AppSettings,
    dark: bool,
) {
    let w = ui.available_width();
    let h = 112.0f32;
    let rect = ui.allocate_fixed(vec2(w, h));
    let pal = active_palette(ui.ctx);
    let anim_spd = settings.animation_speed.clamp(0.5, 2.0);
    let ov_scale = settings.overlay_scale.clamp(0.75, 1.50);
    let t = (ui.ctx.time as f32) * anim_spd;
    let frost = settings.glass_tint.clamp(0.0, 1.0);
    let stretch = settings.liquidity.clamp(0.0, 1.0);

    let split_x = rect.min.x + w * 0.46;
    let left_r = Rect {
        min: rect.min,
        max: vec2(split_x - 6.0, rect.max.y),
    };
    let right_r = Rect {
        min: vec2(split_x + 6.0, rect.min.y),
        max: rect.max,
    };

    // Refresh the real floating indicator texture immediately on any visual setting change or at ~30 Hz
    let real_img = if settings.show_overlay {
        let cur_key = (
            settings.overlay_style.index() as u8,
            (ov_scale * 100.0).round() as u16,
            settings.overlay_position.index() as u8,
            dark,
            (right_r.width().round() as u32) / 16,
        );
        let need_refresh = app.indicator_preview_img.is_none()
            || app.indicator_preview_key != Some(cur_key)
            || (ui.ctx.time - app.indicator_preview_last_t).abs() >= 0.032;
        if need_refresh {
            if let Some(old) = app.indicator_preview_img.take() {
                ui.ctx.remove_image(old);
            }
            let aspect = (right_r.width() / right_r.height().max(1.0)).clamp(1.6, 4.5);
            let (iw, ih, rgba) =
                render_real_indicator_preview_rgba(app, settings, dark, t, aspect);
            let id = ui.ctx.add_image(iw, ih, rgba);
            app.indicator_preview_img = Some(id);
            app.indicator_preview_last_t = ui.ctx.time;
            app.indicator_preview_key = Some(cur_key);
        }
        app.indicator_preview_img
    } else {
        if let Some(old) = app.indicator_preview_img.take() {
            ui.ctx.remove_image(old);
            app.indicator_preview_key = None;
        }
        None
    };

    // 1. Background frames & high-contrast optical target underneath Left pane
    {
        let mut p = ui.painter();
        p.gradient(left_r, 10.0, pal.bg_top, pal.bg_bot, vec2(0.15, 1.0));
        p.stroke(left_r, 10.0, 1.0, pal.border_tint.alpha(0.12));

        let stripe_col = pal.accent.alpha(if dark { 0.34 } else { 0.28 });
        let sec_col = pal.secondary.alpha(if dark { 0.34 } else { 0.28 });
        let orb_a = Rect::from_center_size(
            vec2(left_r.min.x + left_r.width() * 0.28, left_r.center().y + 6.0),
            vec2(54.0, 54.0),
        );
        let orb_b = Rect::from_center_size(
            vec2(left_r.min.x + left_r.width() * 0.72, left_r.center().y - 4.0),
            vec2(48.0, 48.0),
        );
        p.shadow(orb_a, Corner::Capsule, 18.0, stripe_col);
        p.fill(orb_a, Corner::Capsule, stripe_col);
        p.shadow(orb_b, Corner::Capsule, 18.0, sec_col);
        p.fill(orb_b, Corner::Capsule, sec_col);

        for i in 0..7 {
            let bx = left_r.min.x + 18.0 + i as f32 * ((left_r.width() - 36.0) / 6.0);
            let bar = Rect::from_min_size(
                vec2(bx, left_r.min.y + 30.0),
                vec2(3.0, left_r.height() - 44.0),
            );
            p.fill(
                bar,
                1.5,
                pal.surface_tint.alpha(if dark { 0.24 } else { 0.20 }),
            );
        }

        // Right pane: real rendered floating indicator image (pixel-exact `overlay.rs` shader!)
        if let Some(img_id) = real_img {
            let uv = Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0));
            p.image(right_r, 10.0, img_id, uv, Color::WHITE);
            p.stroke(right_r, 10.0, 1.0, pal.border_tint.alpha(0.14));
        } else {
            p.gradient(right_r, 10.0, pal.bg_top, pal.bg_bot, vec2(0.85, 1.0));
            p.stroke(right_r, 10.0, 1.0, pal.border_tint.alpha(0.12));
        }
    }

    // 2. Live GPU glass sample on the left pane
    let glide = (t * 1.45).sin();
    let vel = (t * 1.45).cos().abs();
    let stretch_w = 1.0 + stretch * 0.24 * vel;
    let stretch_h = 1.0 - stretch * 0.10 * vel;
    let lens_w = (left_r.width() * 0.50 * stretch_w).clamp(80.0, left_r.width() - 26.0);
    let lens_h = (36.0 * stretch_h).clamp(28.0, 40.0);
    let travel = ((left_r.width() - lens_w - 26.0) * 0.5).max(0.0);
    let lens_cx = left_r.center().x + glide * travel * (0.25 + 0.75 * stretch);
    let lens_cy = left_r.center().y + 10.0;
    let lens_rect = Rect::from_center_size(vec2(lens_cx, lens_cy), vec2(lens_w, lens_h));
    let preview_mat = Material {
        refraction: 18.0 + stretch * 14.0,
        depth: 10.0 + stretch * 4.0,
        dispersion: 0.42 + stretch * 0.55,
        blur: 1.5 + frost * 14.0,
        haze: frost * 0.72,
        liquidity: stretch,
        rim: 0.85,
        rim_width: 1.0,
        shadow: 0.14,
        shadow_radius: 12.0,
        shadow_y: 4.0,
        tint: Some(if dark {
            Color::WHITE.alpha(0.04 + frost * 0.16)
        } else {
            Color::WHITE.alpha(0.18 + frost * 0.36)
        }),
        ..Material::CLEAR
    };
    ui.glass(ui.make_id("appearance-live-glass"), lens_rect, 10.0, preview_mat, false);

    let left_lbl = ui.layout_text(
        &format!(
            "Glass · {:.0}% frost · {:.0}% stretch · {:.1}×",
            frost * 100.0,
            stretch * 100.0,
            anim_spd
        ),
        &TextStyle::new(10.0).weight(Weight::Medium),
    );
    let right_lbl_str = if settings.show_overlay {
        format!(
            "Live Preview · {} · {:.0}% ({})",
            settings.overlay_style.label(),
            ov_scale * 100.0,
            settings.overlay_position.label()
        )
    } else {
        "Indicator · Hidden (Off)".to_string()
    };
    let right_lbl = ui.layout_text(&right_lbl_str, &TextStyle::new(10.0).weight(Weight::Medium));
    let lens_txt = ui.layout_text("Studio Glass", &TextStyle::new(11.0).weight(Weight::Semibold));
    let chip_txt = if settings.show_overlay
        && settings.overlay_status_chip != OverlayStatusChipMode::Off
    {
        Some(ui.layout_text(
            if settings.overlay_status_chip == OverlayStatusChipMode::Always {
                "Listening"
            } else {
                "Working..."
            },
            &TextStyle::new(9.5).weight(Weight::Medium),
        ))
    } else {
        None
    };

    let cap_col = ui.surface.secondary_color().fade(0.78);
    let txt_col = ui.surface.text_color();

    let mut p = ui.painter();
    p.text_centered(
        Rect::from_min_size(vec2(left_r.min.x + 10.0, left_r.min.y + 7.0), left_lbl.size),
        &left_lbl,
        cap_col,
        1.0,
    );
    p.text_centered(lens_rect, &lens_txt, txt_col.fade(0.92), 1.0);

    let right_lbl_y = if settings.show_overlay && settings.overlay_position.is_top() {
        right_r.max.y - right_lbl.size.y - 6.0
    } else {
        right_r.min.y + 6.0
    };
    p.text_centered(
        Rect::from_min_size(vec2(right_r.min.x + 10.0, right_lbl_y), right_lbl.size),
        &right_lbl,
        cap_col,
        1.0,
    );

    // Mirror the configured Status Chip in the live preview without ever overlapping caption text!
    if let Some(ref cl) = chip_txt {
        let chip_w = cl.size.x + 16.0;
        let chip_h = 16.0;
        let chip_y = if settings.overlay_position.is_top() {
            right_r.max.y - 30.0
        } else {
            right_r.min.y + 30.0
        };
        let chip_cx = match settings.overlay_position {
            OverlayPosition::TopLeft | OverlayPosition::BottomLeft => {
                (right_r.min.x + chip_w * 0.5 + 16.0).min(right_r.center().x)
            }
            OverlayPosition::TopRight | OverlayPosition::BottomRight => {
                (right_r.max.x - chip_w * 0.5 - 16.0).max(right_r.center().x)
            }
            OverlayPosition::TopCenter | OverlayPosition::BottomCenter => right_r.center().x,
        };
        let chip_r = Rect::from_center_size(vec2(chip_cx, chip_y), vec2(chip_w, chip_h));
        p.fill(chip_r, Corner::Capsule, Color::hex(0x0E1117).alpha(0.84));
        p.stroke(chip_r, Corner::Capsule, 0.9, Color::WHITE.alpha(0.18));
        p.text_centered(chip_r, cl, Color::WHITE.alpha(0.92), 1.0);
    }
}

fn show_glass_sound_pane(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    dirty: &mut bool,
    slider_changed: &mut bool,
) {
    let sec = accent_secondary(ui.ctx);
    let accent = ui.ctx.theme.accent;
    let dark_now = ui.ctx.theme.dark;

    pane_header(
        ui,
        "02",
        "Appearance",
        "Theme, palette, floating indicator, glass optics, Quick Note styling, and chimes.",
    );

    micro_section_label(ui, "Theme & Layout");

    pref_row(ui, "Appearance mode", |ui| {
        let mut mode_idx = settings.theme_mode.index();
        if studio_segment_id(
            ui,
            "theme-mode",
            &mut mode_idx,
            &["System", "Dark", "Light"],
            224.0,
        ) {
            settings.theme_mode = ThemeMode::from_index(mode_idx);
            settings.dark_mode = settings.effective_dark_mode();
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Color palette", |ui| {
        ui.spacing = 8.0;
        if color_palette_picker(ui, &mut settings.color_theme, dark_now) {
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "History display layout", |ui| {
        let mut hl_idx = settings.history_layout.index();
        if studio_segment_id(
            ui,
            "hist-layout",
            &mut hl_idx,
            &["Grid", "List", "Compact"],
            224.0,
        ) {
            settings.history_layout = HistoryLayout::from_index(hl_idx);
            *dirty = true;
        }
    });

    ui.space(4.0);
    micro_section_label(ui, "Floating Indicator");

    pref_row(ui, "Show floating indicator", |ui| {
        if settings.show_overlay {
            let mut st_idx = settings.overlay_style.index();
            let labels = ["Capsule", "Mini Bar", "Notch", "Orb"];
            if studio_segment_id(ui, "ov-style", &mut st_idx, &labels, 256.0) {
                settings.overlay_style = OverlayStyle::from_index(st_idx);
                *dirty = true;
            }
        }
        // Keyed toggle: retains full spring animation even when style segment mounts/unmounts!
        if studio_toggle_id(ui, "show-overlay", &mut settings.show_overlay) {
            *dirty = true;
        }
    });

    studio_collapsible(ui, "ov-options", settings.show_overlay, |ui| {
        ui.spacing = 7.0;
        hairline(ui);
        pref_row(ui, "Indicator size", |ui| {
            if (settings.overlay_scale - 1.0).abs() > 0.02 {
                if studio_button_id(ui, "ov-scale-reset", "100%", MurmurBtn::Quiet, 54.0).clicked()
                {
                    settings.overlay_scale = 1.0;
                    *dirty = true;
                }
            } else {
                let _ = ui.allocate_fixed(vec2(54.0, 30.0));
            }
            fixed_width_label(
                ui,
                &format!("{:.0}%", settings.overlay_scale * 100.0),
                44.0,
                TextStyle::new(12.0).weight(Weight::Medium),
                ui.surface.secondary_color(),
            );
            if studio_slider_id(
                ui,
                "ov-scale",
                &mut settings.overlay_scale,
                0.75..=1.50,
                176.0,
                accent,
            ) {
                *slider_changed = true;
            }
        });

        hairline(ui);
        pref_row_h(ui, 54.0, "Home position (drag to move per session)", |ui| {
            let mut pos_idx = settings.overlay_position.index();
            if studio_anchor_grid(
                ui,
                "ov-home-anchor",
                &mut pos_idx,
                &["TL", "Top", "TR", "BL", "Bot", "BR"],
                196.0,
            ) {
                settings.overlay_position = OverlayPosition::ALL[pos_idx.min(5)];
                *dirty = true;
            }
        });

        hairline(ui);
        pref_row(ui, "Live status chip below indicator", |ui| {
            let mut chip_idx = settings.overlay_status_chip.index();
            if studio_segment_id(
                ui,
                "ov-status-chip",
                &mut chip_idx,
                &["Auto", "Always", "Off"],
                212.0,
            ) {
                settings.overlay_status_chip = OverlayStatusChipMode::from_index(chip_idx);
                *dirty = true;
            }
        });

        hairline(ui);
        pref_row(ui, "Hide indicator from screenshots & screen shares", |ui| {
            if studio_toggle_id(ui, "ov-hide-ss", &mut settings.hide_overlay_from_screenshots) {
                *dirty = true;
            }
        });
    });

    ui.space(4.0);
    micro_section_label(ui, "Live Preview & Motion");

    draw_live_appearance_preview(app, ui, settings, dark_now);

    ui.grid(2, 18.0, |ui, col| {
        if col == 0 {
            studio_row(ui, 30.0, |ui| {
                fixed_width_label(
                    ui,
                    &format!("Glass frost ({:.0}%)", settings.glass_tint * 100.0),
                    126.0,
                    TextStyle::new(12.0),
                    ui.surface.text_color().fade(0.92),
                );
                let sw = (ui.available_width() - 6.0).clamp(90.0, 180.0);
                if studio_slider_id(ui, "glass-frost", &mut settings.glass_tint, 0.0..=1.0, sw, accent)
                {
                    *slider_changed = true;
                }
            });
        } else {
            studio_row(ui, 30.0, |ui| {
                fixed_width_label(
                    ui,
                    &format!("Liquid stretch ({:.0}%)", settings.liquidity * 100.0),
                    138.0,
                    TextStyle::new(12.0),
                    ui.surface.text_color().fade(0.92),
                );
                let sw = (ui.available_width() - 6.0).clamp(90.0, 180.0);
                if studio_slider_id(ui, "glass-liq", &mut settings.liquidity, 0.0..=1.0, sw, sec) {
                    *slider_changed = true;
                }
            });
        }
    });

    hairline(ui);

    pref_row(ui, "Animation speed", |ui| {
        if (settings.animation_speed - 1.0).abs() > 0.03 {
            if studio_button_id(ui, "anim-spd-reset", "1.0×", MurmurBtn::Quiet, 54.0).clicked() {
                settings.animation_speed = 1.0;
                *dirty = true;
            }
        } else {
            let _ = ui.allocate_fixed(vec2(54.0, 30.0));
        }
        fixed_width_label(
            ui,
            &format!("{:.2}×", settings.animation_speed),
            44.0,
            TextStyle::new(12.0).weight(Weight::Medium),
            ui.surface.secondary_color(),
        );
        if studio_slider_id(
            ui,
            "anim-spd",
            &mut settings.animation_speed,
            0.50..=2.00,
            176.0,
            sec,
        ) {
            *slider_changed = true;
        }
    });
    setting_hint(
        ui,
        "Adjusts dashboard transitions and floating indicator motion speed (0.5× slower to 2.0× faster).",
    );

    ui.space(4.0);
    micro_section_label(ui, "Quick Note Window");

    pref_row(ui, "Window opacity", |ui| {
        fixed_width_label(
            ui,
            &format!("{:.0}%", settings.quick_note.opacity * 100.0),
            44.0,
            TextStyle::new(12.0).weight(Weight::Medium),
            ui.surface.secondary_color(),
        );
        if studio_slider_id(
            ui,
            "qn-opacity",
            &mut settings.quick_note.opacity,
            0.68..=1.00,
            156.0,
            accent,
        ) {
            *slider_changed = true;
        }
        if studio_button_id(ui, "qn-open", "Preview", MurmurBtn::Quiet, 72.0).clicked() {
            app.core.open_quick_note();
        }
    });

    hairline(ui);

    pref_row(ui, "Corner roundness", |ui| {
        let mut c_idx = settings.quick_note.corner_style.index();
        if studio_segment_id(
            ui,
            "qn-corner",
            &mut c_idx,
            &["Crisp", "Rounded", "Extra"],
            224.0,
        ) {
            settings.quick_note.corner_style = QuickNoteCorner::from_index(c_idx);
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Editor text size", |ui| {
        let mut fs_idx = (settings.quick_note.font_size as usize).min(2);
        if studio_segment_id(
            ui,
            "qn-font",
            &mut fs_idx,
            &["Compact", "Normal", "Large"],
            224.0,
        ) {
            settings.quick_note.font_size = fs_idx as u8;
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Keep Quick Note always on top", |ui| {
        if studio_toggle_id(ui, "qn-topmost", &mut settings.quick_note.always_on_top) {
            *dirty = true;
        }
    });

    ui.space(4.0);
    micro_section_label(ui, "Audio Feedback");

    pref_row(ui, "Start & stop chimes", |ui| {
        if settings.sound_chimes {
            if studio_slider_id(
                ui,
                "chime-vol",
                &mut settings.sound_volume,
                0.05..=1.0,
                130.0,
                accent,
            ) {
                *slider_changed = true;
            }
            if studio_button_id(ui, "chime-test", "Test", MurmurBtn::Quiet, 54.0).clicked() {
                app.core.sound.play_chime(true, settings.sound_volume);
            }
        }
        // Keyed toggle: preserves smooth spring animation when volume slider mounts/unmounts!
        if studio_toggle_id(ui, "sound-chimes", &mut settings.sound_chimes) {
            *dirty = true;
        }
    });
}

fn show_privacy_pane(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    total_data_bytes: u64,
    dirty: &mut bool,
) {
    pane_header(
        ui,
        "03",
        "Privacy",
        "Audio and transcripts stay on this device unless you activate an external API endpoint.",
    );

    micro_section_label(ui, "History & Audio Storage");

    pref_row(ui, "Save transcription history", |ui| {
        if studio_toggle_id(ui, "save-hist", &mut settings.save_history) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Stores transcripts in a local SQLite database for search, copy, and re-transcription. Turn off to avoid saving history.",
    );

    studio_collapsible(ui, "priv-hist-opts", settings.save_history, |ui| {
        ui.spacing = 7.0;
        hairline(ui);
        pref_row(ui, "Save audio recordings", |ui| {
            let mut save_audio = matches!(settings.audio_storage, AudioStorageMode::CompactAdpcm);
            if studio_toggle_id(ui, "save-audio", &mut save_audio) {
                settings.audio_storage = if save_audio {
                    AudioStorageMode::CompactAdpcm
                } else {
                    AudioStorageMode::TextOnly
                };
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Off saves text only (~0.2 KB/item). On keeps compressed 16 kHz audio clips (~480 KB/min).",
        );

        hairline(ui);
        pref_row(ui, "Auto-retention", |ui| {
            let labels: Vec<&str> = RetentionPolicy::presets()
                .iter()
                .map(|(_, l)| *l)
                .collect();
            let mut idx = settings.retention.preset_index();
            if studio_picker_id(ui, "ret-pick", &mut idx, &labels, 210.0) {
                settings.retention = RetentionPolicy::from_preset_index(idx);
                let _ = app.core.history.apply_retention(settings.retention);
                app.refresh_history();
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Cleanup rules only remove unstarred entries — starred notes are always kept.",
        );

        hairline(ui);
        pref_row(ui, "Storage alert threshold", |ui| {
            const MB_OPTS: [u32; 5] = [0, 250, 500, 1024, 2048];
            let mut idx = MB_OPTS
                .iter()
                .position(|&m| m == settings.storage_warning_mb)
                .unwrap_or(2);
            if studio_segment_id(
                ui,
                "storage-warn",
                &mut idx,
                &["Off", "250 MB", "500 MB", "1 GB", "2 GB"],
                292.0,
            ) {
                settings.storage_warning_mb = MB_OPTS[idx];
                app.storage_warning_dismissed = false;
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Notifies you in History when transcripts and audio exceed this size.",
        );
    });

    ui.space(10.0);
    micro_section_label(ui, "Memory & Data Directory");

    pref_row(ui, "Unload idle models from RAM", |ui| {
        const MINS: [u32; 4] = [0, 5, 10, 30];
        let mut idx = MINS
            .iter()
            .position(|&m| m == settings.idle_unload_minutes)
            .unwrap_or(2);
        if studio_segment_id(
            ui,
            "idle-unload",
            &mut idx,
            &["Off", "5m", "10m", "30m"],
            212.0,
        ) {
            settings.idle_unload_minutes = MINS[idx];
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Frees speech model weights from RAM automatically after inactivity.",
    );

    hairline(ui);

    let data_label = if app.core.paths.is_portable {
        format!("Portable Data/ ({})", format_bytes(total_data_bytes))
    } else {
        format!("App Data/ ({})", format_bytes(total_data_bytes))
    };
    pref_row(ui, &data_label, |ui| {
        if murmur_button(ui, "Open Folder", MurmurBtn::Quiet).clicked() {
            let _ = std::process::Command::new("explorer.exe")
                .arg(&app.core.paths.data_dir)
                .spawn();
        }
    });
    let loc_hint = if app.core.paths.is_portable {
        "Settings, models, and history stay inside Data\\ next to murmur.exe."
    } else {
        "Stored in %LOCALAPPDATA%\\Murmur\\Data so upgrades preserve your data."
    };
    setting_hint(ui, loc_hint);
}

fn show_system_pane(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    upd_status: &UpdateStatus,
    dirty: &mut bool,
) {
    let accent = ui.ctx.theme.accent;
    let sec = accent_secondary(ui.ctx);

    pane_header(
        ui,
        "04",
        "System",
        "Windows startup, tray behavior, and verified Stable or Nightly updates.",
    );

    micro_section_label(ui, "Startup & Window Lifecycle");

    pref_row(ui, "Launch on Windows startup (in tray)", |ui| {
        if studio_toggle_id(ui, "win-startup", &mut settings.launch_at_startup) {
            match startup::set_startup_enabled(settings.launch_at_startup) {
                Ok(()) => {
                    *dirty = true;
                    let msg = if settings.launch_at_startup {
                        "Murmur will launch in the system tray at startup"
                    } else {
                        "Removed from Windows startup"
                    };
                    ui.ctx.toast(Some(Icon::Check), msg);
                }
                Err(e) => {
                    settings.launch_at_startup = !settings.launch_at_startup;
                    ui.ctx.toast(Some(Icon::Warning), e.to_string());
                }
            }
        }
    });
    setting_hint(
        ui,
        "Starts Murmur in the system tray when you sign in (no admin rights required).",
    );

    hairline(ui);

    pref_row(ui, "Window close button (×)", |ui| {
        let mut close_idx = if settings.close_to_tray { 0 } else { 1 };
        if studio_segment_id(
            ui,
            "close-behav",
            &mut close_idx,
            &["Hide to Tray", "Quit Immediately"],
            248.0,
        ) {
            settings.close_to_tray = close_idx == 0;
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Hold Ctrl + Click × to invert this action temporarily, or press Ctrl+Q to quit.",
    );

    hairline(ui);

    pref_row(ui, "Start minimized in tray", |ui| {
        if studio_toggle_id(ui, "start-tray", &mut settings.start_in_tray) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Open straight to the system tray whenever Murmur starts.",
    );

    ui.space(10.0);
    micro_section_label(ui, "Updates");

    subtle_surface_id(ui, "sys-updates-card", vec2(14.0, 11.0), |ui| {
        ui.spacing = 6.0;
        let wide_upd = ui.available_width() >= 540.0;
        studio_row(ui, 30.0, |ui| {
            ui.spacing = 8.0;
            ui.styled_text(
                &format!("Murmur {}", current_build_label()),
                TextStyle::new(14.0).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            let ch_tint = if BUILD_CHANNEL.eq_ignore_ascii_case("nightly") {
                Color::hex(0xD4A373)
            } else {
                accent
            };
            chip_badge(
                ui,
                if BUILD_CHANNEL.eq_ignore_ascii_case("nightly") {
                    "Nightly"
                } else {
                    "Stable"
                },
                ch_tint,
            );
            chip_badge(
                ui,
                if app.core.paths.is_portable {
                    "Portable"
                } else {
                    "Installed"
                },
                sec,
            );
            if wide_upd {
                ui.spacer();
                draw_update_actions(app, ui, upd_status, accent);
            }
        });
        if !wide_upd {
            studio_row(ui, 30.0, |ui| {
                ui.spacing = 8.0;
                draw_update_actions(app, ui, upd_status, accent);
            });
        }

        let (status_line, status_col) = match upd_status {
            UpdateStatus::Idle => (
                "Downloads are checked against SHA256SUMS.txt on GitHub Releases before applying."
                    .to_string(),
                ui.surface.secondary_color().fade(0.68),
            ),
            UpdateStatus::Checking => (
                "Checking github.com/anonyplus/Murmur releases...".to_string(),
                accent,
            ),
            UpdateStatus::UpToDate { checked_at } => (
                format!("Up to date (checked at {checked_at})."),
                sec,
            ),
            UpdateStatus::Available(av) => (
                format!("Update ready: {} ({})", av.display_label, av.asset_name),
                accent,
            ),
            UpdateStatus::Downloading { tag, progress } => (
                format!("Downloading {tag} ({:.0}%)...", progress * 100.0),
                accent,
            ),
            UpdateStatus::Installing { tag } => (
                format!("Checksum verified — applying {tag} and restarting..."),
                sec,
            ),
            UpdateStatus::Error(err) => (
                format!("Update check failed: {err}"),
                Color::hex(0xE06C65),
            ),
        };
        ui.styled_text(&status_line, TextStyle::new(11.5), status_col);

        if let UpdateStatus::Downloading { progress, .. } = upd_status {
            let bar_w = ui.available_width();
            let track = ui.allocate_fixed(vec2(bar_w, 4.5));
            let fill_w = (bar_w * progress.clamp(0.02, 1.0)).max(6.0);
            let fill = Rect::from_min_size(track.min, vec2(fill_w, 4.5));
            ui.painter()
                .fill(track, Corner::Capsule, Color::WHITE.alpha(0.10));
            ui.painter().fill(fill, Corner::Capsule, accent);
        }
    });

    ui.space(2.0);

    pref_row(ui, "Release channel", |ui| {
        let mut idx = settings.update_channel.index();
        if studio_segment_id(ui, "upd-chan", &mut idx, &["Stable", "Nightly"], 212.0) {
            settings.update_channel = UpdateChannel::from_index(idx);
            app.core.updater.reset_if_channel_changed();
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Stable tracks tagged releases. Nightly tracks newer rolling builds from main (never downgrades past a newer Stable build).",
    );

    hairline(ui);

    pref_row(ui, "Auto-updates", |ui| {
        let mut idx = settings.auto_update_mode.index();
        if studio_segment_id(ui, "upd-mode", &mut idx, &["Off", "Notify", "Auto"], 212.0) {
            let next_mode = AutoUpdateMode::from_index(idx);
            settings.auto_update_mode = next_mode;
            *dirty = true;
            if next_mode == AutoUpdateMode::Auto {
                // Immediately act when switched to Auto, only auto-installing while Idle!
                if let UpdateStatus::Available(av) = upd_status {
                    if app.core.ui_snapshot().stage == crate::coordinator::CoordinatorStage::Idle {
                        app.core.install_available_update(av.clone());
                    }
                } else {
                    app.core.check_for_updates(true, false);
                }
            }
        }
    });
    let auto_hint = match settings.auto_update_mode {
        AutoUpdateMode::Off => "Manual checks only — no background network requests.",
        AutoUpdateMode::Notify => {
            "Checks at launch and every 4 hours, notifying you when a release is ready."
        }
        AutoUpdateMode::Auto => {
            "Checks at launch and every 4 hours, verifies SHA-256, and applies automatically when idle."
        }
    };
    setting_hint(ui, auto_hint);
}

fn draw_update_actions(
    app: &MurmurApp,
    ui: &mut Ui,
    upd_status: &UpdateStatus,
    accent: Color,
) {
    match upd_status {
        UpdateStatus::Available(av) => {
            if !av.release_url.is_empty()
                && studio_button_id(ui, "upd-notes", "Notes", MurmurBtn::Quiet, 62.0).clicked()
            {
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", &av.release_url])
                    .spawn();
            }
            if studio_button_id(ui, "upd-install", "Install Update", MurmurBtn::Primary, 132.0)
                .clicked()
            {
                app.core.install_available_update(av.clone());
            }
        }
        UpdateStatus::Checking => {
            chip_badge(ui, "Checking...", accent);
        }
        UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => {
            chip_badge(ui, "Working...", accent);
        }
        _ => {
            if studio_button_id(
                ui,
                "upd-check",
                "Check for Updates",
                MurmurBtn::Primary,
                138.0,
            )
            .clicked()
            {
                app.core.check_for_updates(false, true);
            }
        }
    }
}
