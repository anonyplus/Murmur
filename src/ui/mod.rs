//! Frameless Native Liquid Glass Dashboard powered by `MasterKPG/rust-glass` (`Quality::Full`).
//!
//! Designed with disciplined native desktop craft (zero generic web chrome, zero candy icons,
//! zero visible scrollbars, zero redundant hero/preview cards):
//! - **Frameless Windows 11 Window:** Strips the generic black OS titlebar via
//!   `window.set_decorations(false)` + native `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`,
//!   native `HTCAPTION` window drag, and whisper-minimal `–` / `×` controls in the top bar.
//! - **Compact Floating Top Navigation Bar:** Replaces the left sidebar with a horizontal
//!   `rust-glass` `Material::BLOB` gliding Liquid Glass capsule (`History` · `Models` ·
//!   `Vocabulary` · `Settings`) that lifts, stretches horizontally with velocity, and splits
//!   rainbow prism dispersion across labels when clicked or dragged.
//! - **Zero Visible Scrollbars (`silent_scroll`):** Silky spring-damped wheel scrolling with
//!   soft top/bottom `Feather` dissolution and zero browser-style scrollbar rail.
//! - **Subtle Crafted Micro-Animations:** Gentle spring page-switch fade/settle, hover-faded
//!   row actions, tactile glass toggle chips, and live voice-reactive brand dot.

pub mod history_view;
pub mod models_view;
pub mod settings_view;
pub mod vocab_view;

use crate::audio;
use crate::coordinator::{AppCore, CoordinatorStage, UiSnapshot};
use crate::history::{HistoryEntry, StorageStats};
use crate::settings::{ColorTheme, ThemeMode};
use crate::tray::{TrayCommand, TrayController, TrayMenuState, TrayStatus};
use parking_lot::Mutex;
use rust_glass::context::{Cursor, Sense};
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::{Painter, Quality, Waker};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU16, Ordering};
use std::time::Duration;

static ACTIVE_COLOR_THEME: AtomicU8 = AtomicU8::new(0);
static ACTIVE_ANIM_SPEED_X100: AtomicU16 = AtomicU16::new(100);

/// Active global animation speed multiplier (`0.5` relaxed .. `2.0` snappy, default `1.0`).
pub fn active_anim_speed() -> f32 {
    (ACTIVE_ANIM_SPEED_X100.load(Ordering::Relaxed) as f32 / 100.0).clamp(0.5, 2.0)
}

/// Critically-damped studio spring tuning scaled cleanly by user's `animation_speed`.
pub fn anim_tuning(base_secs: f32) -> Tuning {
    Tuning::new((base_secs / active_anim_speed()).clamp(0.035, 0.55), 1.0)
}
#[cfg(windows)]
static SYSTEM_THEME_DIRTY: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static ORIG_MAIN_WNDPROC: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static GLOBAL_UI_WAKER: Mutex<Option<Waker>> = Mutex::new(None);

const SPRING_POINTS: f32 = 0.01;
const TOP_BAR_HEIGHT: f32 = 58.0;
const EDGE_PAD: f32 = 22.0;

/// Complete studio-glass color specification for a `(ColorTheme, dark_mode)` pair.
#[derive(Clone, Copy, Debug)]
pub struct PaletteSpec {
    pub accent: Color,
    pub secondary: Color,
    pub bg_top: Color,
    pub bg_bot: Color,
    pub pool_top: Color,
    pub pool_br: Color,
    pub pool_bl: Color,
    pub surface_tint: Color,
    pub border_tint: Color,
    pub spec_tint: Color,
    pub dwm_border_bgr: u32,
}

pub fn palette(theme: ColorTheme, dark: bool) -> PaletteSpec {
    match (theme, dark) {
        (ColorTheme::StudioAmber, true) => PaletteSpec {
            accent: Color::hex(0xE59A4E),
            secondary: Color::hex(0x4ECDC4),
            bg_top: Color::hex(0x0B0A0C),
            bg_bot: Color::hex(0x131114),
            pool_top: Color::hex(0x7A4417).alpha(0.24),
            pool_br: Color::hex(0x123C3B).alpha(0.20),
            pool_bl: Color::hex(0x3B2112).alpha(0.18),
            surface_tint: Color::hex(0xFFF6EC),
            border_tint: Color::hex(0xFFF2E2),
            spec_tint: Color::hex(0xFFE7C7),
            dwm_border_bgr: 0x002A_221C,
        },
        (ColorTheme::StudioAmber, false) => PaletteSpec {
            accent: Color::hex(0xC46D1E),
            secondary: Color::hex(0x1B8E87),
            bg_top: Color::hex(0xF4F0E9),
            bg_bot: Color::hex(0xEAE4DB),
            pool_top: Color::hex(0xF2B880).alpha(0.24),
            pool_br: Color::hex(0x8FD5CE).alpha(0.18),
            pool_bl: Color::hex(0xE7C8A8).alpha(0.14),
            surface_tint: Color::hex(0x2B2118),
            border_tint: Color::hex(0x2B2118),
            spec_tint: Color::WHITE,
            dwm_border_bgr: 0x00D8_D3CE,
        },
        (ColorTheme::MineralJade, true) => PaletteSpec {
            accent: Color::hex(0x38D39F),
            secondary: Color::hex(0x66BDF6),
            bg_top: Color::hex(0x070B0D),
            bg_bot: Color::hex(0x0F161A),
            pool_top: Color::hex(0x105A47).alpha(0.26),
            pool_br: Color::hex(0x113B5E).alpha(0.22),
            pool_bl: Color::hex(0x0E3230).alpha(0.20),
            surface_tint: Color::hex(0xECFBF6),
            border_tint: Color::hex(0xDDF6EE),
            spec_tint: Color::hex(0xB7F2DF),
            dwm_border_bgr: 0x0024_2D27,
        },
        (ColorTheme::MineralJade, false) => PaletteSpec {
            accent: Color::hex(0x0E8C66),
            secondary: Color::hex(0x236EA8),
            bg_top: Color::hex(0xEEF3F5),
            bg_bot: Color::hex(0xE1EAEF),
            pool_top: Color::hex(0x7FE2C2).alpha(0.24),
            pool_br: Color::hex(0x94CCF0).alpha(0.20),
            pool_bl: Color::hex(0xB7DFD3).alpha(0.14),
            surface_tint: Color::hex(0x14262A),
            border_tint: Color::hex(0x14262A),
            spec_tint: Color::WHITE,
            dwm_border_bgr: 0x00DA_E1E3,
        },
        (ColorTheme::Rosewood, true) => PaletteSpec {
            accent: Color::hex(0xE47B97),
            secondary: Color::hex(0xE6B16A),
            bg_top: Color::hex(0x0D090C),
            bg_bot: Color::hex(0x161015),
            pool_top: Color::hex(0x6D2641).alpha(0.25),
            pool_br: Color::hex(0x5B3D1A).alpha(0.20),
            pool_bl: Color::hex(0x36192C).alpha(0.18),
            surface_tint: Color::hex(0xFDF0F4),
            border_tint: Color::hex(0xF8E4EC),
            spec_tint: Color::hex(0xFFD6E4),
            dwm_border_bgr: 0x002B_1F28,
        },
        (ColorTheme::Rosewood, false) => PaletteSpec {
            accent: Color::hex(0xB83D64),
            secondary: Color::hex(0xB46B22),
            bg_top: Color::hex(0xF5EFF2),
            bg_bot: Color::hex(0xEBE1E6),
            pool_top: Color::hex(0xF0A6BE).alpha(0.24),
            pool_br: Color::hex(0xEBC494).alpha(0.18),
            pool_bl: Color::hex(0xDFC4D0).alpha(0.14),
            surface_tint: Color::hex(0x2D1922),
            border_tint: Color::hex(0x2D1922),
            spec_tint: Color::WHITE,
            dwm_border_bgr: 0x00E0_D5DA,
        },
        (ColorTheme::Monochrome, true) => PaletteSpec {
            accent: Color::hex(0xE8EBF0),
            secondary: Color::hex(0x9BA4B4),
            bg_top: Color::hex(0x08090B),
            bg_bot: Color::hex(0x111317),
            pool_top: Color::hex(0x4E5460).alpha(0.18),
            pool_br: Color::hex(0x2D323C).alpha(0.16),
            pool_bl: Color::hex(0x23272E).alpha(0.15),
            surface_tint: Color::hex(0xF5F7FA),
            border_tint: Color::hex(0xE8ECF2),
            spec_tint: Color::WHITE,
            dwm_border_bgr: 0x002A_2826,
        },
        (ColorTheme::Monochrome, false) => PaletteSpec {
            accent: Color::hex(0x1B1E24),
            secondary: Color::hex(0x525B6B),
            bg_top: Color::hex(0xF5F6F8),
            bg_bot: Color::hex(0xEAECEF),
            pool_top: Color::hex(0xC8CDD6).alpha(0.22),
            pool_br: Color::hex(0xBCC3CF).alpha(0.16),
            pool_bl: Color::hex(0xD2D6DE).alpha(0.14),
            surface_tint: Color::hex(0x14171C),
            border_tint: Color::hex(0x14171C),
            spec_tint: Color::WHITE,
            dwm_border_bgr: 0x00DC_D9D6,
        },
    }
}

pub fn active_color_theme() -> ColorTheme {
    ColorTheme::from_index(ACTIVE_COLOR_THEME.load(Ordering::Relaxed) as usize)
}

pub fn active_palette(ctx: &Context) -> PaletteSpec {
    palette(active_color_theme(), ctx.theme.dark)
}

/// Exact RGB triplet of the active palette accent (for native Win32 windows like Quick Note).
pub fn palette_accent_rgb(theme: ColorTheme, dark: bool) -> (u8, u8, u8) {
    let c = palette(theme, dark).accent;
    (
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Hairline horizontal divider tuned for whisper-quiet editorial hierarchy.
pub fn hairline(ui: &mut Ui) {
    let w = ui.available_width();
    let r = ui.allocate_min(vec2(w, 1.0), vec2(20.0, 1.0));
    let pal = active_palette(ui.ctx);
    let c = pal.border_tint.alpha(if ui.ctx.theme.dark { 0.075 } else { 0.080 });
    ui.painter().fill(r, 0.0, c);
}

/// Murmur secondary acoustic accent (Seafoam Quartz in Studio Amber, Glacier Sky in Mineral Jade).
pub fn accent_secondary(ctx: &Context) -> Color {
    active_palette(ctx).secondary
}

/// Chamfered architectural Studio Glass button variants (zero stock iOS capsule pill!).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MurmurBtn {
    Quiet,
    Primary,
    Danger,
}

/// Crisp `6 px` chamfered Studio Glass button with subtle top Fresnel catchlight, silky
/// hover response, and zero expensive per-button fullscreen backdrop copies.
pub fn murmur_button(ui: &mut Ui, label: &str, style: MurmurBtn) -> Response {
    murmur_button_min_w(ui, label, style, 34.0)
}

/// Fixed minimum-width variant of [`murmur_button`] so dynamic state labels
/// (`Check for Updates` / `Checking...`, `Record` / `Cancel`, `Edit ▾` / `Edit ▴`)
/// keep a rock-solid constant width with zero layout ripple!
pub fn murmur_button_min_w(ui: &mut Ui, label: &str, style: MurmurBtn, min_w: f32) -> Response {
    let id = ui.next_id();
    let txt_style = TextStyle::new(12.0).weight(if style == MurmurBtn::Primary {
        Weight::Semibold
    } else {
        Weight::Medium
    });
    let layout = ui.layout_text(label, &txt_style);
    let w = (layout.size.x + 24.0).max(min_w);
    let h = 28.0;
    let rect = ui.allocate_fixed(vec2(w, h));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered, anim_tuning(0.12));
    let press = ui
        .ctx
        .animate_bool(id.with("p"), r.held, anim_tuning(0.09));
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let danger = Color::hex(0xDF5855);

    let (fill, border, text_col, spec_a) = match style {
        MurmurBtn::Quiet => (
            pal.surface_tint.alpha(if dark {
                0.055 + 0.045 * hov - 0.015 * press
            } else {
                0.045 + 0.040 * hov + 0.015 * press
            }),
            pal.border_tint.alpha(if dark {
                0.12 + 0.10 * hov
            } else {
                0.13 + 0.10 * hov
            }),
            ui.surface.text_color().fade(0.84 + 0.16 * hov),
            if dark { 0.10 + 0.06 * hov } else { 0.55 },
        ),
        MurmurBtn::Primary => (
            pal.accent.alpha(if dark {
                0.86 + 0.12 * hov - 0.10 * press
            } else {
                0.90 + 0.08 * hov - 0.08 * press
            }),
            pal.spec_tint.alpha(if dark { 0.28 + 0.18 * hov } else { 0.22 }),
            if dark { Color::hex(0x0B0C0E) } else { Color::WHITE },
            0.28,
        ),
        MurmurBtn::Danger => (
            danger.alpha(if dark {
                0.20 + 0.14 * hov - 0.05 * press
            } else {
                0.14 + 0.12 * hov
            }),
            danger.alpha(0.45 + 0.22 * hov),
            if dark {
                Color::hex(0xFCA5A5)
            } else {
                Color::hex(0xB91C1C)
            },
            0.10,
        ),
    };

    {
        let mut p = ui.painter();
        if style == MurmurBtn::Primary {
            p.shadow(
                rect.expand(1.0),
                6.0,
                7.0,
                pal.accent.alpha(if dark { 0.22 + 0.10 * hov } else { 0.16 }),
            );
        }
        p.fill(rect, 6.0, fill);
        p.stroke(rect, 6.0, 1.0, border);
        // Subtle machined top specular catchlight
        let spec = Rect::from_min_size(
            vec2(rect.min.x + 6.0, rect.min.y + 0.6),
            vec2((rect.width() - 12.0).max(0.0), 1.0),
        );
        p.fill(spec, 0.0, pal.spec_tint.alpha(spec_a));
        p.text_centered(rect, &layout, text_col, 1.0);
    }

    r
}

/// Signature Murmur **Illuminated Glass Rocker Switch** — crisp chamfered studio hardware
/// channel (`46×22 px`, `5 px` radius) with a sliding machined crystal actuator block +
/// luminous grip notch (zero expensive per-knob fullscreen GPU backdrop copy!).
pub fn murmur_toggle(ui: &mut Ui, on: &mut bool) -> bool {
    let id = ui.next_id();
    let rect = ui.allocate_fixed(vec2(46.0, 22.0));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let mut changed = false;
    if r.clicked {
        *on = !*on;
        changed = true;
    }

    let t = ui
        .ctx
        .animate_bool(id.with("t"), *on, anim_tuning(0.13));
    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered, anim_tuning(0.12));
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;

    // Recessed architectural glass channel
    let off_fill = pal.surface_tint.alpha(if dark {
        0.055 + 0.03 * hov
    } else {
        0.075 + 0.03 * hov
    });
    let on_fill = accent.alpha(if dark { 0.28 } else { 0.24 });
    let ch_fill = off_fill.lerp(on_fill, t);
    let ch_border = pal
        .border_tint
        .alpha(if dark { 0.13 + 0.07 * hov } else { 0.16 + 0.07 * hov })
        .lerp(accent.alpha(0.62), t);

    // Sliding chamfered machined crystal actuator block (`20×16 px`)
    let pad = 3.0;
    let knob_w = 20.0;
    let knob_h = rect.height() - pad * 2.0;
    let x_off = rect.min.x + pad;
    let x_on = rect.max.x - pad - knob_w;
    let kx = x_off + (x_on - x_off) * t;
    let knob_rect = Rect::from_min_size(vec2(kx, rect.min.y + pad), vec2(knob_w, knob_h));

    {
        let mut p = ui.painter();
        p.fill(rect, 5.0, ch_fill);
        p.stroke(rect, 5.0, 1.0, ch_border);
        // Micro studio status indices inside track: glowing vertical slit on left (ON)
        let slit_r =
            Rect::from_center_size(vec2(rect.min.x + 11.0, rect.center().y), vec2(1.8, 7.5));
        p.fill(slit_r, 1.0, accent.alpha(0.88 * t));
        // Quiet etched micro dot on right (OFF)
        let dot_r =
            Rect::from_center_size(vec2(rect.max.x - 11.0, rect.center().y), vec2(4.5, 4.5));
        p.stroke(
            dot_r,
            Corner::Capsule,
            1.0,
            pal.border_tint
                .alpha((if dark { 0.24 } else { 0.28 }) * (1.0 - t)),
        );

        // Soft elevation shadow + machined glass crystal actuator cap
        p.shadow(
            knob_rect.expand(0.5),
            3.5,
            5.0,
            Color::BLACK.alpha(if dark { 0.34 } else { 0.14 }),
        );
        let cap_top = if dark {
            pal.surface_tint.alpha(0.28 + 0.12 * t + 0.06 * hov)
        } else {
            Color::WHITE.alpha(0.96)
        };
        let cap_bot = if dark {
            pal.surface_tint.alpha(0.14 + 0.08 * t + 0.04 * hov)
        } else {
            pal.bg_bot.alpha(0.95)
        };
        p.gradient(knob_rect, 3.5, cap_top, cap_bot, vec2(0.0, 1.0));
        p.stroke(
            knob_rect,
            3.5,
            0.9,
            if dark {
                pal.spec_tint.alpha(0.30 + 0.24 * t)
            } else {
                pal.border_tint.alpha(0.18)
            },
        );
        // Top 1 px Fresnel catchlight
        let spec = Rect::from_min_size(
            vec2(knob_rect.min.x + 3.0, knob_rect.min.y + 0.6),
            vec2(knob_rect.width() - 6.0, 1.0),
        );
        p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.38 } else { 0.85 }));
        // Machined center grip hairline on the crystal actuator
        let grip = Rect::from_center_size(knob_rect.center(), vec2(1.5, 7.5));
        p.fill(
            grip,
            0.8,
            if dark {
                pal.surface_tint.alpha(0.45).lerp(accent, t * 0.88)
            } else {
                pal.border_tint.alpha(0.32).lerp(accent, t * 0.90)
            },
        );
    }

    changed
}

