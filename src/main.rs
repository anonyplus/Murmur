//! Murmur — Pure-Rust Local Dictation Studio for Windows.
//!
//! Combines a frameless Windows 11 native GPU dashboard (`rust-glass` + `studio-glass`),
//! native `dkaraush/tinyasr` (AVX2 live streaming + Silero VAD + TinyLID auto language
//! detection + `ContextGraph` hotwords), Pareto-optimal AVX2 `transcribe-cpp` GGUF engines,
//! OpenAI-compatible API mode, anchored concurrent-edit-safe live Unicode textbox streaming
//! (`LiveTyper`), a standalone floating Quick Note scratchpad, and a real-time refractive
//! floating dictation indicator.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod catalog;
mod commands;
mod coordinator;
mod engine;
mod focus_lock;
mod history;
mod hotkey;
mod live_typer;
mod overlay;
#[cfg(all(windows, feature = "gpu-indicator"))]
mod overlay_dcomp;
mod paste;
mod pill_capture;
mod portable;
mod quick_note;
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
    let boot_started_at = std::time::Instant::now();
    // Set Per-Monitor V2 DPI awareness BEFORE creating ANY Win32 window (including the
    // background floating indicator!) so coordinates are exact physical pixels at all DPIs.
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
            "Murmur {} — Local-First Dictation Studio for Windows\n\n\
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

    let (initial_hotkey, initial_note_hotkey) = {
        let s = core.settings.lock();
        (s.hotkey.clone(), s.note_hotkey.clone())
    };
    let hk_core = Arc::clone(&core);
    let passive_core = Arc::clone(&core);
    match GlobalHotkeyService::start(
        &initial_hotkey,
        &initial_note_hotkey,
        Arc::new(move |action| match action {
            HotkeyAction::DictationPressed(at) => hk_core.handle_hotkey_pressed(at),
            HotkeyAction::DictationReleased(at) => hk_core.handle_hotkey_released(at),
            HotkeyAction::NoteDictationPressed(at) => hk_core.handle_note_hotkey_pressed(at),
            HotkeyAction::NoteDictationReleased(at) => hk_core.handle_note_hotkey_released(at),
            HotkeyAction::CancelPressed => hk_core.cancel_active("Discarded (Esc)"),
        }),
        Arc::new(move |ev| match ev {
            PassiveInputEvent::ScreenshotTriggered => {
                passive_core.notify_screenshot_triggered();
            }
            PassiveInputEvent::UserManualEdit {
                ended_with_whitespace,
                is_mouse_click,
                is_caret_navigation,
            } => {
                passive_core.notify_user_manual_edit(
                    ended_with_whitespace,
                    is_mouse_click,
                    is_caret_navigation,
                );
            }
        }),
    ) {
        Ok(hk) => core.attach_hotkeys(Arc::new(hk)),
        Err(e) => log::error!("Global hotkey service error: {e}"),
    }

    let start_hidden = args.iter().any(|a| a == "--minimized" || a == "--tray")
        || core.settings.lock().start_in_tray;

    let app = MurmurApp::new(Arc::clone(&core), true, !start_hidden, boot_started_at);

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
        min_size: Some((760.0, 520.0)),
        vsync: true,
        low_power: true,
        visible: !start_hidden,
        icon: Some(WindowIcon {
            width: 64,
            height: 64,
            rgba: icon_rgba,
        }),
        title_bar_follows_theme: true,
        title_bar_colors: Some([Color::hex(0xF5F6F8), Color::hex(0x08090B)]),
    };

    let exit_core = Arc::clone(&core);
    if let Err(e) = rust_glass::run(options, app) {
        log::error!("rust-glass exited with error: {e}");
    }
    exit_core.quick_note.destroy();
    exit_core.history.checkpoint();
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
            let t_fin = std::time::Instant::now();
            let finished = sess.finish();
            let finish_ms = t_fin.elapsed().as_millis();
            let lid_res = lid.detect(&pcm, &["en", "ar"]);
            lines.push(format!(
                "LIVE STREAM TEST on real WAV ({:.1}s @ {}Hz): updates={}, first_word_at_audio={}ms, max_live_chars={}, finish_chars={}, total_compute={}ms, instant_finish_tail={}ms, lid={:?}",
                pcm.len() as f32 / sr.max(1) as f32,
                sr,
                live_updates,
                first_update_ms.unwrap_or(0),
                max_live_chars,
                finished.chars().count(),
                ts.elapsed().as_millis(),
                finish_ms,
                lid_res
            ));
        }

    // Empirical Massive Built-In Vocabulary Benchmark (ALL 6 packs enabled simultaneously!)
    let mut all_vocab = vocab::VocabConfig::default();
    all_vocab.set_all_builtins(true);
    let (v_terms, v_rules) = all_vocab.active_counts();
    let t_cg = std::time::Instant::now();
    let top64 = all_vocab.decoder_priority_phrases(64);
    let cg_sess = en.start_stream("en", &all_vocab)?;
    let cg_build_ms = t_cg.elapsed().as_millis();
    let _ = cg_sess.finish();

    let clinical_cases = [
        (
            "Patient taking metaprolol and a torva statin after choly cystectomy had new mo thorax on e k g.",
            "Patient taking metoprolol and atorvastatin after cholecystectomy had pneumothorax on EKG.",
        ),
        (
            "Start furose mide 40 mg IV and check troponins for suspected myocardial infarction.",
            "Start furosemide 40 mg IV and check troponins for suspected myocardial infarction.",
        ),
        (
            "Deploy the stateful set on kuber netes with post gres and wire guard over g r p c.",
            "Deploy the StatefulSet on Kubernetes with PostgreSQL and WireGuard over gRPC.",
        ),
        (
            "ان شاء الله سنراجع تخطيط قلب المريض غدا",
            "إن شاء الله سنراجع تخطيط القلب المريض غدا",
        ),
    ];
    let mut domain_pass = 0usize;
    let t_pp = std::time::Instant::now();
    for (inp, exp) in &clinical_cases {
        let got = all_vocab.post_process(inp);
        if got == *exp {
            domain_pass += 1;
        } else {
            lines.push(format!("VOCAB MISMATCH: expected={exp:?} got={got:?}"));
        }
    }
    let everyday_cases = [
        "Hey, can we grab coffee tomorrow morning after the quick design review? Everything looks great so far.",
        "I went to the grocery store to buy apples, bread, milk, and a bunch of fresh vegetables.",
        "Please send me the slides before noon so I can read through the summary before our call.",
        "The weather outside is really nice today, maybe we should go for a long walk in the park.",
        "Thanks for helping out with the schedule yesterday, that saved us a lot of time.",
    ];
    let mut false_positives = 0usize;
    for s in &everyday_cases {
        let got = all_vocab.post_process(s);
        if got != *s {
            false_positives += 1;
            lines.push(format!("FALSE POSITIVE: in={s:?} out={got:?}"));
        }
    }
    let pp_us = t_pp.elapsed().as_micros();
    lines.push(format!(
        "MASSIVE VOCAB EMPIRICAL BENCHMARK: packs=6/6, active_terms={v_terms}, active_rules={v_rules}, tinyasr_context_graph_phrases={}, tinyasr_context_graph_build={}ms, domain_rescue={}/{}, everyday_false_positives={}/{}, total_post_process={}us",
        top64.len(),
        cg_build_ms,
        domain_pass,
        clinical_cases.len(),
        false_positives,
        everyday_cases.len(),
        pp_us
    ));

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
        s.vocab.set_builtin_enabled("medical", true);
        s.vocab.set_builtin_enabled("engineering", true);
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
    let mut app = MurmurApp::new(core, false, true, std::time::Instant::now());

    let (pw, ph) = (1440u32, 990u32);
    let mut headless = rust_glass::headless::Headless::new(pw, ph, 1.5)
        .map_err(|e| anyhow::anyhow!("Headless GPU init failed: {e}"))?;

    // Default Monochrome Dark Mode — all 4 views
    {
        let mut s = app.core.settings.lock();
        s.theme_mode = settings::ThemeMode::Dark;
        s.dark_mode = true;
        s.color_theme = settings::ColorTheme::Monochrome;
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

    // Spoken Commands Studio view inside Vocabulary (`DictationMode::Commands`)
    {
        app.core.settings.lock().vocab.dictation_mode = vocab::DictationMode::Commands;
        app.page = Page::Vocabulary;
        app.vocab_show_commands_help = true;
        app.cmd_inspect_builtin = Some("editing");
        headless.settle(&mut app, 0.7);
        write_rgba_as_bmp(&out_dir.join("vocab_commands_dark.bmp"), pw, ph, &headless.pixels())?;
        app.vocab_show_commands_help = false;
        app.cmd_inspect_builtin = None;
        app.core.settings.lock().vocab.dictation_mode = vocab::DictationMode::Natural;
    }

    // Maximized / Widescreen verification captures (`1600×900` logical @ 1.25x = `2000×1125` px)
    {
        let (wpw, wph) = (2000u32, 1125u32);
        let mut wide = rust_glass::headless::Headless::new(wpw, wph, 1.25)
            .map_err(|e| anyhow::anyhow!("Wide headless GPU init failed: {e}"))?;
        app.page = Page::Vocabulary;
        wide.settle(&mut app, 0.6);
        write_rgba_as_bmp(&out_dir.join("vocab_wide_dark.bmp"), wpw, wph, &wide.pixels())?;

        app.page = Page::Models;
        wide.settle(&mut app, 0.6);
        write_rgba_as_bmp(&out_dir.join("models_wide_dark.bmp"), wpw, wph, &wide.pixels())?;
    }

    // Capture all remaining Settings sub-tabs (Appearance with Live Preview, Privacy, System)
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

    // Default Monochrome Light Mode — History & Appearance preview
    {
        let mut s = app.core.settings.lock();
        s.theme_mode = settings::ThemeMode::Light;
        s.dark_mode = false;
        s.color_theme = settings::ColorTheme::Monochrome;
        s.glass_tint = 0.28;
    }
    app.page = Page::History;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("history_light.bmp"), pw, ph, &headless.pixels())?;

    app.page = Page::Settings;
    app.settings_tab = 1;
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(
        &out_dir.join("settings_appearance_light.bmp"),
        pw,
        ph,
        &headless.pixels(),
    )?;

    // Models page showcasing Bring Your Own Model + OpenAI-Compatible API expanded in Monochrome Dark!
    {
        let mut s = app.core.settings.lock();
        s.theme_mode = settings::ThemeMode::Dark;
        s.dark_mode = true;
        s.color_theme = settings::ColorTheme::Monochrome;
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
            s.api_endpoints.push(settings::ApiEndpointConfig {
                id: "api:local-whisper".into(),
                name: "Local whisper.cpp".into(),
                base_url: "http://127.0.0.1:8000/v1".into(),
                api_key: String::new(),
                model: "whisper-1".into(),
                language: "auto".into(),
                timeout_secs: 30,
            });
            s.active_model_id = "tinyasr-en".into();
        }
    }
    app.page = Page::Models;
    app.model_guide.view = 1;
    app.family_expanded = [Some(false); 7];
    app.custom_models_expanded = Some(true);
    app.api_expanded = Some(true);
    headless.settle(&mut app, 0.7);
    write_rgba_as_bmp(&out_dir.join("models_custom_api_dark.bmp"), pw, ph, &headless.pixels())?;

    // Render themed Liquid Glass Tray Context Menu (Default Monochrome Dark + Light)
    for (fname, dark_m, theme_p, lid_on, hov, bg) in [
        (
            "tray_menu_dark.bmp",
            true,
            settings::ColorTheme::Monochrome,
            true,
            Some(2usize),
            (18u8, 22u8, 30u8),
        ),
        (
            "tray_menu_light.bmp",
            false,
            settings::ColorTheme::Monochrome,
            false,
            Some(3usize),
            (228u8, 232u8, 238u8),
        ),
    ] {
        let st = tray::TrayMenuState {
            dark_mode: dark_m,
            color_theme: theme_p,
            auto_lid_enabled: lid_on,
            launch_at_startup: true,
            status: TrayStatus::Idle,
            hotkey: crate::hotkey::RECOMMENDED_DICTATION_HOTKEY.into(),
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

    // Render all 4 Floating Indicator styles over a clean synthetic studio backdrop (zero real desktop pixels!)
    let (ow, oh) = (overlay::CANVAS_W as usize, overlay::CANVAS_H as usize);
    let synth_crop = build_synthetic_backdrop(ow, oh);
    let loud_bins = [
        0.24, 0.42, 0.68, 0.85, 0.96, 0.88, 0.76, 0.92, 0.98, 0.84, 0.72, 0.60, 0.46, 0.34, 0.25,
        0.18,
    ];

    let indicator_styles = [
        (
            "indicator_capsule.bmp",
            settings::OverlayStyle::Pill,
            overlay::PILL_BODY_W,
            overlay::PILL_BODY_H,
            overlay::SETTLED_CY_TOP,
            0.0f32,
        ),
        (
            "indicator_minibar.bmp",
            settings::OverlayStyle::EdgeBar,
            148.0,
            16.0,
            24.0,
            0.0,
        ),
        (
            "indicator_notch.bmp",
            settings::OverlayStyle::Notch,
            136.0,
            32.0,
            16.0,
            14.0,
        ),
        (
            "indicator_orb.bmp",
            settings::OverlayStyle::CompactOrb,
            44.0,
            44.0,
            40.0,
            0.0,
        ),
    ];

    for (fname, style, bw, bh, cy, neck_k) in indicator_styles {
        let mut bgra = vec![0u8; ow * oh * 4];
        let params = overlay::PillRenderParams {
            win_x: 0,
            win_y: 0,
            w: ow,
            h: oh,
            t: 1.55,
            style,
            body_w: bw,
            body_h: bh,
            center_y: cy,
            neck_k,
            from_top: true,
            opacity: 1.0,
            hover_alpha: 0.0,
            hover_stop_hot: false,
            hover_discard_hot: false,
            levels: &loud_bins,
            rms: 0.025,
            is_recording: true,
            is_transcribing: false,
            is_error_toast: false,
            backdrop: Some(&synth_crop),
        };
        overlay::render_morphing_pill_bgra(&params, &mut bgra);

        let mut rgba = vec![0u8; ow * oh * 4];
        for y in 0..oh {
            for x in 0..ow {
                let i = y * ow + x;
                let a = bgra[i * 4 + 3] as f32 / 255.0;
                let ci = i * 4;
                let dr = synth_crop.rgba[ci] as f32;
                let dg = synth_crop.rgba[ci + 1] as f32;
                let db = synth_crop.rgba[ci + 2] as f32;
                rgba[i * 4] = (bgra[i * 4 + 2] as f32 + dr * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 1] = (bgra[i * 4 + 1] as f32 + dg * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 2] = (bgra[i * 4] as f32 + db * (1.0 - a)).clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 3] = 255;
            }
        }
        write_rgba_as_bmp(&out_dir.join(fname), ow as u32, oh as u32, &rgba)?;
    }

    // Also render crisp real animated indicator frames for the promo demo GIF!
    if demo_mode {
        let frames_dir = out_dir.join("demo_frames");
        std::fs::create_dir_all(&frames_dir)?;
        let anim_specs: [(&str, settings::OverlayStyle, f32, f32, f32, f32, usize); 4] = [
            (
                "capsule",
                settings::OverlayStyle::Pill,
                overlay::PILL_BODY_W,
                overlay::PILL_BODY_H,
                overlay::SETTLED_CY_TOP,
                0.0,
                30,
            ),
            (
                "minibar",
                settings::OverlayStyle::EdgeBar,
                156.0,
                18.0,
                26.0,
                0.0,
                24,
            ),
            (
                "notch",
                settings::OverlayStyle::Notch,
                148.0,
                32.0,
                16.0,
                14.0,
                20,
            ),
            (
                "orb",
                settings::OverlayStyle::CompactOrb,
                46.0,
                46.0,
                42.0,
                0.0,
                16,
            ),
        ];

        for (prefix, style, target_w, target_h, target_cy, target_neck, count) in anim_specs {
            for f in 0..count {
                let u = f as f32 / (count.saturating_sub(1)).max(1) as f32;
                // Smooth ease-out budding on first 5 frames so indicator emerges organically!
                let bud = ((f as f32 + 1.0) / 5.0).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - bud).powi(3);
                let cur_w = target_w * (0.38 + 0.62 * ease);
                let cur_h = target_h * (0.45 + 0.55 * ease);
                let cur_cy = if style == settings::OverlayStyle::Notch {
                    cur_h * 0.5
                } else {
                    target_cy * ease
                };
                let cur_neck = if style == settings::OverlayStyle::Notch {
                    target_neck * ease
                } else {
                    (1.0 - ease) * 14.0
                };
                let t = 0.4 + f as f32 * 0.14;
                // Natural speech energy modulation across frames (syllable cadence!)
                let speech = 0.45
                    + 0.42 * (t * 2.9).sin().abs()
                    + 0.18 * (t * 5.7 + 0.8).cos().abs();
                let mut bins = [0.0f32; 16];
                for (bi, slot) in bins.iter_mut().enumerate() {
                    let bf = bi as f32 / 15.0;
                    let env = (1.0 - ((bf - 0.46) * 1.9).powi(2)).max(0.16);
                    let ripple = 0.58 + 0.42 * (t * 4.4 + bi as f32 * 0.65).sin().abs();
                    *slot = (env * ripple * speech).clamp(0.08, 1.0);
                }
                let rms = (0.010 + 0.030 * speech * (0.7 + 0.3 * (u * std::f32::consts::TAU).sin()))
                    .clamp(0.006, 0.055);

                let mut bgra = vec![0u8; ow * oh * 4];
                let params = overlay::PillRenderParams {
                    win_x: 0,
                    win_y: 0,
                    w: ow,
                    h: oh,
                    t,
                    style,
                    body_w: cur_w,
                    body_h: cur_h,
                    center_y: cur_cy,
                    neck_k: cur_neck,
                    from_top: true,
                    opacity: ease.clamp(0.15, 1.0),
                    hover_alpha: 0.0,
                    hover_stop_hot: false,
                    hover_discard_hot: false,
                    levels: &bins,
                    rms,
                    is_recording: true,
                    is_transcribing: false,
                    is_error_toast: false,
                    backdrop: Some(&synth_crop),
                };
                overlay::render_morphing_pill_bgra(&params, &mut bgra);
                // Save straight premultiplied-to-unpremultiplied RGBA so Pillow can composite
                // over any clean neutral studio background seamlessly!
                let mut rgba = vec![0u8; ow * oh * 4];
                for i in 0..(ow * oh) {
                    let a = bgra[i * 4 + 3];
                    if a == 0 {
                        continue;
                    }
                    let af = a as f32 / 255.0;
                    rgba[i * 4] = (bgra[i * 4 + 2] as f32 / af).clamp(0.0, 255.0) as u8;
                    rgba[i * 4 + 1] = (bgra[i * 4 + 1] as f32 / af).clamp(0.0, 255.0) as u8;
                    rgba[i * 4 + 2] = (bgra[i * 4] as f32 / af).clamp(0.0, 255.0) as u8;
                    rgba[i * 4 + 3] = a;
                }
                write_rgba_as_bmp(
                    &frames_dir.join(format!("{prefix}_{f:02}.bmp")),
                    ow as u32,
                    oh as u32,
                    &rgba,
                )?;
            }
        }
    }

    Ok(())
}

/// Clean synthetic dark studio gradient + crisp subtle grid for privacy-safe indicator renders.
fn build_synthetic_backdrop(w: usize, h: usize) -> pill_capture::BackdropCrop {
    let mut rgba = vec![255u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let dx = fx - 0.5;
            let dy = fy - 0.45;
            let glow = (-(dx * dx * 5.0 + dy * dy * 7.0)).exp();
            let grid = if x % 24 == 0 || y % 24 == 0 { 10.0 } else { 0.0 };
            let r = (16.0 + 18.0 * fx + 22.0 * glow + grid).clamp(0.0, 255.0) as u8;
            let g = (19.0 + 14.0 * fy + 26.0 * glow + grid).clamp(0.0, 255.0) as u8;
            let b = (26.0 + 24.0 * (1.0 - fx) + 34.0 * glow + grid).clamp(0.0, 255.0) as u8;
            let i = (y * w + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    pill_capture::BackdropCrop {
        origin_x: 0,
        origin_y: 0,
        width: w as u32,
        height: h as u32,
        rgba,
        mean_luma: 0.16,
    }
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
