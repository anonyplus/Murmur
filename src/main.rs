//! Murmur — Pure-Rust Local Windows Liquid Glass Dictation Studio.
//!
//! Combines a frameless Windows 11 native `MasterKPG/rust-glass` GPU Liquid Glass dashboard
//! (`Quality::Full`, horizontal gliding glass top-nav pill, zero scrollbars), native
//! `dkaraush/tinyasr` (AVX2 live streaming + Silero VAD + TinyLID auto language detection +
//! `ContextGraph` hotwords), Pareto-optimal AVX2 `transcribe-cpp` GGUF engines, anchored
//! concurrent-edit-safe live Unicode textbox streaming (`LiveTyper`), and a real-time 60 FPS
//! DXGI-refracting budding white-to-rainbow Liquid Glass top pill.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod catalog;
mod coordinator;
mod engine;
mod history;
mod hotkey;
mod live_typer;
mod overlay;
mod paste;
mod pill_capture;
mod portable;
mod settings;
mod startup;
mod storage_audio;
mod tray;
mod ui;
mod updater;
mod vocab;

use crate::coordinator::AppCore;
use crate::hotkey::{GlobalHotkeyService, HotkeyAction, PassiveInputEvent};
use crate::portable::PortablePaths;
use crate::tray::{TrayStatus, render_orb_rgba};
use crate::ui::{MurmurApp, HostRequest, Page};
use rust_glass::{Color, Options, WindowIcon};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

struct FileLogger {
    file: parking_lot::Mutex<std::fs::File>,
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let mut f = self.file.lock();
        let _ = writeln!(
            f,
            "[{} {:5}] {}",
            chrono::Local::now().format("%H:%M:%S"),
            record.level(),
            record.args()
        );
    }

    fn flush(&self) {
        let _ = self.file.lock().flush();
    }
}

