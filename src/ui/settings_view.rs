//! Calm, Categorized Native Desktop Preferences — zero walls of toggles, zero candy icons.
//!
//! Organized into 4 balanced, zero-scroll sub-tabs (`Dictation` · `Appearance` · `Privacy` ·
//! `System`) inside a centered 780 px editorial column with quiet grouped surfaces, crisp
//! hairline separators, inline hints, and a permanently visible bottom utility bar.

use crate::audio;
use crate::portable::format_bytes;
use crate::settings::{
    ActivationMode, AudioStorageMode, AutoUpdateMode, OverlayPosition, PasteMethod,
    RetentionPolicy, UpdateChannel,
};
use crate::startup;
use crate::ui::{
    HostRequest, MurmurApp, fixed_width_label, hairline, micro_section_label, pref_row,
    subtle_surface,
};
use crate::updater::{BUILD_CHANNEL, UpdateStatus, current_build_label};
use rust_glass::prelude::*;
use std::sync::Arc;

fn setting_hint(ui: &mut Ui, text: &str) {
    ui.styled_text(
        text,
        TextStyle::new(11.0),
        ui.surface.secondary_color().fade(0.62),
    );
}

fn chip_badge(ui: &mut Ui, text: &str, tint: Color) {
    let style = TextStyle::new(10.5).weight(Weight::Semibold);
    let layout = ui.layout_text(text, &style);
    let rect = ui.allocate_fixed(vec2(layout.size.x + 14.0, 20.0));
    ui.painter().fill(rect, Corner::Capsule, tint.alpha(0.16));
    ui.painter()
        .stroke(rect, Corner::Capsule, 1.0, tint.alpha(0.32));
    ui.painter().text_centered(rect, &layout, tint, 1.0);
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

    // Centered comfortable reading column (max 780 px, never stretched awkwardly wide).
    let avail_w = ui.available_width();
    let col_w = avail_w.min(780.0);
    let side_pad = ((avail_w - col_w) * 0.5).max(0.0);

    ui.padded(vec2(side_pad, 0.0), |ui| {
        ui.spacing = 10.0;

        // 1. Minimal horizontal category bar
        ui.horizontal_centered(|ui| {
            ui.spacer();
            let sys_lbl = if has_update {
                "System · 1"
            } else {
                "System"
            };
            let tabs = ["Dictation", "Appearance", "Privacy", sys_lbl];
            let seg_w = if has_update { 428.0 } else { 408.0 };
            ui.add(Segmented::new(&mut app.settings_tab, &tabs).width(seg_w));
            ui.spacer();
        });

        // 2. Balanced zero-scroll category pane (2 quiet cards per tab)
        match app.settings_tab {
            0 => show_dictation_tab(app, ui, &mut settings, is_capturing, &mut dirty),
            1 => show_appearance_tab(app, ui, &mut settings, &mut dirty, &mut slider_changed),
            2 => show_privacy_tab(app, ui, &mut settings, total_data_bytes, &mut dirty),
            _ => show_system_tab(app, ui, &mut settings, &upd_status, &mut dirty),
        }

        // 3. Quiet bottom utility bar (always cleanly visible on every tab)
        ui.space(2.0);
        hairline(ui);
        ui.horizontal_centered(|ui| {
            ui.caption(&format!(
                "Murmur {} · 100% Local & Private",
                current_build_label()
            ));
            ui.spacer();
            if ui.add(Button::new("Hide to Tray").clear().small()).clicked() {
                app.window_visible = false;
                app.window_visible_atomic
                    .store(false, std::sync::atomic::Ordering::Release);
                ui.ctx.hide_window();
            }
            if ui
                .add(
                    Button::new("Quit Murmur")
                        .tinted(Color::hex(0xEF4444))
                        .small(),
                )
                .clicked()
            {
                app.push_host_request(HostRequest::Quit);
            }
        });
    });

    if dirty {
        *app.core.settings.lock() = settings;
        app.core.save_settings();
        app.sync_tray_menu_state();
    } else if slider_changed {
        *app.core.settings.lock() = settings;
        app.schedule_debounced_save(ui.ctx.time);
    }
}

