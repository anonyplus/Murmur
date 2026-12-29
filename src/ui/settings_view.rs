//! Murmur Architectural Split-Rail Preferences — Smoked Studio Glass aesthetic.
//!
//! - **Left Acoustic Index Rail (`196 px`):** Numbered studio indices (`01 Dictation`,
//!   `02 Appearance`, `03 Privacy`, `04 System`) with a subtle glass indicator and quiet build info.
//!   (`Hide to Tray` & `Quit` live cleanly in the top-bar `⋯` menu, `×` button, and `Ctrl+Q`.)
//! - **Right Open Editorial Canvas:** Unboxed typographic preference rows separated by
//!   hairline rules using single-pass non-wrapping `studio_row` / `pref_row` (zero 1-frame glitches!).

use crate::audio;
use crate::portable::format_bytes;
use crate::settings::{
    ActivationMode, AudioStorageMode, AutoUpdateMode, ColorTheme, HistoryLayout, OverlayPosition,
    OverlayStyle, PasteMethod, QuickNoteCorner, RetentionPolicy, ThemeMode, UpdateChannel,
};
use crate::startup;
use crate::ui::{
    MurmurApp, MurmurBtn, accent_secondary, active_palette, anim_tuning, fixed_width_label,
    hairline, micro_section_label, murmur_button, murmur_button_min_w, murmur_picker,
    murmur_segment, murmur_slider, murmur_toggle, palette, pref_row, pref_row_h, studio_row,
    subtle_surface_id,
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
    let style = TextStyle::new(10.2).weight(Weight::Semibold);
    let layout = ui.layout_text(text, &style);
    let rect = ui.allocate_fixed(vec2(layout.size.x + 14.0, 19.0));
    ui.painter().fill(rect, 6.0, tint.alpha(0.15));
    ui.painter().stroke(rect, 6.0, 1.0, tint.alpha(0.32));
    ui.painter().text_centered(rect, &layout, tint, 1.0);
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
    let active = *selected == idx;
    let w = ui.available_width();
    let rect = ui.allocate_fixed(vec2(w, 36.0));
    let id = ui.make_id(("settings-rail", idx));
    let resp = ui.interact(id, rect, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if resp.clicked && *selected != idx {
        *selected = idx;
        ui.ctx.request_relayout();
    }

    let on_t = ui
        .ctx
        .animate_bool(id.with("on"), active, anim_tuning(0.14));
    let hov_t = ui
        .ctx
        .animate_bool(id.with("hov"), resp.hovered, anim_tuning(0.12));
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;

    if on_t > 0.04 {
        let mat = Material {
            refraction: 14.0,
            depth: 7.0,
            dispersion: 0.28,
            blur: 2.5,
            haze: 0.0,
            rim: 0.65 * on_t,
            rim_width: 0.85,
            shadow: 0.08 * on_t,
            shadow_radius: 8.0,
            shadow_y: 2.0,
            tint: Some(accent.alpha(if dark { 0.12 } else { 0.10 } * on_t)),
            ..Material::CLEAR
        };
        ui.glass(id.with("g"), rect, 8.0, mat, false);
    }

    let num_style = TextStyle::new(10.5).weight(Weight::Semibold);
    let lbl_style = TextStyle::new(13.0).weight(if active {
        Weight::Semibold
    } else {
        Weight::Regular
    });
    let num_layout = ui.layout_text(num, &num_style);
    let lbl_layout = ui.layout_text(label, &lbl_style);

    let num_col = ui
        .surface
        .secondary_color()
        .fade(0.45 + 0.20 * hov_t)
        .lerp(accent, on_t);
    let lbl_col = ui
        .surface
        .secondary_color()
        .fade(0.76 + 0.20 * hov_t)
        .lerp(ui.surface.text_color(), on_t);

    let mut p = ui.painter();
    if !active && hov_t > 0.01 {
        p.fill(rect, 8.0, pal.surface_tint.alpha(0.042 * hov_t));
    }
    if on_t > 0.04 {
        p.stroke(rect, 8.0, 1.0, accent.alpha(0.32 * on_t));
        let bar_h = 18.0 * on_t;
        let bar_r = Rect::from_center_size(vec2(rect.min.x + 2.5, rect.center().y), vec2(2.6, bar_h));
        p.shadow(bar_r.expand(2.0), Corner::Capsule, 6.0, accent.alpha(0.55 * on_t));
        p.fill(bar_r, Corner::Capsule, accent);
    }

    let cy = rect.center().y;
    p.text_centered(
        Rect::from_min_size(vec2(rect.min.x + 14.0, cy - num_layout.size.y * 0.5), num_layout.size),
        &num_layout,
        num_col,
        1.0,
    );
    p.text_centered(
        Rect::from_min_size(vec2(rect.min.x + 38.0, cy - lbl_layout.size.y * 0.5), lbl_layout.size),
        &lbl_layout,
        lbl_col,
        1.0,
    );

    if badge_dot {
        let dot_r = Rect::from_center_size(vec2(rect.max.x - 14.0, cy), vec2(6.5, 6.5));
        p.shadow(dot_r.expand(2.0), Corner::Capsule, 5.0, accent.alpha(0.60));
        p.fill(dot_r, Corner::Capsule, accent);
    }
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

    // Responsive centered architectural workspace — right canvas sizes naturally so
    // `main-silent-scroll` scrolls effortlessly on shorter windows with zero clipping!
    let avail_w = ui.available_width();
    let total_w = avail_w.min(1120.0);
    let side_pad = ((avail_w - total_w) * 0.5).max(0.0);
    let rail_w = if total_w < 780.0 { 164.0f32 } else { 196.0f32 };
    let gutter = if total_w < 780.0 { 20.0f32 } else { 28.0f32 };
    let pane_w = (total_w - rail_w - gutter).max(340.0);
    let min_h = (ui.ctx.screen.height() - 116.0).max(500.0);

    if app.settings_tab != app.last_settings_tab {
        app.last_settings_tab = app.settings_tab;
        app.settings_pane_reveal = Spring::new(0.0);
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

        // Lay out RIGHT editorial canvas FIRST using `in_rect_sized` so we get its exact height!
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

        // Crisp vertical architectural separator between index rail and right canvas
        let sep_x = origin.x + rail_w + gutter * 0.45;
        let sep_r = Rect::from_min_size(
            vec2(sep_x, full_rect.min.y + 4.0),
            vec2(1.0, (workspace_h - 8.0).max(20.0)),
        );
        ui.painter().fill(sep_r, 0.0, pal.border_tint.alpha(0.08));

        // LEFT: Acoustic Index Rail (clean, uncluttered — Hide to Tray & Quit live in top-right ⋯ menu & ×!)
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

/// Draw a fixed-width glass keycap readout showing the active shortcut OR live held keys during recording.
fn draw_shortcut_keycap(ui: &mut Ui, text: &str, recording: bool, disabled: bool) {
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;
    let w = 148.0f32;
    let h = 28.0f32;
    let rect = ui.allocate_fixed(vec2(w, h));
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
        pal.surface_tint.alpha(if dark { 0.055 } else { 0.050 })
    };
    let border = if recording {
        accent.alpha(0.75)
    } else {
        pal.border_tint.alpha(if dark { 0.14 } else { 0.15 })
    };
    p.fill(rect, 6.0, fill);
    p.stroke(rect, 6.0, if recording { 1.3 } else { 1.0 }, border);
    let spec = Rect::from_min_size(
        vec2(rect.min.x + 8.0, rect.min.y + 0.6),
        vec2(rect.width() - 16.0, 1.0),
    );
    p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.14 } else { 0.65 }));
    p.text_centered(rect, &layout, txt_col, 1.0);
}