/// Signature Murmur **Calibrated Studio Glass Fader** — recessed precision groove with
/// 5 calibration micro-ticks and a vertical chamfered crystal fader cap etched with a
/// luminous index hairline (120 FPS lag-free dragging!).
pub fn murmur_slider(
    ui: &mut Ui,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    tint: Color,
) -> bool {
    let id = ui.next_id();
    let rect = ui.allocate_fixed(vec2(width, 26.0));
    let r = ui.interact(id, rect, Sense::Drag);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);
    let pad_x = 7.0;
    let track_l = rect.min.x + pad_x;
    let track_r = rect.max.x - pad_x;
    let track_w = (track_r - track_l).max(1.0);

    let mut changed = false;
    if (r.held || r.pressed)
        && let Some(pt) = r.pointer
    {
        let norm = ((pt.x - track_l) / track_w).clamp(0.0, 1.0);
        let next = min_v + norm * span;
        if (next - *val).abs() > 1e-4 {
            *val = next;
            changed = true;
        }
    }

    let norm = ((*val - min_v) / span).clamp(0.0, 1.0);
    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered || r.held, Tuning::new(0.12, 1.0));
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let cy = rect.center().y - 2.0;

    let cap_w = 11.0 + 1.2 * hov;
    let cap_h = 19.0 + 1.4 * hov;
    let cx = track_l + track_w * norm;
    let cap_rect = Rect::from_center_size(vec2(cx, cy), vec2(cap_w, cap_h));

    {
        let mut p = ui.painter();
        // Precision recessed fader groove
        let groove = Rect::from_min_size(vec2(track_l, cy - 1.8), vec2(track_w, 3.6));
        p.fill(groove, 2.0, pal.surface_tint.alpha(if dark { 0.09 } else { 0.11 }));
        // Active luminous fill bar
        let fill_w = (track_w * norm).max(0.0);
        if fill_w > 0.5 {
            let fill_r = Rect::from_min_size(vec2(track_l, cy - 1.8), vec2(fill_w, 3.6));
            p.shadow(fill_r.expand(1.5), 2.0, 5.5, tint.alpha(0.30));
            p.fill(fill_r, 2.0, tint.alpha(0.88));
        }
        // Five subtle studio calibration tick marks underneath the groove
        for i in 0..=4 {
            let frac = i as f32 * 0.25;
            let tx = track_l + track_w * frac;
            let major = i == 0 || i == 2 || i == 4;
            let tick_h = if major { 4.0 } else { 2.5 };
            let tick_r = Rect::from_min_size(vec2(tx - 0.5, cy + 4.5), vec2(1.0, tick_h));
            p.fill(
                tick_r,
                0.0,
                pal.border_tint.alpha(if dark {
                    if major { 0.20 } else { 0.11 }
                } else if major {
                    0.22
                } else {
                    0.12
                }),
            );
        }

        // Vertical chamfered machined crystal fader cap (`11×19 px`)
        p.shadow(
            cap_rect.expand(0.6),
            3.5,
            6.0,
            Color::BLACK.alpha(if dark { 0.36 } else { 0.15 }),
        );
        let cap_top = if dark {
            pal.surface_tint.alpha(0.30 + 0.10 * hov)
        } else {
            Color::WHITE.alpha(0.96)
        };
        let cap_bot = if dark {
            pal.surface_tint.alpha(0.15 + 0.06 * hov)
        } else {
            pal.bg_bot.alpha(0.96)
        };
        p.gradient(cap_rect, 3.5, cap_top, cap_bot, vec2(0.0, 1.0));
        p.stroke(
            cap_rect,
            3.5,
            0.9,
            if dark {
                pal.spec_tint.alpha(0.34 + 0.22 * hov)
            } else {
                pal.border_tint.alpha(0.22)
            },
        );
        // Centered glowing precision index line down the crystal fader cap
        let idx_line = Rect::from_center_size(cap_rect.center(), vec2(1.6, cap_h - 8.0));
        p.fill(idx_line, 0.8, tint);
    }

    changed
}

/// Signature Murmur **Chamfered Glass Prism Selector** — crisp architectural bay (`6 px`
/// radius) with a spring-gliding refractive `ui.glass` crystal prism + glowing bottom
/// accent rail (zero Apple pill-in-pill!).
pub fn murmur_segment(ui: &mut Ui, selected: &mut usize, labels: &[&str], width: f32) -> bool {
    if labels.is_empty() {
        return false;
    }
    let id = ui.next_id();
    let n = labels.len();
    let h = 30.0;
    let pad = 3.0;
    let rect = ui.allocate_fixed(vec2(width, h));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let inner_w = (width - pad * 2.0).max(1.0);
    let item_w = inner_w / n as f32;
    let before = *selected;

    if r.clicked
        && let Some(pt) = r.pointer
    {
        let idx = (((pt.x - (rect.min.x + pad)) / item_w).floor().max(0.0) as usize).min(n - 1);
        *selected = idx;
    }

    let changed = *selected != before;
    let target_x = item_w * (*selected as f32 + 0.5);
    let mut pos: Spring = ui.ctx.try_get(id.with("pos")).unwrap_or_else(|| Spring::new(target_x));
    if pos.step_within(target_x, anim_tuning(0.15), ui.ctx.dt, 0.05) {
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id.with("pos"), pos);

    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;
    let prism_rect = Rect::from_center_size(
        vec2(rect.min.x + pad + pos.value, rect.center().y),
        vec2((item_w - 2.0).max(8.0), h - pad * 2.0),
    );

    // Outer architectural smoked bay
    {
        let mut p = ui.painter();
        p.fill(rect, 6.0, pal.surface_tint.alpha(if dark { 0.042 } else { 0.050 }));
        p.stroke(rect, 6.0, 1.0, pal.border_tint.alpha(if dark { 0.095 } else { 0.11 }));
    }

    // Gliding chamfered refractive crystal prism (`ui.glass`!)
    let mat = Material {
        refraction: 14.0,
        depth: 7.0,
        dispersion: 0.30,
        blur: 1.8,
        haze: 0.0,
        rim: 0.76,
        rim_width: 0.85,
        shadow: 0.09,
        shadow_radius: 6.0,
        shadow_y: 2.0,
        tint: Some(if dark {
            pal.surface_tint.alpha(0.10)
        } else {
            Color::WHITE.alpha(0.68)
        }),
        ..Material::CLEAR
    };
    ui.glass(id.with("g"), prism_rect, 4.5, mat, false);

    let layouts: Vec<_> = labels
        .iter()
        .enumerate()
        .map(|(i, lbl)| {
            let st = TextStyle::new(12.0).weight(if i == *selected {
                Weight::Semibold
            } else {
                Weight::Medium
            });
            ui.layout_text(lbl, &st)
        })
        .collect();

    let text_col = ui.surface.text_color();
    let quiet_col = ui.surface.secondary_color().fade(0.76);
    let mut p = ui.painter();
    p.stroke(prism_rect, 4.5, 0.9, accent.alpha(0.30));
    // Signature glowing 2 px accent underline rail inside the active glass prism
    let line_w = (prism_rect.width() * 0.42).clamp(14.0, 34.0);
    let rail_r = Rect::from_center_size(
        vec2(prism_rect.center().x, prism_rect.max.y - 1.5),
        vec2(line_w, 2.0),
    );
    p.shadow(rail_r.expand(1.5), 1.0, 5.0, accent.alpha(0.55));
    p.fill(rail_r, 1.0, accent);

    for (i, layout) in layouts.iter().enumerate() {
        let cell = Rect::from_min_size(
            vec2(rect.min.x + pad + item_w * i as f32, rect.min.y + pad),
            vec2(item_w, h - pad * 2.0),
        );
        let col = if i == *selected { text_col } else { quiet_col };
        p.text_centered(cell, layout, col, 1.0);
    }

    changed
}

#[derive(Clone, Copy, Debug, Default)]
struct PickerMotion {
    open_t: Spring,
    highlight_y: Spring,
    scroll: Spring,
    scroll_target: f32,
    initialized: bool,
    opened_frame: u64,
    kb_idx: usize,
}

