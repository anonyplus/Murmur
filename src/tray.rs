//! Native Windows System Tray integration (`tray-icon`) + **Custom Theme-Matched
//! Liquid Glass Popup Context Menu** running on its own dedicated Win32 message-pump thread!
//!
//! Highlights:
//! - **Zero Legacy White Win32 Right-Click Menu:** Replaces Windows's default `TrackPopupMenu`
//!   with a custom pure-Rust layered Liquid Glass popup menu that automatically matches
//!   Murmur's Dark Obsidian or Warm Alabaster Light theme, complete with rounded 14 px
//!   corners, soft ambient elevation shadow, subtle Fresnel top catchlight, smooth hover pills,
//!   and crisp anti-aliased Segoe UI Variable typography!
//! - **Live Checkmark & Status Indicators:** Shows a glowing emerald checkmark (`✓`) next to
//!   `Auto Language Detection` so you always see its live state, dynamically switches
//!   `Start Dictation` / `Stop Dictation` with your active shortcut hint, and highlights
//!   `Quit Murmur` in soft coral on hover.
//! - **Deadlock-Free Dedicated Win32 Thread:** Left-click, right-click menu, Show Dashboard,
//!   and Quit ALWAYS respond in <1 ms even when the main dashboard window is hidden in the tray.

use crate::settings::ColorTheme;
use anyhow::{Result, anyhow};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Sender};
use tray_icon::{
    Icon as TrayIconImg, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayStatus {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    ShowDashboard,
    ToggleDictation,
    ToggleBilingual,
    ToggleStartup,
    Quit,
}

#[derive(Clone, Debug)]
pub struct TrayMenuState {
    pub dark_mode: bool,
    pub color_theme: ColorTheme,
    pub auto_lid_enabled: bool,
    pub launch_at_startup: bool,
    pub status: TrayStatus,
    pub hotkey: String,
}

impl Default for TrayMenuState {
    fn default() -> Self {
        Self {
            dark_mode: true,
            color_theme: ColorTheme::Monochrome,
            auto_lid_enabled: true,
            launch_at_startup: false,
            status: TrayStatus::Idle,
            hotkey: crate::hotkey::RECOMMENDED_DICTATION_HOTKEY.into(),
        }
    }
}

enum TrayMsg {
    SetStatus(TrayStatus, String),
    SyncMenuState(TrayMenuState),
    ShowContextMenu(i32, i32),
    Destroy,
}

#[cfg(windows)]
const WM_TRAY_SYNC: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 41;

pub struct TrayController {
    tx: Sender<TrayMsg>,
    #[cfg(windows)]
    tray_tid: Arc<AtomicIsize>,
}

impl TrayController {
    /// Spawn the tray icon & custom Liquid Glass popup context menu on a dedicated Win32 thread.
    pub fn spawn(
        initial_state: TrayMenuState,
        on_cmd: Arc<dyn Fn(TrayCommand) + Send + Sync>,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<TrayMsg>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        #[cfg(windows)]
        let tray_tid = Arc::new(AtomicIsize::new(0));
        #[cfg(windows)]
        let tray_tid_thread = Arc::clone(&tray_tid);

        let tx_click = tx.clone();
        #[cfg(windows)]
        let tid_click = Arc::clone(&tray_tid);

        std::thread::Builder::new()
            .name("murmur-tray-win32".into())
            .spawn(move || {
                // Build ONLY the Idle icon before registering the tray & signaling ready;
                // build Recording/Transcribing variants right afterward off the startup critical path!
                let img_idle = match make_orb_icon(TrayStatus::Idle) {
                    Ok(a) => a,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };

                // Build TrayIcon with a clean explicit ID so Windows 11 doesn't reuse a stale
                // cached legacy icon, and open our theme-matched menu on right-click!
                let tray = match TrayIconBuilder::new()
                    .with_id("murmur.studio.tray.v2")
                    .with_tooltip("Murmur — Local Dictation Studio")
                    .with_icon(img_idle.clone())
                    .build()
                {
                    Ok(t) => t,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("Tray icon build failed: {e}")));
                        return;
                    }
                };

                #[cfg(windows)]
                {
                    let tid =
                        unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
                    tray_tid_thread.store(tid as isize, Ordering::Release);
                }

                // Forward tray left-clicks (open dashboard) & right-clicks (Liquid Glass menu).
                let cb_click = Arc::clone(&on_cmd);
                std::thread::Builder::new()
                    .name("tray-click-events".into())
                    .spawn(move || {
                        let crx = TrayIconEvent::receiver();
                        while let Ok(ev) = crx.recv() {
                            match ev {
                                TrayIconEvent::Click {
                                    button: MouseButton::Left,
                                    button_state: MouseButtonState::Up,
                                    ..
                                }
                                | TrayIconEvent::DoubleClick {
                                    button: MouseButton::Left,
                                    ..
                                } => {
                                    log::info!("Tray icon left-clicked -> ShowDashboard");
                                    cb_click(TrayCommand::ShowDashboard);
                                }
                                TrayIconEvent::Click {
                                    button: MouseButton::Right,
                                    button_state: MouseButtonState::Up,
                                    position,
                                    ..
                                } => {
                                    let _ = tx_click.send(TrayMsg::ShowContextMenu(
                                        position.x.round() as i32,
                                        position.y.round() as i32,
                                    ));
                                    #[cfg(windows)]
                                    {
                                        let tid = tid_click.load(Ordering::Acquire) as u32;
                                        if tid != 0 {
                                            unsafe {
                                                windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                                                    tid,
                                                    WM_TRAY_SYNC,
                                                    0,
                                                    0,
                                                );
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    })
                    .ok();

                let _ = ready_tx.send(Ok(()));

                let img_recording = make_orb_icon(TrayStatus::Recording).unwrap_or_else(|_| img_idle.clone());
                let img_transcribing = make_orb_icon(TrayStatus::Transcribing).unwrap_or_else(|_| img_idle.clone());

                run_tray_message_loop(
                    tray,
                    rx,
                    initial_state,
                    on_cmd,
                    img_idle,
                    img_recording,
                    img_transcribing,
                );
            })?;

        ready_rx
            .recv()
            .map_err(|_| anyhow!("Tray thread exited early"))??;

        Ok(Self {
            tx,
            #[cfg(windows)]
            tray_tid,
        })
    }

    pub fn set_status(&self, status: TrayStatus, tooltip: &str) {
        let _ = self
            .tx
            .send(TrayMsg::SetStatus(status, tooltip.to_string()));
        self.wake_tray_thread();
    }

    pub fn sync_menu_state(&self, state: TrayMenuState) {
        let _ = self.tx.send(TrayMsg::SyncMenuState(state));
        self.wake_tray_thread();
    }

    /// Cleanly remove the notification-area icon before process exit so no ghost
    /// icon remains in the Windows system tray.
    pub fn destroy_now(&self) {
        let _ = self.tx.send(TrayMsg::Destroy);
        self.wake_tray_thread();
        std::thread::sleep(std::time::Duration::from_millis(45));
    }

    fn wake_tray_thread(&self) {
        #[cfg(windows)]
        {
            let tid = self.tray_tid.load(Ordering::Acquire) as u32;
            if tid != 0 {
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                        tid,
                        WM_TRAY_SYNC,
                        0,
                        0,
                    );
                }
            }
        }
    }
}

// ---------- Custom Theme-Matched Liquid Glass Tray Context Menu ----------

const MENU_SHADOW_PAD: i32 = 14;
const MENU_CARD_W: i32 = 258;
const MENU_ROW_H: i32 = 34;
const MENU_PAD_Y: i32 = 8;
const MENU_SEP_H: i32 = 11;
const MENU_CARD_H: i32 = MENU_PAD_Y * 2 + MENU_ROW_H * 5 + MENU_SEP_H;
pub const MENU_WIN_W: i32 = MENU_CARD_W + MENU_SHADOW_PAD * 2;
pub const MENU_WIN_H: i32 = MENU_CARD_H + MENU_SHADOW_PAD * 2;

fn menu_row_rect(idx: usize) -> (i32, i32, i32, i32) {
    let x0 = MENU_SHADOW_PAD + 7;
    let x1 = MENU_SHADOW_PAD + MENU_CARD_W - 7;
    let y0 = match idx {
        0 => MENU_SHADOW_PAD + MENU_PAD_Y,
        1 => MENU_SHADOW_PAD + MENU_PAD_Y + MENU_ROW_H,
        2 => MENU_SHADOW_PAD + MENU_PAD_Y + MENU_ROW_H * 2,
        3 => MENU_SHADOW_PAD + MENU_PAD_Y + MENU_ROW_H * 3,
        _ => MENU_SHADOW_PAD + MENU_PAD_Y + MENU_ROW_H * 4 + MENU_SEP_H,
    };
    (x0, y0, x1, y0 + MENU_ROW_H)
}

fn hit_test_menu_row(lx: i32, ly: i32) -> Option<usize> {
    for idx in 0..5 {
        let (x0, y0, x1, y1) = menu_row_rect(idx);
        if lx >= x0 && lx <= x1 && ly >= y0 && ly < y1 {
            return Some(idx);
        }
    }
    None
}

#[inline]
fn sd_rounded_rect(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = px.abs() - (hw - r);
    let qy = py.abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paint the pure-Rust Liquid Glass card surface, elevation shadow, Fresnel top catchlight,
/// hover pill, status dots, emerald checkmark (`✓`), and hairline divider into premultiplied BGRA!
fn render_menu_chrome_bgra(
    state: &TrayMenuState,
    hovered_row: Option<usize>,
    out_bgra: &mut [u8],
) {
    let w = MENU_WIN_W as usize;
    let h = MENU_WIN_H as usize;
    let dark = state.dark_mode;

    let card_cx = MENU_WIN_W as f32 * 0.5;
    let card_cy = MENU_WIN_H as f32 * 0.5;
    let card_hw = MENU_CARD_W as f32 * 0.5;
    let card_hh = MENU_CARD_H as f32 * 0.5;
    let card_r = 14.0f32;

    let sep_y = (MENU_SHADOW_PAD + MENU_PAD_Y + MENU_ROW_H * 4 + MENU_SEP_H / 2) as f32 + 0.5;
    let sep_x0 = (MENU_SHADOW_PAD + 14) as f32;
    let sep_x1 = (MENU_SHADOW_PAD + MENU_CARD_W - 14) as f32;

    for py in 0..h {
        let fy = py as f32 + 0.5;
        for px in 0..w {
            let fx = px as f32 + 0.5;
            let idx = (py * w + px) * 4;

            let d = sd_rounded_rect(fx - card_cx, fy - card_cy, card_hw, card_hh, card_r);
            let cov = smoothstep(0.85, -0.85, d);

            // Soft elevation drop shadow outside card
            let mut sh_a = 0.0f32;
            if cov < 0.999 {
                let sd = sd_rounded_rect(
                    fx - card_cx,
                    fy - (card_cy + 4.5),
                    card_hw - 0.5,
                    card_hh - 0.5,
                    card_r,
                );
                if sd < 14.0 {
                    let peak = if dark { 0.50 } else { 0.24 };
                    sh_a = (1.0 - (sd.max(0.0) / 14.0)).powf(2.3) * peak;
                }
            }

            if cov <= 0.002 {
                if sh_a <= 0.002 {
                    out_bgra[idx..idx + 4].fill(0);
                } else {
                    out_bgra[idx] = 0;
                    out_bgra[idx + 1] = 0;
                    out_bgra[idx + 2] = 0;
                    out_bgra[idx + 3] = (sh_a * 255.0) as u8;
                }
                continue;
            }

            let ny = ((fy - card_cy) / card_hh).clamp(-1.0, 1.0);
            let top_l = (-ny + 1.0) * 0.5;
            let (mut r, mut g, mut b, base_a) = match (dark, state.color_theme) {
                (true, ColorTheme::StudioAmber) => (
                    0.078 + 0.032 * top_l,
                    0.074 + 0.028 * top_l,
                    0.082 + 0.026 * top_l,
                    0.950f32,
                ),
                (false, ColorTheme::StudioAmber) => (
                    0.952 + 0.024 * top_l,
                    0.938 + 0.022 * top_l,
                    0.915 + 0.020 * top_l,
                    0.962f32,
                ),
                (true, ColorTheme::MineralJade) => (
                    0.056 + 0.026 * top_l,
                    0.080 + 0.030 * top_l,
                    0.094 + 0.032 * top_l,
                    0.950f32,
                ),
                (false, ColorTheme::MineralJade) => (
                    0.928 + 0.024 * top_l,
                    0.950 + 0.022 * top_l,
                    0.958 + 0.020 * top_l,
                    0.962f32,
                ),
                (true, ColorTheme::Rosewood) => (
                    0.090 + 0.032 * top_l,
                    0.064 + 0.024 * top_l,
                    0.084 + 0.028 * top_l,
                    0.950f32,
                ),
                (false, ColorTheme::Rosewood) => (
                    0.958 + 0.020 * top_l,
                    0.932 + 0.022 * top_l,
                    0.944 + 0.020 * top_l,
                    0.962f32,
                ),
                (true, ColorTheme::Monochrome) => (
                    0.074 + 0.028 * top_l,
                    0.078 + 0.028 * top_l,
                    0.086 + 0.030 * top_l,
                    0.950f32,
                ),
                (false, ColorTheme::Monochrome) => (
                    0.944 + 0.022 * top_l,
                    0.948 + 0.022 * top_l,
                    0.955 + 0.022 * top_l,
                    0.962f32,
                ),
            };

            // Subtle upper ambient optical depth glow matching active ColorTheme
            let dx_g = (fx - card_cx) / card_hw;
            let dy_g = (fy - (card_cy - card_hh * 0.85)) / (card_hh * 0.9);
            let glow = (-dx_g * dx_g * 1.4 - dy_g * dy_g * 3.2).exp() * if dark { 0.09 } else { 0.06 };
            let (gr, gg, gb) = match state.color_theme {
                ColorTheme::StudioAmber => (0.88, 0.56, 0.26),
                ColorTheme::MineralJade => (0.22, 0.86, 0.66),
                ColorTheme::Rosewood => (0.88, 0.44, 0.58),
                ColorTheme::Monochrome => (0.72, 0.75, 0.80),
            };
            r = (r + glow * gr).clamp(0.0, 1.0);
            g = (g + glow * gg).clamp(0.0, 1.0);
            b = (b + glow * gb).clamp(0.0, 1.0);

            // Hovered row rounded glass pill highlight
            if let Some(hi) = hovered_row {
                let (rx0, ry0, rx1, ry1) = menu_row_rect(hi);
                let rcx = (rx0 + rx1) as f32 * 0.5;
                let rcy = (ry0 + ry1) as f32 * 0.5;
                let rhw = (rx1 - rx0) as f32 * 0.5;
                let rhh = (ry1 - ry0) as f32 * 0.5 - 1.0;
                let hd = sd_rounded_rect(fx - rcx, fy - rcy, rhw, rhh, 8.5);
                let hc = smoothstep(0.75, -0.75, hd);
                if hc > 0.002 {
                    let (hr, hg, hb, ha) = if hi == 4 {
                        // Quit row gets delicate coral glass tint on hover!
                        (0.94, 0.27, 0.30, if dark { 0.22 } else { 0.14 })
                    } else if dark {
                        (1.0, 1.0, 1.0, 0.105)
                    } else {
                        (0.05, 0.12, 0.26, 0.075)
                    };
                    let a = ha * hc;
                    r = r * (1.0 - a) + hr * a;
                    g = g * (1.0 - a) + hg * a;
                    b = b * (1.0 - a) + hb * a;
                }
            }

            // Hairline separator above Quit
            if (fy - sep_y).abs() < 0.65 && fx >= sep_x0 && fx <= sep_x1 {
                let sa = if dark { 0.10 } else { 0.09 };
                let (sr, sg, sb) = if dark { (1.0, 1.0, 1.0) } else { (0.0, 0.0, 0.0) };
                r = r * (1.0 - sa) + sr * sa;
                g = g * (1.0 - sa) + sg * sa;
                b = b * (1.0 - sa) + sb * sa;
            }

            // Crisp Fresnel hairline glass rim + subtle top specular catchlight
            if -d < 1.8 {
                let rim = smoothstep(1.8, 0.0, -d);
                let top_bias = if ny < -0.55 { 1.45 } else { 1.0 };
                let ra = (rim * if dark { 0.20 } else { 0.16 } * top_bias).clamp(0.0, 0.45);
                let (rr, rg, rb) = if dark { (0.85, 0.92, 1.0) } else { (0.10, 0.15, 0.25) };
                r = r * (1.0 - ra) + rr * ra;
                g = g * (1.0 - ra) + rg * ra;
                b = b * (1.0 - ra) + rb * ra;
            }

            let fg_a = cov * base_a;
            let out_a = (fg_a + sh_a * (1.0 - fg_a)).clamp(0.0, 1.0);
            out_bgra[idx] = (b * fg_a * 255.0) as u8;
            out_bgra[idx + 1] = (g * fg_a * 255.0) as u8;
            out_bgra[idx + 2] = (r * fg_a * 255.0) as u8;
            out_bgra[idx + 3] = (out_a * 255.0) as u8;
        }
    }

    // Draw crisp vector indicators per row (zero font-glyph guessing!):
    // Row 0: Theme primary accent dot ("Open Murmur")
    let (rx0, ry0, _, ry1) = menu_row_rect(0);
    let cy0 = (ry0 + ry1) as f32 * 0.5;
    let open_dot_col = match (dark, state.color_theme) {
        (true, ColorTheme::StudioAmber) => (0.90, 0.60, 0.31),
        (false, ColorTheme::StudioAmber) => (0.77, 0.43, 0.12),
        (true, ColorTheme::MineralJade) => (0.20, 0.83, 0.60),
        (false, ColorTheme::MineralJade) => (0.06, 0.54, 0.39),
        (true, ColorTheme::Rosewood) => (0.89, 0.48, 0.59),
        (false, ColorTheme::Rosewood) => (0.72, 0.24, 0.39),
        (true, ColorTheme::Monochrome) => (0.85, 0.86, 0.89),
        (false, ColorTheme::Monochrome) => (0.16, 0.18, 0.22),
    };
    draw_filled_circle_bgra(
        out_bgra,
        w,
        h,
        (rx0 + 14) as f32,
        cy0,
        3.6,
        open_dot_col,
        0.95,
    );

    // Row 1: Recording dot (crimson when recording, cool cyan when transcribing, neutral when idle)
    let (rx1, ry1_0, _, ry1_1) = menu_row_rect(1);
    let cy1 = (ry1_0 + ry1_1) as f32 * 0.5;
    let rec_col = match state.status {
        TrayStatus::Recording => (1.00, 0.35, 0.37),
        TrayStatus::Transcribing => (0.32, 0.84, 0.96),
        TrayStatus::Idle => {
            if dark {
                (0.62, 0.70, 0.80)
            } else {
                (0.35, 0.42, 0.52)
            }
        }
    };
    draw_filled_circle_bgra(out_bgra, w, h, (rx1 + 14) as f32, cy1, 3.6, rec_col, 0.95);

    // Row 2: Auto Language Detection — LIVE SEAFOAM QUARTZ CHECKMARK BADGE on the right!
    let (rx2, ry2_0, rx2_end, ry2_1) = menu_row_rect(2);
    let cy2 = (ry2_0 + ry2_1) as f32 * 0.5;
    let lid_col = if state.auto_lid_enabled {
        (0.31, 0.80, 0.77)
    } else if dark {
        (0.50, 0.48, 0.46)
    } else {
        (0.55, 0.53, 0.50)
    };
    draw_filled_circle_bgra(out_bgra, w, h, (rx2 + 14) as f32, cy2, 3.2, lid_col, 0.92);

    let chk_cx = (rx2_end - 16) as f32;
    if state.auto_lid_enabled {
        // Subtle glowing seafoam-quartz ring + crisp anti-aliased checkmark (`✓`)!
        draw_filled_circle_bgra(out_bgra, w, h, chk_cx, cy2, 8.8, (0.31, 0.80, 0.77), 0.22);
        draw_checkmark_bgra(out_bgra, w, h, chk_cx, cy2, (0.34, 0.86, 0.82));
    } else {
        // Quiet hollow circle ring indicating disabled state cleanly!
        draw_ring_circle_bgra(
            out_bgra,
            w,
            h,
            chk_cx,
            cy2,
            6.5,
            1.3,
            if dark { (0.65, 0.72, 0.82) } else { (0.35, 0.40, 0.48) },
            0.35,
        );
    }

    // Row 3: Launch at Startup (Tray) — LIVE CHECKMARK BADGE on the right!
    let (rx3, ry3_0, rx3_end, ry3_1) = menu_row_rect(3);
    let cy3 = (ry3_0 + ry3_1) as f32 * 0.5;
    let boot_col = if state.launch_at_startup {
        (0.31, 0.80, 0.77)
    } else if dark {
        (0.50, 0.48, 0.46)
    } else {
        (0.55, 0.53, 0.50)
    };
    draw_filled_circle_bgra(out_bgra, w, h, (rx3 + 14) as f32, cy3, 3.2, boot_col, 0.92);
    let chk3_cx = (rx3_end - 16) as f32;
    if state.launch_at_startup {
        draw_filled_circle_bgra(out_bgra, w, h, chk3_cx, cy3, 8.8, (0.31, 0.80, 0.77), 0.22);
        draw_checkmark_bgra(out_bgra, w, h, chk3_cx, cy3, (0.34, 0.86, 0.82));
    } else {
        draw_ring_circle_bgra(
            out_bgra,
            w,
            h,
            chk3_cx,
            cy3,
            6.5,
            1.3,
            if dark { (0.65, 0.72, 0.82) } else { (0.35, 0.40, 0.48) },
            0.35,
        );
    }

    // Row 4: Quit subtle coral dot
    let (rx4, ry4_0, _, ry4_1) = menu_row_rect(4);
    let cy4 = (ry4_0 + ry4_1) as f32 * 0.5;
    draw_filled_circle_bgra(
        out_bgra,
        w,
        h,
        (rx4 + 14) as f32,
        cy4,
        3.2,
        (0.95, 0.36, 0.38),
        if hovered_row == Some(4) { 0.98 } else { 0.68 },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_filled_circle_bgra(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    rgb: (f32, f32, f32),
    alpha: f32,
) {
    let x0 = ((cx - r - 1.5).floor() as isize).clamp(0, w as isize) as usize;
    let x1 = ((cx + r + 1.5).ceil() as isize).clamp(0, w as isize) as usize;
    let y0 = ((cy - r - 1.5).floor() as isize).clamp(0, h as isize) as usize;
    let y1 = ((cy + r + 1.5).ceil() as isize).clamp(0, h as isize) as usize;
    for py in y0..y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let cov = smoothstep(0.8, -0.8, dx.hypot(dy) - r) * alpha;
            if cov <= 0.003 {
                continue;
            }
            blend_premul_bgra(buf, (py * w + px) * 4, rgb, cov);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ring_circle_bgra(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    thickness: f32,
    rgb: (f32, f32, f32),
    alpha: f32,
) {
    let pad = r + thickness + 1.5;
    let x0 = ((cx - pad).floor() as isize).clamp(0, w as isize) as usize;
    let x1 = ((cx + pad).ceil() as isize).clamp(0, w as isize) as usize;
    let y0 = ((cy - pad).floor() as isize).clamp(0, h as isize) as usize;
    let y1 = ((cy + pad).ceil() as isize).clamp(0, h as isize) as usize;
    for py in y0..y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let d = (dx.hypot(dy) - r).abs() - thickness * 0.5;
            let cov = smoothstep(0.75, -0.75, d) * alpha;
            if cov <= 0.003 {
                continue;
            }
            blend_premul_bgra(buf, (py * w + px) * 4, rgb, cov);
        }
    }
}

fn dist_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-5);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

fn draw_checkmark_bgra(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    rgb: (f32, f32, f32),
) {
    let (ax, ay) = (cx - 4.0, cy + 0.2);
    let (bx, by) = (cx - 1.1, cy + 3.2);
    let (ex, ey) = (cx + 4.4, cy - 3.0);
    let x0 = ((cx - 7.0).floor() as isize).clamp(0, w as isize) as usize;
    let x1 = ((cx + 7.0).ceil() as isize).clamp(0, w as isize) as usize;
    let y0 = ((cy - 6.0).floor() as isize).clamp(0, h as isize) as usize;
    let y1 = ((cy + 6.0).ceil() as isize).clamp(0, h as isize) as usize;
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        for px in x0..x1 {
            let fx = px as f32 + 0.5;
            let d = dist_seg(fx, fy, ax, ay, bx, by).min(dist_seg(fx, fy, bx, by, ex, ey)) - 0.95;
            let cov = smoothstep(0.75, -0.75, d);
            if cov <= 0.003 {
                continue;
            }
            blend_premul_bgra(buf, (py * w + px) * 4, rgb, cov * 0.98);
        }
    }
}

#[inline]
fn blend_premul_bgra(buf: &mut [u8], i: usize, rgb: (f32, f32, f32), a: f32) {
    let a = a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let db = buf[i] as f32 / 255.0;
    let dg = buf[i + 1] as f32 / 255.0;
    let dr = buf[i + 2] as f32 / 255.0;
    let da = buf[i + 3] as f32 / 255.0;
    buf[i] = ((rgb.2 * a + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 1] = ((rgb.1 * a + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 2] = ((rgb.0 * a + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 3] = ((a + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
}

/// Render a full preview of our native Liquid Glass tray menu into RGBA8 (used by `--capture`!).
#[cfg(windows)]
pub fn render_tray_menu_preview_rgba(state: &TrayMenuState, hovered_row: Option<usize>) -> Vec<u8> {
    let bgra = win_popup_menu::render_full_menu_bgra(state, hovered_row);
    let mut rgba = vec![0u8; bgra.len()];
    for (d, s) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(bgra.as_chunks::<4>().0) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
    rgba
}

#[cfg(not(windows))]
pub fn render_tray_menu_preview_rgba(_state: &TrayMenuState, _hovered_row: Option<usize>) -> Vec<u8> {
    vec![0u8; (MENU_WIN_W * MENU_WIN_H * 4) as usize]
}

#[cfg(windows)]
mod win_popup_menu {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
        BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        DIB_RGB_COLORS, DEFAULT_CHARSET, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
        DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_MEDIUM, FW_REGULAR, GetDC,
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW,
        HWND_TOPMOST, IDC_ARROW, IDC_HAND, LoadCursorW, RegisterClassExW, SW_HIDE, SW_SHOW,
        SWP_SHOWWINDOW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    const WM_MOUSELEAVE: u32 = 0x02A3;

    struct MenuDib {
        w: i32,
        h: i32,
        mem_dc: *mut core::ffi::c_void,
        hbmp: *mut core::ffi::c_void,
        old_bmp: *mut core::ffi::c_void,
        bits: *mut u8,
    }

    impl MenuDib {
        unsafe fn new(w: i32, h: i32) -> Option<Self> {
            unsafe {
                let sdc = GetDC(ptr::null_mut());
                let mem_dc = CreateCompatibleDC(sdc);
                ReleaseDC(ptr::null_mut(), sdc);
                if mem_dc.is_null() {
                    return None;
                }
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [std::mem::zeroed()],
                };
                let mut bits: *mut core::ffi::c_void = ptr::null_mut();
                let hbmp =
                    CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
                if hbmp.is_null() || bits.is_null() {
                    DeleteDC(mem_dc);
                    return None;
                }
                let old_bmp = SelectObject(mem_dc, hbmp);
                Some(Self {
                    w,
                    h,
                    mem_dc,
                    hbmp,
                    old_bmp,
                    bits: bits as *mut u8,
                })
            }
        }

        unsafe fn slice_mut(&mut self) -> &mut [u8] {
            unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
        }
    }

    impl Drop for MenuDib {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem_dc, self.old_bmp);
                DeleteObject(self.hbmp);
                DeleteDC(self.mem_dc);
            }
        }
    }

    unsafe fn make_ui_font(px: i32, weight: u32) -> *mut core::ffi::c_void {
        let face: Vec<u16> = "Segoe UI Variable Text\0".encode_utf16().collect();
        unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                FF_SWISS as u32,
                face.as_ptr(),
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_aa_text(
        scratch: &mut MenuDib,
        font: *mut core::ffi::c_void,
        text: &str,
        rect: RECT,
        flags: u32,
        rgb: (f32, f32, f32),
        alpha: f32,
        dst_bgra: &mut [u8],
    ) {
        unsafe {
            scratch.slice_mut().fill(0);
            SetBkMode(scratch.mem_dc, TRANSPARENT as i32);
            let old_f = SelectObject(scratch.mem_dc, font);
            SetTextColor(scratch.mem_dc, 0x00FF_FFFF);
            let mut r = rect;
            let wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(
                scratch.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(scratch.mem_dc, old_f);

            let uw = scratch.w as usize;
            let x0 = r.left.clamp(0, scratch.w) as usize;
            let x1 = r.right.clamp(0, scratch.w) as usize;
            let y0 = r.top.clamp(0, scratch.h) as usize;
            let y1 = r.bottom.clamp(0, scratch.h) as usize;
            let mask = scratch.slice_mut();
            for py in y0..y1 {
                for px in x0..x1 {
                    let i = (py * uw + px) * 4;
                    let cov = (mask[i + 1] as f32 / 255.0) * alpha;
                    if cov <= 0.004 {
                        continue;
                    }
                    blend_premul_bgra(dst_bgra, i, rgb, cov);
                }
            }
        }
    }

    unsafe fn paint_menu_into_dib(
        dib: &mut MenuDib,
        scratch: &mut MenuDib,
        font_main: *mut core::ffi::c_void,
        font_meta: *mut core::ffi::c_void,
        state: &TrayMenuState,
        hovered_row: Option<usize>,
    ) {
        let buf = unsafe { dib.slice_mut() };
        render_menu_chrome_bgra(state, hovered_row, buf);

        let dark = state.dark_mode;
        let primary_rgb = if dark {
            (0.95, 0.96, 0.99)
        } else {
            (0.08, 0.11, 0.16)
        };
        let muted_rgb = if dark {
            (0.62, 0.68, 0.78)
        } else {
            (0.38, 0.44, 0.54)
        };
        let quit_rgb = if hovered_row == Some(4) {
            if dark {
                (0.99, 0.56, 0.58)
            } else {
                (0.84, 0.16, 0.20)
            }
        } else {
            primary_rgb
        };

        let dictate_label = match state.status {
            TrayStatus::Recording => "Stop Dictation",
            TrayStatus::Transcribing => "Transcribing...",
            TrayStatus::Idle => "Start Dictation",
        };

        let items: [(usize, &str, (f32, f32, f32)); 5] = [
            (0, "Open Murmur", primary_rgb),
            (1, dictate_label, primary_rgb),
            (2, "Auto Language Detection", primary_rgb),
            (3, "Launch on Startup (Tray)", primary_rgb),
            (4, "Quit Murmur", quit_rgb),
        ];

        for (idx, label, col) in items {
            let (x0, y0, x1, y1) = menu_row_rect(idx);
            let r = RECT {
                left: x0 + 26,
                top: y0,
                right: x1 - 30,
                bottom: y1,
            };
            unsafe {
                draw_aa_text(scratch, font_main, label, r, DT_LEFT, col, 0.96, buf);
            }
        }

        // Right-aligned quiet hotkey badge on the Dictation row
        let (x0, y0, x1, y1) = menu_row_rect(1);
        let hr = RECT {
            left: x0 + 130,
            top: y0,
            right: x1 - 10,
            bottom: y1,
        };
        unsafe {
            draw_aa_text(
                scratch,
                font_meta,
                &state.hotkey,
                hr,
                DT_RIGHT,
                muted_rgb,
                0.78,
                buf,
            );
        }
    }

    pub fn render_full_menu_bgra(state: &TrayMenuState, hovered_row: Option<usize>) -> Vec<u8> {
        unsafe {
            let Some(mut dib) = MenuDib::new(MENU_WIN_W, MENU_WIN_H) else {
                return vec![0u8; (MENU_WIN_W * MENU_WIN_H * 4) as usize];
            };
            let Some(mut scratch) = MenuDib::new(MENU_WIN_W, MENU_WIN_H) else {
                return vec![0u8; (MENU_WIN_W * MENU_WIN_H * 4) as usize];
            };
            let f_main = make_ui_font(14, FW_MEDIUM);
            let f_meta = make_ui_font(12, FW_REGULAR);
            paint_menu_into_dib(&mut dib, &mut scratch, f_main, f_meta, state, hovered_row);
            let out = dib.slice_mut().to_vec();
            DeleteObject(f_main);
            DeleteObject(f_meta);
            out
        }
    }

    struct PopupData {
        state: Arc<Mutex<TrayMenuState>>,
        on_cmd: Arc<dyn Fn(TrayCommand) + Send + Sync>,
        dib: Option<MenuDib>,
        scratch: Option<MenuDib>,
        font_main: *mut core::ffi::c_void,
        font_meta: *mut core::ffi::c_void,
        cursor_arrow: *mut core::ffi::c_void,
        cursor_hand: *mut core::ffi::c_void,
        hovered: Option<usize>,
        tracking: bool,
        cur_x: i32,
        cur_y: i32,
    }

    pub struct LiquidPopupMenu {
        hwnd: HWND,
        state: Arc<Mutex<TrayMenuState>>,
    }

    impl LiquidPopupMenu {
        pub fn create(
            initial_state: TrayMenuState,
            on_cmd: Arc<dyn Fn(TrayCommand) + Send + Sync>,
        ) -> Option<Self> {
            unsafe {
                let hinst = GetModuleHandleW(ptr::null());
                let cursor_arrow = LoadCursorW(ptr::null_mut(), IDC_ARROW);
                let cursor_hand = LoadCursorW(ptr::null_mut(), IDC_HAND);
                let cls: Vec<u16> = "MurmurLiquidTrayMenu\0".encode_utf16().collect();
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(menu_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: ptr::null_mut(),
                    hCursor: cursor_arrow,
                    hbrBackground: ptr::null_mut(),
                    lpszMenuName: ptr::null(),
                    lpszClassName: cls.as_ptr(),
                    hIconSm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);

                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    cls.as_ptr(),
                    cls.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    MENU_WIN_W,
                    MENU_WIN_H,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    hinst,
                    ptr::null(),
                );
                if hwnd.is_null() {
                    return None;
                }

                let state = Arc::new(Mutex::new(initial_state));
                let data = Box::new(PopupData {
                    state: Arc::clone(&state),
                    on_cmd,
                    dib: MenuDib::new(MENU_WIN_W, MENU_WIN_H),
                    scratch: MenuDib::new(MENU_WIN_W, MENU_WIN_H),
                    font_main: make_ui_font(14, FW_MEDIUM),
                    font_meta: make_ui_font(12, FW_REGULAR),
                    cursor_arrow,
                    cursor_hand,
                    hovered: None,
                    tracking: false,
                    cur_x: 0,
                    cur_y: 0,
                });
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
                Some(Self { hwnd, state })
            }
        }

        pub fn update_state(&self, next: TrayMenuState) {
            *self.state.lock() = next;
        }

        pub fn update_status(&self, status: TrayStatus) {
            self.state.lock().status = status;
        }

        pub fn show_at(&self, anchor_x: i32, anchor_y: i32) {
            unsafe {
                let mut pt = POINT {
                    x: anchor_x,
                    y: anchor_y,
                };
                if pt.x == 0 && pt.y == 0 {
                    let _ = GetCursorPos(&mut pt);
                }

                // Clamp neatly inside the monitor's work area right above the Windows 11 taskbar!
                let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                let work = if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    mi.rcWork
                } else {
                    RECT {
                        left: 0,
                        top: 0,
                        right: 1920,
                        bottom: 1040,
                    }
                };

                let mut wx = pt.x - MENU_WIN_W / 2;
                let mut wy = pt.y - MENU_WIN_H + MENU_SHADOW_PAD - 8;
                if wy < work.top - MENU_SHADOW_PAD {
                    wy = pt.y - MENU_SHADOW_PAD + 8;
                }
                let min_x = work.left - MENU_SHADOW_PAD + 6;
                let max_x = work.right - MENU_WIN_W + MENU_SHADOW_PAD - 6;
                let min_y = work.top - MENU_SHADOW_PAD + 6;
                let max_y = work.bottom - MENU_WIN_H + MENU_SHADOW_PAD - 6;
                wx = wx.clamp(min_x.min(max_x), max_x.max(min_x));
                wy = wy.clamp(min_y.min(max_y), max_y.max(min_y));

                let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut PopupData;
                if !ptr.is_null() {
                    let d = &mut *ptr;
                    d.cur_x = wx;
                    d.cur_y = wy;
                    d.hovered = None;
                    d.tracking = false;
                    redraw_menu_window(self.hwnd, d);
                }

                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    wx,
                    wy,
                    MENU_WIN_W,
                    MENU_WIN_H,
                    SWP_SHOWWINDOW,
                );
                ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }

        pub fn hide(&self) {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    unsafe fn redraw_menu_window(hwnd: HWND, d: &mut PopupData) {
        let snap = d.state.lock().clone();
        if let (Some(dib), Some(scratch)) = (d.dib.as_mut(), d.scratch.as_mut()) {
            unsafe {
                paint_menu_into_dib(dib, scratch, d.font_main, d.font_meta, &snap, d.hovered);
                let sdc = GetDC(ptr::null_mut());
                let dst_pt = POINT {
                    x: d.cur_x,
                    y: d.cur_y,
                };
                let size = SIZE {
                    cx: MENU_WIN_W,
                    cy: MENU_WIN_H,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    hwnd,
                    sdc,
                    &dst_pt,
                    &size,
                    dib.mem_dc,
                    &src_pt,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
                ReleaseDC(ptr::null_mut(), sdc);
            }
        }
    }

    unsafe extern "system" fn menu_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PopupData;
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let d = unsafe { &mut *ptr };

        match msg {
            WM_SETCURSOR => {
                unsafe {
                    SetCursor(if d.hovered.is_some() {
                        d.cursor_hand
                    } else {
                        d.cursor_arrow
                    });
                }
                1
            }
            WM_MOUSEMOVE => {
                let lx = (lparam & 0xFFFF) as i16 as i32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let hit = hit_test_menu_row(lx, ly);
                if hit != d.hovered {
                    d.hovered = hit;
                    unsafe { redraw_menu_window(hwnd, d) };
                }
                if !d.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe { TrackMouseEvent(&mut tme) };
                    d.tracking = true;
                }
                0
            }
            WM_MOUSELEAVE => {
                d.tracking = false;
                if d.hovered.is_some() {
                    d.hovered = None;
                    unsafe { redraw_menu_window(hwnd, d) };
                }
                0
            }
            WM_LBUTTONUP => {
                let lx = (lparam & 0xFFFF) as i16 as i32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                if let Some(idx) = hit_test_menu_row(lx, ly) {
                    let cmd = match idx {
                        0 => TrayCommand::ShowDashboard,
                        1 => TrayCommand::ToggleDictation,
                        2 => TrayCommand::ToggleBilingual,
                        3 => TrayCommand::ToggleStartup,
                        _ => TrayCommand::Quit,
                    };
                    log::info!("Liquid tray menu clicked: {cmd:?}");
                    (d.on_cmd)(cmd);
                }
                0
            }
            WM_KEYDOWN if wparam as u16 == VK_ESCAPE => {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                0
            }
            WM_ACTIVATE if (wparam & 0xFFFF) as u32 == WA_INACTIVE => {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(windows)]
fn run_tray_message_loop(
    tray: TrayIcon,
    rx: mpsc::Receiver<TrayMsg>,
    initial_state: TrayMenuState,
    on_cmd: Arc<dyn Fn(TrayCommand) + Send + Sync>,
    img_idle: TrayIconImg,
    img_recording: TrayIconImg,
    img_transcribing: TrayIconImg,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, TranslateMessage,
    };

    let popup = win_popup_menu::LiquidPopupMenu::create(initial_state, on_cmd);

    let drain = |popup: &Option<win_popup_menu::LiquidPopupMenu>| -> bool {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                TrayMsg::SetStatus(status, tip) => {
                    let img = match status {
                        TrayStatus::Idle => img_idle.clone(),
                        TrayStatus::Recording => img_recording.clone(),
                        TrayStatus::Transcribing => img_transcribing.clone(),
                    };
                    let _ = tray.set_icon(Some(img));
                    let _ = tray.set_tooltip(Some(tip));
                    if let Some(p) = popup {
                        p.update_status(status);
                    }
                }
                TrayMsg::SyncMenuState(st) => {
                    if let Some(p) = popup {
                        p.update_state(st);
                    }
                }
                TrayMsg::ShowContextMenu(x, y) => {
                    if let Some(p) = popup {
                        p.show_at(x, y);
                    }
                }
                TrayMsg::Destroy => {
                    if let Some(p) = popup {
                        p.hide();
                    }
                    return true;
                }
            }
        }
        false
    };

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_TRAY_SYNC {
                if drain(&popup) {
                    drop(tray);
                    return;
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if drain(&popup) {
                drop(tray);
                return;
            }
        }
    }
    drop(tray);
}

#[cfg(not(windows))]
fn run_tray_message_loop(
    tray: TrayIcon,
    rx: mpsc::Receiver<TrayMsg>,
    _initial_state: TrayMenuState,
    _on_cmd: Arc<dyn Fn(TrayCommand) + Send + Sync>,
    img_idle: TrayIconImg,
    img_recording: TrayIconImg,
    img_transcribing: TrayIconImg,
) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            TrayMsg::SetStatus(status, tip) => {
                let img = match status {
                    TrayStatus::Idle => img_idle.clone(),
                    TrayStatus::Recording => img_recording.clone(),
                    TrayStatus::Transcribing => img_transcribing.clone(),
                };
                let _ = tray.set_icon(Some(img));
                let _ = tray.set_tooltip(Some(tip));
            }
            TrayMsg::SyncMenuState(_) | TrayMsg::ShowContextMenu(_, _) => {}
            TrayMsg::Destroy => break,
        }
    }
    drop(tray);
}