#[allow(clippy::too_many_arguments)]
fn shortcut_recorder_row(
    app: &mut MurmurApp,
    ui: &mut Ui,
    label: &str,
    current: &mut String,
    other_binding: &str,
    is_note: bool,
    is_capturing: bool,
    presets: &[&str],
    dirty: &mut bool,
) {
    let capturing_this = is_capturing && (app.capturing_note_hotkey == is_note);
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

    pref_row(ui, label, |ui| {
        ui.spacing = 6.0;
        draw_shortcut_keycap(
            ui,
            &keycap_text,
            capturing_this,
            !capturing_this && current.trim().is_empty(),
        );

        let rec_lbl = if capturing_this { "Cancel" } else { "Record" };
        let rec_style = if capturing_this {
            MurmurBtn::Danger
        } else {
            MurmurBtn::Primary
        };
        if murmur_button_min_w(ui, rec_lbl, rec_style, 74.0).clicked()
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
                            let conflict = {
                                let s = core.settings.lock();
                                let other = if is_note { &s.hotkey } else { &s.note_hotkey };
                                !other.is_empty() && other.eq_ignore_ascii_case(&combo)
                            };
                            if conflict {
                                core.set_notice(
                                    format!("{combo} is already assigned to the other shortcut"),
                                    true,
                                );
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
                                    let kind = if is_note { "Quick Note hotkey" } else { "Hotkey" };
                                    core.set_notice(format!("{kind} set to {combo}"), false);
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

        // Compact gliding Presets picker (constant width — zero layout shift on selection!)
        let mut picker_items: Vec<&str> = Vec::with_capacity(presets.len() + 1);
        picker_items.push("Presets");
        picker_items.extend_from_slice(presets);
        let mut sel = 0usize;
        if murmur_picker(ui, &mut sel, &picker_items, 96.0)
            && sel > 0
            && let Some(hk) = app.core.hotkeys()
        {
            let chosen = picker_items[sel];
            let next_val = if chosen == "Disable" { "" } else { chosen };
            if !next_val.is_empty() && next_val.eq_ignore_ascii_case(other_binding) {
                ui.ctx.toast(
                    Some(Icon::Warning),
                    format!("{next_val} is already used by the other shortcut"),
                );
            } else {
                let res = if is_note {
                    hk.set_note_hotkey(next_val)
                } else {
                    hk.set_dictation_hotkey(next_val)
                };
                match res {
                    Ok(()) => {
                        *current = next_val.to_string();
                        *dirty = true;
                        let msg = if next_val.is_empty() {
                            "Quick Note shortcut disabled".to_string()
                        } else {
                            format!("{label}: {next_val}")
                        };
                        ui.ctx.toast(Some(Icon::Check), msg);
                    }
                    Err(e) => ui.ctx.toast(Some(Icon::Warning), e.to_string()),
                }
            }
        }
    });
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
        "Universal custom shortcuts, microphone input, and live Unicode textbox delivery.",
    );

    micro_section_label(ui, "Trigger & Input");

    let note_other = settings.note_hotkey.clone();
    shortcut_recorder_row(
        app,
        ui,
        "Global shortcut",
        &mut settings.hotkey,
        &note_other,
        false,
        is_capturing,
        &[
            "Ctrl+Space",
            "Alt+Space",
            "Ctrl+Shift+Space",
            "Ctrl+Alt+M",
            "F8",
            "F9",
            "RightAlt",
        ],
        dirty,
    );

    hairline(ui);

    let main_other = settings.hotkey.clone();
    shortcut_recorder_row(
        app,
        ui,
        "Quick Note shortcut",
        &mut settings.note_hotkey,
        &main_other,
        true,
        is_capturing,
        &[
            "Ctrl+Alt+Space",
            "Alt+Shift+Space",
            "Ctrl+Shift+N",
            "F10",
            "Disable",
        ],
        dirty,
    );
    setting_hint(
        ui,
        "Click Record to bind ANY shortcut (multi-modifier + key, F1–F12, or modifier chord like Ctrl+Alt). Press Esc to cancel. Quick Note opens a standalone floating notepad without typing into other apps.",
    );

    hairline(ui);

    pref_row(ui, "Trigger mode", |ui| {
        let mut idx = settings.activation_mode.index();
        if murmur_segment(ui, &mut idx, &["Smart", "Hold", "Toggle"], 224.0) {
            settings.activation_mode = ActivationMode::from_index(idx);
            *dirty = true;
        }
    });
    let mode_hint = match settings.activation_mode {
        ActivationMode::HoldOrToggle => format!(
            "Tap {} to start & tap again to stop — or hold >0.55s for push-to-talk.",
            settings.hotkey
        ),
        ActivationMode::PushToTalk => {
            format!("Hold {} while speaking and release to stop & keep.", settings.hotkey)
        }
        ActivationMode::Toggle => format!(
            "Press {} once to start and press again (or click the indicator) to stop & keep.",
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
        if murmur_picker(ui, &mut selected, &refs, 300.0) {
            settings.mic_device = if selected == 0 {
                None
            } else {
                Some(opts[selected].clone())
            };
            *dirty = true;
        }
        if murmur_button_min_w(ui, "↻", MurmurBtn::Quiet, 34.0).clicked() {
            app.mic_devices = audio::list_input_devices();
            ui.ctx.toast(Some(Icon::Check), "Refreshed microphones");
        }
    });

    ui.space(10.0);
    micro_section_label(ui, "Live Typing & Delivery");

    pref_row(ui, "Stream words live into textbox", |ui| {
        if murmur_toggle(ui, &mut settings.live_stream_to_textbox) {
            settings.live_streaming_preview = settings.live_stream_to_textbox;
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Types directly at your cursor while speaking, sealing safely if you type or switch windows.",
    );

    hairline(ui);

    pref_row(ui, "Fallback paste method", |ui| {
        let labels = ["Ctrl+V", "Ctrl+Shift+V", "Direct Unicode", "Clipboard Only"];
        let mut idx = settings.paste_method.index();
        if murmur_picker(ui, &mut idx, &labels, 204.0) {
            settings.paste_method = PasteMethod::from_index(idx);
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Preserve clipboard", |ui| {
        if murmur_toggle(ui, &mut settings.restore_clipboard) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Restores whatever text or screenshot you had copied before dictation.",
    );
}

/// Tactile chamfered visual color-palette swatch picker (zero text labels — pure color!).
fn color_palette_picker(ui: &mut Ui, selected: &mut ColorTheme, dark: bool) -> bool {
    let mut changed = false;
    for &theme in ColorTheme::ALL {
        let active = *selected == theme;
        let pal = palette(theme, dark);
        let id = ui.make_id(("pal-swatch", theme.index()));
        let rect = ui.allocate_fixed(vec2(46.0, 28.0));
        let r = ui.interact(id, rect, Sense::Click);
        if r.hovered || r.held {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked && !active {
            *selected = theme;
            changed = true;
        }
        let on_t = ui
            .ctx
            .animate_bool(id.with("on"), active, anim_tuning(0.13));
        let hov = ui
            .ctx
            .animate_bool(id.with("h"), r.hovered, anim_tuning(0.12));

        let mut p = ui.painter();
        if on_t > 0.05 {
            p.shadow(
                rect.expand(1.0),
                6.0,
                7.0,
                pal.accent.alpha(if dark { 0.30 } else { 0.22 } * on_t),
            );
        }
        p.gradient(rect, 6.0, pal.bg_top, pal.bg_bot, vec2(0.2, 1.0));
        let border = pal
            .border_tint
            .alpha(if dark { 0.16 + 0.14 * hov } else { 0.18 + 0.14 * hov })
            .lerp(pal.accent.alpha(0.92), on_t);
        p.stroke(rect, 6.0, if active { 1.4 } else { 1.0 }, border);

        let spec = Rect::from_min_size(
            vec2(rect.min.x + 6.0, rect.min.y + 0.7),
            vec2(rect.width() - 12.0, 1.0),
        );
        p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.20 } else { 0.75 }));

        let cy = rect.center().y - if active { 1.0 } else { 0.0 };
        let d1 = Rect::from_center_size(vec2(rect.center().x - 7.5, cy), vec2(9.5, 9.5));
        let d2 = Rect::from_center_size(vec2(rect.center().x + 7.5, cy), vec2(7.5, 7.5));
        p.fill(d1, Corner::Capsule, pal.accent);
        p.fill(d2, Corner::Capsule, pal.secondary);

        if on_t > 0.05 {
            let rail = Rect::from_center_size(
                vec2(rect.center().x, rect.max.y - 2.0),
                vec2(18.0 * on_t, 2.0),
            );
            p.fill(rail, 1.0, pal.accent);
        }
    }
    changed
}

/// Compact 6-point home anchor grid (`Top Left/Center/Right`, `Bottom Left/Center/Right`).
fn position_anchor_picker(ui: &mut Ui, selected: &mut OverlayPosition, dark: bool) -> bool {
    let mut changed = false;
    let box_w = 186.0f32;
    let box_h = 44.0f32;
    let rect = ui.allocate_fixed(vec2(box_w, box_h));
    let pal = active_palette(ui.ctx);

    {
        let mut p = ui.painter();
        p.fill(
            rect,
            8.0,
            pal.surface_tint.alpha(if dark { 0.04 } else { 0.035 }),
        );
        p.stroke(rect, 8.0, 1.0, pal.border_tint.alpha(0.14));
    }

    let cols = 3usize;
    let rows = 2usize;
    let pad = 5.0f32;
    let gap = 4.0f32;
    let cell_w = (box_w - pad * 2.0 - gap * (cols - 1) as f32) / cols as f32;
    let cell_h = (box_h - pad * 2.0 - gap * (rows - 1) as f32) / rows as f32;

    for &pos in OverlayPosition::ALL {
        let idx = pos.index();
        let row = idx / 3;
        let col = idx % 3;
        let cell = Rect::from_min_size(
            vec2(
                rect.min.x + pad + col as f32 * (cell_w + gap),
                rect.min.y + pad + row as f32 * (cell_h + gap),
            ),
            vec2(cell_w, cell_h),
        );
        let id = ui.make_id(("ov-pos", idx));
        let r = ui.interact(id, cell, Sense::Click);
        if r.hovered || r.held {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let active = *selected == pos;
        if r.clicked && !active {
            *selected = pos;
            changed = true;
        }
        let on_t = ui
            .ctx
            .animate_bool(id.with("on"), active, anim_tuning(0.12));
        let hov = ui
            .ctx
            .animate_bool(id.with("h"), r.hovered, anim_tuning(0.10));

        let short_lbl = match pos {
            OverlayPosition::TopLeft => "TL",
            OverlayPosition::TopCenter => "Top",
            OverlayPosition::TopRight => "TR",
            OverlayPosition::BottomLeft => "BL",
            OverlayPosition::BottomCenter => "Bot",
            OverlayPosition::BottomRight => "BR",
        };
        let style = TextStyle::new(10.0).weight(if active {
            Weight::Semibold
        } else {
            Weight::Medium
        });
        let layout = ui.layout_text(short_lbl, &style);
        let txt_col = if active {
            if dark { Color::hex(0x0B0C0E) } else { Color::WHITE }
        } else {
            ui.surface.secondary_color().fade(0.68 + 0.30 * hov)
        };
        let mut p = ui.painter();
        let fill = pal
            .surface_tint
            .alpha(if dark {
                0.04 + 0.05 * hov
            } else {
                0.03 + 0.04 * hov
            })
            .lerp(pal.accent.alpha(0.92), on_t);
        p.fill(cell, 4.5, fill);
        p.text_centered(cell, &layout, txt_col, 1.0);
    }
    changed
}

/// Live interactive Appearance preview card inside `02 Appearance`.
fn draw_live_appearance_preview(
    ui: &mut Ui,
    settings: &crate::settings::AppSettings,
    dark: bool,
) {
    let w = ui.available_width();
    let h = 92.0f32;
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

    // 1. Background frames & high-contrast optical target underneath Left pane
    {
        let mut p = ui.painter();
        p.gradient(left_r, 10.0, pal.bg_top, pal.bg_bot, vec2(0.15, 1.0));
        p.stroke(left_r, 10.0, 1.0, pal.border_tint.alpha(0.12));

        let stripe_col = pal.accent.alpha(if dark { 0.42 } else { 0.34 });
        let sec_col = pal.secondary.alpha(if dark { 0.45 } else { 0.36 });
        let orb_a = Rect::from_center_size(
            vec2(left_r.min.x + left_r.width() * 0.28, left_r.center().y + 4.0),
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
                vec2(bx, left_r.min.y + 28.0),
                vec2(3.0, left_r.height() - 42.0),
            );
            p.fill(
                bar,
                1.5,
                pal.surface_tint.alpha(if dark { 0.24 } else { 0.20 }),
            );
        }

        // Right pane: miniature desktop viewport showcasing the active Floating Indicator style & size!
        p.gradient(right_r, 10.0, pal.bg_top, pal.bg_bot, vec2(0.85, 1.0));
        p.stroke(right_r, 10.0, 1.0, pal.border_tint.alpha(0.12));

        let mock_win = Rect {
            min: vec2(right_r.min.x + 18.0, right_r.min.y + 24.0),
            max: vec2(right_r.max.x - 18.0, right_r.max.y - 16.0),
        };
        p.fill(
            mock_win,
            6.0,
            pal.surface_tint.alpha(if dark { 0.05 } else { 0.04 }),
        );
        p.stroke(mock_win, 6.0, 1.0, pal.border_tint.alpha(0.08));
        for row in 0..3 {
            let lw = (mock_win.width() - 28.0) * [0.72, 0.56, 0.42][row];
            let lr = Rect::from_min_size(
                vec2(mock_win.min.x + 14.0, mock_win.min.y + 16.0 + row as f32 * 14.0),
                vec2(lw.max(20.0), 4.0),
            );
            p.fill(
                lr,
                2.0,
                pal.surface_tint.alpha(if dark { 0.12 } else { 0.11 }),
            );
        }
    }

    // 2. Live GPU glass sample on the left pane (reacts live to Frost, Stretch & Animation speed!)
    let glide = (t * 1.45).sin();
    let vel = (t * 1.45).cos().abs();
    let stretch_w = 1.0 + stretch * 0.24 * vel;
    let stretch_h = 1.0 - stretch * 0.10 * vel;
    let lens_w = (left_r.width() * 0.50 * stretch_w).clamp(80.0, left_r.width() - 26.0);
    let lens_h = (36.0 * stretch_h).clamp(28.0, 40.0);
    let travel = ((left_r.width() - lens_w - 26.0) * 0.5).max(0.0);
    let lens_cx = left_r.center().x + glide * travel * (0.25 + 0.75 * stretch);
    let lens_cy = left_r.center().y + 8.0;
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
            "Optics · {:.0}% frost · {:.0}% stretch · {:.1}×",
            frost * 100.0,
            stretch * 100.0,
            anim_spd
        ),
        &TextStyle::new(10.0).weight(Weight::Medium),
    );
    let right_lbl = ui.layout_text(
        if settings.show_overlay {
            format!(
                "Indicator · {} · {:.0}% ({})",
                settings.overlay_style.label(),
                ov_scale * 100.0,
                settings.overlay_position.label()
            )
        } else {
            "Indicator · Hidden (Off)".to_string()
        }
        .as_str(),
        &TextStyle::new(10.0).weight(Weight::Medium),
    );
    let lens_txt = ui.layout_text("Studio Glass", &TextStyle::new(11.0).weight(Weight::Semibold));
    let cap_col = ui.surface.secondary_color().fade(0.75);
    let txt_col = ui.surface.text_color();

    let mut p = ui.painter();
    p.text_centered(
        Rect::from_min_size(vec2(left_r.min.x + 10.0, left_r.min.y + 7.0), left_lbl.size),
        &left_lbl,
        cap_col,
        1.0,
    );
    p.text_centered(lens_rect, &lens_txt, txt_col.fade(0.92), 1.0);
    p.text_centered(
        Rect::from_min_size(vec2(right_r.min.x + 10.0, right_r.min.y + 7.0), right_lbl.size),
        &right_lbl,
        cap_col,
        1.0,
    );

    if settings.show_overlay {
        // Visually mirror indicator scale smoothly inside the mini preview (0.78× .. 1.24× mini factor)
        let mini_s = (0.52 + 0.48 * ov_scale).clamp(0.78, 1.24);
        let is_top = settings.overlay_position.is_top();
        let horiz = match settings.overlay_position {
            OverlayPosition::TopLeft | OverlayPosition::BottomLeft => 0.30f32,
            OverlayPosition::TopRight | OverlayPosition::BottomRight => 0.70f32,
            _ => 0.50f32,
        };
        let ix = right_r.min.x + right_r.width() * horiz;
        let iy = if is_top {
            match settings.overlay_style {
                OverlayStyle::Notch => right_r.min.y + 11.0 * mini_s,
                OverlayStyle::EdgeBar => right_r.min.y + 34.0,
                _ => right_r.min.y + 45.0,
            }
        } else {
            match settings.overlay_style {
                OverlayStyle::Notch => right_r.max.y - 11.0 * mini_s,
                OverlayStyle::EdgeBar => right_r.max.y - 16.0,
                _ => right_r.max.y - 25.0,
            }
        };

        let ribbons: [(Color, f32, f32, f32); 5] = [
            (Color::hex(0xFF4270), 1.08, 0.00, -1.00),
            (Color::hex(0xFFCC29), 0.94, 0.72, -0.50),
            (Color::hex(0x2EF5AD), 1.00, 1.48, 0.00),
            (Color::hex(0x2EC2FF), 1.15, 2.24, 0.50),
            (Color::hex(0xAD4DFF), 0.88, 3.05, 1.00),
        ];

        let draw_prism_wave = |p: &mut rust_glass::Painter,
                               cx: f32,
                               cy: f32,
                               span_w: f32,
                               amp_h: f32,
                               stroke_w: f32| {
            let steps = 22usize;
            for &(col, fmul, poff, sdir) in &ribbons {
                let mut prev: Option<Vec2> = None;
                for s in 0..=steps {
                    let u = s as f32 / steps as f32;
                    let wx = u * 2.0 - 1.0;
                    let env = (1.0 - wx * wx * 0.94).max(0.0).powf(1.25);
                    let x = cx + wx * span_w * 0.5;
                    let y_off = ((wx * 3.6 * fmul - t * (3.2 + fmul * 0.7) + poff).sin() * 0.65
                        + sdir * 0.30 * (wx * 2.2 - t * 2.2 + poff).cos())
                        * amp_h
                        * env;
                    let pt = vec2(x, cy + y_off);
                    if let Some(p0) = prev {
                        p.line(p0, pt, stroke_w * 2.2, col.alpha(0.24 * env));
                        p.line(p0, pt, stroke_w, col.alpha(0.88 * env));
                    }
                    prev = Some(pt);
                }
            }
            let mut prev: Option<Vec2> = None;
            for s in 0..=steps {
                let u = s as f32 / steps as f32;
                let wx = u * 2.0 - 1.0;
                let env = (1.0 - wx * wx * 0.94).max(0.0).powf(1.3);
                let x = cx + wx * span_w * 0.5;
                let y_off = ((wx * 3.6 - t * 3.6).sin() * 0.48
                    + (wx * 7.2 + t * 2.6).cos() * 0.14)
                    * amp_h
                    * env;
                let pt = vec2(x, cy + y_off);
                if let Some(p0) = prev {
                    p.line(p0, pt, (stroke_w * 1.15).max(1.2), Color::WHITE.alpha(0.86 * env));
                }
                prev = Some(pt);
            }
        };

        let max_pw = (right_r.width() - 32.0).max(64.0);
        match settings.overlay_style {
            OverlayStyle::Pill => {
                let pw = (114.0 * mini_s).min(max_pw);
                let ph = (33.0 * mini_s).min(42.0);
                let pr = Rect::from_center_size(vec2(ix, iy), vec2(pw, ph));
                p.shadow(pr.expand(2.0), Corner::Capsule, 12.0, Color::BLACK.alpha(0.36));
                p.gradient(
                    pr,
                    Corner::Capsule,
                    Color::hex(0x0B0E16).alpha(0.80),
                    Color::hex(0x192030).alpha(0.58),
                    vec2(0.0, 1.0),
                );
                p.stroke(pr.expand(0.6), Corner::Capsule, 1.4, Color::hex(0x4CC9FF).alpha(0.24));
                p.stroke(pr, Corner::Capsule, 1.15, Color::WHITE.alpha(0.46));
                let sheen = Rect::from_center_size(
                    vec2(pr.center().x, pr.min.y + 3.0),
                    vec2((pr.width() - 24.0).max(16.0), 1.5),
                );
                p.fill(sheen, Corner::Capsule, Color::WHITE.alpha(0.34));
                draw_prism_wave(
                    &mut p,
                    pr.center().x,
                    pr.center().y,
                    (pr.width() - 22.0).max(20.0),
                    (9.0 * mini_s).min(13.0),
                    1.35,
                );
            }
            OverlayStyle::EdgeBar => {
                let pw = (114.0 * mini_s).min(max_pw);
                let ph = (12.0 * mini_s).clamp(9.0, 16.0);
                let pr = Rect::from_center_size(vec2(ix, iy), vec2(pw, ph));
                p.shadow(pr.expand(2.0), Corner::Capsule, 9.0, Color::BLACK.alpha(0.30));
                p.gradient(
                    pr,
                    Corner::Capsule,
                    Color::hex(0x0B0E16).alpha(0.82),
                    Color::hex(0x182030).alpha(0.64),
                    vec2(0.0, 1.0),
                );
                p.stroke(pr, Corner::Capsule, 1.0, Color::WHITE.alpha(0.38));
                draw_prism_wave(
                    &mut p,
                    pr.center().x,
                    pr.center().y,
                    (pr.width() - 16.0).max(20.0),
                    (3.2 * mini_s).min(5.0),
                    1.1,
                );
            }
            OverlayStyle::Notch => {
                let nw = (102.0 * mini_s).min(max_pw);
                let nh = (22.0 * mini_s).clamp(17.0, 29.0);
                let nr = if is_top {
                    Rect::from_min_size(vec2(ix - nw * 0.5, right_r.min.y), vec2(nw, nh))
                } else {
                    Rect::from_min_size(vec2(ix - nw * 0.5, right_r.max.y - nh), vec2(nw, nh))
                };
                let ear_bar = if is_top {
                    Rect::from_min_size(vec2(nr.min.x - 8.0, right_r.min.y), vec2(nw + 16.0, 6.0))
                } else {
                    Rect::from_min_size(vec2(nr.min.x - 8.0, right_r.max.y - 6.0), vec2(nw + 16.0, 6.0))
                };
                p.shadow(nr.expand(1.5), 10.0, 10.0, Color::BLACK.alpha(0.36));
                p.fill(ear_bar, 2.0, Color::hex(0x090C12).alpha(0.92));
                p.fill(nr, 10.0, Color::hex(0x090C12).alpha(0.92));
                let cap_flush = if is_top {
                    Rect::from_min_size(nr.min, vec2(nw, nh * 0.5))
                } else {
                    Rect::from_min_size(vec2(nr.min.x, nr.center().y), vec2(nw, nh * 0.5))
                };
                p.fill(cap_flush, 0.0, Color::hex(0x090C12).alpha(0.92));
                let rim_y = if is_top { nr.max.y - 1.2 } else { nr.min.y + 1.2 };
                p.line(
                    vec2(nr.min.x + 12.0, rim_y),
                    vec2(nr.max.x - 12.0, rim_y),
                    1.1,
                    Color::WHITE.alpha(0.38),
                );
                draw_prism_wave(
                    &mut p,
                    nr.center().x,
                    nr.center().y,
                    (nw - 20.0).max(20.0),
                    (6.2 * mini_s).min(9.0),
                    1.2,
                );
            }
            OverlayStyle::CompactOrb => {
                let pulse = 1.0 + 0.08 * (t * 3.8).sin();
                let d = (31.0 * mini_s * pulse).clamp(24.0, 42.0);
                let or = Rect::from_center_size(vec2(ix, iy), vec2(d, d));
                p.shadow(or.expand(4.0), Corner::Capsule, 14.0, Color::hex(0x2EC2FF).alpha(0.45));
                p.fill(or, Corner::Capsule, Color::hex(0x0F131B).alpha(0.84));
                p.stroke(or, Corner::Capsule, 1.4, Color::WHITE.alpha(0.44));
                let halo = Rect::from_center_size(vec2(ix, iy), vec2(d * 0.56, d * 0.56));
                p.stroke(halo, Corner::Capsule, 2.2, Color::hex(0x2EF5AD).alpha(0.70));
                let core = Rect::from_center_size(vec2(ix, iy), vec2(d * 0.30, d * 0.30));
                p.fill(core, Corner::Capsule, Color::WHITE.alpha(0.92));
            }
        }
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
        "Theme, color palette, floating indicator sizing, animation speed, Quick Note styling, and audio feedback.",
    );

    micro_section_label(ui, "Theme, Palette & History Layout");

    pref_row(ui, "Appearance mode", |ui| {
        let mut mode_idx = settings.theme_mode.index();
        if murmur_segment(ui, &mut mode_idx, &["System", "Dark", "Light"], 224.0) {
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
        if murmur_segment(ui, &mut hl_idx, &["Grid", "List", "Compact"], 224.0) {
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
            if murmur_segment(ui, &mut st_idx, &labels, 256.0) {
                settings.overlay_style = OverlayStyle::from_index(st_idx);
                *dirty = true;
            }
        }
        if murmur_toggle(ui, &mut settings.show_overlay) {
            *dirty = true;
        }
    });

    if settings.show_overlay {
        hairline(ui);
        pref_row(ui, "Indicator size", |ui| {
            fixed_width_label(
                ui,
                &format!("{:.0}%", settings.overlay_scale * 100.0),
                44.0,
                TextStyle::new(12.0).weight(Weight::Medium),
                ui.surface.secondary_color(),
            );
            if murmur_slider(ui, &mut settings.overlay_scale, 0.75..=1.50, 176.0, accent) {
                *slider_changed = true;
            }
            if (settings.overlay_scale - 1.0).abs() > 0.02
                && murmur_button_min_w(ui, "100%", MurmurBtn::Quiet, 54.0).clicked()
            {
                settings.overlay_scale = 1.0;
                *dirty = true;
            }
        });

        hairline(ui);
        pref_row_h(ui, 48.0, "Home position (drag to move per transcript)", |ui| {
            if position_anchor_picker(ui, &mut settings.overlay_position, dark_now) {
                *dirty = true;
            }
        });

        hairline(ui);
        pref_row(ui, "Hide indicator from screenshots & screen shares", |ui| {
            if murmur_toggle(ui, &mut settings.hide_overlay_from_screenshots) {
                *dirty = true;
            }
        });
    }

    ui.space(4.0);
    micro_section_label(ui, "Live Optical Preview & Motion");

    draw_live_appearance_preview(ui, settings, dark_now);

    // Side-by-side Frost & Stretch sliders directly beneath the live preview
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
                if murmur_slider(ui, &mut settings.glass_tint, 0.0..=1.0, sw, accent) {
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
                if murmur_slider(ui, &mut settings.liquidity, 0.0..=1.0, sw, sec) {
                    *slider_changed = true;
                }
            });
        }
    });

    hairline(ui);

    pref_row(ui, "Animation speed", |ui| {
        fixed_width_label(
            ui,
            &format!("{:.2}×", settings.animation_speed),
            44.0,
            TextStyle::new(12.0).weight(Weight::Medium),
            ui.surface.secondary_color(),
        );
        if murmur_slider(ui, &mut settings.animation_speed, 0.50..=2.00, 176.0, sec) {
            *slider_changed = true;
        }
        if (settings.animation_speed - 1.0).abs() > 0.03
            && murmur_button_min_w(ui, "1.0×", MurmurBtn::Quiet, 54.0).clicked()
        {
            settings.animation_speed = 1.0;
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Scales dashboard spring transitions and floating indicator waveform/morph motion (0.5× relaxed → 2.0× ultra-snappy).",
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
        if murmur_slider(
            ui,
            &mut settings.quick_note.opacity,
            0.68..=1.00,
            156.0,
            accent,
        ) {
            *slider_changed = true;
        }
        if murmur_button_min_w(ui, "Preview", MurmurBtn::Quiet, 72.0).clicked() {
            app.core.open_quick_note();
        }
    });

    hairline(ui);

    pref_row(ui, "Corner roundness", |ui| {
        let mut c_idx = settings.quick_note.corner_style.index();
        if murmur_segment(ui, &mut c_idx, &["Crisp", "Rounded", "Extra"], 224.0) {
            settings.quick_note.corner_style = QuickNoteCorner::from_index(c_idx);
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Editor text size", |ui| {
        let mut fs_idx = (settings.quick_note.font_size as usize).min(2);
        if murmur_segment(ui, &mut fs_idx, &["Compact", "Normal", "Large"], 224.0) {
            settings.quick_note.font_size = fs_idx as u8;
            *dirty = true;
        }
    });

    hairline(ui);

    pref_row(ui, "Keep Quick Note always on top", |ui| {
        if murmur_toggle(ui, &mut settings.quick_note.always_on_top) {
            *dirty = true;
        }
    });

    ui.space(4.0);
    micro_section_label(ui, "Audio Feedback");

    pref_row(ui, "Harmonic start & stop chimes", |ui| {
        if settings.sound_chimes {
            if murmur_slider(ui, &mut settings.sound_volume, 0.05..=1.0, 130.0, accent) {
                *slider_changed = true;
            }
            if murmur_button_min_w(ui, "Test", MurmurBtn::Quiet, 54.0).clicked() {
                app.core.sound.play_chime(true, settings.sound_volume);
            }
        }
        if murmur_toggle(ui, &mut settings.sound_chimes) {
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
        "100% local processing. Choose exactly what stays on disk and how long it is kept.",
    );

    micro_section_label(ui, "Local History & Audio");

    pref_row(ui, "Save transcription history", |ui| {
        if murmur_toggle(ui, &mut settings.save_history) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Stores transcripts in local SQLite for search, copy, and re-runs. Turn off for zero-trace mode.",
    );

    if settings.save_history {
        hairline(ui);
        pref_row(ui, "Save audio recordings", |ui| {
            let mut save_audio = matches!(settings.audio_storage, AudioStorageMode::CompactAdpcm);
            if murmur_toggle(ui, &mut save_audio) {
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
            "Off stores text only (~0.2 KB/item, zero audio files). On keeps 4:1 ADPCM clips (~480 KB/min).",
        );

        hairline(ui);
        pref_row(ui, "Auto-retention", |ui| {
            let labels: Vec<&str> = RetentionPolicy::presets()
                .iter()
                .map(|(_, l)| *l)
                .collect();
            let mut idx = settings.retention.preset_index();
            if murmur_picker(ui, &mut idx, &labels, 210.0) {
                settings.retention = RetentionPolicy::from_preset_index(idx);
                let _ = app.core.history.apply_retention(settings.retention);
                app.refresh_history();
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Unlimited keeps every recording. Any cleanup rule only removes unstarred entries — starred notes ALWAYS stay.",
        );

        hairline(ui);
        pref_row(ui, "Storage alert threshold", |ui| {
            const MB_OPTS: [u32; 5] = [0, 250, 500, 1024, 2048];
            let mut idx = MB_OPTS
                .iter()
                .position(|&m| m == settings.storage_warning_mb)
                .unwrap_or(2);
            if murmur_segment(ui, &mut idx, &["Off", "250 MB", "500 MB", "1 GB", "2 GB"], 292.0) {
                settings.storage_warning_mb = MB_OPTS[idx];
                app.storage_warning_dismissed = false;
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "When history + audio exceeds this size, Murmur recommends cleaning unstarred items older than 30 days.",
        );
    }

    ui.space(10.0);
    micro_section_label(ui, "Memory & Data Directory");

    pref_row(ui, "Idle RAM unload", |ui| {
        const MINS: [u32; 4] = [0, 5, 10, 30];
        let mut idx = MINS
            .iter()
            .position(|&m| m == settings.idle_unload_minutes)
            .unwrap_or(2);
        if murmur_segment(ui, &mut idx, &["Off", "5m", "10m", "30m"], 212.0) {
            settings.idle_unload_minutes = MINS[idx];
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Frees loaded speech model weights from RAM automatically after inactivity.",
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
        "All settings, models, and history stay inside Data\\ beside murmur.exe (portable)."
    } else {
        "Stored in %LOCALAPPDATA%\\Murmur\\Data so installer & WinGet upgrades preserve your data."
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
        "Windows sign-in startup, close/tray behavior, and SHA-256-verified Stable or Nightly updates.",
    );

    micro_section_label(ui, "Startup & Window Lifecycle");

    pref_row(ui, "Launch on Windows startup (in tray)", |ui| {
        if murmur_toggle(ui, &mut settings.launch_at_startup) {
            match startup::set_startup_enabled(settings.launch_at_startup) {
                Ok(()) => {
                    *dirty = true;
                    let msg = if settings.launch_at_startup {
                        "Murmur will launch silently in tray at startup"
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
        "Starts Murmur silently in the system tray at login so your shortcut is always ready (zero admin rights; also toggleable from the tray menu).",
    );

    hairline(ui);

    pref_row(ui, "Window close button (×)", |ui| {
        let mut close_idx = if settings.close_to_tray { 0 } else { 1 };
        if murmur_segment(
            ui,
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
        "Default click follows this preference. Hold Ctrl + Click × anytime to invert it (force Quit or Hide to Tray), press Ctrl+Q to quit, or open the top-right ⋯ menu.",
    );

    hairline(ui);

    pref_row(ui, "Start minimized in tray", |ui| {
        if murmur_toggle(ui, &mut settings.start_in_tray) {
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Also launch straight into the tray whenever you open Murmur manually.",
    );

    ui.space(10.0);
    micro_section_label(ui, "Updates");

    subtle_surface_id(ui, "sys-updates-card", vec2(14.0, 11.0), |ui| {
        ui.spacing = 6.0;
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
            ui.spacer();

            match upd_status {
                UpdateStatus::Available(av) => {
                    if !av.release_url.is_empty()
                        && murmur_button_min_w(ui, "Notes", MurmurBtn::Quiet, 64.0).clicked()
                    {
                        let _ = std::process::Command::new("cmd")
                            .args(["/C", "start", "", &av.release_url])
                            .spawn();
                    }
                    if murmur_button_min_w(ui, "Install Update", MurmurBtn::Primary, 138.0)
                        .clicked()
                    {
                        app.core.install_available_update(av.clone());
                    }
                }
                UpdateStatus::Checking => {
                    let _ = murmur_button_min_w(ui, "Checking...", MurmurBtn::Quiet, 138.0);
                }
                UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => {
                    let _ = murmur_button_min_w(ui, "Working...", MurmurBtn::Quiet, 138.0);
                }
                _ => {
                    if murmur_button_min_w(ui, "Check for Updates", MurmurBtn::Primary, 138.0)
                        .clicked()
                    {
                        app.core.check_for_updates(false, true);
                    }
                }
            }
        });

        let (status_line, status_col) = match upd_status {
            UpdateStatus::Idle => (
                "Verified against SHA256SUMS.txt on GitHub Releases before applying.".to_string(),
                ui.surface.secondary_color().fade(0.68),
            ),
            UpdateStatus::Checking => (
                "Checking github.com/anonyplus/Murmur releases...".to_string(),
                accent,
            ),
            UpdateStatus::UpToDate { checked_at } => (
                format!("You're up to date (checked at {checked_at})."),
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
                format!("SHA-256 verified — applying {tag} and restarting Murmur..."),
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
        if murmur_segment(ui, &mut idx, &["Stable", "Nightly"], 212.0) {
            settings.update_channel = UpdateChannel::from_index(idx);
            app.core.updater.reset_if_channel_changed();
            *dirty = true;
        }
    });
    setting_hint(
        ui,
        "Stable tracks tagged releases. Nightly delivers rolling daily builds from main.",
    );

    hairline(ui);

    pref_row(ui, "Auto-updates", |ui| {
        let mut idx = settings.auto_update_mode.index();
        if murmur_segment(ui, &mut idx, &["Off", "Notify", "Auto"], 212.0) {
            settings.auto_update_mode = AutoUpdateMode::from_index(idx);
            *dirty = true;
        }
    });
    let auto_hint = match settings.auto_update_mode {
        AutoUpdateMode::Off => "Manual checks only — zero background network calls.",
        AutoUpdateMode::Notify => "Quietly checks on launch and alerts you when an update is ready.",
        AutoUpdateMode::Auto => {
            "Checks on launch, verifies SHA-256, and applies automatically when idle."
        }
    };
    setting_hint(ui, auto_hint);
}