/// Signature Murmur **Top-Nav-Style Gliding Liquid Glass Picker** (replaces sluggish iOS
/// `ComboBox` bubbles!).
///
/// Features the exact same architectural smoked-glass deck & critically-damped gliding
/// `Material::BLOB` crystal prism highlight (with glowing accent rail) as `top_glass_nav`:
/// - Crisp `6 px` chamfered trigger bay with zero idle fullscreen GPU copies
/// - Smooth critically-damped `140 ms` spring open/close on `Order::Popup`
/// - Gliding Liquid Glass highlight bar following pointer hover & Up/Down keys
/// - Built-in zero-scrollbar wheel scroll for long lists (e.g. 18 TinyASR language packs!)
pub fn murmur_picker(
    ui: &mut Ui,
    selected: &mut usize,
    options: &[&str],
    width: f32,
) -> bool {
    if options.is_empty() {
        return false;
    }
    if *selected >= options.len() {
        *selected = 0;
    }

    let id = ui.next_id();
    let h = 30.0f32;
    let rect = ui.allocate_fixed(vec2(width, h));
    let r = ui.interact(id, rect, Sense::Click);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let mut is_open = ui.ctx.popup_open(id);
    let mut st: PickerMotion = ui.ctx.get(id.with("motion"));
    if !st.initialized {
        st.open_t = Spring::new(0.0);
        st.highlight_y = Spring::new(*selected as f32 * 30.0);
        st.scroll = Spring::new(0.0);
        st.scroll_target = 0.0;
        st.kb_idx = *selected;
        st.initialized = true;
    }

    if r.clicked {
        is_open = !is_open;
        ui.ctx.set_popup(id, is_open);
        if is_open {
            st.opened_frame = ui.ctx.frame;
            st.kb_idx = *selected;
            let row_h = 30.0f32;
            let target_row_y = *selected as f32 * row_h;
            st.highlight_y = Spring::new(target_row_y);
            let max_vis = 240.0f32;
            let total_h = options.len() as f32 * row_h;
            if total_h > max_vis {
                let centered = (target_row_y - max_vis * 0.4).clamp(0.0, total_h - max_vis);
                st.scroll_target = centered;
                st.scroll = Spring::new(centered);
            } else {
                st.scroll_target = 0.0;
                st.scroll = Spring::new(0.0);
            }
        }
    }

    let hov = ui
        .ctx
        .animate_bool(id.with("h"), r.hovered || is_open, Tuning::new(0.11, 1.0));
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let accent = pal.accent;

    // Trigger bay (chamfered architectural Studio Glass matching murmur_segment & top_glass_nav!)
    let sel_text = options[*selected];
    let txt_style = TextStyle::new(12.2)
        .weight(Weight::Medium)
        .truncate((width - 36.0).max(24.0));
    let txt_layout = ui.layout_text(sel_text, &txt_style);
    let txt_col = ui.surface.text_color().fade(0.90 + 0.10 * hov);
    let chev_col = ui.surface.secondary_color().lerp(accent, if is_open { 0.85 } else { 0.25 * hov });

    {
        let mut p = ui.painter();
        let fill = pal.surface_tint.alpha(if dark {
            0.048 + 0.036 * hov + if is_open { 0.025 } else { 0.0 }
        } else {
            0.042 + 0.030 * hov + if is_open { 0.020 } else { 0.0 }
        });
        let border = if is_open {
            accent.alpha(0.54)
        } else {
            pal.border_tint.alpha(if dark {
                0.11 + 0.09 * hov
            } else {
                0.12 + 0.09 * hov
            })
        };
        p.fill(rect, 6.0, fill);
        p.stroke(rect, 6.0, 1.0, border);
        let spec = Rect::from_min_size(
            vec2(rect.min.x + 8.0, rect.min.y + 0.6),
            vec2((rect.width() - 16.0).max(0.0), 1.0),
        );
        p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.12 } else { 0.62 }));
        p.text(
            vec2(rect.min.x + 11.0, rect.center().y - txt_layout.size.y * 0.5),
            &txt_layout,
            txt_col,
        );
        p.icon(
            vec2(rect.max.x - 14.0, rect.center().y),
            12.0,
            if is_open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            chev_col,
        );
    }

    // Animate smooth spring open/close (zero sluggish iOS pinch/pour!)
    let dt = ui.ctx.dt;
    let target_open = if is_open { 1.0 } else { 0.0 };
    if st
        .open_t
        .step_within(target_open, anim_tuning(0.13), dt, 0.005)
    {
        ui.ctx.request_repaint();
    }
    let open_v = st.open_t.value.clamp(0.0, 1.0);
    let mut changed = false;

    if is_open || open_v > 0.02 {
        let row_h = 30.0f32;
        let pad = 5.0f32;
        let total_rows_h = options.len() as f32 * row_h;
        let max_list_h = 240.0f32;
        let list_h = total_rows_h.min(max_list_h);
        let full_h = list_h + pad * 2.0;
        let panel_w = width.max(200.0).min(ui.ctx.screen.width() - 24.0);

        let room_below = ui.ctx.screen.max.y - rect.max.y - 12.0;
        let open_above = room_below < full_h && rect.min.y > full_h + 16.0;

        let panel_x = rect
            .min
            .x
            .clamp(ui.ctx.screen.min.x + 10.0, (ui.ctx.screen.max.x - panel_w - 10.0).max(10.0));
        let anim_h = (full_h * (0.72 + 0.28 * open_v)).max(24.0);
        let panel_y = if open_above {
            rect.min.y - 5.0 - anim_h
        } else {
            rect.max.y + 5.0
        };
        let panel_rect = Rect::from_min_size(vec2(panel_x, panel_y), vec2(panel_w, anim_h));
        let list_rect = Rect::from_min_size(
            vec2(panel_rect.min.x + pad, panel_rect.min.y + pad),
            vec2(panel_w - pad * 2.0, (anim_h - pad * 2.0).max(1.0)),
        );

        let pop_layer = ui.ctx.layer(id.with("picker-pop"), rust_glass::context::Order::Popup);

        // Dismiss on Escape or click outside trigger + panel (after opening frame!)
        if is_open && ui.ctx.frame > st.opened_frame {
            let outside_click = ui.ctx.pressed_outside(panel_rect)
                && !ui.ctx.input.pointer.is_some_and(|pt| rect.contains(pt));
            if ui.ctx.input.take_key(rust_glass::input::Key::Escape) || outside_click {
                is_open = false;
                ui.ctx.set_popup(id, false);
            } else if ui.ctx.input.take_key(rust_glass::input::Key::Down) {
                st.kb_idx = (st.kb_idx + 1).min(options.len() - 1);
                let row_y = st.kb_idx as f32 * row_h;
                if row_y + row_h > st.scroll_target + list_h {
                    st.scroll_target = (row_y + row_h - list_h).max(0.0);
                }
                ui.ctx.request_repaint();
            } else if ui.ctx.input.take_key(rust_glass::input::Key::Up) {
                st.kb_idx = st.kb_idx.saturating_sub(1);
                let row_y = st.kb_idx as f32 * row_h;
                if row_y < st.scroll_target {
                    st.scroll_target = row_y;
                }
                ui.ctx.request_repaint();
            } else if ui.ctx.input.take_key(rust_glass::input::Key::Enter) {
                if *selected != st.kb_idx {
                    *selected = st.kb_idx;
                    changed = true;
                }
                is_open = false;
                ui.ctx.set_popup(id, false);
            }
        }

        // Smooth wheel scrolling inside long picker lists (e.g. 18 TinyASR language packs)
        let max_scroll = (total_rows_h - list_h).max(0.0);
        if is_open && max_scroll > 0.5 {
            let wheel = ui.ctx.scroll_area_axes(
                id.with("picker-scroll"),
                panel_rect,
                pop_layer,
                false,
                true,
            );
            if wheel.y != 0.0 {
                st.scroll_target = (st.scroll_target - wheel.y).clamp(0.0, max_scroll);
                ui.ctx.request_repaint();
            }
        }
        st.scroll_target = st.scroll_target.clamp(0.0, max_scroll);
        if st
            .scroll
            .step_within(st.scroll_target, Tuning::new(0.14, 1.0), dt, 0.25)
        {
            ui.ctx.request_repaint();
        }
        let scroll_y = st.scroll.value;

        // Register panel hit blocker FIRST so per-row interactive hits registered AFTER it win!
        // (In rust-glass, later hits on the same layer sit on top of earlier ones!)
        let mut hovered_row: Option<usize> = None;
        let mut clicked_row: Option<usize> = None;
        if is_open {
            let _ = ui.ctx.interact(
                id.with("panel-catch"),
                panel_rect,
                ui.ctx.screen,
                pop_layer,
                Sense::Hover,
            );
            for idx in 0..options.len() {
                let ry = list_rect.min.y + idx as f32 * row_h - scroll_y;
                if ry + row_h < list_rect.min.y - 2.0 || ry > list_rect.max.y + 2.0 {
                    continue;
                }
                let row_r = Rect::from_min_size(vec2(list_rect.min.x, ry), vec2(list_rect.width(), row_h));
                let row_resp = ui.ctx.interact(
                    id.with(("row", idx)),
                    row_r,
                    list_rect,
                    pop_layer,
                    Sense::Click,
                );
                if row_resp.hovered {
                    hovered_row = Some(idx);
                    st.kb_idx = idx;
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if row_resp.clicked {
                    clicked_row = Some(idx);
                }
            }
        }

        if let Some(pick) = clicked_row {
            if *selected != pick {
                *selected = pick;
                changed = true;
            }
            ui.ctx.set_popup(id, false);
        }

        // Gliding Liquid Glass highlight bar (exact same critically-damped glide as top_glass_nav!)
        let focus_idx = hovered_row.unwrap_or(st.kb_idx.min(options.len() - 1));
        let target_hy = focus_idx as f32 * row_h;
        if st
            .highlight_y
            .step_within(target_hy, anim_tuning(0.11), dt, 0.25)
        {
            ui.ctx.request_repaint();
        }

        let panel_mat = Material {
            refraction: 18.0,
            depth: 10.0,
            dispersion: 0.42,
            blur: 8.0,
            haze: 0.16,
            rim: 0.84,
            rim_width: 0.95,
            shadow: 0.22,
            shadow_radius: 18.0,
            shadow_y: 8.0,
            tint: Some(if dark {
                pal.bg_top.alpha(0.84)
            } else {
                Color::WHITE.alpha(0.88)
            }),
            ..Material::CLEAR
        };
        let mut panel_glass = Glass::new(panel_rect, 8.0, panel_mat);
        panel_glass.darkness = Some(if dark { 1.0 } else { 0.0 });

        let hi_y = list_rect.min.y + st.highlight_y.value - scroll_y;
        let hi_rect = Rect::from_min_size(vec2(list_rect.min.x, hi_y), vec2(list_rect.width(), row_h));
        let hi_mat = Material {
            refraction: 20.0,
            depth: 9.0,
            dispersion: 0.85,
            across_dispersion: 0.45,
            blur: 2.0,
            haze: 0.0,
            rim: 0.88,
            rim_width: 0.9,
            shadow: 0.10,
            shadow_radius: 8.0,
            shadow_y: 2.0,
            tint: Some(if dark {
                pal.surface_tint.alpha(0.11)
            } else {
                Color::WHITE.alpha(0.76)
            }),
            ..Material::CLEAR
        };
        let mut hi_glass = Glass::new(hi_rect, 6.0, hi_mat);
        hi_glass.darkness = Some(if dark { 1.0 } else { 0.0 });

        // Pre-layout only visible rows for crisp 120 FPS performance
        let row_layouts: Vec<(usize, Rect, _)> = (0..options.len())
            .filter_map(|idx| {
                let ry = list_rect.min.y + idx as f32 * row_h - scroll_y;
                if ry + row_h < list_rect.min.y - 2.0 || ry > list_rect.max.y + 2.0 {
                    return None;
                }
                let row_r = Rect::from_min_size(vec2(list_rect.min.x, ry), vec2(list_rect.width(), row_h));
                let l_style = TextStyle::new(12.0)
                    .weight(if idx == *selected || idx == focus_idx {
                        Weight::Semibold
                    } else {
                        Weight::Regular
                    })
                    .truncate((list_rect.width() - 34.0).max(24.0));
                let layout = ui.layout_text(options[idx], &l_style);
                Some((idx, row_r, layout))
            })
            .collect();

        let text_primary = ui.surface.text_color();
        let text_quiet = ui.surface.secondary_color().fade(0.84);
        let screen = ui.ctx.screen;

        // Paint floating glass dropdown + gliding prism highlight on Order::Popup
        {
            let mut p = ui.ctx.painter(pop_layer, screen);
            p.opacity = open_v;
            p.shadow(
                panel_rect.expand(1.0),
                8.0,
                16.0,
                Color::BLACK.alpha(if dark { 0.48 } else { 0.16 }),
            );
            p.glass(&panel_glass);
            p.stroke(
                panel_rect,
                8.0,
                1.0,
                pal.border_tint.alpha(if dark { 0.16 } else { 0.14 }),
            );
            let spec = Rect::from_min_size(
                vec2(panel_rect.min.x + 12.0, panel_rect.min.y + 0.6),
                vec2((panel_rect.width() - 24.0).max(0.0), 1.0),
            );
            p.fill(spec, 0.0, pal.spec_tint.alpha(if dark { 0.22 } else { 0.90 }));
        }

        // Clipped list interior with gliding Liquid Glass prism + glowing left accent rail!
        {
            let mut p = ui.ctx.painter(pop_layer, list_rect);
            p.opacity = open_v;

            if hi_rect.max.y >= list_rect.min.y && hi_rect.min.y <= list_rect.max.y {
                p.glass(&hi_glass);
                p.stroke(hi_rect, 6.0, 0.9, accent.alpha(0.38));
                let rail = Rect::from_center_size(
                    vec2(hi_rect.min.x + 3.0, hi_rect.center().y),
                    vec2(2.4, 15.0),
                );
                p.shadow(rail.expand(1.5), Corner::Capsule, 5.0, accent.alpha(0.55));
                p.fill(rail, Corner::Capsule, accent);
            }

            for (idx, row_r, layout) in &row_layouts {
                let is_sel = *idx == *selected;
                let is_hi = *idx == focus_idx;
                let col = if is_sel || is_hi {
                    text_primary
                } else {
                    text_quiet
                };
                p.text(
                    vec2(row_r.min.x + 12.0, row_r.center().y - layout.size.y * 0.5),
                    layout,
                    col,
                );
                if is_sel {
                    p.icon(
                        vec2(row_r.max.x - 14.0, row_r.center().y),
                        12.0,
                        Icon::Check,
                        accent,
                    );
                }
            }
        }
    }

    ui.ctx.set(id.with("motion"), st);
    if changed {
        ui.ctx.request_relayout();
    }
    changed
}
/// Restrained uppercase tracked section micro-heading with warm studio amber signature.
pub fn micro_section_label(ui: &mut Ui, text: &str) {
    let style = TextStyle::new(10.5).weight(Weight::Semibold);
    let col = ui.ctx.theme.accent.fade(if ui.ctx.theme.dark { 0.82 } else { 0.88 });
    ui.styled_text(&text.to_uppercase(), style, col);
}

/// Fixed-width left-aligned label so adjacent sliders NEVER shift horizontally when
/// numeric digits change width (`57%` -> `58%` -> `59%`) while dragging slowly!
pub fn fixed_width_label(ui: &mut Ui, text: &str, width: f32, style: TextStyle, col: Color) {
    let layout = ui.layout_text(text, &style.truncate(width));
    let rect = ui.allocate_fixed(vec2(width, layout.size.y.max(18.0)));
    let text_r = Rect::from_min_size(
        vec2(rect.min.x, rect.center().y - layout.size.y * 0.5),
        layout.size,
    );
    ui.painter().text_centered(text_r, &layout, col, 1.0);
}

/// Single-pass non-wrapping fixed-height horizontal row (`wrap: false`, exact `min.x`).
///
/// Unlike `ui.horizontal_centered` (which uses `Align::Center` + 1-frame-lagged `SizeMem`
/// that can wrap or horizontally shift for 1 frame whenever children change width or toggle),
/// `studio_row` NEVER wraps, NEVER jumps vertically, and NEVER flashes a 1-frame glitch!
pub fn studio_row<R>(ui: &mut Ui, height: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.next_id();
    let w = ui.available_width();
    let r = ui.allocate_min(vec2(w, height), vec2(w.min(120.0), height));
    ui.row_in_rect(id, r, f)
}

/// Clean borderless preference row (left crisp text label, right interactive control —
/// ZERO candy-colored square icons, ZERO 1-frame wrap/shift glitches!).
pub fn pref_row(ui: &mut Ui, label: &str, right: impl FnOnce(&mut Ui)) {
    pref_row_h(ui, 32.0, label, right);
}

/// Height-configurable variant of [`pref_row`] for taller controls (e.g. 48 px anchor grids).
pub fn pref_row_h(ui: &mut Ui, height: f32, label: &str, right: impl FnOnce(&mut Ui)) {
    studio_row(ui, height, |ui| {
        ui.spacing = 10.0;
        let style = TextStyle::new(13.0).weight(Weight::Regular);
        ui.styled_text(label, style, ui.surface.text_color().fade(0.92));
        ui.spacer();
        right(ui);
    });
}

/// Subtle elevated translucent surface container with zero-glitch exact-height relayout.
pub fn subtle_surface<R>(ui: &mut Ui, pad: Vec2, f: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.next_id();
    subtle_surface_inner(ui, id, pad, f)
}

/// Keyed variant of [`subtle_surface`] whose cached height stays stable across conditional siblings
/// (prevents 1-frame border glitches when cards expand or collapse!).
pub fn subtle_surface_id<R>(
    ui: &mut Ui,
    key: impl std::hash::Hash,
    pad: Vec2,
    f: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = ui.make_id(key);
    subtle_surface_inner(ui, id, pad, f)
}

fn subtle_surface_inner<R>(ui: &mut Ui, id: Id, pad: Vec2, f: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.available_width();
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
    // Lay out content FIRST so we know the 100% exact card height on this very pass —
    // zero stale cached height, zero 1-frame border pop, and zero extra relayout pass!
    let (out, used) = ui.in_rect_sized(id.with("body"), inner_max, f);
    let total_h = (used.y + pad.y * 2.0).max(20.0);
    let bg_rect = ui.allocate_min(vec2(w, total_h), vec2(w.min(120.0), total_h));

    let bg_layer = ui
        .ctx
        .layer(Id::new("page-card-backings"), rust_glass::context::Order::Background);
    let dark = ui.ctx.theme.dark;
    let pal = active_palette(ui.ctx);
    let fill_col = pal.surface_tint.alpha(if dark { 0.032 } else { 0.028 });
    let stroke_col = pal.border_tint.alpha(if dark { 0.082 } else { 0.080 });
    let top_spec = pal.spec_tint.alpha(if dark { 0.11 } else { 0.55 });
    let clip = ui.clip;
    let mask = ui.mask;
    let opacity = ui.opacity;
    {
        let mut p = ui.ctx.painter(bg_layer, clip);
        p.opacity = opacity;
        p.with_mask(mask, |p| {
            p.fill(bg_rect, 10.0, fill_col);
            p.stroke(bg_rect, 10.0, 1.0, stroke_col);
            // Subtle architectural top specular catchlight
            let spec_r = Rect::from_min_size(
                vec2(bg_rect.min.x + 12.0, bg_rect.min.y + 0.5),
                vec2((bg_rect.width() - 24.0).max(0.0), 1.0),
            );
            p.fill(spec_r, 0.0, top_spec);
        });
    }
    out
}

// ---------- Zero-Scrollbar Silky Vertical Scroll (`silent_scroll`) ----------

#[derive(Clone, Copy, Default)]
struct SilentScrollState {
    offset: Spring,
    target: f32,
    content_h: f32,
}

/// Smooth spring-damped vertical scroll region with soft top/bottom `Feather` edge fade
/// and **ZERO visible scrollbar** — eliminates the generic browser look completely!
pub fn silent_scroll<R>(
    ui: &mut Ui,
    id_salt: &'static str,
    fade_top: f32,
    fade_bottom: f32,
    inset_top: f32,
    inset_bottom: f32,
    f: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = ui.make_id(id_salt);
    let w = ui.available_width();
    let h = ui.available_height();
    let view = ui.allocate_min(vec2(w, h), vec2(w.min(120.0), h.min(80.0)));

    let mut st: SilentScrollState = ui.ctx.get(id);
    let max_scroll = (st.content_h - h).max(0.0);

    let area = view.intersect(ui.clip);
    let wheel = ui.ctx.scroll_area_axes(id, area, ui.layer, false, true);
    let dt = ui.ctx.dt;

    if wheel.y != 0.0 {
        st.target -= wheel.y;
        ui.ctx.add_scroll_energy(wheel.y * 0.004);
    }

    // Soft elastic bounce at ends
    let end = st.target.clamp(0.0, max_scroll);
    let over = st.target - end;
    if over != 0.0 {
        if wheel.y != 0.0 {
            let lim = if ui.ctx.theme.reduce_motion { 0.5 } else { 36.0 };
            let damp = over.signum() * (1.0 - (-over.abs() / lim).exp()) * lim;
            st.target = end + damp;
        } else {
            let next = over * (-dt * 42.0).exp();
            st.target = end + if next.abs() < 0.35 { 0.0 } else { next };
        }
        ui.ctx.request_repaint();
    }

    if st
        .offset
        .step_within(st.target, Tuning::new(0.16, 1.0), dt, SPRING_POINTS)
    {
        ui.ctx.request_repaint();
    }

    let off = st.offset.value;
    let shown = (off * ui.ctx.pixels_per_point).round() / ui.ctx.pixels_per_point;

    let (old_clip, old_mask) = (ui.clip, ui.mask);
    // Leave generous horizontal room for glass shadows/hover swell while clipping vertically!
    let clip_rect = Rect {
        min: vec2(view.min.x - 24.0, view.min.y),
        max: vec2(view.max.x + 24.0, view.max.y),
    };
    ui.clip = ui.clip.intersect(clip_rect);

    let edge = |o: f32, m: f32| (o / 22.0).clamp(0.0, 1.0) * if m > 0.5 { 1.0 } else { 0.0 };
    let feather = Feather {
        left: 0.0,
        right: 0.0,
        top: fade_top * edge(off, max_scroll),
        bottom: fade_bottom * edge(max_scroll - off, max_scroll),
    };
    if feather.top > 0.5 || feather.bottom > 0.5 {
        ui.mask = ui.painter().add_mask(clip_rect, 0.0, false, feather);
    }

    let body = Rect {
        min: vec2(view.min.x, view.min.y - shown + inset_top),
        max: vec2(view.max.x, view.min.y - shown + inset_top + 1.0e5),
    };
    let (out, used) = ui.in_rect_sized(id.with("body"), body, f);

    ui.clip = old_clip;
    ui.mask = old_mask;

    let total_h = used.y + inset_top + inset_bottom;
    if (total_h - st.content_h).abs() > 0.5 {
        st.content_h = total_h;
        st.target = st.target.clamp(0.0, (total_h - h).max(0.0));
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, st);
    out
}

// ---------- Horizontal Sliding Liquid Glass Top Nav Pill ----------

#[derive(Clone, Copy, Debug, Default)]
struct TopNavMotion {
    pos: Spring,
    lift: Spring,
    chase: Spring,
    initialized: bool,
    dragging: bool,
    drag_offset: f32,
    press_x: f32,
    press_time: f64,
    started_on_active: bool,
}