/// Immediately reveal, un-minimize, focus, and force a `WM_PAINT` on the main
/// Murmur Win32 HWND — even from a background tray/single-instance thread!
#[cfg(windows)]
pub fn force_show_main_window(hwnd: isize) {
    use windows_sys::Win32::Graphics::Gdi::{
        RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, SW_RESTORE, SW_SHOW,
        SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, ShowWindow,
    };

    if hwnd == 0 {
        return;
    }
    unsafe {
        let h = hwnd as _;
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        } else {
            ShowWindow(h, SW_SHOW);
        }
        // Briefly pulse HWND_TOPMOST -> HWND_NOTOPMOST so Windows reliably surfaces the window
        // above Chrome/Electron even when triggered from a background global hotkey thread!
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, flags);
        let _ = SetWindowPos(h, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        let _ = RedrawWindow(
            h,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_FRAME,
        );
    }
}

#[cfg(not(windows))]
pub fn force_show_main_window(_hwnd: isize) {}

#[inline]
fn icon_spectrum(t: f32) -> (f32, f32, f32) {
    let a = std::f32::consts::TAU * t;
    let r = (0.54 + 0.46 * a.cos()).clamp(0.0, 1.0);
    let g = (0.54 + 0.46 * (a - 2.094_395_2).cos()).clamp(0.0, 1.0);
    let b = (0.54 + 0.46 * (a - 4.188_790_3).cos()).clamp(0.0, 1.0);
    (r, g, b)
}