fn init_logging(paths: &PortablePaths) {
    let log_file = paths.logs_dir.join("murmur.log");
    if log_file.metadata().map(|m| m.len() > 2 * 1024 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&log_file, paths.logs_dir.join("murmur.prev.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_file) {
        let logger = Box::new(FileLogger {
            file: parking_lot::Mutex::new(file),
        });
        let _ = log::set_boxed_logger(logger);
        log::set_max_level(log::LevelFilter::Info);
    }
}

fn main() {
    // Set Per-Monitor V2 DPI awareness BEFORE creating ANY Win32 window (including the
    // background floating pill overlay!) so coordinates are exact physical pixels at all DPIs.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    #[cfg(windows)]
    if std::env::var_os("WGPU_BACKEND").is_none() {
        unsafe { std::env::set_var("WGPU_BACKEND", "dx12") };
    }

    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Murmur {}", updater::current_build_label());
        return;
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Murmur {} — Pure-Rust Local Liquid Glass Dictation Studio\n\n\
             USAGE:\n  murmur [FLAGS]\n\n\
             FLAGS:\n  --minimized, --tray      Start silently in the system tray\n  \
             --portable               Force portable Data/ directory beside the executable\n  \
             --verify-engines [FILE]  Run non-interactive local ASR smoke test\n  \
             --capture [DIR]          Render headless GPU captures of all dashboard views\n  \
             --capture-demo [DIR]     Render headless captures using clean synthetic demo data\n  \
             -V, --version            Print version information\n  \
             -h, --help               Print this help message",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }

    let force_portable = args.iter().any(|a| a == "--portable");

    if let Some(pos) = args.iter().position(|a| a == "--verify-engines") {
        let report_path = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("verify_engines.txt"));
        if let Err(e) = run_engine_verification(&report_path) {
            let _ = std::fs::write(&report_path, format!("ERROR: {e}\n"));
            std::process::exit(1);
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--capture" || a == "--capture-demo") {
        let demo_mode = args[pos] == "--capture-demo";
        let out_dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("captures"));
        if let Err(e) = run_headless_capture(&out_dir, demo_mode) {
            eprintln!("Capture failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(windows)]
    let single_guard = match portable::SingleInstanceGuard::acquire() {
        Some(g) => g,
        None => return,
    };

    let paths = PortablePaths::discover_with_portable_override(force_portable)
        .expect("Data directory initialization failed");
    init_logging(&paths);
    log::info!(
        "Murmur {} starting (data dir: {})",
        env!("CARGO_PKG_VERSION"),
        paths.data_dir.display()
    );

    let core = AppCore::new(paths).expect("AppCore init failed");

    let initial_hotkey = core.settings.lock().hotkey.clone();
    let hk_core = Arc::clone(&core);
    let passive_core = Arc::clone(&core);
    match GlobalHotkeyService::start(
        &initial_hotkey,
        Arc::new(move |action| match action {
            HotkeyAction::DictationPressed(at) => hk_core.handle_hotkey_pressed(at),
            HotkeyAction::DictationReleased(at) => hk_core.handle_hotkey_released(at),
            HotkeyAction::CancelPressed => hk_core.cancel_active("Discarded (Esc)"),
        }),
        Arc::new(move |ev| match ev {
            PassiveInputEvent::ScreenshotTriggered => {
                passive_core.notify_screenshot_triggered();
            }
            PassiveInputEvent::UserManualEdit {
                ended_with_whitespace,
                is_mouse_click,
            } => {
                passive_core.notify_user_manual_edit(ended_with_whitespace, is_mouse_click);
            }
        }),
    ) {
        Ok(hk) => core.attach_hotkeys(Arc::new(hk)),
        Err(e) => log::error!("Global hotkey service error: {e}"),
    }

    let start_hidden = args.iter().any(|a| a == "--minimized" || a == "--tray")
        || core.settings.lock().start_in_tray;

    let app = MurmurApp::new(Arc::clone(&core), true, !start_hidden);

    #[cfg(windows)]
    {
        let q = Arc::clone(&app.host_queue);
        let wk = Arc::clone(&app.waker_slot);
        let hwnd_slot = Arc::clone(&core.main_hwnd);
        single_guard.spawn_wake_listener(move || {
            log::info!("Second instance wake received -> showing Murmur dashboard");
            q.lock().push_back(HostRequest::ShowWindow);
            crate::tray::force_show_main_window(
                hwnd_slot.load(std::sync::atomic::Ordering::Acquire),
            );
            if let Some(ref w) = *wk.lock() {
                w.wake();
            }
        });
    }

    let icon_rgba = render_orb_rgba(64, TrayStatus::Idle);
    let options = Options {
        title: "Murmur".into(),
        size: (960.0, 660.0),
        min_size: Some((820.0, 540.0)),
        vsync: true,
        low_power: true,
        visible: !start_hidden,
        icon: Some(WindowIcon {
            width: 64,
            height: 64,
            rgba: icon_rgba,
        }),
        title_bar_follows_theme: true,
        title_bar_colors: Some([Color::hex(0xF4F0E9), Color::hex(0x0B0A0C)]),
    };

    if let Err(e) = rust_glass::run(options, app) {
        log::error!("rust-glass exited with error: {e}");
    }
}

/// Verify TinyASR live streaming (feeding an existing WAV chunk-by-chunk if present),
/// TinyLID, and transcribe-cpp AVX2 backend without printing any private transcript content.
fn run_engine_verification(report_path: &PathBuf) -> anyhow::Result<()> {
    let paths = PortablePaths::discover()?;
    let core = AppCore::new_with_overlay(paths.clone(), false)?;
    let mut lines = Vec::new();
    lines.push(format!("Data dir: {}", paths.data_dir.display()));

    engine::gguf_engine::ensure_backends_initialized();
    let devs = transcribe_cpp::device_count();
    lines.push(format!("transcribe-cpp backends: {devs} device(s)"));

    let t0 = std::time::Instant::now();
    let en = core.engines.ensure_tiny("tinyasr-en")?;
    lines.push(format!(
        "tinyasr-en loaded in {} ms (langs={:?})",
        t0.elapsed().as_millis(),
        en.models.langs()
    ));

    let t1 = std::time::Instant::now();
    let lid = core.engines.ensure_lid()?;
    lines.push(format!("TinyLID loaded in {} ms", t1.elapsed().as_millis()));

    if let Ok(entries) = std::fs::read_dir(&paths.recordings_dir)
        && let Some(wav) = entries
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("wav"))
        {
            let (pcm, sr) = storage_audio::read_wav_to_f32(&wav)?;
            let vocab = core.settings.lock().vocab.clone();
            let mut sess = en.start_stream("en", &vocab)?;
            let ts = std::time::Instant::now();
            let mut live_updates = 0u32;
            let mut first_update_ms: Option<u128> = None;
            let mut max_live_chars = 0usize;
            for (ci, chunk) in pcm.chunks(2560).enumerate() {
                if let Some((c, t)) = sess.push(chunk) {
                    let combined = live_typer::combine_live_text(&c, &t);
                    if !combined.is_empty() {
                        live_updates += 1;
                        max_live_chars = max_live_chars.max(combined.chars().count());
                        if first_update_ms.is_none() {
                            first_update_ms = Some((ci as u128 + 1) * 160);
                        }
                    }
                }
            }
            let finished = sess.finish();
            let lid_res = lid.detect(&pcm, &["en", "ar"]);
            lines.push(format!(
                "LIVE STREAM TEST on real WAV ({:.1}s @ {}Hz): updates={}, first_word_at_audio={}ms, max_live_chars={}, finish_chars={}, compute={}ms, lid={:?}",
                pcm.len() as f32 / sr.max(1) as f32,
                sr,
                live_updates,
                first_update_ms.unwrap_or(0),
                max_live_chars,
                finished.chars().count(),
                ts.elapsed().as_millis(),
                lid_res
            ));
        }

    std::fs::write(report_path, lines.join("\n") + "\n")?;
    Ok(())
}

/// Headless GPU render capture of ALL 4 redesigned frameless views (Dark + Light)
/// plus the themed Liquid Glass tray menus and 4 stages of the budding pill.
/// When `demo_mode` is true, renders strictly with synthetic open-source demo entries
/// (zero personal user transcripts!) for clean public GitHub README screenshots!
fn run_headless_capture(out_dir: &PathBuf, demo_mode: bool) -> anyhow::Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let paths = if demo_mode {
        let demo_root = out_dir.join("_demo_data");
        let _ = std::fs::remove_dir_all(&demo_root);
        PortablePaths::from_data_dir(demo_root.clone(), demo_root)?
    } else {
        PortablePaths::discover()?
    };
    let core = AppCore::new_with_overlay(paths, false)?;
    if demo_mode {
        let samples = [
            (
                "Ship the release build with AVX2 dynamic backends, update the WinGet manifest SHA-256, and verify silent installation on a clean Windows 11 VM.",
                "parakeet-unified-en-0.6b",
                "en",
                7400u32,
                190u32,
                true,
            ),
            (
                "السلام عليكم ورحمة الله، تجربة الإملاء الصوتي المباشر باللغة العربية مع التبديل التلقائي الفوري بين اللغات بدون إنترنت.",
                "tinyasr-ar",
                "ar",
                6200,
                140,
                true,
            ),
            (
                "Can you check why the Kubernetes ingress controller returned 502 after we bumped PostgreSQL connection pooling in staging?",
                "tinyasr-en",
                "en",
                5800,
                115,
                false,
            ),
            (
                "Quick reminder for tomorrow's design review: compare Q4_K_M vs Q8_0 accuracy on multilingual meetings and test Canary translate-to-English mode.",
                "canary-180m-flash",
                "en",
                8100,
                280,
                false,
            ),
            (
                "Notes from architecture sync: keep all platform-specific hooks isolated behind clean traits so Linux X11 and Wayland PRs can slot in without touching the core state machine.",
                "cohere-transcribe-2.0-nano",
                "en",
                9400,
                310,
                false,
            ),
            (
                "Add a custom Engineering Vocabulary Pack with GraphQL, Rust, Cargo, and kubectl replacements so technical terms never get misspelled during live dictation.",
                "tinyasr-en",
                "en",
                6900,
                130,
                false,
            ),
        ];
        for (txt, model, lang, dur, lat, star) in samples {
            if let Ok(entry) = core.history.insert(
                txt,
                model,
                lang,
                dur,
                lat,
                &[],
                settings::AudioStorageMode::TextOnly,
                settings::RetentionPolicy::KeepForever,
            )
                && star {
                    let _ = core.history.toggle_star(entry.id);
                }
        }
        let mut s = core.settings.lock();
        s.vocab.packs.push(vocab::STARTER_TEMPLATES[0].instantiate());
        s.vocab.replacements = vec![
            vocab::ReplacementRule {
                spoken: "cube control".into(),
                written: "kubectl".into(),
            },
            vocab::ReplacementRule {
                spoken: "post gres".into(),
                written: "PostgreSQL".into(),
            },
            vocab::ReplacementRule {
                spoken: "graph q l".into(),
                written: "GraphQL".into(),
            },
            vocab::ReplacementRule {
                spoken: "mur mer".into(),
                written: "Murmur".into(),
            },
        ];
    }
    let mut app = MurmurApp::new(core, false, true);

    let (pw, ph) = (1440u32, 990u32);
    let mut headless = rust_glass::headless::Headless::new(pw, ph, 1.5)
        .map_err(|e| anyhow::anyhow!("Headless GPU init failed: {e}"))?;

    // Dark Mode — all 4 views
    {
        let mut s = app.core.settings.lock();
        s.dark_mode = true;
        s.glass_tint = 0.28;
        s.liquidity = 0.78;
    }
    for (page, name) in [
        (Page::History, "history_dark.bmp"),
        (Page::Models, "models_dark.bmp"),
        (Page::Vocabulary, "vocab_dark.bmp"),
        (Page::Settings, "settings_dark.bmp"),
    ] {
        app.page = page;
        headless.settle(&mut app, 0.7);
        write_rgba_as_bmp(&out_dir.join(name), pw, ph, &headless.pixels())?;
    }

    // Capture all remaining Settings sub-tabs (Appearance, Privacy, Updates)
    app.page = Page::Settings;
    for (tab_idx, fname) in [
        (1usize, "settings_appearance_dark.bmp"),
        (2usize, "settings_privacy_dark.bmp"),
        (3usize, "settings_updates_dark.bmp"),
    ] {
        app.settings_tab = tab_idx;
        headless.settle(&mut app, 0.7);
        write_rgba_as_bmp(&out_dir.join(fname), pw, ph, &headless.pixels())?;
    }
    app.settings_tab = 0;

    // Also capture Models page with NVIDIA Canary & Parakeet expanded to verify GGUF family options!
    app.page = Page::Models;
    app.family_expanded[catalog::ModelFamily::Parakeet.index()] = Some(true);
    app.family_expanded[catalog::ModelFamily::Canary.index()] = Some(true);
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("models_expanded_dark.bmp"), pw, ph, &headless.pixels())?;

    // Light Mode — History Bento Grid (Studio Amber · Warm Alabaster)
    {
        let mut s = app.core.settings.lock();
        s.dark_mode = false;
        s.color_theme = settings::ColorTheme::StudioAmber;
        s.glass_tint = 0.28;
    }
    app.page = Page::History;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("history_light.bmp"), pw, ph, &headless.pixels())?;

    // Second Studio Palette: Mineral Jade (Dark Carbon Slate + Light Porcelain Mist + Appearance pane)
    {
        let mut s = app.core.settings.lock();
        s.dark_mode = true;
        s.color_theme = settings::ColorTheme::MineralJade;
        s.glass_tint = 0.28;
    }
    app.page = Page::History;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("history_jade_dark.bmp"), pw, ph, &headless.pixels())?;

    app.page = Page::Settings;
    app.settings_tab = 1;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(
        &out_dir.join("settings_appearance_jade_dark.bmp"),
        pw,
        ph,
        &headless.pixels(),
    )?;

    {
        let mut s = app.core.settings.lock();
        s.dark_mode = false;
        s.color_theme = settings::ColorTheme::MineralJade;
    }
    app.page = Page::History;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("history_jade_light.bmp"), pw, ph, &headless.pixels())?;

    // Models page showcasing Bring Your Own Model (Custom Local Models expanded!)
    {
        let mut s = app.core.settings.lock();
        s.dark_mode = true;
        s.color_theme = settings::ColorTheme::StudioAmber;
        if demo_mode {
            let demo_custom_dir = app.core.paths.models_dir.join("custom");
            let _ = std::fs::create_dir_all(&demo_custom_dir);
            let demo_file = demo_custom_dir.join("whisper-large-v3-q5.gguf");
            let _ = std::fs::write(&demo_file, vec![0u8; 512 * 1024]);
            s.custom_models.push(settings::CustomModelEntry {
                id: "custom:whisper-large-v3-q5".into(),
                name: "whisper-large-v3-q5".into(),
                path: demo_file.to_string_lossy().to_string(),
                default_lang: "auto".into(),
            });
            s.active_model_id = "custom:whisper-large-v3-q5".into();
        }
    }
    app.page = Page::Models;
    app.family_expanded = [Some(false); 7];
    app.custom_models_expanded = Some(true);
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("models_custom_dark.bmp"), pw, ph, &headless.pixels())?;

    // Render themed Liquid Glass Tray Context Menu (Dark with checkmark ON + Light with checkmark OFF)
    // composited onto clean dark/light backdrops so we can visually inspect typography & checkmarks!
    for (fname, dark_m, theme_p, lid_on, hov, bg) in [
        (
            "tray_menu_dark.bmp",
            true,
            settings::ColorTheme::StudioAmber,
            true,
            Some(2usize),
            (18u8, 22u8, 34u8),
        ),
        (
            "tray_menu_light.bmp",
            false,
            settings::ColorTheme::StudioAmber,
            false,
            Some(3usize),
            (226u8, 232u8, 242u8),
        ),
        (
            "tray_menu_jade_dark.bmp",
            true,
            settings::ColorTheme::MineralJade,
            true,
            Some(2usize),
            (12u8, 22u8, 26u8),
        ),
    ] {
        let st = tray::TrayMenuState {
            dark_mode: dark_m,
            color_theme: theme_p,
            auto_lid_enabled: lid_on,
            status: TrayStatus::Idle,
            hotkey: "Ctrl+Space".into(),
        };
        let fg = tray::render_tray_menu_preview_rgba(&st, hov);
        let (mw, mh) = (tray::MENU_WIN_W as usize, tray::MENU_WIN_H as usize);
        let mut comp = vec![255u8; mw * mh * 4];
        for i in 0..(mw * mh) {
            let a = fg[i * 4 + 3] as f32 / 255.0;
            comp[i * 4] = (fg[i * 4] as f32 + bg.0 as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            comp[i * 4 + 1] =
                (fg[i * 4 + 1] as f32 + bg.1 as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            comp[i * 4 + 2] =
                (fg[i * 4 + 2] as f32 + bg.2 as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            comp[i * 4 + 3] = 255;
        }
        write_rgba_as_bmp(&out_dir.join(fname), mw as u32, mh as u32, &comp)?;
    }

    // Render 4 stages of the budding white-to-rainbow Liquid Glass pill over REAL desktop!
    let scr_w = {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            )
        }
        #[cfg(not(windows))]
        {
            1920
        }
    };
    let (ow, oh) = (overlay::CANVAS_W as usize, overlay::CANVAS_H as usize);
    let ox = ((scr_w - ow as i32) / 2).max(0);
    let oy = 0i32;
    let crop = pill_capture::capture_screen_strip_gdi(ox, oy, ow as i32, oh as i32, 36);

    let quiet_bins = [0.02f32; 16];
    let loud_bins = [
        0.24, 0.42, 0.68, 0.85, 0.96, 0.88, 0.76, 0.92, 0.98, 0.84, 0.72, 0.60, 0.46, 0.34, 0.25,
        0.18,
    ];

    // (filename, bw, bh, cy, neck_k, hover_a, stop_hot, levels, rms, t_val)
    type PillCaptureStage<'a> = (&'a str, f32, f32, f32, f32, f32, bool, &'a [f32; 16], f32, f32);
    let stages: [PillCaptureStage<'_>; 4] = [
        (
            "pill_stage1_budding.bmp",
            68.0,
            48.0,
            24.0,
            21.0,
            0.0,
            false,
            &loud_bins,
            0.025,
            0.40,
        ),
        (
            "pill_stage2_quiet_white.bmp",
            overlay::PILL_BODY_W,
            overlay::PILL_BODY_H,
            overlay::SETTLED_CY_TOP,
            0.0,
            0.0,
            false,
            &quiet_bins,
            0.001,
            1.15,
        ),
        (
            "pill_stage3_voice_rainbow.bmp",
            overlay::PILL_BODY_W,
            overlay::PILL_BODY_H,
            overlay::SETTLED_CY_TOP,
            0.0,
            0.0,
            false,
            &loud_bins,
            0.025,
            1.55,
        ),
        (
            "pill_stage4_hovered_controls.bmp",
            overlay::PILL_BODY_W,
            overlay::PILL_BODY_H,
            overlay::SETTLED_CY_TOP,
            0.0,
            1.0,
            true,
            &loud_bins,
            0.022,
            1.95,
        ),
    ];

    for (fname, bw, bh, cy, neck_k, hover_a, stop_hot, bins, rms, t_val) in stages {
        let mut bgra = vec![0u8; ow * oh * 4];
        let params = overlay::PillRenderParams {
            win_x: ox,
            win_y: oy,
            w: ow,
            h: oh,
            t: t_val,
            body_w: bw,
            body_h: bh,
            center_y: cy,
            neck_k,
            from_top: true,
            opacity: 1.0,
            hover_alpha: hover_a,
            hover_stop_hot: stop_hot,
            hover_discard_hot: false,
            levels: bins,
            rms,
            is_recording: true,
            is_transcribing: false,
            is_error_toast: false,
            backdrop: crop.as_ref(),
        };
        overlay::render_morphing_pill_bgra(&params, &mut bgra);

        let mut rgba = vec![0u8; ow * oh * 4];
        for y in 0..oh {
            for x in 0..ow {
                let i = y * ow + x;
                let a = bgra[i * 4 + 3] as f32 / 255.0;
                let (dr, dg, db) = if let Some(ref c) = crop {
                    let cx = ((ox - c.origin_x) as usize + x).min(c.width as usize - 1);
                    let cy_p = ((oy - c.origin_y) as usize + y).min(c.height as usize - 1);
                    let ci = (cy_p * c.width as usize + cx) * 4;
                    (c.rgba[ci] as f32, c.rgba[ci + 1] as f32, c.rgba[ci + 2] as f32)
                } else {
                    (20.0, 24.0, 32.0)
                };
                rgba[i * 4] = (bgra[i * 4 + 2] as f32 + dr * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 1] = (bgra[i * 4 + 1] as f32 + dg * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 2] = (bgra[i * 4] as f32 + db * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 3] = 255;
            }
        }
        write_rgba_as_bmp(&out_dir.join(fname), ow as u32, oh as u32, &rgba)?;
    }

    Ok(())
}

fn write_rgba_as_bmp(path: &PathBuf, w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<()> {
    let pixel_bytes = w * h * 4;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pixel_bytes.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for px in rgba.as_chunks::<4>().0 {
        out.push(px[2]);
        out.push(px[1]);
        out.push(px[0]);
        out.push(px[3]);
    }
    std::fs::write(path, out)?;
    Ok(())
}