/// Horizontal sliding `rust-glass` Liquid Glass navigation capsule (`Material::BLOB` +
/// spring velocity stretch + rainbow prism edge splitting):
/// - **Click:** Glides directly to the clicked tab center with zero overshoot!
/// - **Hold & Drag:** Lifts into the stretchy magnifying crystal droplet and follows smoothly!
fn top_glass_nav(ui: &mut Ui, selected: &mut usize, labels: &[&str], item_w: f32) -> bool {
    if labels.is_empty() {
        return false;
    }
    let before = *selected;
    let n = labels.len();
    let track_pad = 4.0f32;
    let pill_h = 30.0f32;
    let track_h = pill_h + track_pad * 2.0;
    let track_w = item_w * n as f32 + track_pad * 2.0;

    let track_rect = ui.allocate_fixed(vec2(track_w, track_h));
    let id = ui.make_id("top-glass-nav");
    let r = ui.interact(id, track_rect, Sense::Drag);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let ox = track_rect.min.x + track_pad;
    let center_for = |idx: usize| item_w * (idx as f32 + 0.5);
    let nearest = |cx: f32| ((cx / item_w).floor().max(0.0) as usize).min(n - 1);

    let mut st: TopNavMotion = ui.ctx.get(id);
    if !st.initialized {
        st.pos = Spring::new(center_for(*selected));
        st.lift = Spring::new(0.0);
        st.chase = Spring::new(0.0);
        st.initialized = true;
    }

    let lo = center_for(0);
    let hi = center_for(n - 1);

    let mut drag_target: Option<f32> = None;
    if r.held {
        if let Some(pt) = r.pointer {
            let local_x = pt.x - ox;
            if r.pressed {
                st.press_x = local_x;
                st.press_time = ui.ctx.time;
                st.dragging = false;
                st.started_on_active = (local_x - st.pos.value).abs() < item_w * 0.52;
                st.drag_offset = if st.started_on_active {
                    local_x - st.pos.value
                } else {
                    0.0
                };
                // Immediately select the clicked tab so quick clicks move cleanly to its center!
                *selected = nearest(local_x);
            } else {
                let moved = (local_x - st.press_x).abs();
                let held_secs = ui.ctx.time - st.press_time;
                let threshold = if st.started_on_active { 3.5 } else { 7.5 };
                if !st.dragging && (moved >= threshold || held_secs >= 0.18) {
                    st.dragging = true;
                    // Anchor grab smoothly at current pill position so there's zero sudden jump!
                    st.drag_offset = if st.started_on_active {
                        st.drag_offset
                    } else {
                        0.0
                    };
                }
            }
            if st.dragging {
                let raw = local_x - st.drag_offset;
                let clamped = raw.clamp(lo, hi);
                let over = (raw - clamped).clamp(-14.0, 14.0) * 0.30;
                drag_target = Some(clamped + over);
                *selected = nearest(clamped);
            }
        }
    } else if st.dragging {
        st.dragging = false;
        *selected = nearest(st.pos.value);
    }

    let changed = before != *selected;
    if changed && st.lift.value < 0.36 {
        st.lift.value = 0.40;
    }

    let dt = ui.ctx.dt;
    let target = drag_target.unwrap_or_else(|| center_for(*selected));
    // Crisp, lag-free critically damped glide (`zeta = 1.0`, zero overshoot!)
    let follow = if drag_target.is_some() {
        anim_tuning(0.075)
    } else {
        anim_tuning(0.16)
    };
    let mut moving = st.pos.step_within(target, follow, dt, SPRING_POINTS);

    let far = (st.pos.value - target).abs() > item_w * 0.16;
    let want_lift = st.dragging || (far && st.lift.value > 0.24);
    let lift_tuning = if want_lift {
        anim_tuning(0.14)
    } else {
        anim_tuning(0.16)
    };
    moving |= st.lift.step(want_lift as u32 as f32, lift_tuning, dt);

    let liquidity = ui.ctx.theme.blob.liquidity.clamp(0.0, 1.0);
    let chase_tuning = Tuning::new(0.24 + 0.14 * liquidity, 1.0);
    moving |= st
        .chase
        .step_within(st.pos.velocity.abs(), chase_tuning, dt, 2.0);

    if moving {
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, st);

    let lift = st.lift.value.clamp(0.0, 1.0);
    let stretch = if !st.dragging {
        0.0
    } else {
        let accel = st.chase.velocity / 1350.0;
        (0.06 + 0.08 * liquidity) * (accel / 1.8).tanh() * lift
    };
    let sx = (1.0 + stretch).clamp(0.92, 1.12);
    let sy = (1.0 / sx.sqrt()).clamp(0.95, 1.06);

    let drop_size = vec2(
        item_w * (1.0 + 0.03 * lift) * sx,
        pill_h * (1.0 + 0.08 * lift) * sy,
    );
    let drop_center = vec2(ox + st.pos.value, track_rect.center().y);
    let drop_rect = Rect::from_center_size(drop_center, drop_size);

    let dark = ui.surface.darkness();
    let pal = active_palette(ui.ctx);
    let text_col = ui.surface.text_color();
    let quiet_col = ui.surface.secondary_color();

    // Outer architectural smoked-glass deck (`8 px` chamfered bay — lightweight painted glass so
    // only the gliding prism executes the heavy GPU screen-space dispersion pass!)
    let accent = pal.accent;
    {
        let mut p = ui.painter();
        p.shadow(
            track_rect.expand(1.0),
            8.0,
            10.0,
            Color::BLACK.alpha(if dark > 0.5 { 0.30 } else { 0.09 }),
        );
        p.fill(
            track_rect,
            8.0,
            if dark > 0.5 {
                pal.surface_tint.alpha(0.048)
            } else {
                Color::WHITE.alpha(0.62)
            },
        );
        let top_spec = Rect::from_min_size(
            vec2(track_rect.min.x + 10.0, track_rect.min.y + 0.6),
            vec2((track_rect.width() - 20.0).max(0.0), 1.0),
        );
        p.fill(
            top_spec,
            0.0,
            pal.spec_tint.alpha(if dark > 0.5 { 0.14 } else { 0.85 }),
        );
    }

    // Gliding chamfered Liquid Glass crystal prism (`6 px` radius + optical rainbow dispersion!)
    let mut rest_mat = Material {
        refraction: 20.0,
        depth: 11.0,
        outer_refraction: 3.0,
        outer_depth: 3.0,
        dispersion: 0.48,
        blur: 1.8,
        haze: 0.0,
        saturation: 1.24,
        light_range: (0.14, 1.0),
        dark_range: (0.06, 0.94),
        rim: 0.82,
        rim_width: 0.95,
        rim_base: 0.28,
        dark_edge: 0.24,
        edge_sides: 0.3,
        inner_glow: 0.20,
        shadow: 0.12,
        shadow_radius: 9.0,
        shadow_y: 3.0,
        tint: Some(if dark > 0.5 {
            pal.surface_tint.alpha(0.095)
        } else {
            Color::WHITE.alpha(0.64)
        }),
        glass_tint_response: 0.35,
        ..Material::CLEAR
    };
    let mut blob_mat = ui.ctx.theme.blob;
    blob_mat.refraction = 28.0;
    blob_mat.depth = 12.0;
    blob_mat.pinch = 4.2;
    blob_mat.pinch_width = 14.0;
    blob_mat.dispersion = 1.28;
    blob_mat.across_dispersion = 0.65;
    blob_mat.rim = 0.90;
    blob_mat.shadow = 0.16;
    blob_mat.shadow_radius = 12.0;
    blob_mat.shadow_y = 4.0;

    rest_mat = rest_mat.lerp(&blob_mat, lift);
    let mut lens = Glass::new(drop_rect, 6.0, rest_mat);
    lens.darkness = Some(dark);
    lens.light_bend = (st.pos.velocity / 1600.0).clamp(-0.35, 0.35);
    lens.brightness = 0.06 * lift;
    if r.held
        && let Some(pt) = r.pointer {
            lens = lens.glow(pt, 0.28 * lift);
        }

    let layouts: Vec<_> = labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let st_txt = TextStyle::new(12.5).weight(if i == *selected {
                Weight::Semibold
            } else {
                Weight::Medium
            });
            ui.layout_text(label, &st_txt)
        })
        .collect();

    let hover_idx = if r.hovered && !r.held {
        r.pointer.map(|pt| nearest(pt.x - ox))
    } else {
        None
    };

    let mut p = ui.painter();
    p.stroke(
        track_rect,
        8.0,
        1.0,
        pal.border_tint.alpha(if dark > 0.5 { 0.09 } else { 0.10 }),
    );
    if let Some(hi_i) = hover_idx
        && hi_i != *selected
    {
        let hr = Rect::from_min_size(
            vec2(ox + item_w * hi_i as f32, track_rect.min.y + track_pad),
            vec2(item_w, pill_h),
        );
        p.fill(hr, 6.0, pal.surface_tint.alpha(if dark > 0.5 { 0.055 } else { 0.048 }));
    }

    let draw_labels = |p: &mut Painter, col: Color, scale: f32| {
        for (i, layout) in layouts.iter().enumerate() {
            let tr = Rect::from_min_size(
                vec2(ox + item_w * i as f32, track_rect.min.y + track_pad),
                vec2(item_w, pill_h),
            );
            p.text_centered(tr, layout, col, scale);
        }
    };

    // Outside sliding glass prism: quiet secondary text
    let outside = p.add_mask(drop_rect, 6.0, true, Feather::default());
    p.with_mask(outside, |p| draw_labels(p, quiet_col.fade(0.84), 1.0));

    // Real GPU Liquid Glass prism refracting & rainbow-splitting labels underneath!
    p.glass(&lens);

    // Signature warm amber gliding rail indicator along the bottom edge of the active prism
    let rail_w = (drop_rect.width() * 0.38).clamp(18.0, 36.0);
    let rail_r = Rect::from_center_size(
        vec2(drop_rect.center().x, drop_rect.max.y - 1.5),
        vec2(rail_w, 2.0),
    );
    p.shadow(rail_r.expand(1.5), 1.0, 6.0, accent.alpha(0.60));
    p.fill(rail_r, 1.0, accent);

    // Inside glass prism: crisp magnified primary label
    let inside = p.add_mask(drop_rect, 6.0, false, Feather::default());
    p.with_mask(inside, |p| draw_labels(p, text_col, 1.0 + 0.08 * lift));

    if changed {
        ui.ctx.request_relayout();
    }
    changed
}

// ---------- Native Frameless Window Helpers (Windows 11 DWM Rounded Corners + Drag) ----------

#[cfg(windows)]
fn create_hicon_from_rgba(size: u32) -> *mut core::ffi::c_void {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, LR_DEFAULTCOLOR};
    let rgba = crate::tray::render_orb_rgba(size, crate::tray::TrayStatus::Idle);
    let w = size as usize;
    let h = size as usize;
    let xor_bytes = w * h * 4;
    let and_row = w.div_ceil(32) * 4;
    let and_bytes = and_row * h;

    let mut dib = Vec::with_capacity(40 + xor_bytes + and_bytes);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(size as i32).to_le_bytes());
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&((xor_bytes + and_bytes) as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);

    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * 4;
            dib.push(rgba[i + 2]);
            dib.push(rgba[i + 1]);
            dib.push(rgba[i]);
            dib.push(rgba[i + 3]);
        }
    }
    for y in (0..h).rev() {
        let mut row = vec![0u8; and_row];
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] < 20 {
                row[x / 8] |= 1u8 << (7 - (x % 8));
            }
        }
        dib.extend_from_slice(&row);
    }

    unsafe {
        CreateIconFromResourceEx(
            dib.as_ptr(),
            dib.len() as u32,
            1,
            0x0003_0000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    }
}

#[cfg(windows)]
fn apply_native_taskbar_icon(hwnd: isize) {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GCLP_HICON, GCLP_HICONSM, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED,
        LoadImageW, SendMessageW, SetClassLongPtrW, WM_SETICON,
    };
    if hwnd == 0 {
        return;
    }
    static FALLBACK_ICONS: OnceLock<(isize, isize)> = OnceLock::new();
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        // Load embedded PE icon resource #1 (shared handles — never destroyed while running!)
        let icon_res_id = std::ptr::without_provenance::<u16>(1);
        let mut big = LoadImageW(
            hinst,
            icon_res_id,
            IMAGE_ICON,
            48,
            48,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) as isize;
        let mut small = LoadImageW(
            hinst,
            icon_res_id,
            IMAGE_ICON,
            16,
            16,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) as isize;

        // Runtime fallback if ever launched from a build without embedded PE resources
        if big == 0 || small == 0 {
            let &(fb_big, fb_sm) = FALLBACK_ICONS.get_or_init(|| {
                (
                    create_hicon_from_rgba(48) as isize,
                    create_hicon_from_rgba(16) as isize,
                )
            });
            if big == 0 {
                big = fb_big;
            }
            if small == 0 {
                small = fb_sm;
            }
        }
        if big != 0 {
            SetClassLongPtrW(hwnd as _, GCLP_HICON, big);
            SendMessageW(hwnd as _, WM_SETICON, ICON_BIG as usize, big);
        }
        if small != 0 {
            SetClassLongPtrW(hwnd as _, GCLP_HICONSM, small);
            SendMessageW(hwnd as _, WM_SETICON, ICON_SMALL as usize, small);
        }
    }
}

#[cfg(not(windows))]
fn apply_native_taskbar_icon(_hwnd: isize) {}

#[cfg(windows)]
fn install_frameless_resize_subclass(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GWLP_WNDPROC, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_THICKFRAME,
    };
    if hwnd == 0 || ORIG_MAIN_WNDPROC.load(Ordering::Acquire) != 0 {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd as _, GWL_STYLE);
        let next_style = style | (WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize;
        SetWindowLongPtrW(hwnd as _, GWL_STYLE, next_style);
        let prev = SetWindowLongPtrW(
            hwnd as _,
            GWLP_WNDPROC,
            frameless_main_wndproc as *const () as isize,
        );
        if prev != 0 {
            ORIG_MAIN_WNDPROC.store(prev, Ordering::Release);
        }
        SetWindowPos(
            hwnd as _,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
unsafe extern "system" fn frameless_main_wndproc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWL_STYLE, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT,
        HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, MINMAXINFO,
        NCCALCSIZE_PARAMS, SIZE_MAXIMIZED, STYLESTRUCT, WM_GETMINMAXINFO, WM_NCCALCSIZE,
        WM_NCHITTEST, WM_SETTINGCHANGE, WM_SIZE, WM_STYLECHANGING, WNDPROC, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_THICKFRAME,
    };

    match msg {
        WM_STYLECHANGING if wparam == GWL_STYLE as usize => {
            // Keep WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX intact even when winit
            // reapplies undecorated styles, enabling native 8-edge resize + full-window maximize!
            let ss = lparam as *mut STYLESTRUCT;
            if !ss.is_null() {
                unsafe {
                    (*ss).styleNew |= WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
                }
            }
        }
        WM_NCCALCSIZE if wparam != 0 => {
            // Suppress Windows non-client frame completely; when maximized, clamp client rect
            // cleanly to the active monitor's work area so nothing bleeds off-screen or under
            // the taskbar!
            if unsafe { IsZoomed(hwnd) } != 0 {
                let params = lparam as *mut NCCALCSIZE_PARAMS;
                if !params.is_null() {
                    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
                        unsafe {
                            (*params).rgrc[0] = mi.rcWork;
                        }
                    }
                }
            }
            return 0;
        }
        WM_GETMINMAXINFO => {
            let mmi = lparam as *mut MINMAXINFO;
            if !mmi.is_null() {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                let scale = dpi / 96.0;
                unsafe {
                    (*mmi).ptMinTrackSize.x = (760.0 * scale).round() as i32;
                    (*mmi).ptMinTrackSize.y = (520.0 * scale).round() as i32;
                }
                let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
                    unsafe {
                        (*mmi).ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                        (*mmi).ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                        (*mmi).ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                        (*mmi).ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                    }
                }
                return 0;
            }
        }
        WM_SIZE => {
            // Square corners when maximized (full-window) and restore Win11 rounded corners when normal.
            let pref: u32 = if wparam == SIZE_MAXIMIZED as usize { 1 } else { 2 };
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd as _,
                    33,
                    &pref as *const u32 as *const _,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
        WM_NCHITTEST if unsafe { IsZoomed(hwnd) } == 0 => {
            let mut wr: RECT = unsafe { std::mem::zeroed() };
            if unsafe { GetWindowRect(hwnd, &mut wr) } != 0 {
                let x = ((lparam as i32) << 16) >> 16;
                let y = (lparam as i32) >> 16;
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
                let b = ((7 * dpi) / 96).max(6);
                let left = x >= wr.left && x < wr.left + b;
                let right = x <= wr.right && x > wr.right - b;
                let top = y >= wr.top && y < wr.top + b;
                let bottom = y <= wr.bottom && y > wr.bottom - b;
                let hit = match (left, right, top, bottom) {
                    (true, _, true, _) => Some(HTTOPLEFT),
                    (_, true, true, _) => Some(HTTOPRIGHT),
                    (true, _, _, true) => Some(HTBOTTOMLEFT),
                    (_, true, _, true) => Some(HTBOTTOMRIGHT),
                    (true, _, _, _) => Some(HTLEFT),
                    (_, true, _, _) => Some(HTRIGHT),
                    (_, _, true, _) => Some(HTTOP),
                    (_, _, _, true) => Some(HTBOTTOM),
                    _ => None,
                };
                if let Some(h) = hit {
                    return h as isize;
                }
            }
        }
        WM_SETTINGCHANGE => {
            SYSTEM_THEME_DIRTY.store(true, Ordering::Release);
            if let Some(ref w) = *GLOBAL_UI_WAKER.lock() {
                w.wake();
            }
        }
        _ => {}
    }

    let orig = ORIG_MAIN_WNDPROC.load(Ordering::Acquire);
    if orig != 0 {
        let proc: WNDPROC = unsafe { std::mem::transmute(orig) };
        unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) }
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