/// Generate (and memoize) Murmur's rainbow capsule emblem (4×4 MSAA SDF, matching
/// `build.rs` PE icon pixel-for-pixel in Idle). Caching eliminates repeated CPU MSAA work on boot!
pub fn render_orb_rgba(size: u32, status: TrayStatus) -> Vec<u8> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    type OrbCache = Mutex<HashMap<(u32, u8), Vec<u8>>>;
    static CACHE: OnceLock<OrbCache> = OnceLock::new();
    let key = (
        size,
        match status {
            TrayStatus::Idle => 0,
            TrayStatus::Recording => 1,
            TrayStatus::Transcribing => 2,
        },
    );
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = map.lock().get(&key) {
        return hit.clone();
    }
    let rendered = render_orb_rgba_uncached(size, status);
    map.lock().insert(key, rendered.clone());
    rendered
}

fn render_orb_rgba_uncached(size: u32, status: TrayStatus) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 * 0.5;
    let scale = half;
    let hw = 0.94f32;
    let hh = 0.62f32;
    let r_cap = hh;
    let straight_x = hw - r_cap;

    const SUB: usize = 4;
    const INV_N: f32 = 1.0 / (SUB * SUB) as f32;

    for y in 0..size {
        for x in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..SUB {
                let fy = y as f32 + (sy as f32 + 0.5) / SUB as f32;
                let dy = (fy - half) / scale;
                for sx in 0..SUB {
                    let fx = x as f32 + (sx as f32 + 0.5) / SUB as f32;
                    let dx = (fx - half) / scale;

                    // Optional glowing live crimson dot at top-right when actively recording
                    if status == TrayStatus::Recording {
                        let dot_d = (dx - 0.74).hypot(dy + 0.62);
                        if dot_d < 0.22 {
                            acc_r += 1.0;
                            acc_g += 0.24;
                            acc_b += 0.34;
                            acc_a += 1.0;
                            continue;
                        }
                    }

                    let qx = (dx.abs() - straight_x).max(0.0);
                    let qy = dy.abs();
                    let d = qx.hypot(qy) - r_cap;

                    // Crisp clean cutout outside capsule (zero muddy gray fringe on 16/32 px tray icons!)
                    if d > 0.0 {
                        continue;
                    }

                    let top_grad = ((-dy / hh + 1.0) * 0.5).clamp(0.0, 1.0);
                    let dome =
                        (1.0 - (dx * dx * 0.48 + (dy + 0.12) * (dy + 0.12) * 1.1)).max(0.0);
                    let mut cr = 0.048 + 0.056 * top_grad + 0.028 * dome;
                    let mut cg = 0.056 + 0.066 * top_grad + 0.036 * dome;
                    let mut cb = 0.092 + 0.094 * top_grad + 0.058 * dome;

                    let top_shadow = ((-d) / 0.18).clamp(0.0, 1.0);
                    let top_tint = (1.0 - top_shadow) * ((-dy / hh).max(0.0));
                    cr *= 1.0 - 0.28 * top_tint;
                    cg *= 1.0 - 0.24 * top_tint;
                    cb *= 1.0 - 0.16 * top_tint;

                    let env = (1.0 - (dx / 0.84).powi(2)).max(0.0).powf(1.15);
                    let y1 = 0.28 * env * (dx * 3.75).sin();
                    let y2 = -0.25 * env * (dx * 3.25 + 0.85).sin();
                    let y3 = 0.11 * env * (dx * 5.0 - 0.45).cos();

                    let d1 = (dy - y1).abs();
                    let d2 = (dy - y2).abs();
                    let d3 = (dy - y3).abs();

                    let (r1, g1, b1) = match status {
                        TrayStatus::Idle => icon_spectrum(0.48 + dx * 0.26),
                        TrayStatus::Recording => (1.0, 0.26, 0.44),
                        TrayStatus::Transcribing => (0.24, 0.90, 0.88),
                    };
                    let (r2, g2, b2) = match status {
                        TrayStatus::Idle => icon_spectrum(0.74 + dx * 0.24),
                        TrayStatus::Recording => (0.94, 0.36, 0.92),
                        TrayStatus::Transcribing => (0.46, 0.64, 1.0),
                    };

                    let glow1 = (-(d1 * d1) / 0.032).exp() * 0.56 * env;
                    let core1 = (-(d1 * d1) / 0.0042).exp() * 0.92 * env;
                    let glow2 = (-(d2 * d2) / 0.032).exp() * 0.54 * env;
                    let core2 = (-(d2 * d2) / 0.0042).exp() * 0.88 * env;
                    let core3 = (-(d3 * d3) / 0.0034).exp() * 0.74 * env;

                    let wave_calm = 1.0 - 0.30 * (-(dx * dx) / 0.18).exp();
                    cr += (r1 * (glow1 + core1) + r2 * (glow2 + core2) + core3 * 0.96) * wave_calm;
                    cg += (g1 * (glow1 + core1) + g2 * (glow2 + core2) + core3 * 0.98) * wave_calm;
                    cb += (b1 * (glow1 + core1) + b2 * (glow2 + core2) + core3 * 1.00) * wave_calm;

                    let cross = (core1 * core2 * 1.7).min(0.45) * wave_calm;
                    cr += cross;
                    cg += cross;
                    cb += cross;

                    let edge_in = (-d).max(0.0);
                    let rim = (1.0 - (edge_in / 0.14).clamp(0.0, 1.0)).powf(2.2);
                    let angle = dy.atan2(dx) / std::f32::consts::TAU;
                    let (rr, rg, rb) = match status {
                        TrayStatus::Idle => icon_spectrum(angle + 0.55),
                        TrayStatus::Recording => (1.0, 0.32, 0.52),
                        TrayStatus::Transcribing => (0.30, 0.88, 0.96),
                    };
                    let top_arc = ((-dy / hh - 0.12).max(0.0) * 1.35).min(1.0);
                    let rim_prism = rim * 0.48;
                    let rim_spec = rim * (0.18 + 0.58 * top_arc);
                    cr += rr * rim_prism + rim_spec;
                    cg += rg * rim_prism + rim_spec;
                    cb += rb * rim_prism + rim_spec;

                    // Crisp 1 px smoked outer bevel so the capsule pops sharply on light taskbars too
                    let outer_bevel = (1.0 - (edge_in / 0.036).clamp(0.0, 1.0)).powf(1.8);
                    cr *= 1.0 - 0.36 * outer_bevel;
                    cg *= 1.0 - 0.34 * outer_bevel;
                    cb *= 1.0 - 0.30 * outer_bevel;

                    let hl_y = dy + hh * 0.64;
                    let hl_env = (1.0 - (dx / 0.66).powi(2)).max(0.0);
                    let hl = (-(hl_y * hl_y) / 0.012).exp() * hl_env * 0.22;
                    cr += hl;
                    cg += hl;
                    cb += hl;

                    // Foreground acoustic mark: 3 luminous pure-white asymmetric vertical bars (8 : 15 : 10.5)
                    const BARS: [(f32, f32); 3] = [(-0.22, 0.175), (0.00, 0.330), (0.22, 0.232)];
                    const BAR_R: f32 = 0.056;
                    let mut bar_d = f32::MAX;
                    let mut sh_d = f32::MAX;
                    for &(bx, bh) in &BARS {
                        let sy_bar = (bh - BAR_R).max(0.0);
                        bar_d = bar_d.min((dx - bx).hypot((dy.abs() - sy_bar).max(0.0)) - BAR_R);
                        sh_d = sh_d.min(
                            (dx - bx).hypot(((dy - 0.028).abs() - sy_bar).max(0.0)) - BAR_R,
                        );
                    }
                    if sh_d < 0.15 {
                        let sh = (1.0 - (sh_d.max(0.0) / 0.15)).powi(2) * 0.64;
                        cr *= 1.0 - sh;
                        cg *= 1.0 - sh;
                        cb *= 1.0 - sh;
                    }
                    if bar_d < 0.0 {
                        let sheen = ((-dy / 0.36 + 1.0) * 0.5).clamp(0.0, 1.0);
                        cr = 0.93 + 0.07 * sheen;
                        cg = 0.945 + 0.055 * sheen;
                        cb = 0.97 + 0.03 * sheen;
                    }

                    acc_r += cr.clamp(0.0, 1.0);
                    acc_g += cg.clamp(0.0, 1.0);
                    acc_b += cb.clamp(0.0, 1.0);
                    acc_a += 1.0;
                }
            }

            let a = (acc_a * INV_N).clamp(0.0, 1.0);
            let idx = ((y * size + x) * 4) as usize;
            if a > 0.04 {
                let inv_a = 1.0 / (acc_a * INV_N);
                rgba[idx] = ((acc_r * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 1] = ((acc_g * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 2] = ((acc_b * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 3] = (a * 255.0) as u8;
            }
        }
    }
    rgba
}

fn make_orb_icon(status: TrayStatus) -> Result<TrayIconImg> {
    let rgba = render_orb_rgba(32, status);
    TrayIconImg::from_rgba(rgba, 32, 32).map_err(|e| anyhow!("Tray icon RGBA error: {e}"))
}