fn show_dictation_tab(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    is_capturing: bool,
    dirty: &mut bool,
) {
    micro_section_label(ui, "Shortcut & Microphone");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Global shortcut", |ui| {
            let lbl = if is_capturing {
                "Press keys...".to_string()
            } else {
                settings.hotkey.clone()
            };
            if ui.add(Button::new(&lbl).prominent().small()).clicked()
                && !is_capturing
                && let Some(hk) = app.core.hotkeys()
            {
                let core = Arc::clone(&app.core);
                let hk_clone = Arc::clone(&hk);
                hk.capture_next_hotkey(Arc::new(move |captured| {
                    if let Some(combo) = captured {
                        match hk_clone.set_dictation_hotkey(&combo) {
                            Ok(()) => {
                                core.settings.lock().hotkey = combo.clone();
                                core.save_settings();
                                core.set_notice(format!("Hotkey updated to {combo}"), false);
                            }
                            Err(e) => core.set_notice(e.to_string(), true),
                        }
                    } else {
                        core.wake_ui();
                    }
                }));
            }
            for preset in ["Ctrl+Space", "Alt+Space", "F9"] {
                if preset != settings.hotkey
                    && ui.add(Button::new(preset).clear().small()).clicked()
                    && let Some(hk) = app.core.hotkeys()
                {
                    match hk.set_dictation_hotkey(preset) {
                        Ok(()) => {
                            settings.hotkey = preset.to_string();
                            *dirty = true;
                            ui.ctx.toast(Some(Icon::Check), format!("Hotkey: {preset}"));
                        }
                        Err(e) => ui.ctx.toast(Some(Icon::Warning), e.to_string()),
                    }
                }
            }
        });

        hairline(ui);

        pref_row(ui, "Trigger mode", |ui| {
            let mut idx = settings.activation_mode.index();
            if ui
                .add(Segmented::new(&mut idx, &["Smart", "Hold", "Toggle"]).width(220.0))
                .changed()
            {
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
                "Press {} once to start and press again (or click the pill) to stop & keep.",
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
            if ComboBox::new(&mut selected, &refs).width(300.0).show(ui) {
                settings.mic_device = if selected == 0 {
                    None
                } else {
                    Some(opts[selected].clone())
                };
                *dirty = true;
            }
            if ui.add(Button::new("↻").clear().small()).clicked() {
                app.mic_devices = audio::list_input_devices();
                ui.ctx.toast(Some(Icon::Check), "Refreshed microphones");
            }
        });
    });

    micro_section_label(ui, "Live Typing & Delivery");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Stream words live into textbox", |ui| {
            if ui
                .add(Toggle::new(&mut settings.live_stream_to_textbox))
                .changed()
            {
                settings.live_streaming_preview = settings.live_stream_to_textbox;
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Types words directly at your cursor while speaking, sealing safely if you type or switch windows.",
        );

        hairline(ui);

        pref_row(ui, "Fallback paste method", |ui| {
            let labels = ["Ctrl+V", "Ctrl+Shift+V", "Direct Unicode", "Clipboard Only"];
            let mut idx = settings.paste_method.index();
            if ComboBox::new(&mut idx, &labels).width(196.0).show(ui) {
                settings.paste_method = PasteMethod::from_index(idx);
                *dirty = true;
            }
        });

        hairline(ui);

        pref_row(ui, "Preserve clipboard", |ui| {
            if ui.add(Toggle::new(&mut settings.restore_clipboard)).changed() {
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Restores whatever text or image you had copied before dictation.",
        );
    });
}

fn show_appearance_tab(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    dirty: &mut bool,
    slider_changed: &mut bool,
) {
    micro_section_label(ui, "Floating Pill & Liquid Glass");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Floating Liquid Glass pill", |ui| {
            if settings.show_overlay {
                let mut idx = settings.overlay_position.index();
                if ui
                    .add(Segmented::new(&mut idx, &["Top", "Bottom"]).width(148.0))
                    .changed()
                {
                    settings.overlay_position = OverlayPosition::from_index(idx);
                    *dirty = true;
                }
            }
            if ui.add(Toggle::new(&mut settings.show_overlay)).changed() {
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Real-time voice-reactive refractive capsule anchored to the screen edge (0% idle CPU when hidden).",
        );

        hairline(ui);

        ui.horizontal_centered(|ui| {
            fixed_width_label(
                ui,
                &format!("Glass frost ({:.0}%)", settings.glass_tint * 100.0),
                180.0,
                TextStyle::new(13.0),
                ui.surface.text_color().fade(0.92),
            );
            ui.spacer();
            if ui
                .add(
                    Slider::new(&mut settings.glass_tint, 0.0..=1.0)
                        .width(220.0)
                        .tint(ui.ctx.theme.accent),
                )
                .changed()
            {
                *slider_changed = true;
            }
        });

        hairline(ui);

        ui.horizontal_centered(|ui| {
            fixed_width_label(
                ui,
                &format!("Liquid stretch ({:.0}%)", settings.liquidity * 100.0),
                180.0,
                TextStyle::new(13.0),
                ui.surface.text_color().fade(0.92),
            );
            ui.spacer();
            if ui
                .add(
                    Slider::new(&mut settings.liquidity, 0.0..=1.0)
                        .width(220.0)
                        .tint(Color::hex(0x818CF8)),
                )
                .changed()
            {
                *slider_changed = true;
            }
        });

        hairline(ui);

        pref_row(ui, "Reduce motion", |ui| {
            if ui.add(Toggle::new(&mut settings.reduce_motion)).changed() {
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Uses gentler, shorter transitions across tabs and controls.",
        );
    });

    micro_section_label(ui, "Sound Feedback");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Harmonic start & stop chimes", |ui| {
            if settings.sound_chimes && ui.add(Button::new("Test").clear().small()).clicked() {
                app.core.sound.play_chime(true, settings.sound_volume);
            }
            if ui.add(Toggle::new(&mut settings.sound_chimes)).changed() {
                *dirty = true;
            }
        });

        if settings.sound_chimes {
            hairline(ui);
            ui.horizontal_centered(|ui| {
                fixed_width_label(
                    ui,
                    &format!("Chime volume ({:.0}%)", settings.sound_volume * 100.0),
                    180.0,
                    TextStyle::new(13.0),
                    ui.surface.text_color().fade(0.92),
                );
                ui.spacer();
                if ui
                    .add(
                        Slider::new(&mut settings.sound_volume, 0.05..=1.0)
                            .width(220.0)
                            .tint(ui.ctx.theme.accent),
                    )
                    .changed()
                {
                    *slider_changed = true;
                }
            });
        }
    });
}