#[cfg(not(windows))]
fn install_frameless_resize_subclass(_hwnd: isize) {}

#[cfg(windows)]
fn apply_frameless_dwm_style(hwnd: isize, dark: bool, color_theme: ColorTheme) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    if hwnd == 0 {
        return;
    }
    unsafe {
        // DWMWA_WINDOW_CORNER_PREFERENCE (33) = DWMWCP_ROUND (2) -> native Win11 rounded corners + shadow!
        let pref: u32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            33,
            &pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        // DWMWA_BORDER_COLOR (34) -> whisper-subtle hairline border matching active palette & mode
        let border_bgr: u32 = palette(color_theme, dark).dwm_border_bgr;
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            34,
            &border_bgr as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_frameless_dwm_style(_hwnd: isize, _dark: bool, _color_theme: ColorTheme) {}

/// Open a native Windows file picker on a background thread for selecting local `.gguf`
/// or `.tzf` speech models without ever blocking the UI event loop.
#[cfg(windows)]
pub fn spawn_pick_local_model_dialog(
    owner_hwnd: isize,
    initial_dir: PathBuf,
    result_slot: Arc<Mutex<Option<PathBuf>>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
) {
    std::thread::Builder::new()
        .name("murmur-model-picker".into())
        .spawn(move || {
            use windows_sys::Win32::UI::Controls::Dialogs::{
                GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            };
            let filter: Vec<u16> =
                "Speech Models (*.gguf;*.tzf)\0*.gguf;*.tzf\0GGUF Models (*.gguf)\0*.gguf\0TinyASR Models (*.tzf)\0*.tzf\0All Files (*.*)\0*.*\0\0"
                    .encode_utf16()
                    .collect();
            let title: Vec<u16> = "Select Local Speech Model (.gguf or .tzf)\0"
                .encode_utf16()
                .collect();
            let init_dir_w: Vec<u16> = initial_dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut file_buf = vec![0u16; 4096];

            let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = owner_hwnd as _;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.nFilterIndex = 1;
            ofn.lpstrFile = file_buf.as_mut_ptr();
            ofn.nMaxFile = file_buf.len() as u32;
            ofn.lpstrInitialDir = init_dir_w.as_ptr();
            ofn.lpstrTitle = title.as_ptr();
            ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

            let ok = unsafe { GetOpenFileNameW(&mut ofn) };
            if ok != 0 {
                let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
                if len > 0 {
                    let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..len]));
                    *result_slot.lock() = Some(chosen);
                    if let Some(ref w) = *waker_slot.lock() {
                        w.wake();
                    }
                }
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn_pick_local_model_dialog(
    _owner_hwnd: isize,
    _initial_dir: PathBuf,
    _result_slot: Arc<Mutex<Option<PathBuf>>>,
    _waker_slot: Arc<Mutex<Option<Waker>>>,
) {
}

/// Open a native Windows file picker for importing a `.json` vocabulary preset.
#[cfg(windows)]
pub fn spawn_pick_vocab_import_dialog(
    owner_hwnd: isize,
    initial_dir: PathBuf,
    result_slot: Arc<Mutex<Option<PathBuf>>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
) {
    std::thread::Builder::new()
        .name("murmur-vocab-import-picker".into())
        .spawn(move || {
            use windows_sys::Win32::UI::Controls::Dialogs::{
                GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            };
            let filter: Vec<u16> =
                "Murmur Vocabulary Presets (*.json)\0*.json\0All Files (*.*)\0*.*\0\0"
                    .encode_utf16()
                    .collect();
            let title: Vec<u16> = "Import Vocabulary Preset (.json)\0"
                .encode_utf16()
                .collect();
            let init_dir_w: Vec<u16> = initial_dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut file_buf = vec![0u16; 4096];

            let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = owner_hwnd as _;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.nFilterIndex = 1;
            ofn.lpstrFile = file_buf.as_mut_ptr();
            ofn.nMaxFile = file_buf.len() as u32;
            ofn.lpstrInitialDir = init_dir_w.as_ptr();
            ofn.lpstrTitle = title.as_ptr();
            ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

            let ok = unsafe { GetOpenFileNameW(&mut ofn) };
            if ok != 0 {
                let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
                if len > 0 {
                    let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..len]));
                    *result_slot.lock() = Some(chosen);
                    if let Some(ref w) = *waker_slot.lock() {
                        w.wake();
                    }
                }
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn_pick_vocab_import_dialog(
    _owner_hwnd: isize,
    _initial_dir: PathBuf,
    _result_slot: Arc<Mutex<Option<PathBuf>>>,
    _waker_slot: Arc<Mutex<Option<Waker>>>,
) {
}

/// Export target metadata paired with the chosen save path from the native Save dialog.
#[derive(Clone, Debug)]
pub struct VocabExportRequest {
    pub builtin_id: Option<String>,
    pub custom_pack_idx: Option<usize>,
    pub path: PathBuf,
}

/// Open a native Windows Save dialog for exporting any built-in or custom vocabulary preset as JSON.
#[cfg(windows)]
pub fn spawn_pick_vocab_export_dialog(
    owner_hwnd: isize,
    initial_dir: PathBuf,
    suggested_name: String,
    builtin_id: Option<String>,
    custom_pack_idx: Option<usize>,
    result_slot: Arc<Mutex<Option<VocabExportRequest>>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
) {
    std::thread::Builder::new()
        .name("murmur-vocab-export-picker".into())
        .spawn(move || {
            use windows_sys::Win32::UI::Controls::Dialogs::{
                GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            };
            let filter: Vec<u16> =
                "Murmur Vocabulary Preset (*.json)\0*.json\0All Files (*.*)\0*.*\0\0"
                    .encode_utf16()
                    .collect();
            let def_ext: Vec<u16> = "json\0".encode_utf16().collect();
            let title: Vec<u16> = "Export Vocabulary Preset (.json)\0"
                .encode_utf16()
                .collect();
            let init_dir_w: Vec<u16> = initial_dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut file_buf = vec![0u16; 4096];
            for (i, ch) in suggested_name.encode_utf16().take(240).enumerate() {
                file_buf[i] = ch;
            }

            let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = owner_hwnd as _;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.nFilterIndex = 1;
            ofn.lpstrDefExt = def_ext.as_ptr();
            ofn.lpstrFile = file_buf.as_mut_ptr();
            ofn.nMaxFile = file_buf.len() as u32;
            ofn.lpstrInitialDir = init_dir_w.as_ptr();
            ofn.lpstrTitle = title.as_ptr();
            ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

            let ok = unsafe { GetSaveFileNameW(&mut ofn) };
            if ok != 0 {
                let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
                if len > 0 {
                    let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..len]));
                    *result_slot.lock() = Some(VocabExportRequest {
                        builtin_id,
                        custom_pack_idx,
                        path: chosen,
                    });
                    if let Some(ref w) = *waker_slot.lock() {
                        w.wake();
                    }
                }
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn_pick_vocab_export_dialog(
    _owner_hwnd: isize,
    _initial_dir: PathBuf,
    _suggested_name: String,
    _builtin_id: Option<String>,
    _custom_pack_idx: Option<usize>,
    _result_slot: Arc<Mutex<Option<VocabExportRequest>>>,
    _waker_slot: Arc<Mutex<Option<Waker>>>,
) {
}

#[cfg(windows)]
fn begin_native_window_drag(hwnd: isize) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTCAPTION, SendMessageW, WM_NCLBUTTONDOWN};
    if hwnd == 0 {
        return;
    }
    unsafe {
        ReleaseCapture();
        SendMessageW(hwnd as _, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
    }
}

#[cfg(not(windows))]
fn begin_native_window_drag(_hwnd: isize) {}

#[cfg(windows)]
fn minimize_native_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};
    if hwnd == 0 {
        return;
    }
    unsafe {
        ShowWindow(hwnd as _, SW_MINIMIZE);
    }
}

#[cfg(not(windows))]
fn minimize_native_window(_hwnd: isize) {}

#[cfg(windows)]
fn is_native_window_maximized(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd as _) != 0 }
}

#[cfg(not(windows))]
fn is_native_window_maximized(_hwnd: isize) -> bool {
    false
}

#[cfg(windows)]
fn toggle_maximize_native_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsZoomed, SW_MAXIMIZE, SW_RESTORE, ShowWindow,
    };
    if hwnd == 0 {
        return;
    }
    unsafe {
        let cmd = if IsZoomed(hwnd as _) != 0 {
            SW_RESTORE
        } else {
            SW_MAXIMIZE
        };
        ShowWindow(hwnd as _, cmd);
    }
}

#[cfg(not(windows))]
fn toggle_maximize_native_window(_hwnd: isize) {}

// ---------- Pages & App State ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    History = 0,
    Models = 1,
    Vocabulary = 2,
    Settings = 3,
}

impl Page {
    pub const ALL: &'static [Self] = &[Self::History, Self::Models, Self::Vocabulary, Self::Settings];
    pub const LABELS: &'static [&'static str] = &["History", "Models", "Vocabulary", "Settings"];
}

pub enum HostRequest {
    ShowWindow,
    #[allow(dead_code)]
    HideWindow,
    Toast(Option<Icon>, String),
    Quit,
}

#[derive(Clone, Debug)]
pub struct PendingHistoryUndo {
    pub entries: Vec<HistoryEntry>,
    pub created_at: std::time::Instant,
    pub duration: Duration,
    pub label: String,
}

pub struct MurmurApp {
    pub core: Arc<AppCore>,
    pub page: Page,
    pub host_queue: Arc<Mutex<VecDeque<HostRequest>>>,
    pub tray: Arc<Mutex<Option<TrayController>>>,
    pub enable_tray: bool,
    pub window_visible: bool,
    pub window_visible_atomic: Arc<AtomicBool>,
    pub allow_exit: Arc<AtomicBool>,
    pub main_hwnd: isize,
    last_dwm_palette: Option<(bool, ColorTheme)>,
    cached_system_dark: bool,
    last_sys_theme_poll: f64,

    // Subtle crisp page & Settings-pane transition springs
    page_reveal: Spring,
    pub settings_pane_reveal: Spring,
    pub last_settings_tab: usize,

    // Cached UI state
    pub history_items: Vec<HistoryEntry>,
    pub storage_stats: StorageStats,
    pub history_search: String,
    pub history_filter: usize,
    pub expanded_history_ids: HashSet<i64>,
    pub editing_history_id: Option<i64>,
    pub editing_history_buf: String,
    pub editing_history_undo: Vec<String>,
    pub editing_history_redo: Vec<String>,
    pub editing_history_last_snap: String,
    pub storage_warning_dismissed: bool,
    pub old_unstarred_30d: (usize, u64),
    pub pending_history_undo: Option<PendingHistoryUndo>,
    pub mic_devices: Vec<String>,
    mic_devices_loaded: bool,

    // Vocabulary, Settings & Models UI state
    pub settings_tab: usize, // 0 = Dictation, 1 = Appearance, 2 = Privacy, 3 = System
    pub capturing_note_hotkey: bool,
    pub vocab_tab: usize,    // 0 = Replacements, 1 = Hotwords, 2 = Vocab Packs
    pub vocab_search: String,
    pub vocab_creating_pack: bool,
    pub vocab_inspect_builtin: Option<&'static str>,
    pub vocab_inspect_custom: Option<usize>,
    pub vocab_builtin_new_term: String,
    pub vocab_builtin_new_spoken: String,
    pub vocab_builtin_new_written: String,
    pub vocab_import_path: Arc<Mutex<Option<PathBuf>>>,
    pub vocab_export_req: Arc<Mutex<Option<VocabExportRequest>>>,
    pub selected_pack_idx: usize,
    pub new_pack_name: String,
    pub pack_new_term: String,
    pub pack_new_spoken: String,
    pub pack_new_written: String,
    pub new_term_input: String,
    pub new_rule_spoken: String,
    pub new_rule_written: String,
    pub family_pickers: [usize; 7],
    pub family_expanded: [Option<bool>; 7],
    pub custom_models_expanded: Option<bool>,
    pub custom_model_path_input: String,
    pub picked_model_path: Arc<Mutex<Option<PathBuf>>>,
    pub api_expanded: Option<bool>,
    pub api_name_input: String,
    pub api_url_input: String,
    pub api_key_input: String,
    pub api_model_input: String,
    pub api_lang_input: String,
    pub api_test_status: Arc<Mutex<Option<(String, bool)>>>,
    pub api_testing: Arc<AtomicBool>,
    debounced_save_at: Option<f64>,

    pub last_seen_notice: Option<String>,
    pub waker_slot: Arc<Mutex<Option<Waker>>>,
}

impl MurmurApp {
    pub fn new(core: Arc<AppCore>, enable_tray: bool, initially_visible: bool) -> Self {
        let history_items = core.history.list("", false, 2000);
        let storage_stats = core.history.stats();
        let old_unstarred_30d = core.history.count_unstarred_older_than_days(30);
        let host_queue = Arc::new(Mutex::new(VecDeque::new()));
        let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let tray_slot: Arc<Mutex<Option<TrayController>>> = Arc::new(Mutex::new(None));

        {
            let hq = Arc::clone(&host_queue);
            let wk = Arc::clone(&waker_slot);
            core.set_exit_callback(Arc::new(move || {
                hq.lock().push_back(HostRequest::Quit);
                if let Some(ref w) = *wk.lock() {
                    w.wake();
                }
            }));
        }
        {
            let tr_slot = Arc::clone(&tray_slot);
            core.set_tray_callback(Arc::new(move |status, tip| {
                if let Some(ref t) = *tr_slot.lock() {
                    t.set_status(status, &tip);
                }
            }));
        }
        {
            let wk = Arc::clone(&waker_slot);
            let win_vis = Arc::new(AtomicBool::new(initially_visible));
            let win_vis_wake = Arc::clone(&win_vis);
            core.set_ui_waker(Arc::new(move || {
                // Skip unnecessary cross-thread winit wakes while dashboard is hidden in tray!
                if win_vis_wake.load(Ordering::Relaxed)
                    && let Some(ref w) = *wk.lock() {
                        w.wake();
                    }
            }));
            Self {
                core,
                page: Page::History,
                host_queue,
                tray: tray_slot,
                enable_tray,
                window_visible: initially_visible,
                window_visible_atomic: win_vis,
                allow_exit: Arc::new(AtomicBool::new(false)),
                main_hwnd: 0,
                last_dwm_palette: None,
                cached_system_dark: crate::settings::detect_system_dark_mode(),
                last_sys_theme_poll: 0.0,
                page_reveal: Spring::new(1.0),
                settings_pane_reveal: Spring::new(1.0),
                last_settings_tab: 0,
                history_items,
                storage_stats,
                history_search: String::new(),
                history_filter: 0,
                expanded_history_ids: HashSet::new(),
                editing_history_id: None,
                editing_history_buf: String::new(),
                editing_history_undo: Vec::new(),
                editing_history_redo: Vec::new(),
                editing_history_last_snap: String::new(),
                storage_warning_dismissed: false,
                old_unstarred_30d,
                pending_history_undo: None,
                mic_devices: Vec::new(),
                mic_devices_loaded: false,
                settings_tab: 0,
                capturing_note_hotkey: false,
                vocab_tab: 0,
                vocab_search: String::new(),
                vocab_creating_pack: false,
                vocab_inspect_builtin: None,
                vocab_inspect_custom: None,
                vocab_builtin_new_term: String::new(),
                vocab_builtin_new_spoken: String::new(),
                vocab_builtin_new_written: String::new(),
                vocab_import_path: Arc::new(Mutex::new(None)),
                vocab_export_req: Arc::new(Mutex::new(None)),
                selected_pack_idx: 0,
                new_pack_name: String::new(),
                pack_new_term: String::new(),
                pack_new_spoken: String::new(),
                pack_new_written: String::new(),
                new_term_input: String::new(),
                new_rule_spoken: String::new(),
                new_rule_written: String::new(),
                family_pickers: [0; 7],
                family_expanded: [None; 7],
                custom_models_expanded: None,
                custom_model_path_input: String::new(),
                picked_model_path: Arc::new(Mutex::new(None)),
                api_expanded: None,
                api_name_input: String::new(),
                api_url_input: "http://127.0.0.1:8000/v1".into(),
                api_key_input: String::new(),
                api_model_input: "whisper-1".into(),
                api_lang_input: "auto".into(),
                api_test_status: Arc::new(Mutex::new(None)),
                api_testing: Arc::new(AtomicBool::new(false)),
                debounced_save_at: None,
                last_seen_notice: None,
                waker_slot,
            }
        }
    }

