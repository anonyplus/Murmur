//! Clean 2-Column Native Desktop Preferences — zero candy icons, full-width microphone
//! dropdown, crystal-clear inline explanations for every non-obvious setting, and silky
//! fixed-width debounced `rust-glass` liquid sliders.

use crate::audio;
use crate::portable::format_bytes;
use crate::settings::{
    ActivationMode, AudioStorageMode, AutoUpdateMode, OverlayPosition, PasteMethod,
    RetentionPolicy, UpdateChannel,
};
use crate::startup;
use crate::ui::{
    MurmurApp, HostRequest, fixed_width_label, hairline, micro_section_label, pref_row,
};
use crate::updater::{UpdateStatus, current_build_label};
use rust_glass::prelude::*;
use std::sync::Arc;

fn setting_hint(ui: &mut Ui, text: &str) {
    ui.styled_text(
        text,
        TextStyle::new(10.8),
        ui.surface.secondary_color().fade(0.58),
    );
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

    let total_data_bytes = app.storage_stats.recordings_bytes
        + app.storage_stats.models_bytes
        + app.storage_stats.db_bytes;

    ui.grid(2, 28.0, |ui, col| {
        ui.spacing = 3.5;
        if col == 0 {
            // LEFT COLUMN: Dictation, Microphone & Delivery
            micro_section_label(ui, "Dictation & Shortcut");

            pref_row(ui, "Shortcut", |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing = 5.0;
                    let lbl = if is_capturing {
                        "Press keys...".to_string()
                    } else {
                        settings.hotkey.clone()
                    };
                    if ui.add(Button::new(&lbl).prominent().small()).clicked() && !is_capturing
                        && let Some(hk) = app.core.hotkeys() {
                            let core = Arc::clone(&app.core);
                            let hk_clone = Arc::clone(&hk);
                            hk.capture_next_hotkey(Arc::new(move |captured| {
                                if let Some(combo) = captured {
                                    match hk_clone.set_dictation_hotkey(&combo) {
                                        Ok(()) => {
                                            core.settings.lock().hotkey = combo.clone();
                                            core.save_settings();
                                            core.set_notice(
                                                format!("Hotkey updated to {combo}"),
                                                false,
                                            );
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
                            && let Some(hk) = app.core.hotkeys() {
                                match hk.set_dictation_hotkey(preset) {
                                    Ok(()) => {
                                        settings.hotkey = preset.to_string();
                                        dirty = true;
                                        ui.ctx.toast(
                                            Some(Icon::Check),
                                            format!("Hotkey: {preset}"),
                                        );
                                    }
                                    Err(e) => ui.ctx.toast(Some(Icon::Warning), e.to_string()),
                                }
                            }
                    }
                });
            });

            pref_row(ui, "Trigger Mode", |ui| {
                let mut idx = settings.activation_mode.index();
                if ui
                    .add(Segmented::new(&mut idx, &["Smart", "Hold", "Toggle"]).width(210.0))
                    .changed()
                {
                    settings.activation_mode = ActivationMode::from_index(idx);
                    dirty = true;
                }
            });

            let mode_hint = match settings.activation_mode {
                ActivationMode::HoldOrToggle => format!(
                    "Tap {} to start & tap again to stop — or hold >0.55s & release. Clicking the pill also stops & keeps.",
                    settings.hotkey
                ),
                ActivationMode::PushToTalk => format!(
                    "Hold {} while speaking and release to Stop & Keep.",
                    settings.hotkey
                ),
                ActivationMode::Toggle => format!(
                    "Press {} once to start, press {} again (or click pill) to Stop & Keep.",
                    settings.hotkey, settings.hotkey
                ),
            };
            setting_hint(ui, &mode_hint);

            hairline(ui);

            // Wide Microphone selector so full Windows device names never clip!
            pref_row(ui, "Mic", |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing = 6.0;
                    let mut opts: Vec<String> = vec!["System Default".into()];
                    opts.extend(app.mic_devices.iter().cloned());
                    let refs: Vec<&str> = opts.iter().map(|s| s.as_str()).collect();
                    let mut selected = settings
                        .mic_device
                        .as_deref()
                        .and_then(|name| opts.iter().position(|o| o == name))
                        .unwrap_or(0);
                    if ComboBox::new(&mut selected, &refs).width(276.0).show(ui) {
                        settings.mic_device = if selected == 0 {
                            None
                        } else {
                            Some(opts[selected].clone())
                        };
                        dirty = true;
                    }
                    if ui.add(Button::new("↻").clear().small()).clicked() {
                        app.mic_devices = audio::list_input_devices();
                        ui.ctx.toast(Some(Icon::Check), "Refreshed microphones");
                    }
                });
            });

            pref_row(ui, "Stream words live into textbox", |ui| {
                if ui
                    .add(Toggle::new(&mut settings.live_stream_to_textbox))
                    .changed()
                {
                    settings.live_streaming_preview = settings.live_stream_to_textbox;
                    dirty = true;
                }
            });
            setting_hint(
                ui,
                "Types recognized words straight at your cursor while speaking, then polishes on stop.",
            );

            ui.space(3.0);
            micro_section_label(ui, "Delivery & Chimes");

            pref_row(ui, "Fallback paste", |ui| {
                let labels = ["Ctrl+V", "Ctrl+Shift+V", "Direct Unicode", "Clipboard Only"];
                let mut idx = settings.paste_method.index();
                if ComboBox::new(&mut idx, &labels).width(174.0).show(ui) {
                    settings.paste_method = PasteMethod::from_index(idx);
                    dirty = true;
                }
            });

            pref_row(ui, "Preserve clipboard", |ui| {
                if ui.add(Toggle::new(&mut settings.restore_clipboard)).changed() {
                    dirty = true;
                }
            });
            setting_hint(
                ui,
                "Restores whatever text or screenshot you had copied before dictation.",
            );

            pref_row(ui, "Harmonic chimes", |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing = 8.0;
                    if ui.add(Toggle::new(&mut settings.sound_chimes)).changed() {
                        dirty = true;
                    }
                    if settings.sound_chimes
                        && ui.add(Button::new("Test").clear().small()).clicked()
                    {
                        app.core.sound.play_chime(true, settings.sound_volume);
                    }
                });
            });

            if settings.sound_chimes {
                ui.horizontal_centered(|ui| {
                    fixed_width_label(
                        ui,
                        &format!("Chime volume ({:.0}%)", settings.sound_volume * 100.0),
                        164.0,
                        TextStyle::new(13.0),
                        ui.surface.text_color().fade(0.92),
                    );
                    ui.spacer();
                    if ui
                        .add(
                            Slider::new(&mut settings.sound_volume, 0.05..=1.0)
                                .width(150.0)
                                .tint(ui.ctx.theme.accent),
                        )
                        .changed()
                    {
                        slider_changed = true;
                    }
                });
            }

            ui.space(2.0);
            micro_section_label(ui, "Startup & Updates");

            pref_row(ui, "Launch at Windows sign-in", |ui| {
                if ui.add(Toggle::new(&mut settings.launch_at_startup)).changed() {
                    match startup::set_startup_enabled(settings.launch_at_startup) {
                        Ok(()) => {
                            dirty = true;
                            let msg = if settings.launch_at_startup {
                                "Will launch silently in tray at sign-in"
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

            pref_row(ui, "Release channel", |ui| {
                let mut idx = settings.update_channel.index();
                if ui
                    .add(Segmented::new(&mut idx, &["Stable", "Nightly"]).width(174.0))
                    .changed()
                {
                    settings.update_channel = UpdateChannel::from_index(idx);
                    app.core.updater.reset_if_channel_changed();
                    dirty = true;
                }
            });

            pref_row(ui, "Auto-updates", |ui| {
                let mut idx = settings.auto_update_mode.index();
                if ui
                    .add(Segmented::new(&mut idx, &["Off", "Notify", "Auto"]).width(174.0))
                    .changed()
                {
                    settings.auto_update_mode = AutoUpdateMode::from_index(idx);
                    dirty = true;
                }
            });

            let upd_status = app.core.updater.status();
            let build_lbl = current_build_label();
            let status_text = match &upd_status {
                UpdateStatus::Idle => format!("{build_lbl} · ready"),
                UpdateStatus::Checking => format!("{build_lbl} · checking..."),
                UpdateStatus::UpToDate { checked_at } => {
                    format!("{build_lbl} · up to date ({checked_at})")
                }
                UpdateStatus::Available(av) => format!("Ready: {}", av.display_label),
                UpdateStatus::Downloading { tag, progress } => {
                    format!("Downloading {tag} ({:.0}%)", progress * 100.0)
                }
                UpdateStatus::Installing { tag } => format!("Installing {tag}..."),
                UpdateStatus::Error(err) => format!("Check failed: {err}"),
            };
            pref_row(ui, &status_text, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing = 6.0;
                    match &upd_status {
                        UpdateStatus::Available(av) => {
                            if !av.release_url.is_empty()
                                && ui.add(Button::new("Notes").clear().small()).clicked()
                            {
                                let _ = std::process::Command::new("cmd")
                                    .args(["/C", "start", "", &av.release_url])
                                    .spawn();
                            }
                            if ui.add(Button::new("Install").prominent().small()).clicked() {
                                app.core.install_available_update(av.clone());
                            }
                        }
                        UpdateStatus::Checking
                        | UpdateStatus::Downloading { .. }
                        | UpdateStatus::Installing { .. } => {
                            let _ = ui.add(Button::new("Working...").clear().small());
                        }
                        _ => {
                            if ui.add(Button::new("Check").clear().small()).clicked() {
                                app.core.check_for_updates(false);
                            }
                        }
                    }
                });
            });
        } else {
            // RIGHT COLUMN: Storage, Privacy, Memory, Overlay & Liquid Glass
            micro_section_label(ui, "Storage & Privacy");

            pref_row(ui, "Save history", |ui| {
                if ui.add(Toggle::new(&mut settings.save_history)).changed() {
                    dirty = true;
                }
            });
            setting_hint(
                ui,
                "Stores transcripts locally. Turn off for zero-trace mode.",
            );

            if settings.save_history {
                pref_row(ui, "Save audio recordings", |ui| {
                    let mut save_audio =
                        matches!(settings.audio_storage, AudioStorageMode::CompactAdpcm);
                    if ui.add(Toggle::new(&mut save_audio)).changed() {
                        settings.audio_storage = if save_audio {
                            AudioStorageMode::CompactAdpcm
                        } else {
                            AudioStorageMode::TextOnly
                        };
                        dirty = true;
                    }
                });
                setting_hint(
                    ui,
                    "Off saves text only (~0.2 KB/item). On keeps compact 4:1 ADPCM clips.",
                );

                pref_row(ui, "Auto-retention", |ui| {
                    let labels: Vec<&str> = RetentionPolicy::presets()
                        .iter()
                        .map(|(_, l)| *l)
                        .collect();
                    let mut idx = settings.retention.preset_index();
                    if ComboBox::new(&mut idx, &labels).width(176.0).show(ui) {
                        settings.retention = RetentionPolicy::from_preset_index(idx);
                        let _ = app.core.history.apply_retention(settings.retention);
                        app.refresh_history();
                        dirty = true;
                    }
                });
            }

            pref_row(ui, "Idle RAM unload", |ui| {
                const MINS: [u32; 4] = [0, 5, 10, 30];
                let mut idx = MINS
                    .iter()
                    .position(|&m| m == settings.idle_unload_minutes)
                    .unwrap_or(2);
                if ui
                    .add(Segmented::new(&mut idx, &["Off", "5m", "10m", "30m"]).width(176.0))
                    .changed()
                {
                    settings.idle_unload_minutes = MINS[idx];
                    dirty = true;
                }
            });
            setting_hint(
                ui,
                "Automatically frees loaded speech models from RAM after inactivity.",
            );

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

            ui.space(3.0);
            micro_section_label(ui, "Overlay, Glass & Tray");

            pref_row(ui, "Floating Liquid Glass pill", |ui| {
                if ui.add(Toggle::new(&mut settings.show_overlay)).changed() {
                    dirty = true;
                }
            });

            if settings.show_overlay {
                pref_row(ui, "Pill edge anchor", |ui| {
                    let mut idx = settings.overlay_position.index();
                    if ui
                        .add(Segmented::new(&mut idx, &["Top", "Bottom"]).width(156.0))
                        .changed()
                    {
                        settings.overlay_position = OverlayPosition::from_index(idx);
                        dirty = true;
                    }
                });
            }

            ui.horizontal_centered(|ui| {
                fixed_width_label(
                    ui,
                    &format!("Glass frost ({:.0}%)", settings.glass_tint * 100.0),
                    156.0,
                    TextStyle::new(13.0),
                    ui.surface.text_color().fade(0.92),
                );
                ui.spacer();
                if ui
                    .add(
                        Slider::new(&mut settings.glass_tint, 0.0..=1.0)
                            .width(150.0)
                            .tint(ui.ctx.theme.accent),
                    )
                    .changed()
                {
                    slider_changed = true;
                }
            });

            ui.horizontal_centered(|ui| {
                fixed_width_label(
                    ui,
                    &format!("Liquid stretch ({:.0}%)", settings.liquidity * 100.0),
                    156.0,
                    TextStyle::new(13.0),
                    ui.surface.text_color().fade(0.92),
                );
                ui.spacer();
                if ui
                    .add(
                        Slider::new(&mut settings.liquidity, 0.0..=1.0)
                            .width(150.0)
                            .tint(Color::hex(0x818CF8)),
                    )
                    .changed()
                {
                    slider_changed = true;
                }
            });

            pref_row(ui, "Close to tray", |ui| {
                if ui.add(Toggle::new(&mut settings.close_to_tray)).changed() {
                    dirty = true;
                }
            });

            pref_row(ui, "Start minimized in tray", |ui| {
                if ui.add(Toggle::new(&mut settings.start_in_tray)).changed() {
                    dirty = true;
                }
            });

            pref_row(ui, "Reduce motion", |ui| {
                if ui.add(Toggle::new(&mut settings.reduce_motion)).changed() {
                    dirty = true;
                }
            });
        }
    });

    ui.space(4.0);
    hairline(ui);
    ui.horizontal_centered(|ui| {
        ui.caption("Murmur · 100% Local & Private");
        ui.spacer();
        if ui.add(Button::new("Hide to Tray").clear().small()).clicked() {
            app.window_visible = false;
            app.window_visible_atomic
                .store(false, std::sync::atomic::Ordering::Release);
            ui.ctx.hide_window();
        }
        if ui
            .add(Button::new("Quit Murmur").tinted(Color::hex(0xEF4444)).small())
            .clicked()
        {
            app.push_host_request(HostRequest::Quit);
        }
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