fn show_privacy_tab(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    total_data_bytes: u64,
    dirty: &mut bool,
) {
    micro_section_label(ui, "Local History & Audio");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Save transcription history", |ui| {
            if ui.add(Toggle::new(&mut settings.save_history)).changed() {
                *dirty = true;
            }
        });
        setting_hint(
            ui,
            "Stores transcripts locally in SQLite so you can search, copy, or re-run. Turn off for zero-trace dictation.",
        );

        if settings.save_history {
            hairline(ui);
            pref_row(ui, "Save audio recordings", |ui| {
                let mut save_audio =
                    matches!(settings.audio_storage, AudioStorageMode::CompactAdpcm);
                if ui.add(Toggle::new(&mut save_audio)).changed() {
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
                "Off stores transcript text only (~0.2 KB/item, zero audio files). On keeps compact 4:1 ADPCM clips (~480 KB/min).",
            );

            hairline(ui);
            pref_row(ui, "Auto-retention", |ui| {
                let labels: Vec<&str> = RetentionPolicy::presets()
                    .iter()
                    .map(|(_, l)| *l)
                    .collect();
                let mut idx = settings.retention.preset_index();
                if ComboBox::new(&mut idx, &labels).width(210.0).show(ui) {
                    settings.retention = RetentionPolicy::from_preset_index(idx);
                    let _ = app.core.history.apply_retention(settings.retention);
                    app.refresh_history();
                    *dirty = true;
                }
            });
            setting_hint(
                ui,
                "Automatically trims older unstarred items. Starred entries are always protected.",
            );
        }
    });

    micro_section_label(ui, "Memory & Data Directory");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Idle RAM unload", |ui| {
            const MINS: [u32; 4] = [0, 5, 10, 30];
            let mut idx = MINS
                .iter()
                .position(|&m| m == settings.idle_unload_minutes)
                .unwrap_or(2);
            if ui
                .add(Segmented::new(&mut idx, &["Off", "5m", "10m", "30m"]).width(210.0))
                .changed()
            {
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
            if ui.add(Button::new("Open Folder").clear().small()).clicked() {
                let _ = std::process::Command::new("explorer.exe")
                    .arg(&app.core.paths.data_dir)
                    .spawn();
            }
        });
        let loc_hint = if app.core.paths.is_portable {
            "All settings, models, and history stay inside Data\\ beside murmur.exe (portable)."
        } else {
            "Stored in %LOCALAPPDATA%\\Murmur\\Data so installer & WinGet upgrades keep your data."
        };
        setting_hint(ui, loc_hint);
    });
}