    /// Schedule a debounced `settings.json` disk save (250 ms after continuous slider motion
    /// stops) so dragging sliders stays silky 120 FPS with zero disk I/O jitter!
    pub fn schedule_debounced_save(&mut self, now: f64) {
        self.debounced_save_at = Some(now + 0.25);
    }

    /// Arm a 5-second reversible Undo banner for deleted history entries (finalizing any
    /// previous expired/replaced deletion's audio files first).
    pub fn push_history_undo(&mut self, entries: Vec<HistoryEntry>, label: String) {
        if entries.is_empty() {
            return;
        }
        self.flush_pending_history_undo();
        self.pending_history_undo = Some(PendingHistoryUndo {
            entries,
            created_at: std::time::Instant::now(),
            duration: Duration::from_secs(5),
            label,
        });
    }

    /// Finalize any pending reversible history deletion (removing its audio files cleanly).
    pub fn flush_pending_history_undo(&mut self) {
        if let Some(prev) = self.pending_history_undo.take() {
            self.core.history.finalize_deleted_audio(&prev.entries);
        }
    }

    /// Floating bottom-center 5-second Undo popup bar (with live animated countdown progress)
    /// rendered on `Order::Popup` so the user can reverse a deletion even if they scroll or
    /// switch tabs within 5 seconds!
    fn draw_undo_popup(&mut self, ctx: &mut Context) {
        let Some(ref pending) = self.pending_history_undo else {
            return;
        };
        let elapsed = pending.created_at.elapsed();
        if elapsed >= pending.duration {
            self.flush_pending_history_undo();
            self.refresh_history();
            return;
        }

        let rem = pending.duration.saturating_sub(elapsed);
        let frac = (rem.as_secs_f32() / pending.duration.as_secs_f32()).clamp(0.0, 1.0);
        let rem_secs = rem.as_secs_f32().ceil().clamp(1.0, 5.0) as u32;
        let label = pending.label.clone();

        if self.window_visible {
            ctx.request_repaint_after(Duration::from_millis(24));
        }

        let dark = ctx.theme.dark;
        let pal = active_palette(ctx);
        let accent = pal.accent;
        let screen = ctx.screen;
        let pop_id = Id::new("history-undo-popup");
        let layer = ctx.layer(pop_id, rust_glass::context::Order::Popup);

        let bar_w = (screen.width() - 48.0).clamp(320.0, 480.0);
        let bar_h = 46.0f32;
        let bar_rect = Rect::from_center_size(
            vec2(screen.center().x, screen.max.y - bar_h * 0.5 - 18.0),
            vec2(bar_w, bar_h),
        );

        let close_r = Rect::from_center_size(
            vec2(bar_rect.max.x - 19.0, bar_rect.center().y - 1.0),
            vec2(24.0, 24.0),
        );
        let undo_r = Rect::from_center_size(
            vec2(close_r.min.x - 42.0, bar_rect.center().y - 1.0),
            vec2(68.0, 28.0),
        );

        // Register blocker first, then interactive buttons on top
        let _ = ctx.interact(pop_id.with("bg"), bar_rect, screen, layer, Sense::Hover);
        let undo_resp = ctx.interact(pop_id.with("undo"), undo_r, screen, layer, Sense::Click);
        let close_resp = ctx.interact(pop_id.with("close"), close_r, screen, layer, Sense::Click);
        if undo_resp.hovered || close_resp.hovered {
            ctx.cursor = Cursor::Pointer;
        }
        let uh = ctx.animate_bool(pop_id.with("uh"), undo_resp.hovered, anim_tuning(0.10));
        let ch = ctx.animate_bool(pop_id.with("ch"), close_resp.hovered, anim_tuning(0.10));

        let lbl_style = TextStyle::new(12.2)
            .weight(Weight::Medium)
            .truncate((undo_r.min.x - bar_rect.min.x - 52.0).max(80.0));
        let sec_style = TextStyle::new(10.8).weight(Weight::Semibold);
        let undo_style = TextStyle::new(12.0).weight(Weight::Semibold);
        let lbl_layout = ctx.text.layout(&label, &lbl_style);
        let sec_layout = ctx.text.layout(&format!("{rem_secs}s"), &sec_style);
        let undo_layout = ctx.text.layout("Undo", &undo_style);

        let glass_mat = Material {
            refraction: 16.0,
            depth: 9.0,
            dispersion: 0.36,
            blur: 8.0,
            haze: 0.14,
            rim: 0.80,
            rim_width: 0.9,
            shadow: 0.24,
            shadow_radius: 18.0,
            shadow_y: 8.0,
            tint: Some(if dark {
                pal.bg_top.alpha(0.88)
            } else {
                Color::WHITE.alpha(0.92)
            }),
            ..Material::CLEAR
        };
        let mut glass = Glass::new(bar_rect, 10.0, glass_mat);
        glass.darkness = Some(if dark { 1.0 } else { 0.0 });

        let text_col = if dark {
            Color::WHITE.fade(0.94)
        } else {
            Color::hex(0x14171C)
        };
        let sec_col = if dark {
            Color::WHITE.fade(0.58)
        } else {
            Color::hex(0x14171C).fade(0.58)
        };

        {
            let mut p = ctx.painter(layer, screen);
            p.shadow(
                bar_rect.expand(1.0),
                10.0,
                16.0,
                Color::BLACK.alpha(if dark { 0.48 } else { 0.16 }),
            );
            p.glass(&glass);
            p.stroke(
                bar_rect,
                10.0,
                1.0,
                pal.border_tint.alpha(if dark { 0.18 } else { 0.15 }),
            );

            // Live 5-second countdown progress track along the bottom edge
            let prog_margin = 10.0f32;
            let track_w = (bar_w - prog_margin * 2.0).max(20.0);
            let track_y = bar_rect.max.y - 3.5;
            let track_r = Rect::from_min_size(vec2(bar_rect.min.x + prog_margin, track_y), vec2(track_w, 2.2));
            p.fill(track_r, 1.1, pal.surface_tint.alpha(0.10));
            let fill_r = Rect::from_min_size(
                vec2(bar_rect.min.x + prog_margin, track_y),
                vec2((track_w * frac).max(2.0), 2.2),
            );
            p.fill(fill_r, 1.1, accent);

            // Text label + countdown badge
            let cy = bar_rect.center().y - 1.0;
            p.text(
                vec2(bar_rect.min.x + 14.0, cy - lbl_layout.size.y * 0.5),
                &lbl_layout,
                text_col,
            );
            p.text_centered(
                Rect::from_center_size(vec2(undo_r.min.x - 18.0, cy), sec_layout.size),
                &sec_layout,
                sec_col,
                1.0,
            );

            // Prominent Undo button
            p.fill(undo_r, 6.0, accent.alpha(0.88 + 0.12 * uh));
            p.stroke(undo_r, 6.0, 0.9, pal.spec_tint.alpha(0.28));
            let undo_fg = if dark { Color::hex(0x0B0C0E) } else { Color::WHITE };
            p.text_centered(undo_r, &undo_layout, undo_fg, 1.0);

            // Subtle dismiss × icon
            if ch > 0.01 {
                p.fill(close_r, Corner::Capsule, pal.surface_tint.alpha(0.10 * ch));
            }
            p.icon(close_r.center(), 11.5, Icon::Close, sec_col.lerp(text_col, ch));
        }

        if undo_resp.clicked {
            if let Some(u) = self.pending_history_undo.take() {
                match self.core.history.restore_entries(&u.entries) {
                    Ok(n) => {
                        self.refresh_history();
                        let noun = if n == 1 { "note" } else { "notes" };
                        ctx.toast(Some(Icon::Check), format!("Restored {n} {noun}"));
                    }
                    Err(e) => ctx.toast(Some(Icon::Warning), format!("Undo failed: {e}")),
                }
            }
        } else if close_resp.clicked {
            self.flush_pending_history_undo();
            self.refresh_history();
        }
    }

