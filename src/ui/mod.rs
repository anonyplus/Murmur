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
use crate::coordinator::{AppCore, CoordinatorStage};
use crate::history::{HistoryEntry, StorageStats};
use crate::tray::{TrayCommand, TrayController, TrayMenuState, TrayStatus};
use parking_lot::Mutex;
use rust_glass::context::{Cursor, Sense};
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::{Painter, Quality, Waker};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const SPRING_POINTS: f32 = 0.01;
const TOP_BAR_HEIGHT: f32 = 58.0;
const EDGE_PAD: f32 = 22.0;

/// Hairline horizontal divider tuned for whisper-quiet editorial hierarchy.
pub fn hairline(ui: &mut Ui) {
    let w = ui.available_width();
    let r = ui.allocate_min(vec2(w, 1.0), vec2(20.0, 1.0));
    let c = if ui.ctx.theme.dark {
        Color::WHITE.alpha(0.075)
    } else {
        Color::BLACK.alpha(0.075)
    };
    ui.painter().fill(r, 0.0, c);
}

/// Restrained uppercase tracked section micro-heading (zero heavy card headers!).
pub fn micro_section_label(ui: &mut Ui, text: &str) {
    let style = TextStyle::new(10.5).weight(Weight::Semibold);
    let col = ui.surface.secondary_color().fade(0.75);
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

/// Clean borderless preference row (left crisp text label, right interactive control —
/// ZERO candy-colored square icons!).
pub fn pref_row(ui: &mut Ui, label: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal_centered(|ui| {
        ui.spacing = 10.0;
        let style = TextStyle::new(13.0).weight(Weight::Regular);
        ui.styled_text(label, style, ui.surface.text_color().fade(0.92));
        ui.spacer();
        right(ui);
    });
}

/// Subtle elevated translucent surface container (used sparingly — never stacked 5-deep!).
pub fn subtle_surface<R>(ui: &mut Ui, pad: Vec2, f: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.next_id();
    let w = ui.available_width();
    let prev_h = ui
        .ctx
        .try_get::<f32>(id.with("h"))
        .unwrap_or(44.0)
        .max(24.0);
    let bg_rect = Rect::from_min_size(
        vec2(
            ui.cursor.x,
            ui.cursor.y + if ui.used().height() > 0.0 { ui.spacing } else { 0.0 },
        ),
        vec2(w, prev_h),
    );
    let dark = ui.ctx.theme.dark;
    let fill_col = if dark {
        Color::WHITE.alpha(0.036)
    } else {
        Color::BLACK.alpha(0.030)
    };
    let stroke_col = if dark {
        Color::WHITE.alpha(0.075)
    } else {
        Color::BLACK.alpha(0.070)
    };
    {
        let mut p = ui.painter();
        p.fill(bg_rect, 14.0, fill_col);
        p.stroke(bg_rect, 14.0, 1.0, stroke_col);
    }
    let (out, rect) = ui.scope(|ui| ui.padded(pad, f));
    if (rect.height() - prev_h).abs() > 0.5 {
        ui.ctx.set(id.with("h"), rect.height());
        ui.ctx.request_relayout();
    }
    out
}

/// Tactile selectable Liquid Glass toggle chip (replaces generic stacked candy-icon rows!).
pub fn glass_toggle_chip(ui: &mut Ui, id_salt: &str, title: &str, meta: &str, active: &mut bool) -> bool {
    let dark = ui.ctx.theme.dark;
    let accent = ui.ctx.theme.accent;
    let title_style = TextStyle::new(12.5).weight(Weight::Medium);
    let meta_style = TextStyle::new(11.0).weight(Weight::Regular);
    let tl = ui.layout_text(title, &title_style);
    let ml = ui.layout_text(meta, &meta_style);

    let pad_x = 13.0;
    let dot_d = 6.5;
    let w = pad_x + dot_d + 8.0 + tl.size.x + 6.0 + ml.size.x + pad_x;
    let h = 34.0;

    let rect = ui.allocate_fixed(vec2(w, h));
    let id = ui.make_id(("chip", id_salt));
    let resp = ui.interact(id, rect, Sense::Click);
    if resp.hovered || resp.held {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let mut changed = false;
    if resp.clicked {
        *active = !*active;
        changed = true;
    }

    let on_t = ui.ctx.animate_bool(id.with("on"), *active, Tuning::SNAP);
    let hov_t = ui.ctx.animate_bool(id.with("hov"), resp.hovered, Tuning::SNAP);

    if on_t > 0.04 {
        let mat = Material {
            refraction: 14.0,
            depth: 8.0,
            dispersion: 0.34,
            blur: 2.0,
            haze: 0.0,
            rim: 0.72 * on_t,
            rim_width: 0.9,
            shadow: 0.08 * on_t,
            shadow_radius: 8.0,
            shadow_y: 2.0,
            tint: Some(if dark {
                accent.alpha(0.16 * on_t)
            } else {
                accent.alpha(0.12 * on_t)
            }),
            ..Material::CLEAR
        };
        ui.glass(id.with("g"), rect, Corner::Capsule, mat, false);
    }

    let txt_col = ui
        .surface
        .secondary_color()
        .lerp(ui.surface.text_color(), 0.35 + 0.65 * on_t);
    let meta_col = ui.surface.secondary_color().fade(0.62 + 0.25 * on_t);

    let mut p = ui.painter();
    let idle_fill = if dark {
        Color::WHITE.alpha(0.035 + 0.035 * hov_t)
    } else {
        Color::BLACK.alpha(0.032 + 0.028 * hov_t)
    };
    if on_t < 0.98 {
        p.fill(rect, Corner::Capsule, idle_fill.fade(1.0 - on_t));
    }
    let border = if dark {
        Color::WHITE
            .alpha(0.09 + 0.06 * hov_t)
            .lerp(accent.alpha(0.45), on_t)
    } else {
        Color::BLACK
            .alpha(0.08 + 0.05 * hov_t)
            .lerp(accent.alpha(0.42), on_t)
    };
    p.stroke(rect, Corner::Capsule, 1.0, border);

    let cy = rect.center().y;
    let dot_r = Rect::from_center_size(vec2(rect.min.x + pad_x + dot_d * 0.5, cy), vec2(dot_d, dot_d));
    let dot_off = if dark {
        Color::WHITE.alpha(0.22)
    } else {
        Color::BLACK.alpha(0.22)
    };
    let dot_col = dot_off.lerp(accent, on_t);
    if on_t > 0.1 {
        p.shadow(dot_r.expand(2.5), Corner::Capsule, 5.0, accent.alpha(0.55 * on_t));
    }
    p.fill(dot_r, Corner::Capsule, dot_col);

    let txt_x = dot_r.max.x + 8.0;
    p.text_centered(
        Rect::from_min_size(vec2(txt_x, cy - tl.size.y * 0.5), tl.size),
        &tl,
        txt_col,
        1.0,
    );
    let meta_x = txt_x + tl.size.x + 6.0;
    p.text_centered(
        Rect::from_min_size(vec2(meta_x, cy - ml.size.y * 0.5), ml.size),
        &ml,
        meta_col,
        1.0,
    );

    changed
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
fn top_glass_nav(ui: &mut Ui, selected: &mut usize, labels: &[&str]) -> bool {
    if labels.is_empty() {
        return false;
    }
    let before = *selected;
    let n = labels.len();
    let item_w = 88.0f32;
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
    // Critically damped on click (`zeta = 0.96` -> ZERO overshoot!), lively follow on drag!
    let follow = if drag_target.is_some() {
        Tuning::new(0.085, 0.92)
    } else {
        Tuning::new(0.24, 0.96)
    };
    let mut moving = st
        .pos
        .step_within(target, ui.ctx.tuning(follow), dt, SPRING_POINTS);

    let far = (st.pos.value - target).abs() > item_w * 0.16;
    let want_lift = st.dragging || (far && st.lift.value > 0.24);
    let lift_tuning = if want_lift {
        Tuning::new(0.18, 0.78)
    } else {
        Tuning::new(0.22, 0.92)
    };
    moving |= st
        .lift
        .step(want_lift as u32 as f32, ui.ctx.tuning(lift_tuning), dt);

    let liquidity = ui.ctx.theme.blob.liquidity.clamp(0.0, 1.0);
    let chase_tuning = Tuning::new(0.30 + 0.22 * liquidity, 0.84 - 0.22 * liquidity);
    moving |= st
        .chase
        .step_within(st.pos.velocity.abs(), chase_tuning, dt, 1.5);

    if moving {
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, st);

    let lift = st.lift.value.clamp(0.0, 1.0);
    let stretch = if ui.ctx.theme.reduce_motion {
        0.0
    } else {
        let accel = st.chase.velocity / 1150.0;
        (0.12 + 0.16 * liquidity) * (accel / 1.8).tanh() * (0.28 + 0.72 * lift)
    };
    let sx = (1.0 + stretch).clamp(0.84, 1.24);
    let sy = (1.0 / sx.sqrt()).clamp(0.90, 1.12);

    let drop_size = vec2(
        item_w * (1.0 + 0.06 * lift) * sx,
        pill_h * (1.0 + 0.16 * lift) * sy,
    );
    let drop_center = vec2(ox + st.pos.value, track_rect.center().y);
    let drop_rect = Rect::from_center_size(drop_center, drop_size);

    let dark = ui.surface.darkness();
    let text_col = ui.surface.text_color();
    let quiet_col = ui.surface.secondary_color();

    // Outer subtle translucent glass track
    let track_mat = Material {
        refraction: 16.0,
        depth: 10.0,
        dispersion: 0.24,
        blur: 4.0,
        haze: 0.0,
        rim: 0.62,
        rim_width: 0.85,
        rim_base: 0.20,
        dark_edge: 0.18,
        shadow: 0.12,
        shadow_radius: 14.0,
        shadow_y: 4.0,
        tint: Some(if dark > 0.5 {
            Color::WHITE.alpha(0.045)
        } else {
            Color::WHITE.alpha(0.45)
        }),
        ..Material::CLEAR
    };
    ui.glass(id.with("track"), track_rect, Corner::Capsule, track_mat, false);

    // Gliding Liquid Glass lens pill (`Material::BLOB` with rainbow chromatic dispersion!)
    let mut rest_mat = Material {
        refraction: 20.0,
        depth: 11.0,
        outer_refraction: 3.0,
        outer_depth: 3.0,
        dispersion: 0.45,
        blur: 1.8,
        haze: 0.0,
        saturation: 1.24,
        light_range: (0.14, 1.0),
        dark_range: (0.06, 0.94),
        rim: 0.82,
        rim_width: 0.95,
        rim_base: 0.30,
        dark_edge: 0.24,
        edge_sides: 0.3,
        inner_glow: 0.20,
        shadow: 0.12,
        shadow_radius: 10.0,
        shadow_y: 3.0,
        tint: Some(if dark > 0.5 {
            Color::WHITE.alpha(0.11)
        } else {
            Color::WHITE.alpha(0.58)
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
    let mut lens = Glass::new(drop_rect, Corner::Capsule, rest_mat);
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
    if let Some(hi_i) = hover_idx
        && hi_i != *selected {
            let hr = Rect::from_min_size(
                vec2(ox + item_w * hi_i as f32, track_rect.min.y + track_pad),
                vec2(item_w, pill_h),
            );
            p.fill(
                hr,
                Corner::Capsule,
                if dark > 0.5 {
                    Color::WHITE.alpha(0.05)
                } else {
                    Color::BLACK.alpha(0.04)
                },
            );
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

    // Outside sliding glass pill: quiet secondary text
    let outside = p.add_mask(drop_rect, Corner::Capsule, true, Feather::default());
    p.with_mask(outside, |p| draw_labels(p, quiet_col.fade(0.84), 1.0));

    // Real GPU Liquid Glass pill refracting & rainbow-splitting labels underneath!
    p.glass(&lens);

    // Inside glass pill: crisp magnified primary label
    let inside = p.add_mask(drop_rect, Corner::Capsule, false, Feather::default());
    p.with_mask(inside, |p| draw_labels(p, text_col, 1.0 + 0.08 * lift));

    if changed {
        ui.ctx.request_relayout();
    }
    changed
}

// ---------- Native Frameless Window Helpers (Windows 11 DWM Rounded Corners + Drag) ----------

#[cfg(windows)]
fn apply_frameless_dwm_style(hwnd: isize, dark: bool) {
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
        // DWMWA_BORDER_COLOR (34) -> whisper-subtle hairline border matching Dark/Light canvas
        let border_bgr: u32 = if dark { 0x002A_221C } else { 0x00D8_D3CE };
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            34,
            &border_bgr as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_frameless_dwm_style(_hwnd: isize, _dark: bool) {}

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
    last_dwm_dark: Option<bool>,

    // Subtle page transition spring
    page_reveal: Spring,

    // Cached UI state
    pub history_items: Vec<HistoryEntry>,
    pub storage_stats: StorageStats,
    pub history_search: String,
    pub history_filter: usize,
    pub expanded_history_ids: HashSet<i64>,
    pub mic_devices: Vec<String>,
    mic_devices_loaded: bool,

    // Vocabulary, Settings & Models UI state
    pub settings_tab: usize, // 0 = General, 1 = Appearance, 2 = Privacy, 3 = Updates
    pub vocab_tab: usize,    // 0 = Replacements, 1 = Hotwords, 2 = Vocab Packs
    pub vocab_search: String,
    pub vocab_creating_pack: bool,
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
    debounced_save_at: Option<f64>,

    pub last_seen_notice: Option<String>,
    pub waker_slot: Arc<Mutex<Option<Waker>>>,
}

impl MurmurApp {
    pub fn new(core: Arc<AppCore>, enable_tray: bool, initially_visible: bool) -> Self {
        let history_items = core.history.list("", false, 80);
        let storage_stats = core.history.stats();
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
                last_dwm_dark: None,
                page_reveal: Spring::new(1.0),
                history_items,
                storage_stats,
                history_search: String::new(),
                history_filter: 0,
                expanded_history_ids: HashSet::new(),
                mic_devices: Vec::new(),
                mic_devices_loaded: false,
                settings_tab: 0,
                vocab_tab: 0,
                vocab_search: String::new(),
                vocab_creating_pack: false,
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

    pub fn sync_tray_menu_state(&self) {
        if let Some(ref t) = *self.tray.lock() {
            let s = self.core.settings.lock();
            let stage = self.core.ui_snapshot().stage;
            let status = match stage {
                CoordinatorStage::Recording => TrayStatus::Recording,
                CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                    TrayStatus::Transcribing
                }
                CoordinatorStage::Idle => TrayStatus::Idle,
            };
            t.sync_menu_state(TrayMenuState {
                dark_mode: s.dark_mode,
                auto_lid_enabled: s.auto_bilingual_en_ar,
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
        self.history_items = self.core.history.list(&self.history_search, starred_only, 200);
        self.storage_stats = self.core.history.stats();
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
        ctx.quality = Quality::Full;
        let s = self.core.settings.lock();
        let liq = s.liquidity.clamp(0.0, 1.0);
        ctx.theme.dark = s.dark_mode;
        ctx.theme.glass_tint = s.glass_tint.clamp(0.0, 1.0);
        ctx.theme.reduce_motion = s.reduce_motion;
        ctx.theme.accent = if s.dark_mode {
            Color::hex(0x38BDF8)
        } else {
            Color::hex(0x0A84FF)
        };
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

        if self.main_hwnd != 0 && self.last_dwm_dark != Some(s.dark_mode) {
            self.last_dwm_dark = Some(s.dark_mode);
            apply_frameless_dwm_style(self.main_hwnd, s.dark_mode);
        }
    }

    /// Refined Obsidian Graphite (Dark) / Warm Alabaster (Light) GPU atmospheric canvas.
    /// Restrained, calm, editorial — gives `rust-glass` lenses subtle depth to refract
    /// without loud neon AI-slop saturation!
    fn draw_canvas(&self, ctx: &mut Context) {
        let screen = ctx.screen.expand(48.0);
        let dark = ctx.theme.dark;
        let mut bg = ctx.background();

        if dark {
            bg.gradient(
                screen,
                0.0,
                Color::hex(0x090C12),
                Color::hex(0x10141F),
                vec2(0.25, 1.0),
            );
            // Whisper-quiet atmospheric depth pools (subtle optical food for top glass pill!)
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.50, screen.min.y + 42.0),
                    vec2(screen.width() * 0.44, 150.0),
                ),
                Corner::Capsule,
                140.0,
                Color::hex(0x1E3A5F).alpha(0.28),
            );
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.84, screen.min.y + screen.height() * 0.78),
                    vec2(screen.width() * 0.36, screen.height() * 0.32),
                ),
                Corner::Capsule,
                170.0,
                Color::hex(0x312E81).alpha(0.16),
            );
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.14, screen.min.y + screen.height() * 0.84),
                    vec2(screen.width() * 0.30, screen.height() * 0.28),
                ),
                Corner::Capsule,
                150.0,
                Color::hex(0x0C4A6E).alpha(0.16),
            );
        } else {
            bg.gradient(
                screen,
                0.0,
                Color::hex(0xF1F4F9),
                Color::hex(0xF8F9FC),
                vec2(0.25, 1.0),
            );
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.50, screen.min.y + 42.0),
                    vec2(screen.width() * 0.44, 140.0),
                ),
                Corner::Capsule,
                130.0,
                Color::hex(0x93C5FD).alpha(0.22),
            );
            bg.shadow(
                Rect::from_center_size(
                    vec2(screen.min.x + screen.width() * 0.82, screen.min.y + screen.height() * 0.80),
                    vec2(screen.width() * 0.36, screen.height() * 0.30),
                ),
                Corner::Capsule,
                150.0,
                Color::hex(0xC4B5FD).alpha(0.16),
            );
        }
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
                    if let Some(hk) = self.core.hotkeys() {
                        hk.shutdown();
                    }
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
    fn draw_top_bar(&mut self, ctx: &mut Context, bar_rect: Rect) {
        let snap = self.core.ui_snapshot();
        let (mut dark_mode, close_to_tray) = {
            let s = self.core.settings.lock();
            (s.dark_mode, s.close_to_tray)
        };
        let mut theme_toggled = false;
        let mut want_toggle_rec = false;
        let mut want_minimize = false;
        let mut want_close = false;
        let mut next_page = self.page;

        // Subtle drag layer underneath the interactive controls in the top bar!
        let drag_id = Id::new("frameless-topbar-drag");
        let main_hwnd = self.main_hwnd;

        region(ctx, "top-bar", bar_rect, |ui| {
            // 1. Register full-bar drag background BEFORE child buttons so buttons win hits!
            let drag_resp = ui.interact(drag_id, bar_rect, Sense::Press);
            if drag_resp.pressed && main_hwnd != 0 {
                begin_native_window_drag(main_hwnd);
            }

            let cy = bar_rect.center().y;
            let dark = ui.ctx.theme.dark;

            // 2. LEFT: Minimal clickable live status dot only (zero redundant text clutter!)
            let left_rect = Rect {
                min: vec2(bar_rect.min.x + EDGE_PAD, bar_rect.min.y),
                max: vec2(bar_rect.min.x + EDGE_PAD + 32.0, bar_rect.max.y),
            };
            ui.row_in_rect("brand-left", left_rect, |ui| {
                let dot_box = ui.allocate_fixed(vec2(22.0, 22.0));
                let dot_id = ui.make_id("brand-rec-dot");
                let dr = ui.interact(dot_id, dot_box, Sense::Click);
                if dr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if dr.clicked {
                    want_toggle_rec = true;
                }
                let hov = ui.ctx.animate_bool(dot_id.with("h"), dr.hovered, Tuning::SNAP);
                let dot_col = match snap.stage {
                    CoordinatorStage::Recording => Color::hex(0xFF5A5F),
                    CoordinatorStage::Transcribing | CoordinatorStage::Pasting => {
                        Color::hex(0xF59E0B)
                    }
                    CoordinatorStage::Idle => ui.ctx.theme.accent,
                };
                let pulse = if snap.stage == CoordinatorStage::Recording {
                    (snap.rms * 14.0).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let core_sz = 9.0 + 1.6 * hov + 2.2 * pulse;
                let dot_r = Rect::from_center_size(dot_box.center(), vec2(core_sz, core_sz));
                {
                    let mut p = ui.painter();
                    p.shadow(
                        dot_r.expand(2.5 + 3.0 * pulse + 1.5 * hov),
                        Corner::Capsule,
                        8.0 + 4.0 * pulse,
                        dot_col.alpha(0.65 + 0.30 * pulse),
                    );
                    p.fill(dot_r, Corner::Capsule, dot_col);
                    p.fill(dot_r.shrink(2.5), Corner::Capsule, Color::WHITE.alpha(0.85));
                }
            });

            // 3. CENTER: Gliding Horizontal Liquid Glass Nav Capsule!
            let nav_w = 88.0 * Page::LABELS.len() as f32 + 8.0;
            let nav_rect = Rect::from_center_size(vec2(bar_rect.center().x, cy), vec2(nav_w, 38.0));
            ui.in_rect("top-nav-center", nav_rect, |ui| {
                let mut idx = self.page as usize;
                if top_glass_nav(ui, &mut idx, Page::LABELS) {
                    next_page = Page::ALL[idx];
                }
            });

            // 4. RIGHT: Minimal Theme Toggle + Frameless Minimize (`–`) + Close (`×`)
            let right_w = 104.0;
            let right_rect = Rect::from_min_size(
                vec2(bar_rect.max.x - EDGE_PAD - right_w, cy - 14.0),
                vec2(right_w, 28.0),
            );
            ui.row_in_rect("win-controls", right_rect, |ui| {
                ui.spacing = 6.0;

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
                let th = ui.ctx.animate_bool(theme_id.with("h"), tr.hovered, Tuning::SNAP);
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
                let mh = ui.ctx.animate_bool(min_id.with("h"), mr.hovered, Tuning::SNAP);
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

                // Close / Hide-to-Tray (`×`) micro-button
                let cls_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let cls_id = ui.make_id("btn-close");
                let cr = ui.interact(cls_id, cls_r, Sense::Click);
                if cr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if cr.clicked {
                    want_close = true;
                }
                let ch = ui.ctx.animate_bool(cls_id.with("h"), cr.hovered, Tuning::SNAP);
                let ccol = ui
                    .surface
                    .secondary_color()
                    .lerp(if dark { Color::hex(0xFCA5A5) } else { Color::hex(0xDC2626) }, ch);
                {
                    let mut p = ui.painter();
                    if ch > 0.01 {
                        p.fill(cls_r, Corner::Capsule, Color::hex(0xEF4444).alpha(0.22 * ch));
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
            self.core.settings.lock().dark_mode = dark_mode;
            self.core.save_settings();
            self.sync_tray_menu_state();
        }
        if want_toggle_rec {
            self.core.toggle_manual_recording();
        }
        if want_minimize {
            minimize_native_window(self.main_hwnd);
        }
        if want_close {
            if close_to_tray && self.tray.lock().is_some() {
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
        // top bar owns the entire chrome!
        window.set_decorations(false);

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
                && let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    let hwnd = win32.hwnd.get();
                    self.main_hwnd = hwnd;
                    self.core.main_hwnd.store(hwnd, Ordering::Release);
                    let dark = self.core.settings.lock().dark_mode;
                    self.last_dwm_dark = Some(dark);
                    apply_frameless_dwm_style(hwnd, dark);
                }
        }
    }

    fn setup(&mut self, ctx: &mut Context) {
        self.sync_theme(ctx);
        if let Some(w) = ctx.waker() {
            *self.waker_slot.lock() = Some(w);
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
                    dark_mode: s.dark_mode,
                    auto_lid_enabled: s.auto_bilingual_en_ar,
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
                                dark_mode: s.dark_mode,
                                auto_lid_enabled: s.auto_bilingual_en_ar,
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
                    TrayCommand::Quit => {
                        log::info!("Quitting Murmur cleanly from system tray");
                        allow_exit.store(true, Ordering::SeqCst);
                        if let Some(hk) = core.hotkeys() {
                            hk.shutdown();
                        }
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
            if let Some(hk) = self.core.hotkeys() {
                hk.shutdown();
            }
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

        // Advance subtle page-switch transition spring!
        let reveal_tuning = ctx.tuning(Tuning::new(0.20, 0.92));
        if self
            .page_reveal
            .step_within(1.0, reveal_tuning, ctx.dt, 0.004)
        {
            ctx.request_repaint();
        }
        let rev = self.page_reveal.value.clamp(0.0, 1.0);
        let slide_y = if ctx.theme.reduce_motion {
            0.0
        } else {
            (1.0 - rev) * 7.0
        };
        let page_alpha = if ctx.theme.reduce_motion {
            1.0
        } else {
            0.25 + 0.75 * rev
        };

        // Flush debounced slider settings saves cleanly once dragging settles!
        if let Some(due) = self.debounced_save_at {
            if ctx.time >= due {
                self.debounced_save_at = None;
                self.core.save_settings();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64((due - ctx.time).max(0.02)));
            }
        }

        // ZERO idle polling! Repaint smoothly ONLY during live dictation or active downloads.
        let downloading_any = !self.core.downloads.progress_snapshot().is_empty();
        if self.window_visible && (snap.stage != CoordinatorStage::Idle || downloading_any) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        let screen = ctx.screen;
        let top_rect = Rect {
            min: screen.min,
            max: vec2(screen.max.x, (screen.min.y + TOP_BAR_HEIGHT).min(screen.max.y)),
        };
        let content_rect = Rect {
            min: vec2(screen.min.x + EDGE_PAD, top_rect.max.y + slide_y),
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
                    Page::History => history_view::show(self, ui),
                    Page::Models => models_view::show(self, ui),
                    Page::Vocabulary => vocab_view::show(self, ui),
                    Page::Settings => {
                        self.ensure_mic_devices();
                        settings_view::show(self, ui);
                    }
                }
            });
        });

        // Draw compact floating Top Bar last so its Liquid Glass capsule floats cleanly over scrolled edges!
        self.draw_top_bar(ctx, top_rect);
    }
}