fn show_system_tab(
    app: &mut MurmurApp,
    ui: &mut Ui,
    settings: &mut crate::settings::AppSettings,
    upd_status: &UpdateStatus,
    dirty: &mut bool,
) {
    micro_section_label(ui, "Startup & Tray");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        pref_row(ui, "Launch at Windows sign-in", |ui| {
            if ui
                .add(Toggle::new(&mut settings.launch_at_startup))
                .changed()
            {
                match startup::set_startup_enabled(settings.launch_at_startup) {
                    Ok(()) => {
                        *dirty = true;
                        let msg = if settings.launch_at_startup {
                            "Murmur will launch silently in tray at sign-in"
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

        hairline(ui);

        pref_row(ui, "Close window to system tray", |ui| {
            if ui.add(Toggle::new(&mut settings.close_to_tray)).changed() {
                *dirty = true;
            }
        });

        hairline(ui);

        pref_row(ui, "Start minimized in tray", |ui| {
            if ui.add(Toggle::new(&mut settings.start_in_tray)).changed() {
                *dirty = true;
            }
        });
    });

    micro_section_label(ui, "Updates");
    subtle_surface(ui, vec2(16.0, 11.0), |ui| {
        ui.spacing = 7.0;

        ui.horizontal_centered(|ui| {
            ui.spacing = 8.0;
            ui.styled_text(
                &format!("Murmur {}", current_build_label()),
                TextStyle::new(14.5).weight(Weight::Semibold),
                ui.surface.text_color(),
            );
            let ch_tint = if BUILD_CHANNEL.eq_ignore_ascii_case("nightly") {
                Color::hex(0xA78BFA)
            } else {
                Color::hex(0x38BDF8)
            };
            let ch_label = if BUILD_CHANNEL.eq_ignore_ascii_case("nightly") {
                "Nightly"
            } else {
                "Stable"
            };
            chip_badge(ui, ch_label, ch_tint);
            chip_badge(
                ui,
                if app.core.paths.is_portable {
                    "Portable"
                } else {
                    "Installed"
                },
                Color::hex(0x34D399),
            );
            ui.spacer();

            match upd_status {
                UpdateStatus::Available(av) => {
                    if !av.release_url.is_empty()
                        && ui.add(Button::new("Release Notes").clear().small()).clicked()
                    {
                        let _ = std::process::Command::new("cmd")
                            .args(["/C", "start", "", &av.release_url])
                            .spawn();
                    }
                    if ui
                        .add(Button::new("Install Update").prominent().small())
                        .clicked()
                    {
                        app.core.install_available_update(av.clone());
                    }
                }
                UpdateStatus::Checking
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Installing { .. } => {
                    let _ = ui.add(Button::new("Working...").clear().small());
                }
                _ => {
                    if ui
                        .add(Button::new("Check for Updates").prominent().small())
                        .clicked()
                    {
                        app.core.check_for_updates(false);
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
                Color::hex(0x38BDF8),
            ),
            UpdateStatus::UpToDate { checked_at } => (
                format!("You're up to date (checked at {checked_at})."),
                Color::hex(0x34D399),
            ),
            UpdateStatus::Available(av) => (
                format!("Update ready: {} ({})", av.display_label, av.asset_name),
                Color::hex(0x38BDF8),
            ),
            UpdateStatus::Downloading { tag, progress } => (
                format!("Downloading {tag} ({:.0}%)...", progress * 100.0),
                Color::hex(0x38BDF8),
            ),
            UpdateStatus::Installing { tag } => (
                format!("SHA-256 verified — applying {tag} and restarting Murmur..."),
                Color::hex(0x34D399),
            ),
            UpdateStatus::Error(err) => (
                format!("Update check failed: {err}"),
                Color::hex(0xF87171),
            ),
        };
        ui.styled_text(&status_line, TextStyle::new(11.5), status_col);

        if let UpdateStatus::Downloading { progress, .. } = upd_status {
            let accent = ui.ctx.theme.accent;
            let bar_w = ui.available_width();
            let track = ui.allocate_fixed(vec2(bar_w, 5.0));
            let fill_w = (bar_w * progress.clamp(0.02, 1.0)).max(6.0);
            let fill = Rect::from_min_size(track.min, vec2(fill_w, 5.0));
            ui.painter()
                .fill(track, Corner::Capsule, Color::WHITE.alpha(0.10));
            ui.painter().fill(fill, Corner::Capsule, accent);
        }

        hairline(ui);

        pref_row(ui, "Release channel", |ui| {
            let mut idx = settings.update_channel.index();
            if ui
                .add(Segmented::new(&mut idx, &["Stable", "Nightly"]).width(210.0))
                .changed()
            {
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
            if ui
                .add(Segmented::new(&mut idx, &["Off", "Notify", "Auto"]).width(210.0))
                .changed()
            {
                settings.auto_update_mode = AutoUpdateMode::from_index(idx);
                *dirty = true;
            }
        });
        let auto_hint = match settings.auto_update_mode {
            AutoUpdateMode::Off => "Manual checks only — zero background network calls.",
            AutoUpdateMode::Notify => "Quietly checks on launch and alerts you when an update is ready.",
            AutoUpdateMode::Auto => "Checks on launch, verifies SHA-256, and applies automatically when idle.",
        };
        setting_hint(ui, auto_hint);
    });
}