    pub fn sync_tray_menu_state(&self) {
        if let Some(ref t) = *self.tray.lock() {
            let s = self.core.settings.lock();
            let dark_now = match s.theme_mode {
                ThemeMode::System => self.cached_system_dark,
                ThemeMode::Dark => true,
                ThemeMode::Light => false,
            };
            let stage = self.core.ui_snapshot().stage;
            let status = match stage {
                CoordinatorStage::Recording => TrayStatus::Recording,
                CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                    TrayStatus::Transcribing
                }
                CoordinatorStage::Idle => TrayStatus::Idle,
            };
            t.sync_menu_state(TrayMenuState {
                dark_mode: dark_now,
                color_theme: s.color_theme,
                auto_lid_enabled: s.auto_bilingual_en_ar,
                launch_at_startup: s.launch_at_startup,
                status,
                hotkey: s.hotkey.clone(),
            });
        }
    }

    pub fn push_host_request(&self, req: HostRequest) {
        let mut q = self.host_queue.lock();
        // Never stack multiple stale toasts when the window is hidden or toggled repeatedly!
        if matches!(req, HostRequest::Toast(_, _)) {
            q.retain(|existing| !matches!(existing, HostRequest::Toast(_, _)));
        }
        q.push_back(req);
        drop(q);
        if let Some(ref w) = *self.waker_slot.lock() {
            w.wake();
        }
    }

    pub fn refresh_history(&mut self) {
        let starred_only = self.history_filter == 1;
        self.history_items = self.core.history.list(&self.history_search, starred_only, 2000);
        self.storage_stats = self.core.history.stats();
        self.old_unstarred_30d = self.core.history.count_unstarred_older_than_days(30);
    }

    pub fn ensure_mic_devices(&mut self) {
        if !self.mic_devices_loaded {
            self.mic_devices = audio::list_input_devices();
            self.mic_devices_loaded = true;
        }
    }

    fn switch_page(&mut self, next: Page) {
        if self.page != next {
            self.page = next;
            self.page_reveal = Spring::new(0.0);
            if next == Page::History {
                self.refresh_history();
            } else if next == Page::Settings {
                self.ensure_mic_devices();
            }
        }
    }

    fn sync_theme(&mut self, ctx: &mut Context) {
        // Use adaptive GPU quality on live windows so integrated GPUs never drop below 60 FPS,
        // while keeping full quality during headless screenshot captures!
        ctx.quality = if self.enable_tray {
            Quality::Auto
        } else {
            Quality::Full
        };
        let (theme_mode, color_theme, glass_tint, liq, anim_speed, quick_note_app) = {
            let s = self.core.settings.lock();
            (
                s.theme_mode,
                s.color_theme,
                s.glass_tint.clamp(0.0, 1.0),
                s.liquidity.clamp(0.0, 1.0),
                s.animation_speed.clamp(0.5, 2.0),
                s.quick_note,
            )
        };
        ACTIVE_ANIM_SPEED_X100.store((anim_speed * 100.0).round() as u16, Ordering::Relaxed);
        if theme_mode == ThemeMode::System {
            #[cfg(windows)]
            let dirty_flag = SYSTEM_THEME_DIRTY.swap(false, Ordering::AcqRel);
            #[cfg(not(windows))]
            let dirty_flag = false;
            if dirty_flag || (ctx.time - self.last_sys_theme_poll) > 2.5 {
                self.cached_system_dark = crate::settings::detect_system_dark_mode();
                self.last_sys_theme_poll = ctx.time;
            }
        }
        let dark_mode = match theme_mode {
            ThemeMode::System => self.cached_system_dark,
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        };
        let pal = palette(color_theme, dark_mode);
        ACTIVE_COLOR_THEME.store(color_theme.index() as u8, Ordering::Relaxed);
        ctx.theme.dark = dark_mode;
        ctx.theme.glass_tint = glass_tint;
        // Reduced motion is always active by default for calm, crisp, overshoot-free transitions.
        ctx.theme.reduce_motion = true;
        ctx.theme.accent = pal.accent;
        ctx.theme.regular = Material {
            dispersion: 0.24,
            liquidity: liq,
            ..Material::REGULAR
        };
        ctx.theme.thick = Material {
            dispersion: 0.30,
            liquidity: liq,
            ..Material::THICK
        };
        ctx.theme.lens = Material {
            dispersion: 0.38,
            liquidity: liq,
            ..Material::LENS
        };
        ctx.theme.blob = Material {
            dispersion: 1.28,
            liquidity: liq,
            ..Material::BLOB
        };

        if self.last_dwm_palette != Some((dark_mode, color_theme)) {
            self.last_dwm_palette = Some((dark_mode, color_theme));
            if self.main_hwnd != 0 {
                apply_frameless_dwm_style(self.main_hwnd, dark_mode, color_theme);
            }
            self.core.quick_note.apply_theme(
                dark_mode,
                color_theme,
                palette_accent_rgb(color_theme, dark_mode),
                quick_note_app,
            );
            self.sync_tray_menu_state();
        }
    }

    /// Atmospheric Studio Glass GPU canvas supporting both curated palettes in Dark & Light:
    /// - **Studio Amber:** Smoked Obsidian (Dark) / Warm Alabaster (Light)
    /// - **Mineral Jade:** Carbon Slate (Dark) / Porcelain Mist (Light)
    fn draw_canvas(&self, ctx: &mut Context) {
        let screen = ctx.screen.expand(48.0);
        let pal = active_palette(ctx);
        {
            let mut bg = ctx.background();

            bg.gradient(screen, 0.0, pal.bg_top, pal.bg_bot, vec2(0.25, 1.0));
            // Upper ambient optical refraction pool beneath the floating glass nav deck
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.50, screen.min.y + 38.0),
                    vec2(screen.width() * 0.42, 140.0),
                ),
                Corner::Capsule,
                140.0,
                pal.pool_top,
            );
            // Secondary depth pool (lower right)
            bg.shadow(
                Rect::from_center_size(
                    vec2(
                        screen.min.x + screen.width() * 0.84,
                        screen.min.y + screen.height() * 0.80,
                    ),
                    vec2(screen.width() * 0.36, screen.height() * 0.32),
                ),
                Corner::Capsule,
                165.0,
                pal.pool_br,
            );
            // Subtle grounding warmth/mineral pool (lower left)
            bg.shadow(
                Rect::from_center_size(
                    vec2(
                        screen.min.x + screen.width() * 0.14,
                        screen.min.y + screen.height() * 0.84,
                    ),
                    vec2(screen.width() * 0.30, screen.height() * 0.28),
                ),
                Corner::Capsule,
                150.0,
                pal.pool_bl,
            );
        }
        // Keep card-backing layer permanently stacked right above the canvas gradient
        // and strictly behind Order::Content so cards NEVER flash stale heights!
        let _ = ctx.layer(
            Id::new("page-card-backings"),
            rust_glass::context::Order::Background,
        );
    }

    fn process_host_queue(&mut self, ctx: &mut Context) {
        let mut pending = Vec::new();
        {
            let mut q = self.host_queue.lock();
            while let Some(item) = q.pop_front() {
                pending.push(item);
            }
        }
        for req in pending {
            match req {
                HostRequest::ShowWindow => {
                    self.window_visible = true;
                    self.window_visible_atomic.store(true, Ordering::Release);
                    self.refresh_history();
                    ctx.show_window();
                    apply_native_taskbar_icon(self.main_hwnd);
                }
                HostRequest::HideWindow => {
                    self.window_visible = false;
                    self.window_visible_atomic.store(false, Ordering::Release);
                    ctx.hide_window();
                }
                HostRequest::Toast(icon, msg) => {
                    ctx.toast(icon, msg);
                }
                HostRequest::Quit => {
                    self.allow_exit.store(true, Ordering::SeqCst);
                    self.core.history.checkpoint();
                    if let Some(hk) = self.core.hotkeys() {
                        hk.shutdown();
                    }
                    self.core.quick_note.destroy();
                    self.core.overlay.hide();
                    if let Some(ref tray) = *self.tray.lock() {
                        tray.destroy_now();
                    }
                    std::process::exit(0);
                }
            }
        }
    }

    /// Compact integrated frameless Top Bar:
    /// - Left: minimal live status dot only (click to toggle dictation; zero redundant text!)
    /// - Center: horizontal gliding Liquid Glass navigation capsule (`History · Models · Vocabulary · Settings`)
    /// - Right: whisper-quiet theme switch + native frameless `–` (minimize) & `×` (hide to tray)
    /// - Empty bar background: native 120 FPS OS drag (`WM_NCLBUTTONDOWN / HTCAPTION`)!
    fn draw_top_bar(&mut self, ctx: &mut Context, bar_rect: Rect, snap: &UiSnapshot) {
        let (close_to_tray, note_hotkey) = {
            let s = self.core.settings.lock();
            (s.close_to_tray, s.note_hotkey.clone())
        };
        let mut dark_mode = ctx.theme.dark;
        let mut theme_toggled = false;
        let mut want_toggle_rec = false;
        let mut want_open_quick_note = false;
        let mut want_hide_to_tray = false;
        let mut want_quit_now = false;
        let mut want_minimize = false;
        let mut want_toggle_maximize = false;
        let mut want_close = false;
        let mut next_page = self.page;
        let is_maximized = is_native_window_maximized(self.main_hwnd);
        let ctrl_held = ctx.input.modifiers.command;

        // Subtle drag layer underneath the interactive controls in the top bar!
        let drag_id = Id::new("frameless-topbar-drag");
        let main_hwnd = self.main_hwnd;

        region(ctx, "top-bar", bar_rect, |ui| {
            // 1. Register full-bar drag background BEFORE child buttons so buttons win hits!
            //    Double-click toggles full-window maximize/restore; single press starts OS drag!
            let drag_resp = ui.interact(drag_id, bar_rect, Sense::Press);
            if drag_resp.double_clicked && main_hwnd != 0 {
                want_toggle_maximize = true;
            } else if drag_resp.pressed && main_hwnd != 0 {
                begin_native_window_drag(main_hwnd);
            }

            let cy = bar_rect.center().y;
            let dark = ui.ctx.theme.dark;

            // 2. LEFT: Murmur Signature 3-Bar Live Acoustic Mark + Quiet Lowercase Wordmark
            //    (Click to start/stop dictation; bars dance live with mic FFT while listening!)
            let left_rect = Rect {
                min: vec2(bar_rect.min.x + EDGE_PAD, bar_rect.min.y),
                max: vec2(bar_rect.min.x + EDGE_PAD + 112.0, bar_rect.max.y),
            };
            ui.row_in_rect("brand-left", left_rect, |ui| {
                ui.spacing = 9.0;
                let mark_box = ui.allocate_fixed(vec2(96.0, 26.0));
                let mark_id = ui.make_id("brand-acoustic-mark");
                let dr = ui.interact(mark_id, mark_box, Sense::Click);
                if dr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if dr.clicked {
                    want_toggle_rec = true;
                }
                let hov = ui
                    .ctx
                    .animate_bool(mark_id.with("h"), dr.hovered, Tuning::SNAP);
                let bar_col = match snap.stage {
                    CoordinatorStage::Recording => Color::hex(0xF25F5C),
                    CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                        accent_secondary(ui.ctx)
                    }
                    CoordinatorStage::Idle => ui.ctx.theme.accent,
                };
                let bar_heights = if snap.stage == CoordinatorStage::Recording {
                    [
                        (7.0 + snap.levels[2] * 11.0).clamp(6.0, 18.0),
                        (11.0 + snap.levels[6] * 10.0).clamp(9.0, 20.0),
                        (8.0 + snap.levels[11] * 11.0).clamp(6.0, 18.0),
                    ]
                } else {
                    [8.0 + 1.5 * hov, 15.0 + 2.0 * hov, 10.5 + 1.5 * hov]
                };

                let wm_style = TextStyle::new(13.5).weight(Weight::Semibold);
                let wm_layout = ui.layout_text("murmur", &wm_style);
                let wm_col = ui
                    .surface
                    .text_color()
                    .fade(0.76 + 0.22 * hov);

                let mut p = ui.painter();
                let cy_m = mark_box.center().y;
                for (i, &bh) in bar_heights.iter().enumerate() {
                    let bx = mark_box.min.x + 2.0 + i as f32 * 5.5;
                    let br = Rect::from_center_size(vec2(bx + 1.4, cy_m), vec2(2.8, bh));
                    if i == 1 || snap.stage == CoordinatorStage::Recording {
                        p.shadow(br.expand(1.5), Corner::Capsule, 6.0, bar_col.alpha(0.45));
                    }
                    p.fill(br, Corner::Capsule, bar_col.fade(if i == 1 { 1.0 } else { 0.80 }));
                }
                let wm_rect = Rect::from_min_size(
                    vec2(mark_box.min.x + 24.0, cy_m - wm_layout.size.y * 0.5),
                    wm_layout.size,
                );
                p.text_centered(wm_rect, &wm_layout, wm_col, 1.0);
            });

            // 3. CENTER: Gliding Horizontal Liquid Glass Nav Capsule (scales smoothly down to 760px!)
            let nav_item_w = if bar_rect.width() < 840.0 { 78.0 } else { 88.0 };
            let nav_w = nav_item_w * Page::LABELS.len() as f32 + 8.0;
            let nav_rect = Rect::from_center_size(vec2(bar_rect.center().x, cy), vec2(nav_w, 38.0));
            ui.in_rect("top-nav-center", nav_rect, |ui| {
                let mut idx = self.page as usize;
                if top_glass_nav(ui, &mut idx, Page::LABELS, nav_item_w) {
                    next_page = Page::ALL[idx];
                }
            });

            // 4. RIGHT: Clean `⋯` App Menu (Quick Note / Hide to Tray / Quit) + Theme + `–` + `□` + `×`
            let right_w = 172.0;
            let right_rect = Rect::from_min_size(
                vec2(bar_rect.max.x - EDGE_PAD - right_w, cy - 14.0),
                vec2(right_w, 28.0),
            );
            ui.row_in_rect("win-controls", right_rect, |ui| {
                ui.spacing = 6.0;

                // App Menu (`⋯`) micro-button opening floating Liquid Glass action popover
                let menu_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let menu_id = ui.make_id("btn-app-menu");
                let mur = ui.interact(menu_id, menu_r, Sense::Click);
                if mur.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                    tooltip(ui.ctx, menu_id, menu_r, "App menu · Quick Note, Hide to Tray, Quit");
                }
                let mut menu_open = ui.ctx.popup_open(menu_id);
                let mut opened_now = false;
                if mur.clicked {
                    menu_open = !menu_open;
                    ui.ctx.set_popup(menu_id, menu_open);
                    opened_now = menu_open;
                }
                let muh = ui
                    .ctx
                    .animate_bool(menu_id.with("h"), mur.hovered || menu_open, anim_tuning(0.11));
                let mucol = ui.surface.secondary_color().lerp(ui.surface.text_color(), muh);
                {
                    let mut p = ui.painter();
                    if muh > 0.01 {
                        p.fill(
                            menu_r,
                            Corner::Capsule,
                            if dark {
                                Color::WHITE.alpha(0.08 * muh)
                            } else {
                                Color::BLACK.alpha(0.06 * muh)
                            },
                        );
                    }
                    let mc = menu_r.center();
                    for dx in [-5.0f32, 0.0, 5.0] {
                        let dot = Rect::from_center_size(vec2(mc.x + dx, mc.y), vec2(2.6, 2.6));
                        p.fill(dot, Corner::Capsule, mucol);
                    }
                }

                // Floating Liquid Glass App Menu popover (`Order::Popup`)
                let mut menu_t: Spring = ui
                    .ctx
                    .try_get(menu_id.with("ot"))
                    .unwrap_or_else(|| Spring::new(0.0));
                if menu_t.step_within(
                    if menu_open { 1.0 } else { 0.0 },
                    anim_tuning(0.12),
                    ui.ctx.dt,
                    0.005,
                ) {
                    ui.ctx.request_repaint();
                }
                ui.ctx.set(menu_id.with("ot"), menu_t);
                let mv = menu_t.value.clamp(0.0, 1.0);
                if menu_open || mv > 0.02 {
                    let mw = 224.0f32;
                    let row_h = 32.0f32;
                    let pad = 6.0f32;
                    let full_h = pad * 2.0 + row_h * 3.0 + 9.0;
                    let anim_h = (full_h * (0.76 + 0.24 * mv)).max(24.0);
                    let mx = (menu_r.max.x - mw).max(10.0);
                    let my = menu_r.max.y + 8.0;
                    let pop_rect = Rect::from_min_size(vec2(mx, my), vec2(mw, anim_h));
                    let pop_layer = ui
                        .ctx
                        .layer(menu_id.with("pop"), rust_glass::context::Order::Popup);

                    if menu_open && !opened_now {
                        let outside = ui.ctx.pressed_outside(pop_rect)
                            && !ui.ctx.input.pointer.is_some_and(|pt| menu_r.contains(pt));
                        if ui.ctx.input.take_key(rust_glass::input::Key::Escape) || outside {
                            menu_open = false;
                            ui.ctx.set_popup(menu_id, false);
                        }
                    }

                    let row_rects = [
                        Rect::from_min_size(
                            vec2(pop_rect.min.x + pad, pop_rect.min.y + pad),
                            vec2(mw - pad * 2.0, row_h),
                        ),
                        Rect::from_min_size(
                            vec2(pop_rect.min.x + pad, pop_rect.min.y + pad + row_h),
                            vec2(mw - pad * 2.0, row_h),
                        ),
                        Rect::from_min_size(
                            vec2(pop_rect.min.x + pad, pop_rect.min.y + pad + row_h * 2.0 + 9.0),
                            vec2(mw - pad * 2.0, row_h),
                        ),
                    ];
                    let sep_y = pop_rect.min.y + pad + row_h * 2.0 + 4.5;

                    let mut hovered_item: Option<usize> = None;
                    let mut clicked_item: Option<usize> = None;
                    if menu_open {
                        // Register backdrop blocker BEFORE rows so row clicks always win!
                        let _ = ui.ctx.interact(
                            menu_id.with("catch"),
                            pop_rect,
                            ui.ctx.screen,
                            pop_layer,
                            Sense::Hover,
                        );
                        for (idx, rr) in row_rects.iter().enumerate() {
                            let resp = ui.ctx.interact(
                                menu_id.with(("mitem", idx)),
                                *rr,
                                pop_rect,
                                pop_layer,
                                Sense::Click,
                            );
                            if resp.hovered {
                                hovered_item = Some(idx);
                                ui.ctx.cursor = Cursor::Pointer;
                            }
                            if resp.clicked {
                                clicked_item = Some(idx);
                            }
                        }
                    }
                    if let Some(pick) = clicked_item {
                        ui.ctx.set_popup(menu_id, false);
                        match pick {
                            0 => want_open_quick_note = true,
                            1 => want_hide_to_tray = true,
                            _ => want_quit_now = true,
                        }
                    }

                    let pal = active_palette(ui.ctx);
                    let pop_mat = Material {
                        refraction: 18.0,
                        depth: 10.0,
                        dispersion: 0.42,
                        blur: 8.0,
                        haze: 0.16,
                        rim: 0.84,
                        rim_width: 0.95,
                        shadow: 0.22,
                        shadow_radius: 18.0,
                        shadow_y: 8.0,
                        tint: Some(if dark {
                            pal.bg_top.alpha(0.88)
                        } else {
                            Color::WHITE.alpha(0.90)
                        }),
                        ..Material::CLEAR
                    };
                    let mut pop_glass = Glass::new(pop_rect, 9.0, pop_mat);
                    pop_glass.darkness = Some(if dark { 1.0 } else { 0.0 });

                    let note_hint = if note_hotkey.trim().is_empty() {
                        String::new()
                    } else {
                        note_hotkey.clone()
                    };
                    let labels = [
                        ("Open Quick Note", note_hint.as_str()),
                        ("Hide to Tray", ""),
                        ("Quit Murmur", "Ctrl+Q"),
                    ];
                    let layouts: Vec<_> = labels
                        .iter()
                        .map(|(l, r)| {
                            (
                                ui.layout_text(l, &TextStyle::new(12.2).weight(Weight::Medium)),
                                ui.layout_text(r, &TextStyle::new(10.8)),
                            )
                        })
                        .collect();

                    let text_primary = ui.surface.text_color();
                    let text_muted = ui.surface.secondary_color().fade(0.70);
                    let screen = ui.ctx.screen;
                    let mut p = ui.ctx.painter(pop_layer, screen);
                    p.opacity = mv;
                    p.shadow(
                        pop_rect.expand(1.0),
                        9.0,
                        16.0,
                        Color::BLACK.alpha(if dark { 0.50 } else { 0.18 }),
                    );
                    p.glass(&pop_glass);
                    p.stroke(
                        pop_rect,
                        9.0,
                        1.0,
                        pal.border_tint.alpha(if dark { 0.16 } else { 0.14 }),
                    );
                    let sep_r = Rect::from_min_size(
                        vec2(pop_rect.min.x + 12.0, sep_y),
                        vec2(mw - 24.0, 1.0),
                    );
                    p.fill(
                        sep_r,
                        0.0,
                        pal.border_tint.alpha(if dark { 0.10 } else { 0.09 }),
                    );
                    for (idx, rr) in row_rects.iter().enumerate() {
                        if rr.max.y > pop_rect.max.y + 2.0 {
                            continue;
                        }
                        let is_hov = hovered_item == Some(idx);
                        if is_hov {
                            let hcol = if idx == 2 {
                                Color::hex(0xEF4444).alpha(if dark { 0.22 } else { 0.14 })
                            } else {
                                pal.surface_tint.alpha(if dark { 0.10 } else { 0.07 })
                            };
                            p.fill(*rr, 6.0, hcol);
                        }
                        let (ref ll, ref rl) = layouts[idx];
                        let lcol = if idx == 2 && is_hov {
                            if dark {
                                Color::hex(0xFCA5A5)
                            } else {
                                Color::hex(0xDC2626)
                            }
                        } else {
                            text_primary
                        };
                        p.text(
                            vec2(rr.min.x + 10.0, rr.center().y - ll.size.y * 0.5),
                            ll,
                            lcol,
                        );
                        if rl.size.x > 0.5 {
                            p.text(
                                vec2(rr.max.x - 10.0 - rl.size.x, rr.center().y - rl.size.y * 0.5),
                                rl,
                                text_muted,
                            );
                        }
                    }
                }

                // Theme toggle micro-button
                let theme_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let theme_id = ui.make_id("btn-theme");
                let tr = ui.interact(theme_id, theme_r, Sense::Click);
                if tr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if tr.clicked {
                    dark_mode = !dark_mode;
                    theme_toggled = true;
                }
                let th = ui.ctx.animate_bool(theme_id.with("h"), tr.hovered, anim_tuning(0.11));
                let ic = ui.surface.secondary_color().lerp(ui.surface.text_color(), th);
                {
                    let mut p = ui.painter();
                    if th > 0.01 {
                        p.fill(
                            theme_r,
                            Corner::Capsule,
                            if dark {
                                Color::WHITE.alpha(0.08 * th)
                            } else {
                                Color::BLACK.alpha(0.06 * th)
                            },
                        );
                    }
                    p.icon(
                        theme_r.center(),
                        14.0,
                        if dark_mode { Icon::Sun } else { Icon::Moon },
                        ic,
                    );
                }

                // Minimize (`–`) micro-button
                let min_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let min_id = ui.make_id("btn-min");
                let mr = ui.interact(min_id, min_r, Sense::Click);
                if mr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if mr.clicked {
                    want_minimize = true;
                }
                let mh = ui.ctx.animate_bool(min_id.with("h"), mr.hovered, anim_tuning(0.11));
                let mcol = ui.surface.secondary_color().lerp(ui.surface.text_color(), mh);
                {
                    let mut p = ui.painter();
                    if mh > 0.01 {
                        p.fill(
                            min_r,
                            Corner::Capsule,
                            if dark {
                                Color::WHITE.alpha(0.08 * mh)
                            } else {
                                Color::BLACK.alpha(0.06 * mh)
                            },
                        );
                    }
                    let bar = Rect::from_center_size(min_r.center(), vec2(10.0, 1.5));
                    p.fill(bar, Corner::Capsule, mcol);
                }

                // Maximize / Restore (`□`) micro-button
                let max_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let max_id = ui.make_id("btn-max");
                let xr = ui.interact(max_id, max_r, Sense::Click);
                if xr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if xr.clicked {
                    want_toggle_maximize = true;
                }
                let xh = ui.ctx.animate_bool(max_id.with("h"), xr.hovered, anim_tuning(0.11));
                let xcol = ui.surface.secondary_color().lerp(ui.surface.text_color(), xh);
                {
                    let mut p = ui.painter();
                    if xh > 0.01 {
                        p.fill(
                            max_r,
                            Corner::Capsule,
                            if dark {
                                Color::WHITE.alpha(0.08 * xh)
                            } else {
                                Color::BLACK.alpha(0.06 * xh)
                            },
                        );
                    }
                    let c = max_r.center();
                    if is_maximized {
                        // Crisp overlapping restore glyph
                        let back = Rect::from_center_size(vec2(c.x + 1.5, c.y - 1.5), vec2(7.5, 7.5));
                        let front = Rect::from_center_size(vec2(c.x - 1.5, c.y + 1.5), vec2(7.5, 7.5));
                        p.stroke(back, 1.5, 1.2, xcol.fade(0.65));
                        p.stroke(front, 1.5, 1.3, xcol);
                    } else {
                        let sq = Rect::from_center_size(c, vec2(9.2, 9.2));
                        p.stroke(sq, 1.6, 1.35, xcol);
                    }
                }

                // Smart Close (`×`) micro-button: obeys Setting (`Hide to Tray` vs `Quit`) and
                // supports `Ctrl+Click` to immediately invert (e.g. `Ctrl+Click ×` quits completely!).
                let cls_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let cls_id = ui.make_id("btn-close");
                let cr = ui.interact(cls_id, cls_r, Sense::Click);
                let will_quit = if close_to_tray { ctrl_held } else { !ctrl_held };
                if cr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                    let tip = match (close_to_tray, ctrl_held) {
                        (true, false) => "Hide to tray (Ctrl+Click to quit)",
                        (true, true) => "Quit Murmur completely",
                        (false, false) => "Quit Murmur (Ctrl+Click to hide to tray)",
                        (false, true) => "Hide to tray",
                    };
                    tooltip(ui.ctx, cls_id, cls_r, tip);
                }
                if cr.clicked {
                    want_close = true;
                }
                let ch = ui.ctx.animate_bool(cls_id.with("h"), cr.hovered, anim_tuning(0.11));
                let ccol = ui.surface.secondary_color().lerp(
                    if will_quit {
                        if dark { Color::hex(0xFCA5A5) } else { Color::hex(0xDC2626) }
                    } else {
                        ui.surface.text_color()
                    },
                    ch,
                );
                {
                    let mut p = ui.painter();
                    if ch > 0.01 {
                        let bg = if will_quit {
                            Color::hex(0xEF4444).alpha(if ctrl_held { 0.36 } else { 0.22 } * ch)
                        } else if dark {
                            Color::WHITE.alpha(0.10 * ch)
                        } else {
                            Color::BLACK.alpha(0.08 * ch)
                        };
                        p.fill(cls_r, Corner::Capsule, bg);
                    }
                    p.icon(cls_r.center(), 13.0, Icon::Close, ccol);
                }
            });

            // Whisper-quiet hairline under top bar
            let sep = Rect::from_min_size(
                vec2(bar_rect.min.x + EDGE_PAD, bar_rect.max.y - 1.0),
                vec2((bar_rect.width() - EDGE_PAD * 2.0).max(1.0), 1.0),
            );
            ui.painter().fill(
                sep,
                0.0,
                if dark {
                    Color::WHITE.alpha(0.06)
                } else {
                    Color::BLACK.alpha(0.06)
                },
            );
        });

        if next_page != self.page {
            self.switch_page(next_page);
        }
        if theme_toggled {
            {
                let mut s = self.core.settings.lock();
                s.dark_mode = dark_mode;
                s.theme_mode = if dark_mode {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                };
            }
            self.core.save_settings();
            self.sync_tray_menu_state();
        }
        if want_toggle_rec {
            self.core.toggle_manual_recording();
        }
        if want_open_quick_note {
            self.core.open_quick_note();
        }
        if want_hide_to_tray {
            self.window_visible = false;
            self.window_visible_atomic.store(false, Ordering::Release);
            ctx.hide_window();
        }
        if want_quit_now {
            self.push_host_request(HostRequest::Quit);
        }
        if want_minimize {
            minimize_native_window(self.main_hwnd);
        }
        if want_toggle_maximize {
            toggle_maximize_native_window(self.main_hwnd);
        }
        if want_close {
            let should_hide = if close_to_tray { !ctrl_held } else { ctrl_held };
            if should_hide && self.tray.lock().is_some() {
                self.window_visible = false;
                self.window_visible_atomic.store(false, Ordering::Release);
                ctx.hide_window();
            } else {
                self.push_host_request(HostRequest::Quit);
            }
        }
    }
}

impl App for MurmurApp {
    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        // Strip generic OS titlebar so our frameless native Windows 11 rounded Liquid Glass
        // top bar owns the entire chrome, while keeping native 8-edge window resizing enabled!
        window.set_decorations(false);
        window.set_resizable(true);

        #[cfg(windows)]
        {
            use rust_glass::winit::platform::windows::WindowExtWindows;
            use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use rust_glass::winit::window::Icon as WinitIcon;

            // Explicitly assign BOTH `ICON_BIG` (Taskbar) and `ICON_SMALL` (Alt+Tab) after
            // stripping decorations so Windows 11 Taskbar never falls back to a blank white sheet!
            let rgba_big = crate::tray::render_orb_rgba(64, crate::tray::TrayStatus::Idle);
            if let Ok(ic_big) = WinitIcon::from_rgba(rgba_big, 64, 64) {
                window.set_taskbar_icon(Some(ic_big));
            }
            let rgba_sm = crate::tray::render_orb_rgba(32, crate::tray::TrayStatus::Idle);
            if let Ok(ic_sm) = WinitIcon::from_rgba(rgba_sm, 32, 32) {
                window.set_window_icon(Some(ic_sm));
            }

            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                let hwnd = win32.hwnd.get();
                self.main_hwnd = hwnd;
                self.core.main_hwnd.store(hwnd, Ordering::Release);
                let (dark, color_theme) = {
                    let s = self.core.settings.lock();
                    (s.effective_dark_mode(), s.color_theme)
                };
                self.last_dwm_palette = Some((dark, color_theme));
                install_frameless_resize_subclass(hwnd);
                apply_frameless_dwm_style(hwnd, dark, color_theme);
                apply_native_taskbar_icon(hwnd);
            }
        }
    }

    fn setup(&mut self, ctx: &mut Context) {
        self.sync_theme(ctx);
        if let Some(w) = ctx.waker() {
            *self.waker_slot.lock() = Some(w.clone());
            #[cfg(windows)]
            {
                *GLOBAL_UI_WAKER.lock() = Some(w);
            }
        }

        if self.enable_tray && self.tray.lock().is_none() {
            let core = Arc::clone(&self.core);
            let q = Arc::clone(&self.host_queue);
            let wk = Arc::clone(&self.waker_slot);
            let tray_ref = Arc::clone(&self.tray);
            let allow_exit = Arc::clone(&self.allow_exit);
            let win_vis = Arc::clone(&self.window_visible_atomic);

            let initial_menu_state = {
                let s = self.core.settings.lock();
                TrayMenuState {
                    dark_mode: s.effective_dark_mode(),
                    color_theme: s.color_theme,
                    auto_lid_enabled: s.auto_bilingual_en_ar,
                    launch_at_startup: s.launch_at_startup,
                    status: TrayStatus::Idle,
                    hotkey: s.hotkey.clone(),
                }
            };

            match TrayController::spawn(
                initial_menu_state,
                Arc::new(move |cmd| match cmd {
                    TrayCommand::ShowDashboard => {
                        q.lock().push_back(HostRequest::ShowWindow);
                        let hwnd = core.main_hwnd.load(Ordering::Acquire);
                        crate::tray::force_show_main_window(hwnd);
                        if let Some(ref w) = *wk.lock() {
                            w.wake();
                        }
                    }
                    TrayCommand::ToggleDictation => {
                        core.toggle_manual_recording();
                    }
                    TrayCommand::ToggleBilingual => {
                        let stage = core.ui_snapshot().stage;
                        let st = match stage {
                            CoordinatorStage::Recording => TrayStatus::Recording,
                            CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                                TrayStatus::Transcribing
                            }
                            CoordinatorStage::Idle => TrayStatus::Idle,
                        };
                        let (now_on, menu_state) = {
                            let mut s = core.settings.lock();
                            s.auto_bilingual_en_ar = !s.auto_bilingual_en_ar;
                            let ms = TrayMenuState {
                                dark_mode: s.effective_dark_mode(),
                                color_theme: s.color_theme,
                                auto_lid_enabled: s.auto_bilingual_en_ar,
                                launch_at_startup: s.launch_at_startup,
                                status: st,
                                hotkey: s.hotkey.clone(),
                            };
                            (s.auto_bilingual_en_ar, ms)
                        };
                        core.save_settings();
                        if let Some(ref t) = *tray_ref.lock() {
                            t.sync_menu_state(menu_state);
                        }
                        let msg = if now_on {
                            "Auto language detection enabled"
                        } else {
                            "Auto language detection paused"
                        };
                        core.overlay.show_toast(msg, false, 1800);
                        // ONLY show in-app toast if dashboard is currently visible so toggling
                        // repeatedly from the tray NEVER builds up stale toasts!
                        if win_vis.load(Ordering::Acquire) {
                            let mut ql = q.lock();
                            ql.retain(|e| !matches!(e, HostRequest::Toast(_, _)));
                            ql.push_back(HostRequest::Toast(Some(Icon::Check), msg.into()));
                            drop(ql);
                            if let Some(ref w) = *wk.lock() {
                                w.wake();
                            }
                        }
                    }
                    TrayCommand::ToggleStartup => {
                        let want = !core.settings.lock().launch_at_startup;
                        let stage = core.ui_snapshot().stage;
                        let st = match stage {
                            CoordinatorStage::Recording => TrayStatus::Recording,
                            CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                                TrayStatus::Transcribing
                            }
                            CoordinatorStage::Idle => TrayStatus::Idle,
                        };
                        match crate::startup::set_startup_enabled(want) {
                            Ok(()) => {
                                let menu_state = {
                                    let mut s = core.settings.lock();
                                    s.launch_at_startup = want;
                                    TrayMenuState {
                                        dark_mode: s.effective_dark_mode(),
                                        color_theme: s.color_theme,
                                        auto_lid_enabled: s.auto_bilingual_en_ar,
                                        launch_at_startup: s.launch_at_startup,
                                        status: st,
                                        hotkey: s.hotkey.clone(),
                                    }
                                };
                                core.save_settings();
                                if let Some(ref t) = *tray_ref.lock() {
                                    t.sync_menu_state(menu_state);
                                }
                                let msg = if want {
                                    "Murmur will launch in tray at startup"
                                } else {
                                    "Removed from Windows startup"
                                };
                                core.overlay.show_toast(msg, false, 1800);
                                if win_vis.load(Ordering::Acquire) {
                                    let mut ql = q.lock();
                                    ql.retain(|e| !matches!(e, HostRequest::Toast(_, _)));
                                    ql.push_back(HostRequest::Toast(Some(Icon::Check), msg.into()));
                                    drop(ql);
                                    if let Some(ref w) = *wk.lock() {
                                        w.wake();
                                    }
                                }
                            }
                            Err(e) => {
                                log::warn!("Tray ToggleStartup failed: {e}");
                                core.overlay
                                    .show_toast(&format!("Startup toggle failed: {e}"), true, 2400);
                            }
                        }
                    }
                    TrayCommand::Quit => {
                        log::info!("Quitting Murmur cleanly from system tray");
                        allow_exit.store(true, Ordering::SeqCst);
                        core.history.checkpoint();
                        if let Some(hk) = core.hotkeys() {
                            hk.shutdown();
                        }
                        core.quick_note.destroy();
                        core.overlay.hide();
                        if let Some(ref t) = *tray_ref.lock() {
                            t.destroy_now();
                        }
                        std::process::exit(0);
                    }
                }),
            ) {
                Ok(t) => *self.tray.lock() = Some(t),
                Err(e) => log::warn!("System tray unavailable: {e}"),
            }
        }
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.allow_exit.load(Ordering::SeqCst) {
            return true;
        }
        let close_to_tray = self.core.settings.lock().close_to_tray;
        if close_to_tray && self.tray.lock().is_some() {
            log::info!("Dashboard closed -> running silently in Windows system tray");
            self.window_visible = false;
            self.window_visible_atomic.store(false, Ordering::Release);
            ctx.hide_window();
            #[cfg(windows)]
            if self.main_hwnd != 0 {
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                        self.main_hwnd as _,
                        windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
            }
            false
        } else {
            self.flush_pending_history_undo();
            self.core.history.checkpoint();
            if let Some(hk) = self.core.hotkeys() {
                hk.shutdown();
            }
            self.core.quick_note.destroy();
            self.core.overlay.hide();
            if let Some(ref t) = *self.tray.lock() {
                t.destroy_now();
            }
            true
        }
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        self.process_host_queue(ctx);
        self.sync_theme(ctx);
        self.draw_canvas(ctx);

        if self.core.take_history_dirty() {
            self.refresh_history();
        }

        let snap = self.core.ui_snapshot();
        if let Some((ref msg, is_err)) = snap.last_notice
            && self.last_seen_notice.as_deref() != Some(msg.as_str()) {
                self.last_seen_notice = Some(msg.clone());
                let icon = if is_err {
                    Some(Icon::Warning)
                } else {
                    Some(Icon::Check)
                };
                ctx.toast(icon, msg.clone());
            }

        // Global in-window `Ctrl+Q` quits Murmur cleanly (standard desktop convention)
        let ctrl_q = ctx
            .input
            .keys
            .iter()
            .any(|(k, m)| *k == rust_glass::input::Key::Char('q') && m.command);
        if ctrl_q {
            self.push_host_request(HostRequest::Quit);
        }

        // Crisp critically-damped page crossfade (`140 ms`, scaled by animation speed!)
        if self
            .page_reveal
            .step_within(1.0, anim_tuning(0.14), ctx.dt, 0.005)
        {
            ctx.request_repaint();
        }
        let rev = self.page_reveal.value.clamp(0.0, 1.0);
        let page_alpha = 0.65 + 0.35 * rev;

        // Flush debounced slider settings saves cleanly once dragging settles!
        if let Some(due) = self.debounced_save_at {
            if ctx.time >= due {
                self.debounced_save_at = None;
                self.core.save_settings();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64((due - ctx.time).max(0.02)));
            }
        }

        // ZERO idle polling & zero per-frame HashMap clones! Animate smoothly while recording,
        // downloading, or viewing the live Appearance optical preview.
        let downloading_any = self.core.downloads.has_active_downloads();
        let live_appearance_preview =
            self.page == Page::Settings && self.settings_tab == 1;
        if self.window_visible
            && (snap.stage != CoordinatorStage::Idle
                || downloading_any
                || live_appearance_preview)
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        let screen = ctx.screen;
        let top_rect = Rect {
            min: screen.min,
            max: vec2(screen.max.x, (screen.min.y + TOP_BAR_HEIGHT).min(screen.max.y)),
        };
        let content_rect = Rect {
            min: vec2(screen.min.x + EDGE_PAD, top_rect.max.y),
            max: vec2(
                (screen.max.x - EDGE_PAD).max(screen.min.x + 260.0),
                (screen.max.y - 12.0).max(top_rect.max.y + 120.0),
            ),
        };

        // Draw page content cleanly inside our zero-scrollbar `silent_scroll` region
        region(ctx, "page-region", content_rect, |ui| {
            ui.opacity = page_alpha;
            silent_scroll(ui, "main-silent-scroll", 12.0, 18.0, 14.0, 22.0, |ui| {
                ui.spacing = 14.0;
                match self.page {
                    Page::History => history_view::show(self, ui, &snap),
                    Page::Models => models_view::show(self, ui),
                    Page::Vocabulary => vocab_view::show(self, ui),
                    Page::Settings => {
                        self.ensure_mic_devices();
                        settings_view::show(self, ui);
                    }
                }
            });
        });

        // Draw compact floating Top Bar last so its Liquid Glass prism floats cleanly over scrolled edges!
        self.draw_top_bar(ctx, top_rect, &snap);

        // Draw floating 5-second Undo popup (if user recently deleted history entries)
        self.draw_undo_popup(ctx);
    }
}
