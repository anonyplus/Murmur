//! Native Windows pure-Rust **Real-Time Refractive Floating Dictation Indicator**.
//!
//! Engineered for ultra-low-latency desktop refraction, unobtrusive form factors, and effortless control:
//! - **4 Selectable Styles (`OverlayStyle`):**
//!   - `Pill`: Compact floating refractive crystal capsule (`188 × 56`)
//!   - `EdgeBar`: Ultra-slim floating spectrum bar (`148 × 14`, opens cleanly on hover for Stop/Discard)
//!   - `Notch`: Compact bezel-welded edge notch (`148 × 32`, expands to `172 × 40` on hover)
//!   - `CompactOrb`: Minimal draggable glass orb (`42 × 42`, opens smoothly on hover for Stop/Discard)
//! - **Draggable Out of the Way:** Grab and drag anywhere on screen (`>= 5 px` threshold so clicks
//!   never trigger accidental drags and drags never accidentally stop recording!); custom offset
//!   persists in `settings.json` and can be re-centered anytime.
//! - **Screenshot Privacy Toggle (`hide_from_screenshots`):**
//!   - When enabled, permanently locks `WDA_EXCLUDEFROMCAPTURE` so the indicator NEVER appears in
//!     screenshots, Snipping Tool, OBS, Discord, or screen shares.
//!   - When disabled (default), automatically flips `WDA_NONE` for ~7 s on `Win+Shift+S` / `PrintScreen`
//!     so screenshots capture the live glass indicator cleanly, then resumes live refraction.
//! - **Low-Latency DWM-Synced Scrolling Refraction (~10× Faster Shader):**
//!   Precomputes 1D acoustic wave curves once per column, uses fast rational exponentials (`<0.8 ms/frame`),
//!   pulls direct strip-only DXGI `CopySubresourceRegion`, and synchronizes frames with `DwmFlush()`
//!   so refracted desktop scrolling tracks frame-for-frame!
//! - **Strict `enabled` Guard:** Toggling the indicator off in Settings hides it immediately and
//!   prevents any recording/toast surface from appearing until re-enabled.

use crate::pill_capture::BackdropCrop;
use crate::settings::{OverlayPosition, OverlayStatusChipMode, OverlayStyle};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum OverlayMode {
    Hidden,
    Recording,
    Transcribing,
    Toast {
        message: String,
        is_error: bool,
    },
}

/// How long a dragged indicator position is retained across `Ctrl+Space` pause/resume cycles
/// inside the same target window before snapping back to the configured home anchor.
const SESSION_DRAG_RETENTION: Duration = Duration::from_secs(90);

/// Decide whether a newly started recording belongs to the same dictation session and should
/// preserve the user's dragged `(temp_offset_x, temp_offset_y)` instead of snapping back.
pub fn should_preserve_drag_offset(
    prev_target: isize,
    new_target: isize,
    prev_ended_at: Option<Instant>,
    now: Instant,
    was_active_or_closing: bool,
) -> bool {
    let within_window = was_active_or_closing
        || prev_ended_at.is_some_and(|ended| now.saturating_duration_since(ended) <= SESSION_DRAG_RETENTION);
    if !within_window {
        return false;
    }
    if new_target != 0 && prev_target != 0 {
        prev_target == new_target
    } else {
        true
    }
}

struct OverlayShared {
    enabled: bool,
    mode: OverlayMode,
    style: OverlayStyle,
    scale: f32,
    anim_speed: f32,
    position: OverlayPosition,
    status_chip_mode: OverlayStatusChipMode,
    status_text: Option<String>,
    hide_from_screenshots: bool,
    /// Temporary session drag offset (retained across quick pause/resume cycles in the same
    /// window; resets cleanly on a new window, after 90 s idle, or when changing Home Position!).
    temp_offset_x: i32,
    temp_offset_y: i32,
    session_target_hwnd: isize,
    session_ended_at: Option<Instant>,
    /// Forces an explicit `SetWindowPos(HWND_TOPMOST, ...)` on the next paint pass.
    force_topmost: bool,
    levels: [f32; 16],
    rms: f32,
    toast_until: Option<Instant>,
    screenshot_freeze_until: Option<Instant>,
    on_stop: Option<Arc<dyn Fn() + Send + Sync>>,
    on_discard: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Clone)]
pub struct FloatingOverlay {
    shared: Arc<Mutex<OverlayShared>>,
    #[cfg(windows)]
    hwnd_atomic: Arc<AtomicIsize>,
    #[cfg(windows)]
    screenshot_frozen: Arc<AtomicBool>,
}

#[cfg(windows)]
const WM_GLASS_SYNC: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 17;

/// Layered canvas holding any of the 4 indicator styles plus hover micro-tooltips & shadow.
pub const CANVAS_W: i32 = 248;
pub const CANVAS_H: i32 = 124;
/// Settled capsule dimensions (`OverlayStyle::Pill`).
pub const PILL_BODY_W: f32 = 188.0;
pub const PILL_BODY_H: f32 = 56.0;
/// Settled capsule center Y inside the top-anchored canvas (`14 px` clear gap below `y = 0`).
pub const SETTLED_CY_TOP: f32 = 44.0;
/// Initial compact budding droplet dimensions as it emerges from the bezel.
pub const BUD_START_W: f32 = 44.0;
pub const BUD_START_H: f32 = 34.0;
/// Initial compact budding width for a bezel-welded `OverlayStyle::Notch`.
const NOTCH_BUD_START_W: f32 = 56.0;
/// Full-weld `neck_k` reference value for `OverlayStyle::Notch` (matches headless captures).
const NOTCH_WELD_FULL_K: f32 = 14.0;

const TOAST_W: i32 = 344;
const TOAST_H: i32 = 64;

impl FloatingOverlay {
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new(Mutex::new(OverlayShared {
                enabled: false,
                mode: OverlayMode::Hidden,
                style: OverlayStyle::Pill,
                scale: 1.0,
                anim_speed: 1.0,
                position: OverlayPosition::TopCenter,
                status_chip_mode: OverlayStatusChipMode::Auto,
                status_text: None,
                hide_from_screenshots: false,
                temp_offset_x: 0,
                temp_offset_y: 0,
                session_target_hwnd: 0,
                session_ended_at: None,
                force_topmost: false,
                levels: [0.0; 16],
                rms: 0.0,
                toast_until: None,
                screenshot_freeze_until: None,
                on_stop: None,
                on_discard: None,
            })),
            #[cfg(windows)]
            hwnd_atomic: Arc::new(AtomicIsize::new(0)),
            #[cfg(windows)]
            screenshot_frozen: Arc::new(AtomicBool::new(false)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        enabled: bool,
        style: OverlayStyle,
        scale: f32,
        anim_speed: f32,
        position: OverlayPosition,
        status_chip_mode: OverlayStatusChipMode,
        hide_from_screenshots: bool,
        on_stop: Arc<dyn Fn() + Send + Sync>,
        on_discard: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let shared = Arc::new(Mutex::new(OverlayShared {
            enabled,
            mode: OverlayMode::Hidden,
            style,
            scale: scale.clamp(0.75, 1.50),
            anim_speed: anim_speed.clamp(0.5, 2.0),
            position,
            status_chip_mode,
            status_text: None,
            hide_from_screenshots,
            temp_offset_x: 0,
            temp_offset_y: 0,
            session_target_hwnd: 0,
            session_ended_at: None,
            force_topmost: false,
            levels: [0.0; 16],
            rms: 0.0,
            toast_until: None,
            screenshot_freeze_until: None,
            on_stop: Some(on_stop),
            on_discard: Some(on_discard),
        }));

        #[cfg(windows)]
        let hwnd_atomic = Arc::new(AtomicIsize::new(0));
        #[cfg(windows)]
        let screenshot_frozen = Arc::new(AtomicBool::new(false));

        #[cfg(windows)]
        {
            let sh = Arc::clone(&shared);
            let hw = Arc::clone(&hwnd_atomic);
            let sf = Arc::clone(&screenshot_frozen);
            std::thread::Builder::new()
                .name("murmur-indicator".into())
                .spawn(move || win32_overlay::run_overlay_thread(sh, hw, sf))
                .ok();
        }

        Self {
            shared,
            #[cfg(windows)]
            hwnd_atomic,
            #[cfg(windows)]
            screenshot_frozen,
        }
    }

    pub fn hwnd(&self) -> isize {
        #[cfg(windows)]
        {
            self.hwnd_atomic.load(Ordering::Acquire)
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        !matches!(self.shared.lock().mode, OverlayMode::Hidden)
    }

    /// Synchronize all appearance/behavior preferences live without restarting Murmur!
    #[allow(clippy::too_many_arguments)]
    pub fn apply_config(
        &self,
        enabled: bool,
        style: OverlayStyle,
        scale: f32,
        anim_speed: f32,
        position: OverlayPosition,
        status_chip_mode: OverlayStatusChipMode,
        hide_from_screenshots: bool,
    ) {
        let mut s = self.shared.lock();
        s.enabled = enabled;
        s.style = style;
        s.scale = scale.clamp(0.75, 1.50);
        s.anim_speed = anim_speed.clamp(0.5, 2.0);
        if s.position != position {
            s.position = position;
            s.temp_offset_x = 0;
            s.temp_offset_y = 0;
            s.session_ended_at = None;
        }
        s.status_chip_mode = status_chip_mode;
        s.hide_from_screenshots = hide_from_screenshots;
        if !enabled {
            s.mode = OverlayMode::Hidden;
            s.status_text = None;
            s.levels = [0.0; 16];
            s.rms = 0.0;
            s.toast_until = None;
        }
        if hide_from_screenshots {
            s.screenshot_freeze_until = None;
            #[cfg(windows)]
            self.screenshot_frozen.store(false, Ordering::Release);
        }
        drop(s);
        self.notify_thread();
    }

    /// Triggered synchronously (<0.1 ms) when `Win+Shift+S` or `PrintScreen` is pressed.
    /// Respects `hide_from_screenshots` — stays hidden from captures when enabled!
    pub fn prepare_for_screenshot(&self) {
        #[cfg(windows)]
        {
            let (hide_pref, visible) = {
                let s = self.shared.lock();
                (s.hide_from_screenshots, !matches!(s.mode, OverlayMode::Hidden))
            };
            if hide_pref {
                return;
            }
            let hwnd = self.hwnd_atomic.load(Ordering::Acquire);
            if hwnd != 0 && visible {
                self.screenshot_frozen.store(true, Ordering::Release);
                self.shared.lock().screenshot_freeze_until =
                    Some(Instant::now() + Duration::from_secs(7));
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
                        hwnd as _,
                        windows_sys::Win32::UI::WindowsAndMessaging::WDA_NONE,
                    );
                }
                log::info!("Indicator switched to WDA_NONE for screenshot capture");
                self.notify_thread();
            }
        }
    }

    #[allow(dead_code)]
    pub fn show_recording(&self) {
        self.show_recording_for_target(0);
    }

    pub fn show_recording_for_target(&self, target_hwnd: isize) {
        let mut s = self.shared.lock();
        if !s.enabled {
            return;
        }
        let now = Instant::now();
        let was_active = !matches!(s.mode, OverlayMode::Hidden);
        if !should_preserve_drag_offset(
            s.session_target_hwnd,
            target_hwnd,
            s.session_ended_at,
            now,
            was_active,
        ) {
            s.temp_offset_x = 0;
            s.temp_offset_y = 0;
        }
        if target_hwnd != 0 {
            s.session_target_hwnd = target_hwnd;
        }
        s.session_ended_at = None;
        s.force_topmost = true;
        s.mode = OverlayMode::Recording;
        s.status_text = None;
        s.toast_until = None;
        drop(s);
        self.notify_thread();
    }

    pub fn update_levels(&self, levels: [f32; 16], rms: f32) {
        let mut s = self.shared.lock();
        if !s.enabled {
            return;
        }
        s.levels = levels;
        s.rms = rms;
    }

    /// Update the compact live status chip text without changing the active indicator mode
    /// (e.g., `"Paused · tab changed"`, `"Cursor moved · background"`, `"Typing..."`).
    pub fn set_status_text(&self, label: Option<&str>) {
        let mut s = self.shared.lock();
        if !s.enabled {
            return;
        }
        let next = label.map(|t| t.to_string());
        if s.status_text != next {
            s.status_text = next;
            drop(s);
            self.notify_thread();
        }
    }

    pub fn show_transcribing(&self) {
        self.show_transcribing_with_status("Finishing...");
    }

    pub fn show_transcribing_with_status(&self, label: &str) {
        let mut s = self.shared.lock();
        if !s.enabled {
            return;
        }
        s.force_topmost = true;
        s.mode = OverlayMode::Transcribing;
        s.status_text = Some(label.to_string());
        s.toast_until = None;
        drop(s);
        self.notify_thread();
    }

    pub fn show_toast(&self, message: &str, is_error: bool, duration_ms: u64) {
        let mut s = self.shared.lock();
        if !s.enabled {
            return;
        }
        s.force_topmost = true;
        s.mode = OverlayMode::Toast {
            message: message.to_string(),
            is_error,
        };
        s.status_text = None;
        s.toast_until = Some(Instant::now() + Duration::from_millis(duration_ms));
        drop(s);
        self.notify_thread();
    }

    pub fn hide(&self) {
        let mut s = self.shared.lock();
        if !matches!(s.mode, OverlayMode::Hidden) {
            s.session_ended_at = Some(Instant::now());
        }
        s.mode = OverlayMode::Hidden;
        s.status_text = None;
        s.levels = [0.0; 16];
        s.rms = 0.0;
        s.toast_until = None;
        drop(s);
        self.notify_thread();
    }

    fn notify_thread(&self) {
        #[cfg(windows)]
        {
            let h = self.hwnd_atomic.load(Ordering::Acquire);
            if h != 0 {
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        h as _,
                        WM_GLASS_SYNC,
                        0,
                        0,
                    );
                }
            }
        }
    }
}

/// Target `(body_w, body_h, settled_cy)` scaled smoothly by `scale` (`0.75..=1.50`).
pub fn scaled_style_metrics(
    style: OverlayStyle,
    hovered: bool,
    from_top: bool,
    canvas_h: f32,
    scale: f32,
) -> (f32, f32, f32) {
    let sc = scale.clamp(0.75, 1.50);
    let (base_w, base_h, base_cy) = style_target_metrics(style, hovered, true, canvas_h);
    let bw = base_w * sc;
    let bh = base_h * sc;
    let edge_cy = match style {
        OverlayStyle::Notch => bh * 0.5,
        OverlayStyle::EdgeBar => (base_cy - base_h * 0.5) + bh * 0.5,
        OverlayStyle::Pill | OverlayStyle::CompactOrb => {
            (base_cy - base_h * 0.5).max(12.0) + bh * 0.5
        }
    };
    let cy = if from_top { edge_cy } else { canvas_h - edge_cy };
    (bw, bh, cy)
}

/// Target `(body_w, body_h, settled_cy_from_edge, corner_radius_cap)` for each `OverlayStyle`.
pub fn style_target_metrics(
    style: OverlayStyle,
    hovered: bool,
    from_top: bool,
    canvas_h: f32,
) -> (f32, f32, f32) {
    let (bw, bh, edge_cy) = match style {
        OverlayStyle::Pill => (PILL_BODY_W, PILL_BODY_H, SETTLED_CY_TOP),
        OverlayStyle::EdgeBar => {
            if hovered {
                (164.0, 36.0, 30.0)
            } else {
                (144.0, 14.0, 19.0)
            }
        }
        OverlayStyle::Notch => {
            if hovered {
                (172.0, 40.0, 20.0)
            } else {
                (148.0, 32.0, 16.0)
            }
        }
        OverlayStyle::CompactOrb => {
            if hovered {
                (112.0, 42.0, 36.0)
            } else {
                (42.0, 42.0, 36.0)
            }
        }
    };
    let cy = if from_top { edge_cy } else { canvas_h - edge_cy };
    (bw, bh, cy)
}

// ---------- High-Speed Physical Liquid Glass Optical Math ----------

#[inline]
fn spring_step(val: &mut f32, vel: &mut f32, target: f32, omega: f32, zeta: f32, dt: f32) {
    let dt = dt.clamp(0.001, 0.04);
    let f = (target - *val) * (omega * omega) - 2.0 * zeta * omega * (*vel);
    *vel += f * dt;
    *val += *vel * dt;
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Ultra-fast rational approximation of `exp(-x)` for `x >= 0` (~5× faster than libm `exp()`,
/// visually indistinguishable across `[0, 16]`).
#[inline]
fn fast_exp_neg(x: f32) -> f32 {
    if x <= 0.0 {
        return 1.0;
    }
    if x >= 14.0 {
        return 0.0;
    }
    let d = 1.0 + x * (0.25 + x * (0.031_25 + x * 0.002_604_17));
    let d2 = d * d;
    1.0 / (d2 * d2)
}

/// Fast smooth polynomial minimum (metaball liquid bridge between edge & indicator).
#[inline]
fn smin_poly(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.001 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Exact Euclidean rounded-capsule SDF + outward unit normal `(d, nx, ny)`.
#[inline]
fn sd_capsule(px: f32, py: f32, half_w: f32, half_h: f32, r: f32) -> (f32, f32, f32) {
    let sx = if px >= 0.0 { 1.0 } else { -1.0 };
    let sy = if py >= 0.0 { 1.0 } else { -1.0 };
    let qx = px.abs() - (half_w - r);
    let qy = py.abs() - (half_h - r);
    if qx > 0.0 || qy > 0.0 {
        let ax = qx.max(0.0);
        let ay = qy.max(0.0);
        let l = ax.hypot(ay).max(1e-5);
        (l - r, sx * ax / l, sy * ay / l)
    } else if qx > qy {
        (qx - r, sx, 0.0)
    } else {
        (qy - r, 0.0, sy)
    }
}

/// Scalar distance of the indicator shape, optionally welded to the screen edge (`neck_k > 0`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn sd_budding_scalar(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    r: f32,
    neck_k: f32,
    from_top: bool,
    canvas_h: f32,
) -> f32 {
    let (d_pill, _, _) = sd_capsule(x - cx, y - cy, half_w, half_h, r);
    if neck_k <= 0.05 {
        return d_pill;
    }
    let anchor_hw = (half_w * 0.78).max(18.0);
    let anchor_y = if from_top { -8.0 } else { canvas_h + 8.0 };
    let (d_bezel, _, _) = sd_capsule(x - cx, y - anchor_y, anchor_hw, 10.0, 9.0);
    smin_poly(d_pill, d_bezel, neck_k)
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_pill_sdf(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    r: f32,
    neck_k: f32,
    from_top: bool,
    canvas_h: f32,
) -> (f32, f32, f32) {
    if neck_k <= 0.05 {
        return sd_capsule(x - cx, y - cy, half_w, half_h, r);
    }
    let d = sd_budding_scalar(x, y, cx, cy, half_w, half_h, r, neck_k, from_top, canvas_h);
    let eps = 0.75;
    let dx = sd_budding_scalar(x + eps, y, cx, cy, half_w, half_h, r, neck_k, from_top, canvas_h)
        - sd_budding_scalar(x - eps, y, cx, cy, half_w, half_h, r, neck_k, from_top, canvas_h);
    let dy = sd_budding_scalar(x, y + eps, cx, cy, half_w, half_h, r, neck_k, from_top, canvas_h)
        - sd_budding_scalar(x, y - eps, cx, cy, half_w, half_h, r, neck_k, from_top, canvas_h);
    let len = dx.hypot(dy).max(1e-5);
    (d, dx / len, dy / len)
}

/// Normalize `neck_k` into `[0.0, 1.0]` bezel-weld strength for `OverlayStyle::Notch`.
#[inline]
pub(crate) fn notch_weld_factor(style: OverlayStyle, neck_k: f32) -> f32 {
    if style == OverlayStyle::Notch && neck_k > 0.05 {
        (neck_k / NOTCH_WELD_FULL_K).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Compute `(corner_r, ear_r)` for a bezel-welded hardware notch, keeping `ear_r + corner_r < body_h`
/// smoothly across every budding, settled, hover, and retracting height.
#[inline]
fn notch_radii(half_w: f32, body_h: f32, notch_weld: f32) -> (f32, f32) {
    let h = body_h.max(0.5);
    let hw = half_w.max(2.0);
    let cr = (h * 0.44)
        .clamp(6.0, 14.0)
        .min(h * 0.52)
        .min(hw * 0.90)
        .max(0.5);
    let ear_r = 11.0f32.min((h - cr).max(0.0) * 0.95) * notch_weld.clamp(0.0, 1.0);
    (cr, ear_r)
}

/// Effective vertical center for wave ribbons, hover controls, and hit-testing.
/// When a `Notch` is welded to the screen edge, centers cleanly at `body_h * 0.5` from the bezel.
#[inline]
pub(crate) fn effective_center_y(
    style: OverlayStyle,
    center_y: f32,
    body_h: f32,
    notch_weld: f32,
    from_top: bool,
    canvas_h: f32,
) -> f32 {
    if style != OverlayStyle::Notch || notch_weld <= 0.001 {
        return center_y;
    }
    let w = smoothstep(0.0, 1.0, notch_weld);
    let h = body_h.max(0.5);
    let welded_cy = if from_top { h * 0.5 } else { canvas_h - h * 0.5 };
    center_y * (1.0 - w) + welded_cy * w
}

/// Exact Euclidean SDF + analytical outward unit normal `(d, nx, ny)` for a true hardware
/// bezel-welded notch:
/// - Flush flat bezel contact at `y = 0` (or `y = canvas_h` when `!from_top`) with zero gap
///   and no bezel-edge seam highlight.
/// - Smoothly rounded free-side corners (`corner_r`).
/// - C¹-continuous concave outward-flaring shoulder fillets ("ears", `ear_r`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn sd_bezel_notch(
    x: f32,
    y: f32,
    cx: f32,
    half_w: f32,
    body_h: f32,
    corner_r: f32,
    ear_r: f32,
    from_top: bool,
    canvas_h: f32,
) -> (f32, f32, f32) {
    let dx_c = x - cx;
    let sx = if dx_c >= 0.0 { 1.0 } else { -1.0 };
    let sy_flip = if from_top { 1.0 } else { -1.0 };
    let ax = dx_c.abs();
    let ly = if from_top { y } else { canvas_h - y };

    let h = body_h.max(0.5);
    let hw = half_w.max(2.0);
    let max_cr = (h * 0.55).min(hw * 0.92).max(0.5);
    let cr = corner_r.clamp(0.5, max_cr);
    let er = ear_r.clamp(0.0, (h - cr).max(0.0));

    let bx = ax - (hw - cr);
    let by = ly - (h - cr);
    let ex = ax - (hw + er);
    let ey = ly - er;

    let inside = if ly > h {
        false
    } else if ly > h - cr {
        if ax <= hw - cr {
            true
        } else if ax <= hw {
            bx * bx + by * by <= cr * cr
        } else {
            false
        }
    } else if ly >= er {
        ax <= hw
    } else if ax <= hw {
        true
    } else if ax <= hw + er {
        if ly < 0.0 {
            true
        } else {
            ex * ex + ey * ey >= er * er
        }
    } else {
        false
    };

    // 1. Flat free edge S_bot: x in [0, hw - cr], y = h
    let bot_qx = ax.min(hw - cr);
    let bot_dx = ax - bot_qx;
    let bot_dy = ly - h;
    let mut best_d2 = bot_dx * bot_dx + bot_dy * bot_dy;
    let mut best_nx = 0.0f32;
    let mut best_ny = 1.0f32;
    if best_d2 > 1e-8 {
        let inv = best_d2.sqrt().recip();
        let sgn = if inside { -1.0 } else { 1.0 };
        best_nx = bot_dx * inv * sgn;
        best_ny = bot_dy * inv * sgn;
    }

    // 2. Convex free-side corner arc A_bot: center (hw - cr, h - cr), radius cr
    if bx > 0.0 && by > 0.0 {
        let r_b = bx.hypot(by).max(1e-5);
        let diff = r_b - cr;
        let d2 = diff * diff;
        if d2 < best_d2 {
            best_d2 = d2;
            best_nx = bx / r_b;
            best_ny = by / r_b;
        }
    }

    // 3. Vertical side wall S_side: x = hw, y in [er, h - cr]
    let side_bot = (h - cr).max(er);
    let side_qy = ly.clamp(er, side_bot);
    let side_dx = ax - hw;
    let side_dy = ly - side_qy;
    let side_d2 = side_dx * side_dx + side_dy * side_dy;
    if side_d2 < best_d2 {
        best_d2 = side_d2;
        if side_d2 > 1e-8 {
            let inv = side_d2.sqrt().recip();
            let sgn = if inside { -1.0 } else { 1.0 };
            best_nx = side_dx * inv * sgn;
            best_ny = side_dy * inv * sgn;
        } else {
            best_nx = 1.0;
            best_ny = 0.0;
        }
    }

    // 4. Concave outward-flaring shoulder fillet A_ear: center (hw + er, er), radius er
    if er > 0.01 {
        if ex <= 0.0 && ey <= 0.0 {
            let r_e = ex.hypot(ey).max(1e-5);
            let diff = er - r_e;
            let d2 = diff * diff;
            if d2 < best_d2 {
                best_d2 = d2;
                best_nx = -ex / r_e;
                best_ny = -ey / r_e;
            }
        } else {
            // Outside Q3 relative to fillet center, closest point on A_ear is tip T = (hw + er, 0)
            // (the other endpoint (hw, er) is already included on S_side).
            let tip_d2 = ex * ex + ly * ly;
            if tip_d2 < best_d2 {
                best_d2 = tip_d2;
                if tip_d2 > 1e-8 {
                    let inv = tip_d2.sqrt().recip();
                    let sgn = if inside { -1.0 } else { 1.0 };
                    best_nx = ex * inv * sgn;
                    best_ny = ly * inv * sgn;
                } else {
                    best_nx = 0.0;
                    best_ny = 1.0;
                }
            }
        }
    }

    // Keep SDF continuous even if queried behind the bezel (ly < 0).
    if ly < 0.0 && ax <= hw + er {
        let neck_dx = (hw + er) - ax;
        let neck_d2 = neck_dx * neck_dx;
        if neck_d2 < best_d2 {
            best_d2 = neck_d2;
            best_nx = 1.0;
            best_ny = 0.0;
        }
    }

    let dist = best_d2.sqrt();
    let signed_d = if inside { -dist } else { dist };
    (signed_d, sx * best_nx, sy_flip * best_ny)
}

/// Unified indicator SDF + outward unit normal `(d, nx, ny)` shared by rendering and hit-testing.
/// For `OverlayStyle::Notch`, smoothly morphs between a bezel-welded hardware notch (`neck_k > 0`)
/// and a detached floating rounded pill (`neck_k == 0`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_indicator_sdf(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    body_h: f32,
    style: OverlayStyle,
    neck_k: f32,
    from_top: bool,
    canvas_h: f32,
) -> (f32, f32, f32) {
    if style == OverlayStyle::Notch {
        let weld = notch_weld_factor(style, neck_k);
        if weld <= 0.001 {
            let hh = (body_h * 0.5).max(6.0);
            return sd_capsule(x - cx, y - cy, half_w, hh, hh.min(half_w));
        }
        let w = smoothstep(0.0, 1.0, weld);
        let notch_h = body_h.max(0.5);
        let (cr, ear_r) = notch_radii(half_w, notch_h, weld);
        let (dn, nnx, nny) =
            sd_bezel_notch(x, y, cx, half_w, notch_h, cr, ear_r, from_top, canvas_h);
        if w >= 0.999 {
            return (dn, nnx, nny);
        }
        let hh = (body_h * 0.5).max(0.5);
        let (dc, cnx, cny) = sd_capsule(x - cx, y - cy, half_w, hh, hh.min(half_w));
        let d = dc * (1.0 - w) + dn * w;
        let gx = cnx * (1.0 - w) + nnx * w;
        let gy = cny * (1.0 - w) + nny * w;
        let gl = gx.hypot(gy).max(1e-5);
        return (d, gx / gl, gy / gl);
    }
    let hh = (body_h * 0.5).max(6.0);
    let corner_r = hh.min(half_w);
    eval_pill_sdf(x, y, cx, cy, half_w, hh, corner_r, neck_k, from_top, canvas_h)
}

#[inline]
fn bevel_profile(t: f32) -> f32 {
    let u = (1.0 - t).clamp(0.0, 1.0);
    let u2 = u * u;
    u2 * u * (2.65 - 1.12 * u)
}

#[inline]
fn spectral_rainbow(phase: f32) -> (f32, f32, f32) {
    let r = (0.52 + 0.48 * phase.cos()).clamp(0.0, 1.0);
    let g = (0.52 + 0.48 * (phase - 2.0944).cos()).clamp(0.0, 1.0);
    let b = (0.52 + 0.48 * (phase - 4.1888).cos()).clamp(0.0, 1.0);
    (r, g, b)
}

#[inline]
fn sample_bilinear_rgba(crop: &BackdropCrop, sx: f32, sy: f32) -> (f32, f32, f32) {
    let max_x = (crop.width as f32 - 1.001).max(0.0);
    let max_y = (crop.height as f32 - 1.001).max(0.0);
    let x = sx.clamp(0.0, max_x);
    let y = sy.clamp(0.0, max_y);
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(crop.width.saturating_sub(1) as usize);
    let y1 = (y0 + 1).min(crop.height.saturating_sub(1) as usize);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let ifx = 1.0 - fx;
    let ify = 1.0 - fy;
    let w = crop.width as usize;

    let p00 = (y0 * w + x0) * 4;
    let p10 = (y0 * w + x1) * 4;
    let p01 = (y1 * w + x0) * 4;
    let p11 = (y1 * w + x1) * 4;
    let buf = &crop.rgba;

    const INV255: f32 = 1.0 / 255.0;
    let w00 = ifx * ify * INV255;
    let w10 = fx * ify * INV255;
    let w01 = ifx * fy * INV255;
    let w11 = fx * fy * INV255;

    let r = buf[p00] as f32 * w00
        + buf[p10] as f32 * w10
        + buf[p01] as f32 * w01
        + buf[p11] as f32 * w11;
    let g = buf[p00 + 1] as f32 * w00
        + buf[p10 + 1] as f32 * w10
        + buf[p01 + 1] as f32 * w01
        + buf[p11 + 1] as f32 * w11;
    let b = buf[p00 + 2] as f32 * w00
        + buf[p10 + 2] as f32 * w10
        + buf[p01 + 2] as f32 * w01
        + buf[p11 + 2] as f32 * w11;
    (r, g, b)
}

/// Fast 2-tap diagonal optical softening (half the memory reads of 4-tap while keeping crisp crystal glass!).
#[inline]
fn sample_glass_soft(crop: &BackdropCrop, sx: f32, sy: f32) -> (f32, f32, f32) {
    let d = 0.72f32;
    let (r0, g0, b0) = sample_bilinear_rgba(crop, sx - d, sy - d);
    let (r1, g1, b1) = sample_bilinear_rgba(crop, sx + d, sy + d);
    ((r0 + r1) * 0.5, (g0 + g1) * 0.5, (b0 + b1) * 0.5)
}

/// Parameters controlling one rendered frame of the floating glass indicator.
pub struct PillRenderParams<'a> {
    pub win_x: i32,
    pub win_y: i32,
    pub w: usize,
    pub h: usize,
    pub t: f32,
    pub style: OverlayStyle,
    pub body_w: f32,
    pub body_h: f32,
    pub center_y: f32,
    pub neck_k: f32,
    pub from_top: bool,
    pub opacity: f32,
    pub hover_alpha: f32,
    pub hover_stop_hot: bool,
    pub hover_discard_hot: bool,
    pub levels: &'a [f32; 16],
    pub rms: f32,
    pub is_recording: bool,
    pub is_transcribing: bool,
    pub is_error_toast: bool,
    pub backdrop: Option<&'a BackdropCrop>,
}

const PRISM_RIBBONS: [(f32, f32, f32, f32, f32, f32); 5] = [
    (1.00, 0.26, 0.44, 1.08, 0.00, -1.00), // Rose-Coral
    (1.00, 0.80, 0.16, 0.94, 0.72, -0.50), // Champagne Gold
    (0.18, 0.96, 0.68, 1.00, 1.48, 0.00),  // Mint-Aqua
    (0.18, 0.76, 1.00, 1.15, 2.24, 0.50),  // Sky-Cyan
    (0.68, 0.30, 1.00, 0.88, 3.05, 1.00),  // Orchid-Violet
];

#[derive(Clone, Copy, Default)]
struct ColWave {
    active: bool,
    env_x: f32,
    local_voice: f32,
    split: f32,
    base_wave: f32,
    y_rib: [f32; 5],
}

/// Render one frame of the **Refractive Floating Dictation Indicator** into premultiplied BGRA.
/// Precomputes horizontal acoustic wave columns once per frame for `< 0.8 ms` CPU execution!
pub fn render_morphing_pill_bgra(p: &PillRenderParams<'_>, out_bgra: &mut [u8]) {
    let w = p.w;
    let h = p.h;
    if p.opacity <= 0.004 {
        out_bgra.fill(0);
        return;
    }

    let canvas_h = h as f32;
    let notch_weld = notch_weld_factor(p.style, p.neck_k);
    let is_welded_notch = notch_weld > 0.001;
    if is_welded_notch && p.body_h <= 0.4 {
        out_bgra.fill(0);
        return;
    }

    let cx = w as f32 * 0.5;
    let cy = effective_center_y(p.style, p.center_y, p.body_h, notch_weld, p.from_top, canvas_h);
    let half_w = (p.body_w * 0.5).max(12.0);
    let half_h = if is_welded_notch {
        (p.body_h * 0.5).max(0.5)
    } else {
        (p.body_h * 0.5).max(6.0)
    };
    let (notch_cr, ear_r) = if is_welded_notch {
        notch_radii(half_w, p.body_h, notch_weld)
    } else {
        (0.0, 0.0)
    };
    let corner_r = if is_welded_notch {
        notch_cr
    } else {
        half_h.min(half_w)
    };

    let is_orb_style = p.style == OverlayStyle::CompactOrb;
    let pill_morph = if is_orb_style {
        ((p.body_w - 42.0) / 70.0).clamp(0.0, 1.0)
    } else if p.style == OverlayStyle::EdgeBar {
        1.0
    } else if p.style == OverlayStyle::Notch {
        ((p.body_w - NOTCH_BUD_START_W) / (132.0 - NOTCH_BUD_START_W)).clamp(0.0, 1.0)
    } else {
        ((p.body_w - BUD_START_W) / (PILL_BODY_W - BUD_START_W)).clamp(0.0, 1.0)
    };
    let orb_mix = 1.0 - pill_morph;
    let wave_vis = if p.style == OverlayStyle::Notch {
        smoothstep(4.5, 13.0, p.body_h)
    } else {
        1.0
    };

    // Crisp crystal optics scaled gracefully to body thickness
    let depth = if is_welded_notch {
        (half_h * 0.44).clamp(2.0, 13.5)
    } else {
        (half_h * 0.44).clamp(5.0, 13.5)
    };
    let refract_px = if is_welded_notch {
        (half_h * 0.17).clamp(0.8, 5.2)
    } else {
        (half_h * 0.17).clamp(2.2, 5.2)
    };
    let disp_px = if is_welded_notch {
        (half_h * 0.07).clamp(0.3, 2.1)
    } else {
        (half_h * 0.07).clamp(0.9, 2.1)
    };
    let magnify = 1.015f32;

    let bg_luma = p.backdrop.map(|c| c.mean_luma).unwrap_or(0.22);
    let is_dark_bg = bg_luma < 0.48;

    let rms_boost = ((p.rms - 0.0016).max(0.0) * 34.0).clamp(0.0, 1.45).powf(0.76);
    let avg_lvl: f32 = p.levels.iter().sum::<f32>() / 16.0;
    let voice_amp = (rms_boost * 0.48 + avg_lvl * 1.18).clamp(0.0, 1.35);

    let (off_x, off_y) = p
        .backdrop
        .map(|c| ((p.win_x - c.origin_x) as f32, (p.win_y - c.origin_y) as f32))
        .unwrap_or((0.0, 0.0));

    let ctrl_inset = (half_w * 0.27).clamp(18.0, 25.0);
    let stop_bx = -half_w + ctrl_inset;
    let disc_bx = half_w - ctrl_inset;
    let btn_r = (half_h - 4.0).clamp(9.0, 13.0);
    let wave_pad = (half_h * 0.35).clamp(6.0, 13.0) + (btn_r + 12.0) * p.hover_alpha;
    let wave_left = -half_w + wave_pad;
    let wave_right = half_w - wave_pad;
    let wave_span = (wave_right - wave_left).max(16.0);

    let pad_shadow = 18.0f32;
    let horiz_reach = half_w + ear_r + pad_shadow;
    let bbox_x0 = ((cx - horiz_reach).floor() as isize).clamp(0, w as isize) as usize;
    let bbox_x1 = ((cx + horiz_reach).ceil() as isize).clamp(0, w as isize) as usize;
    let mut bbox_y0 = ((cy - half_h - pad_shadow).floor() as isize).clamp(0, h as isize) as usize;
    let mut bbox_y1 =
        ((cy + half_h + pad_shadow + 6.0).ceil() as isize).clamp(0, h as isize) as usize;
    if is_welded_notch {
        let notch_h = p.body_h.max(0.5);
        if p.from_top {
            bbox_y0 = 0;
            let ny1 = ((notch_h + pad_shadow + 6.0).ceil() as isize).clamp(0, h as isize) as usize;
            bbox_y1 = bbox_y1.max(ny1);
        } else {
            let ny0 = ((canvas_h - notch_h - pad_shadow - 6.0).floor() as isize)
                .clamp(0, h as isize) as usize;
            bbox_y0 = bbox_y0.min(ny0);
            bbox_y1 = h;
        }
    } else if p.neck_k > 0.05 {
        if p.from_top {
            bbox_y0 = 0;
        } else {
            bbox_y1 = h;
        }
    }
    out_bgra.fill(0);

    // Precompute 1D wave curves ONCE per horizontal column (eliminates ~98% of trig calls!).
    // Sized to 640 px so 150% desktop scale (`w=372`) and wide Appearance previews (`w<=640`)
    // always draw the full pearlescent/rainbow acoustic waveform.
    let mut col_waves = [ColWave::default(); 640];
    if p.is_recording && pill_morph > 0.01 && w <= col_waves.len() {
        for (px, cw) in col_waves.iter_mut().enumerate().take(bbox_x1).skip(bbox_x0) {
            let rel_x = px as f32 + 0.5 - cx;
            let wx = ((rel_x - wave_left) / wave_span) * 2.0 - 1.0;
            if wx.abs() <= 1.04 {
                let ex_base = (1.0 - (wx * 0.96) * (wx * 0.96)).clamp(0.0, 1.0);
                let env_x = ex_base * ex_base.sqrt().sqrt();
                let u = ((wx + 1.0) * 0.5).clamp(0.0, 1.0);
                let mirror_u = 1.0 - (u * 2.0 - 1.0).abs();
                let bin_f = (u * 10.0 + mirror_u * 5.0).clamp(0.0, 15.0);
                let b0 = bin_f as usize;
                let b1 = (b0 + 1).min(15);
                let bf = bin_f - b0 as f32;
                let spec_val = p.levels[b0] * (1.0 - bf) + p.levels[b1] * bf;

                let local_voice = (voice_amp * 0.65 + spec_val * 0.92).clamp(0.0, 1.35);
                let breathe = 0.13 + 0.04 * (p.t * 2.1 + wx * 1.4).sin();
                let amp = (breathe + local_voice * 0.30) * env_x;
                let ambient_split = 0.18 + 0.08 * (p.t * 1.65).sin();
                let split = (ambient_split + smoothstep(0.04, 0.48, local_voice) * 0.85)
                    .clamp(0.0, 1.0);
                let base_wave = (wx * 3.6 - p.t * 3.8).sin() * amp * 0.76
                    + (wx * 7.2 + p.t * 2.9).cos() * amp * 0.24;

                let mut y_rib = [0.0f32; 5];
                for (ri, &(_, _, _, fmul, poff, sdir)) in PRISM_RIBBONS.iter().enumerate() {
                    let harm = (wx * (3.6 * fmul) - p.t * (3.4 + fmul * 0.8) + poff).sin()
                        * (amp * (0.45 + 0.55 * split))
                        + (wx * (6.2 * fmul) + p.t * 2.6 + poff * 1.4).cos()
                            * (amp * 0.24 * split);
                    y_rib[ri] = (base_wave * (1.0 - 0.55 * split)
                        + harm * (0.12 + 0.88 * split)
                        + sdir
                            * (0.015 + 0.22 * split)
                            * env_x
                            * (0.45 + 0.55 * (wx * 2.2 - p.t * 2.4 + poff).cos()))
                    .clamp(-0.66, 0.66);
                }

                *cw = ColWave {
                    active: true,
                    env_x,
                    local_voice,
                    split,
                    base_wave,
                    y_rib,
                };
            }
        }
    }

    let inv_half_h = 1.0 / half_h.max(2.0);
    let inv_half_w = 1.0 / half_w;
    let inv_magnify = 1.0 / magnify;
    let sh_peak = if is_dark_bg { 0.40 } else { 0.24 };
    let crown_depth = if is_dark_bg { 0.42 } else { 0.52 };
    let sweep = (p.t * 3.1).sin() * 0.66;

    for py in bbox_y0..bbox_y1 {
        let fy = py as f32 + 0.5;
        let rel_y = fy - cy;
        let ny = (rel_y * inv_half_h).clamp(-1.2, 1.2);
        let top_g0 = ((-ny + 0.35) / 1.35).clamp(0.0, 1.0);
        let top_dark_alpha = 0.07 + crown_depth * (top_g0 * top_g0.sqrt());
        let base_y = cy + rel_y * inv_magnify + off_y;

        for px in bbox_x0..bbox_x1 {
            let fx = px as f32 + 0.5;
            let rel_x = fx - cx;
            let (d, nx_v, ny_v) = eval_indicator_sdf(
                fx,
                fy,
                cx,
                cy,
                half_w,
                p.body_h,
                p.style,
                p.neck_k,
                p.from_top,
                canvas_h,
            );
            let idx = (py * w + px) * 4;
            let cov = smoothstep(0.95, -0.95, d) * p.opacity;

            let mut sh_a = 0.0f32;
            if cov < 0.999 {
                let sd = if is_welded_notch {
                    let ly_cur = if p.from_top { fy } else { canvas_h - fy };
                    let sh_dy = 3.2 * smoothstep(0.0, (ear_r + 2.0).max(4.0), ly_cur);
                    let sh_y = if p.from_top {
                        fy - sh_dy
                    } else {
                        fy + sh_dy * 0.7
                    };
                    let (d_sh, _, _) = eval_indicator_sdf(
                        fx,
                        sh_y,
                        cx,
                        cy,
                        (half_w - 0.5).max(2.0),
                        (p.body_h - 0.5).max(0.5),
                        p.style,
                        p.neck_k,
                        p.from_top,
                        canvas_h,
                    );
                    d_sh
                } else {
                    sd_budding_scalar(
                        fx,
                        fy - 3.8,
                        cx,
                        cy,
                        (half_w - 0.5).max(4.0),
                        (half_h - 0.5).max(3.0),
                        (corner_r - 0.5).max(1.0),
                        p.neck_k * 0.7,
                        p.from_top,
                        canvas_h,
                    )
                };
                if sd < 15.0 {
                    let s = 1.0 - sd.max(0.0) / 15.0;
                    sh_a = s * s * s.sqrt() * sh_peak * p.opacity;
                }
            }

            if cov <= 0.002 {
                if sh_a > 0.002 {
                    out_bgra[idx + 3] = (sh_a * 255.0) as u8;
                }
                continue;
            }

            let neg_d = (-d).max(0.0);
            let bevel_t = (neg_d / depth).clamp(0.0, 1.0);
            let bend = bevel_profile(bevel_t);
            let base_x = cx + rel_x * inv_magnify + off_x;

            // 1. Live desktop refraction + 3-channel RGB prism split
            let (mut r, mut g, mut b) = if let Some(crop) = p.backdrop {
                let (sr0, sg0, sb0) = sample_glass_soft(crop, base_x, base_y);
                let bend_w = smoothstep(0.0, 0.14, bend);
                if bend_w > 0.002 {
                    let off_g = refract_px * bend;
                    let off_r = (refract_px - disp_px) * bend;
                    let off_b = (refract_px + disp_px) * bend;
                    let (rc, _, _) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_r, base_y - ny_v * off_r);
                    let (_, gc, _) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_g, base_y - ny_v * off_g);
                    let (_, _, bc) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_b, base_y - ny_v * off_b);
                    let ibw = 1.0 - bend_w;
                    (
                        sr0 * ibw + rc * bend_w,
                        sg0 * ibw + gc * bend_w,
                        sb0 * ibw + bc * bend_w,
                    )
                } else {
                    (sr0, sg0, sb0)
                }
            } else if is_dark_bg {
                (0.05, 0.06, 0.09)
            } else {
                (0.92, 0.94, 0.97)
            };

            // 2. Dark crystal upper meniscus depth — or adaptive frosted readability veil for toasts
            let is_toast_mode = !p.is_recording && !p.is_transcribing;
            if is_toast_mode {
                // High-contrast frosted glass veil so toast copy stays razor-sharp over pure white,
                // pure black, AND busy mixed webpages while keeping live edge refraction & rim!
                let (vr, vg, vb, va) = if is_dark_bg {
                    if p.is_error_toast {
                        (0.20f32, 0.055f32, 0.075f32, 0.84f32)
                    } else {
                        (0.055f32, 0.068f32, 0.098f32, 0.82f32)
                    }
                } else if p.is_error_toast {
                    (0.99f32, 0.93f32, 0.94f32, 0.86f32)
                } else {
                    (0.96f32, 0.97f32, 0.99f32, 0.84f32)
                };
                let iv = 1.0 - va;
                r = r * iv + vr * va;
                g = g * iv + vg * va;
                b = b * iv + vb * va;
            } else {
                let inner_top_shadow = if neg_d < 10.5 && ny_v < -0.08 {
                    let u = 1.0 - neg_d / 10.5;
                    u * u * (-ny_v) * 0.28
                } else {
                    0.0
                };
                let dark_veil = (top_dark_alpha + inner_top_shadow).clamp(0.0, 0.78);
                let idv = 1.0 - dark_veil;
                r = r * idv + 0.012 * dark_veil;
                g = g * idv + 0.016 * dark_veil;
                b = b * idv + 0.028 * dark_veil;
            }

            // 3. Lower internal caustic bounce
            if ny > 0.22 && neg_d > 1.5 && neg_d < 14.0 {
                let cr_t = (1.0 - ((neg_d - 5.2).abs() / 8.0).clamp(0.0, 1.0)).powi(2);
                let cy_t = ((ny - 0.22) / 0.78).clamp(0.0, 1.0);
                let caustic = cr_t * cy_t * if is_dark_bg { 0.16 } else { 0.23 };
                r = (r + caustic * 0.90).min(1.0);
                g = (g + caustic * 0.95).min(1.0);
                b = (b + caustic).min(1.0);
            }

            // 4. Prismatic rainbow rim dispersion (only evaluated inside outer rim band!)
            if neg_d < 11.0 {
                let rim_u = 1.0 - ((neg_d - 0.5).max(0.0) / 10.5).clamp(0.0, 1.0);
                let prism_env = rim_u * rim_u * (1.0 - (bevel_t * 2.0).min(1.0));
                if prism_env > 0.005 {
                    let angle = ny_v.atan2(nx_v);
                    let phase = angle * 2.0 + p.t * 0.50 + rel_x * inv_half_w * 1.5;
                    let (pr, pg, pb) = spectral_rainbow(phase);
                    let corner_boost = 0.70 + 0.55 * (nx_v.abs() * ny_v.abs() * 2.0).min(1.0);
                    let ps = prism_env * corner_boost * if is_dark_bg { 0.42 } else { 0.34 };
                    let ips = 1.0 - ps * 0.42;
                    r = (r * ips + pr * ps).min(1.0);
                    g = (g * ips + pg * ps).min(1.0);
                    b = (b * ips + pb * ps).min(1.0);
                }
            }

            // 5. Voice-reactive pearlescent white -> split rainbow acoustic visualization
            if p.is_recording {
                let mut sr = 0.0f32;
                let mut sg = 0.0f32;
                let mut sb = 0.0f32;
                let mut sa = 0.0f32;

                if orb_mix > 0.01 {
                    let ox = rel_x * inv_half_h;
                    let oy = ny;
                    let rr2 = ox * ox + oy * oy;
                    let rr = rr2.sqrt();
                    let ang = oy.atan2(ox);
                    let (pr, pg, pb) = spectral_rainbow(ang * 2.0 - p.t * 3.8 + rr * 2.5);
                    let pulse = 1.0 + voice_amp * 0.35;
                    let core = fast_exp_neg(rr2 * (4.2 / pulse));
                    let dr = rr - (0.44 + 0.10 * voice_amp.min(1.0));
                    let halo = fast_exp_neg(dr * dr * 12.0);
                    let mix = 0.40 + 0.60 * voice_amp.clamp(0.0, 1.0);
                    sr += (core * 0.98 + halo * ((1.0 - mix) + mix * pr)) * orb_mix;
                    sg += (core * 0.99 + halo * ((1.0 - mix) + mix * pg)) * orb_mix;
                    sb += (core * 1.00 + halo * ((1.0 - mix) + mix * pb)) * orb_mix;
                    sa += (core * 0.92 + halo * 0.82) * orb_mix;
                }

                if pill_morph > 0.01 && px < col_waves.len() {
                    let cw = col_waves[px];
                    if cw.active {
                        let split = cw.split;
                        let env_x = cw.env_x;
                        let aura_k = 16.0 + 10.0 * (1.0 - split);
                        let line_k = 95.0 + 40.0 * (1.0 - split);
                        let aura_gain = env_x * (0.28 + 0.34 * split);
                        let line_gain = env_x * (0.56 + 0.28 * cw.local_voice.min(1.0));
                        let w_mix = (1.0 - split) * 0.45;
                        let iw = 1.0 - w_mix;

                        let mut rr_sum = 0.0f32;
                        let mut gg_sum = 0.0f32;
                        let mut bb_sum = 0.0f32;
                        let mut aa_sum = 0.0f32;

                        for (ri, &(cr, cg, cb, _, _, _)) in PRISM_RIBBONS.iter().enumerate() {
                            let dy = ny - cw.y_rib[ri];
                            let dy2 = dy * dy;
                            let intensity = fast_exp_neg(dy2 * aura_k) * aura_gain * 0.65
                                + fast_exp_neg(dy2 * line_k) * line_gain * 0.92;
                            if intensity > 0.004 {
                                rr_sum += (cr * iw + w_mix) * intensity;
                                gg_sum += (cg * iw + w_mix) * intensity;
                                bb_sum += (cb * iw + w_mix) * intensity;
                                aa_sum += intensity * 0.48;
                            }
                        }

                        let dy_c = ny - cw.base_wave;
                        let white_spine = fast_exp_neg(dy_c * dy_c * 150.0)
                            * env_x
                            * (0.85 - 0.32 * split + 0.22 * cw.local_voice.min(1.0));

                        let pm = pill_morph;
                        sr += (1.0 - fast_exp_neg((rr_sum * 0.85 + white_spine) * 1.15)) * pm;
                        sg += (1.0 - fast_exp_neg((gg_sum * 0.85 + white_spine) * 1.15)) * pm;
                        sb += (1.0 - fast_exp_neg((bb_sum * 0.85 + white_spine) * 1.15)) * pm;
                        sa += (aa_sum + white_spine * 0.95).clamp(0.0, 0.96) * pm;
                    }
                }

                sr *= wave_vis;
                sg *= wave_vis;
                sb *= wave_vis;
                sa *= wave_vis;

                if !is_dark_bg && sa > 0.04 {
                    let back = (sa * 0.42).clamp(0.0, 0.36);
                    let ib = 1.0 - back;
                    r *= ib;
                    g *= ib;
                    b *= ib;
                }
                let blend = sa.clamp(0.0, 0.94);
                if is_dark_bg {
                    r = (r + sr * 0.95).min(1.0);
                    g = (g + sg * 0.95).min(1.0);
                    b = (b + sb * 0.95).min(1.0);
                } else {
                    let ib = 1.0 - blend * 0.72;
                    let fg = 0.28 + 0.72 * blend;
                    r = (r * ib + sr.min(1.0) * fg).min(1.0);
                    g = (g * ib + sg.min(1.0) * fg).min(1.0);
                    b = (b * ib + sb.min(1.0) * fg).min(1.0);
                }
            } else if p.is_transcribing {
                let wx = (rel_x * inv_half_w).clamp(-1.0, 1.0);
                let env_x = (1.0 - (wx * 0.94) * (wx * 0.94)).clamp(0.0, 1.0);
                let orb =
                    fast_exp_neg((wx - sweep) * (wx - sweep) * 8.0 + ny * ny * 5.8) * env_x * wave_vis;
                let (pr, pg, pb) = spectral_rainbow(wx * 2.5 - p.t * 3.5);
                let sr = (orb * (0.65 + 0.35 * pr)).min(1.0);
                let sg = (orb * (0.65 + 0.35 * pg)).min(1.0);
                let sb = (orb * (0.65 + 0.35 * pb)).min(1.0);
                if is_dark_bg {
                    r = (r + sr).min(1.0);
                    g = (g + sg).min(1.0);
                    b = (b + sb).min(1.0);
                } else {
                    let bl = (orb * 0.85).min(0.88);
                    let ib = 1.0 - bl;
                    r = r * ib + sr * bl;
                    g = g * ib + sg * bl;
                    b = b * ib + sb * bl;
                }
            } else if p.is_error_toast {
                let rim_err = (1.0 - (neg_d / 5.5).clamp(0.0, 1.0)).powi(2) * 0.34;
                let ir = 1.0 - rim_err;
                let (er, eg, eb) = if is_dark_bg {
                    (0.96f32, 0.28f32, 0.32f32)
                } else {
                    (0.84f32, 0.16f32, 0.22f32)
                };
                r = (r * ir + er * rim_err).clamp(0.0, 1.0);
                g = (g * ir + eg * rim_err).clamp(0.0, 1.0);
                b = (b * ir + eb * rim_err).clamp(0.0, 1.0);
            }

            // 6. Outer dark optical edge + dual-sided Fresnel specular
            if neg_d < 2.6 {
                let edge_t = 1.0 - (neg_d / 2.6).clamp(0.0, 1.0);
                let de = edge_t * edge_t.sqrt() * if is_dark_bg { 0.20 } else { 0.34 };
                let ide = 1.0 - de;
                r *= ide;
                g *= ide;
                b *= ide;
            }
            if neg_d < 6.0 {
                let top_w = (-ny_v).max(0.0);
                let bot_w = ny_v.max(0.0);
                let dir = top_w * top_w * 0.96 + bot_w * bot_w * 0.56 + 0.14;
                let rim_line = fast_exp_neg(neg_d / 1.45) * dir;
                let s_mix = (rim_line * 0.82).clamp(0.0, 0.88);
                let is_m = 1.0 - s_mix;
                r = r * is_m + 0.98 * s_mix;
                g = g * is_m + 0.99 * s_mix;
                b = b * is_m + 1.00 * s_mix;
            }
            if neg_d > 1.4 && neg_d < 4.5 && ny_v < -0.25 {
                let sheen = (1.0 - ((neg_d - 2.6).abs() / 1.8).clamp(0.0, 1.0)) * (-ny_v) * 0.32;
                r = (r + sheen).min(1.0);
                g = (g + sheen).min(1.0);
                b = (b + sheen).min(1.0);
            }

            // 7. Hover-only symmetrical controls: Stop (`■`) left, Discard (`×`) right!
            if (p.is_recording || p.is_transcribing)
                && p.hover_alpha > 0.01
                && p.body_w >= 88.0
                && p.body_h >= 24.0
            {
                let ha = p.hover_alpha;
                let sd_stop = (rel_x - stop_bx).hypot(rel_y);
                if sd_stop < btn_r {
                    let aa = ((btn_r - sd_stop) * 1.25).clamp(0.0, 1.0) * ha;
                    let (fr, fg, fb, fa) = if p.hover_stop_hot {
                        (0.14, 0.72, 0.46, 0.64)
                    } else if is_dark_bg {
                        (0.16, 0.22, 0.26, 0.48)
                    } else {
                        (0.10, 0.14, 0.20, 0.42)
                    };
                    let f = fa * aa;
                    let ifa = 1.0 - f;
                    r = r * ifa + fr * f;
                    g = g * ifa + fg * f;
                    b = b * ifa + fb * f;

                    let sq_s = (btn_r * 0.31).clamp(3.0, 4.0);
                    let (sq_d, _, _) = sd_capsule(rel_x - stop_bx, rel_y, sq_s, sq_s, 1.0);
                    if sq_d < 0.8 {
                        let ga = (0.8 - sq_d).clamp(0.0, 1.0) * ha * 0.94;
                        let ig = 1.0 - ga;
                        r = r * ig + 0.98 * ga;
                        g = g * ig + 0.99 * ga;
                        b = b * ig + 1.00 * ga;
                    }
                }

                let sd_disc = (rel_x - disc_bx).hypot(rel_y);
                if sd_disc < btn_r {
                    let aa = ((btn_r - sd_disc) * 1.25).clamp(0.0, 1.0) * ha;
                    let (fr, fg, fb, fa) = if p.hover_discard_hot {
                        (0.86, 0.24, 0.28, 0.68)
                    } else if is_dark_bg {
                        (0.22, 0.18, 0.22, 0.48)
                    } else {
                        (0.14, 0.12, 0.16, 0.42)
                    };
                    let f = fa * aa;
                    let ifa = 1.0 - f;
                    r = r * ifa + fr * f;
                    g = g * ifa + fg * f;
                    b = b * ifa + fb * f;

                    let rx = rel_x - disc_bx;
                    let ry = rel_y;
                    let x_lim = (btn_r * 0.33).clamp(3.2, 4.2);
                    if rx.abs() < x_lim && ry.abs() < x_lim {
                        let d1 = (rx - ry).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        let d2 = (rx + ry).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        let stroke = (1.25 - d1.min(d2)).clamp(0.0, 1.0) * ha * 0.94;
                        let is = 1.0 - stroke;
                        r = r * is + 0.98 * stroke;
                        g = g * is + 0.99 * stroke;
                        b = b * is + 1.00 * stroke;
                    }
                }
            }

            let out_a = (cov + sh_a * (1.0 - cov)).clamp(0.0, 1.0);
            out_bgra[idx] = (b.clamp(0.0, 1.0) * cov * 255.0) as u8;
            out_bgra[idx + 1] = (g.clamp(0.0, 1.0) * cov * 255.0) as u8;
            out_bgra[idx + 2] = (r.clamp(0.0, 1.0) * cov * 255.0) as u8;
            out_bgra[idx + 3] = (out_a * 255.0) as u8;
        }
    }

    // 8. Hover-only micro-tooltip badge underneath `■` ("Stop") or `×` ("Discard")
    if (p.is_recording || p.is_transcribing)
        && p.hover_alpha > 0.25
        && (p.hover_stop_hot || p.hover_discard_hot)
    {
        let tip_cx = cx + if p.hover_stop_hot { stop_bx } else { disc_bx };
        let tip_cy = if p.from_top {
            (cy + half_h + 15.0).min(h as f32 - 11.0)
        } else {
            (cy - half_h - 15.0).max(11.0)
        };
        let label = if p.hover_stop_hot { "Stop" } else { "Discard" };
        let tip_hw = if p.hover_stop_hot { 23.0 } else { 31.0 };
        let tip_hh = 10.0f32;
        let ta = p.hover_alpha * p.opacity;

        let y0 = ((tip_cy - tip_hh - 2.0).floor() as isize).max(0) as usize;
        let y1 = ((tip_cy + tip_hh + 2.0).ceil() as isize).min(h as isize) as usize;
        let x0 = ((tip_cx - tip_hw - 2.0).floor() as isize).max(0) as usize;
        let x1 = ((tip_cx + tip_hw + 2.0).ceil() as isize).min(w as isize) as usize;

        for py in y0..y1 {
            let ry = py as f32 + 0.5 - tip_cy;
            for px in x0..x1 {
                let rx = px as f32 + 0.5 - tip_cx;
                let (td, _, _) = sd_capsule(rx, ry, tip_hw, tip_hh, tip_hh);
                let tc = smoothstep(0.85, -0.85, td) * ta;
                if tc <= 0.002 {
                    continue;
                }
                let rim = (1.0 - ((-td).max(0.0) / 1.5).clamp(0.0, 1.0)) * 0.28;
                let (br, bg, bb) = if p.hover_discard_hot {
                    (0.18 + rim * 0.8, 0.07 + rim * 0.3, 0.09 + rim * 0.3)
                } else {
                    (0.07 + rim * 0.6, 0.10 + rim * 0.7, 0.15 + rim * 0.8)
                };
                let fg_a = tc * 0.88;
                let idx = (py * w + px) * 4;
                let dst_b = out_bgra[idx] as f32 / 255.0;
                let dst_g = out_bgra[idx + 1] as f32 / 255.0;
                let dst_r = out_bgra[idx + 2] as f32 / 255.0;
                let dst_a = out_bgra[idx + 3] as f32 / 255.0;
                let inv = 1.0 - fg_a;
                out_bgra[idx] = ((bb * fg_a + dst_b * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 1] = ((bg * fg_a + dst_g * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 2] = ((br * fg_a + dst_r * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 3] = ((fg_a + dst_a * inv).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
        draw_crisp_micro_text_bgra(out_bgra, w, h, tip_cx, tip_cy, label, ta);
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'S' => [0b01110, 0b10001, 0b10000, 0b01110, 0b00001, 0b10001, 0b01110],
        't' => [0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00101, 0b00010],
        'o' => [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        'p' => [0b00000, 0b10110, 0b11001, 0b10001, 0b11110, 0b10000, 0b10000],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'i' => [0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        's' => [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        'c' => [0b00000, 0b00000, 0b01110, 0b10001, 0b10000, 0b10001, 0b01110],
        'a' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        'r' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        'd' => [0b00001, 0b00001, 0b01101, 0b10011, 0b10001, 0b10001, 0b01111],
        _ => [0; 7],
    }
}

fn draw_crisp_micro_text_bgra(
    out_bgra: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    text: &str,
    alpha: f32,
) {
    let char_count = text.chars().count();
    if char_count == 0 {
        return;
    }
    let char_stride = 6isize;
    let total_w = char_count as isize * char_stride - 1;
    let start_x = (cx.round() as isize) - total_w / 2;
    let start_y = (cy.round() as isize) - 3;

    for (ci, ch) in text.chars().enumerate() {
        let rows = glyph_5x7(ch);
        let gx = start_x + ci as isize * char_stride;
        for (ry, &bits) in rows.iter().enumerate() {
            let py = start_y + ry as isize;
            if py < 0 || py >= h as isize {
                continue;
            }
            for rx in 0..5isize {
                if (bits & (1 << (4 - rx))) == 0 {
                    continue;
                }
                let px = gx + rx;
                if px < 0 || px >= w as isize {
                    continue;
                }
                let idx = (py as usize * w + px as usize) * 4;
                let a = (alpha * 0.96).clamp(0.0, 1.0);
                let inv = 1.0 - a;
                let dst_b = out_bgra[idx] as f32 / 255.0;
                let dst_g = out_bgra[idx + 1] as f32 / 255.0;
                let dst_r = out_bgra[idx + 2] as f32 / 255.0;
                let dst_a = out_bgra[idx + 3] as f32 / 255.0;
                out_bgra[idx] = ((1.00 * a + dst_b * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 1] = ((0.98 * a + dst_g * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 2] = ((0.96 * a + dst_r * inv).clamp(0.0, 1.0) * 255.0) as u8;
                out_bgra[idx + 3] = ((a + dst_a * inv).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
}

#[cfg(windows)]
mod win32_overlay {
    use super::*;
    use crate::pill_capture::PillCapturer;
    use std::ptr;
    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmFlush;
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
        BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        DIB_RGB_COLORS, DEFAULT_CHARSET, DT_CALCRECT, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX,
        DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_MEDIUM, GetDC,
        OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA, GetClassNameW,
        GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, HWND_TOPMOST,
        IDC_ARROW, IDC_HAND, IDC_SIZEALL, LoadCursorW, MA_NOACTIVATE, MSG,
        MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassExW,
        SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetWindowDisplayAffinity,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
        UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOWPOS, WM_CAPTURECHANGED,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_QUIT, WM_SETCURSOR,
        WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    const WM_MOUSELEAVE: u32 = 0x02A3;
    const OVERSCAN_PX: i32 = 28;
    const DRAG_THRESHOLD_PX: i32 = 5;
    const NOTCH_BUD_START_H: f32 = 4.0;
    const NOTCH_CLOSE_TARGET_W: f32 = 48.0;
    const NOTCH_WELD_EDGE_PX: i32 = 8;

    fn is_snipping_tool_active() -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() {
                return false;
            }
            let mut buf = [0u16; 96];
            let len = GetClassNameW(fg, buf.as_mut_ptr(), buf.len() as i32);
            if len <= 0 {
                return false;
            }
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            let low = name.to_ascii_lowercase();
            low.contains("screenclipping") || low.contains("snipping") || low.contains("capture")
        }
    }

    struct PersistentDib {
        w: i32,
        h: i32,
        mem_dc: *mut core::ffi::c_void,
        hbmp: *mut core::ffi::c_void,
        old_bmp: *mut core::ffi::c_void,
        bits: *mut u8,
    }

    impl PersistentDib {
        unsafe fn new(w: i32, h: i32) -> Option<Self> {
            unsafe {
                let screen_dc = GetDC(ptr::null_mut());
                let mem_dc = CreateCompatibleDC(screen_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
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

    impl Drop for PersistentDib {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem_dc, self.old_bmp);
                DeleteObject(self.hbmp);
                DeleteDC(self.mem_dc);
            }
        }
    }

    struct WinState {
        shared: Arc<Mutex<OverlayShared>>,
        screenshot_frozen: Arc<AtomicBool>,
        capturer: PillCapturer,
        #[cfg(feature = "gpu-indicator")]
        gpu: crate::overlay_dcomp::Indicator,
        exclude_from_capture: bool,
        wave_time: f32,
        last_frame: Instant,
        timer_active: bool,
        visible: bool,
        cur_w: i32,
        cur_h: i32,
        cur_x: i32,
        cur_y: i32,
        backdrop: Option<BackdropCrop>,
        dib: Option<PersistentDib>,
        text_scratch: Option<PersistentDib>,
        font_toast: *mut core::ffi::c_void,
        font_chip: *mut core::ffi::c_void,
        cursor_arrow: *mut core::ffi::c_void,
        cursor_hand: *mut core::ffi::c_void,
        cursor_move: *mut core::ffi::c_void,

        body_w: f32,
        body_w_vel: f32,
        body_h: f32,
        body_h_vel: f32,
        center_y: f32,
        center_y_vel: f32,
        notch_weld: f32,
        cur_style: OverlayStyle,
        cur_from_top: bool,
        opacity: f32,
        hovered: bool,
        hover_stop: bool,
        hover_discard: bool,
        tracking_mouse: bool,
        hover_alpha: f32,
        closing: bool,
        last_active_mode: OverlayMode,

        // Drag-to-reposition state & locked monitor / topmost watchdog
        pointer_down: bool,
        drag_active: bool,
        pressed_on_button: bool,
        drag_start_screen: (i32, i32),
        drag_start_offset: (i32, i32),
        drag_from_top: bool,
        locked_monitor: Option<(i32, i32, i32, i32)>,
        last_topmost_assert: Instant,
    }

    pub fn run_overlay_thread(
        shared: Arc<Mutex<OverlayShared>>,
        hwnd_atomic: Arc<AtomicIsize>,
        screenshot_frozen: Arc<AtomicBool>,
    ) {
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cursor_arrow = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            let cursor_hand = LoadCursorW(ptr::null_mut(), IDC_HAND);
            let cursor_move = LoadCursorW(ptr::null_mut(), IDC_SIZEALL);
            let class_name: Vec<u16> = "MurmurFloatingIndicator\0".encode_utf16().collect();

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: ptr::null_mut(),
                hCursor: cursor_arrow,
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            // Windows only accepts WS_EX_NOREDIRECTIONBITMAP at creation time.
            // Keep the layered renderer available by toggling WS_EX_LAYERED.
            #[cfg(feature = "gpu-indicator")]
            let style =
                style | windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP;
            let hwnd = CreateWindowExW(
                style,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                0,
                0,
                CANVAS_W,
                CANVAS_H,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                log::error!("Failed to create floating indicator window");
                return;
            }

            let excluded = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;

            let face: Vec<u16> = "Segoe UI Variable Text\0".encode_utf16().collect();
            let font_toast = CreateFontW(
                -15,
                0,
                0,
                0,
                FW_MEDIUM as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                FF_SWISS as u32,
                face.as_ptr(),
            );
            let font_chip = CreateFontW(
                -12,
                0,
                0,
                0,
                FW_MEDIUM as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                FF_SWISS as u32,
                face.as_ptr(),
            );

            let now = Instant::now();
            let state = Box::new(WinState {
                shared,
                screenshot_frozen,
                capturer: PillCapturer::new(),
                #[cfg(feature = "gpu-indicator")]
                gpu: Default::default(),
                exclude_from_capture: excluded,
                wave_time: 0.0,
                last_frame: now,
                timer_active: false,
                visible: false,
                cur_w: CANVAS_W,
                cur_h: CANVAS_H,
                cur_x: 0,
                cur_y: 0,
                backdrop: None,
                dib: PersistentDib::new(CANVAS_W, CANVAS_H),
                text_scratch: None,
                font_toast,
                font_chip,
                cursor_arrow,
                cursor_hand,
                cursor_move,
                body_w: BUD_START_W,
                body_w_vel: 0.0,
                body_h: BUD_START_H,
                body_h_vel: 0.0,
                center_y: -14.0,
                center_y_vel: 0.0,
                notch_weld: 1.0,
                cur_style: OverlayStyle::Pill,
                cur_from_top: true,
                opacity: 0.0,
                hovered: false,
                hover_stop: false,
                hover_discard: false,
                tracking_mouse: false,
                hover_alpha: 0.0,
                closing: false,
                last_active_mode: OverlayMode::Recording,
                pointer_down: false,
                drag_active: false,
                pressed_on_button: false,
                drag_start_screen: (0, 0),
                drag_start_offset: (0, 0),
                drag_from_top: true,
                locked_monitor: None,
                last_topmost_assert: now,
            });
            let state_raw = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_raw as isize);
            hwnd_atomic.store(hwnd as isize, Ordering::Release);

            let mut msg: MSG = std::mem::zeroed();

            loop {
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        return;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if (*state_raw).timer_active {
                    // Synchronize directly to Windows DWM VSync (`DwmFlush`) so we capture each
                    // scrolled desktop frame the exact millisecond DWM commits it — eliminating
                    // unsynchronized timer beat lag while keeping 0% CPU when hidden!
                    #[cfg(feature = "gpu-indicator")]
                    let paced = (*state_raw).gpu.wait();
                    #[cfg(not(feature = "gpu-indicator"))]
                    let paced = false;
                    if !paced && DwmFlush() != 0 {
                        MsgWaitForMultipleObjects(0, ptr::null(), 0, 8, QS_ALLINPUT);
                    }
                    while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == WM_QUIT {
                            return;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    sync_and_paint(hwnd, &mut *state_raw);
                } else {
                    // Sleep with 0% CPU until WM_GLASS_SYNC wakes us!
                    MsgWaitForMultipleObjects(0, ptr::null(), 0, u32::MAX, QS_ALLINPUT);
                }
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WinState;
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let st = unsafe { &mut *ptr };

        match msg {
            windows_sys::Win32::UI::WindowsAndMessaging::WM_DISPLAYCHANGE
            | windows_sys::Win32::UI::WindowsAndMessaging::WM_DPICHANGED => {
                st.locked_monitor = None;
                st.capturer.release();
                st.backdrop = None;
                #[cfg(feature = "gpu-indicator")]
                st.gpu.release(hwnd, st.exclude_from_capture);
                0
            }
            #[cfg(feature = "gpu-indicator")]
            windows_sys::Win32::UI::WindowsAndMessaging::WM_NCHITTEST if st.gpu.active() => {
                use windows_sys::Win32::UI::WindowsAndMessaging::{HTCLIENT, HTTRANSPARENT};
                let x = (lparam as i16 as i32 - st.cur_x) as f32;
                let y = ((lparam >> 16) as i16 as i32 - st.cur_y) as f32;
                let cy = effective_center_y(
                    st.cur_style,
                    st.center_y,
                    st.body_h,
                    st.notch_weld,
                    st.cur_from_top,
                    st.cur_h as f32,
                );
                let (dist, _, _) = eval_indicator_sdf(
                    x,
                    y,
                    st.cur_w as f32 * 0.5,
                    cy,
                    st.body_w * 0.5,
                    st.body_h,
                    st.cur_style,
                    st.notch_weld * NOTCH_WELD_FULL_K,
                    st.cur_from_top,
                    st.cur_h as f32,
                );
                if dist <= 1.0 {
                    HTCLIENT as isize
                } else {
                    HTTRANSPARENT as isize
                }
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            WM_WINDOWPOSCHANGING => {
                // Keep our floating indicator strictly HWND_TOPMOST whenever visible so focus
                // changes, Ctrl+Space, or ReleaseCapture() can never bury it behind other windows!
                if st.visible {
                    let wp = lparam as *mut WINDOWPOS;
                    if !wp.is_null() && unsafe { ((*wp).flags & SWP_NOZORDER) == 0 } {
                        unsafe {
                            (*wp).hwndInsertAfter = HWND_TOPMOST;
                        }
                    }
                }
                0
            }
            WM_SETCURSOR => {
                unsafe {
                    SetCursor(if st.drag_active {
                        st.cursor_move
                    } else if st.hovered {
                        st.cursor_hand
                    } else {
                        st.cursor_arrow
                    });
                }
                1
            }
            WM_MOUSEMOVE => {
                if st.pointer_down && !st.pressed_on_button {
                    let mut pt = POINT { x: 0, y: 0 };
                    unsafe { GetCursorPos(&mut pt) };
                    let dx = pt.x - st.drag_start_screen.0;
                    let dy = pt.y - st.drag_start_screen.1;
                    if !st.drag_active && (dx.abs() >= DRAG_THRESHOLD_PX || dy.abs() >= DRAG_THRESHOLD_PX) {
                        st.drag_active = true;
                        unsafe { SetCapture(hwnd) };
                    }
                    if st.drag_active {
                        let (mon_l, _, mon_w, mon_h) = st
                            .locked_monitor
                            .unwrap_or_else(active_monitor_bounds);
                        let pos = st.shared.lock().position;
                        let base_x = match pos {
                            OverlayPosition::TopLeft | OverlayPosition::BottomLeft => mon_l + 16,
                            OverlayPosition::TopCenter | OverlayPosition::BottomCenter => {
                                mon_l + (mon_w - st.cur_w) / 2
                            }
                            OverlayPosition::TopRight | OverlayPosition::BottomRight => {
                                (mon_l + mon_w - st.cur_w - 16).max(mon_l)
                            }
                        };
                        let min_ox = (mon_l + 6) - base_x;
                        let max_ox = ((mon_l + mon_w - st.cur_w - 6).max(mon_l + 6)) - base_x;
                        let max_oy = (mon_h - st.cur_h - 16).max(0);
                        let new_ox = (st.drag_start_offset.0 + dx).clamp(min_ox, max_ox);
                        let signed_dy = if st.drag_from_top { dy } else { -dy };
                        let new_oy = (st.drag_start_offset.1 + signed_dy).clamp(0, max_oy);
                        {
                            let mut s = st.shared.lock();
                            s.temp_offset_x = new_ox;
                            s.temp_offset_y = new_oy;
                        }
                        sync_and_paint(hwnd, st);
                        return 0;
                    }
                }

                let lx = (lparam & 0xFFFF) as i16 as f32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                let cx = st.cur_w as f32 * 0.5;
                let canvas_h = st.cur_h as f32;
                let hw = (st.body_w * 0.5).max(4.0);
                let hh = (st.body_h * 0.5).max(2.0);
                let notch_weld = if st.cur_style == OverlayStyle::Notch {
                    st.notch_weld
                } else {
                    0.0
                };
                let eff_cy = effective_center_y(
                    st.cur_style,
                    st.center_y,
                    st.body_h,
                    notch_weld,
                    st.cur_from_top,
                    canvas_h,
                );
                let (d, _, _) = eval_indicator_sdf(
                    lx,
                    ly,
                    cx,
                    eff_cy,
                    hw,
                    st.body_h,
                    st.cur_style,
                    notch_weld * NOTCH_WELD_FULL_K,
                    st.cur_from_top,
                    canvas_h,
                );
                let rel_x = lx - cx;
                let rel_y = ly - eff_cy;
                // Generous hit envelope for slim EdgeBar / CompactOrb / Notch so hovering feels effortless
                st.hovered = d <= 12.0;
                let ctrl_inset = (hw * 0.27).clamp(18.0, 25.0);
                let stop_bx = -hw + ctrl_inset;
                let disc_bx = hw - ctrl_inset;
                let hit_r = hh.clamp(12.0, 15.0);
                st.hover_stop = st.hovered
                    && st.body_w >= 88.0
                    && st.body_h >= 24.0
                    && (rel_x - stop_bx).hypot(rel_y) <= hit_r;
                st.hover_discard = st.hovered
                    && st.body_w >= 88.0
                    && st.body_h >= 24.0
                    && (rel_x - disc_bx).hypot(rel_y) <= hit_r;
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe { TrackMouseEvent(&mut tme) };
                    st.tracking_mouse = true;
                }
                0
            }
            WM_MOUSELEAVE => {
                if !st.drag_active {
                    st.hovered = false;
                    st.hover_stop = false;
                    st.hover_discard = false;
                }
                st.tracking_mouse = false;
                0
            }
            WM_LBUTTONDOWN => {
                if st.hovered {
                    let mut pt = POINT { x: 0, y: 0 };
                    unsafe { GetCursorPos(&mut pt) };
                    let (ox, oy, pos) = {
                        let s = st.shared.lock();
                        (s.temp_offset_x, s.temp_offset_y, s.position)
                    };
                    st.pointer_down = true;
                    st.drag_active = false;
                    st.pressed_on_button = st.hover_stop || st.hover_discard;
                    st.drag_start_screen = (pt.x, pt.y);
                    st.drag_start_offset = (ox, oy);
                    st.drag_from_top = pos.is_top();
                }
                0
            }
            WM_LBUTTONUP => {
                let was_drag = st.drag_active;
                let was_down = st.pointer_down;
                st.pointer_down = false;
                st.drag_active = false;
                st.pressed_on_button = false;
                if was_drag {
                    unsafe {
                        ReleaseCapture();
                        // Immediately re-assert HWND_TOPMOST after ending capture so the
                        // indicator never slips behind the active window after dragging!
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                    st.tracking_mouse = false;
                    st.last_topmost_assert = Instant::now();
                    return 0;
                }
                if was_down && st.hovered {
                    if st.hover_discard {
                        let cb = st.shared.lock().on_discard.clone();
                        if let Some(f) = cb {
                            f();
                        }
                    } else {
                        let cb = st.shared.lock().on_stop.clone();
                        if let Some(f) = cb {
                            f();
                        }
                    }
                }
                0
            }
            WM_CAPTURECHANGED => {
                st.pointer_down = false;
                st.drag_active = false;
                st.pressed_on_button = false;
                0
            }
            WM_GLASS_SYNC => {
                sync_and_paint(hwnd, st);
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn sync_and_paint(hwnd: HWND, st: &mut WinState) {
        let now = Instant::now();
        let dt = now.duration_since(st.last_frame).as_secs_f32().clamp(0.004, 0.04);
        st.last_frame = now;

        let (
            enabled,
            mode,
            style,
            scale_f,
            anim_speed,
            pos,
            chip_mode,
            status_text,
            hide_from_ss,
            offset_x,
            offset_y,
            force_topmost,
            levels,
            rms,
            freeze_until,
        ) = {
            let mut s = st.shared.lock();
            if !s.enabled || s.toast_until.map(|u| now >= u).unwrap_or(false) {
                s.mode = OverlayMode::Hidden;
                s.toast_until = None;
            }
            let ft = s.force_topmost;
            s.force_topmost = false;
            (
                s.enabled,
                s.mode.clone(),
                s.style,
                s.scale.clamp(0.75, 1.50),
                s.anim_speed.clamp(0.5, 2.0),
                s.position,
                s.status_chip_mode,
                s.status_text.clone(),
                s.hide_from_screenshots,
                s.temp_offset_x,
                s.temp_offset_y,
                ft,
                s.levels,
                s.rms,
                s.screenshot_freeze_until,
            )
        };
        let dt_anim = (dt * anim_speed).clamp(0.004, 0.075);
        st.wave_time += dt * anim_speed;

        // Immediate hard hide when disabled in Settings!
        if !enabled {
            if st.visible {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                st.visible = false;
            }
            st.timer_active = false;
            st.closing = false;
            st.backdrop = None;
            st.capturer.release();
            #[cfg(feature = "gpu-indicator")]
            st.gpu.release(hwnd, st.exclude_from_capture);
            return;
        }

        let render_mode = if matches!(mode, OverlayMode::Hidden) {
            if !st.visible {
                st.timer_active = false;
                st.backdrop = None;
                st.capturer.release();
                #[cfg(feature = "gpu-indicator")]
                st.gpu.release(hwnd, st.exclude_from_capture);
                st.closing = false;
                return;
            }
            st.closing = true;
            st.hovered = false;
            st.hover_stop = false;
            st.hover_discard = false;
            st.last_active_mode.clone()
        } else {
            st.closing = false;
            st.last_active_mode = mode.clone();
            mode
        };

        let is_toast = matches!(render_mode, OverlayMode::Toast { .. });
        let (w, h) = if is_toast {
            (TOAST_W, TOAST_H)
        } else {
            let canvas_mul = scale_f.max(1.0);
            (
                ((CANVAS_W as f32 * canvas_mul).ceil() as i32).max(CANVAS_W),
                ((CANVAS_H as f32 * canvas_mul).ceil() as i32).max(CANVAS_H),
            )
        };
        let from_top = pos.is_top();

        // Lock the active monitor once when opening from hidden (unless resuming a dragged
        // session on the same monitor) so switching windows / Alt+Tab never yanks or hides it!
        if st.locked_monitor.is_none() || (!st.visible && offset_x == 0 && offset_y == 0) {
            st.locked_monitor = Some(active_monitor_bounds());
        }
        let (mon_l, mon_t, mon_w, mon_h) = st
            .locked_monitor
            .unwrap_or_else(active_monitor_bounds);
        let edge_margin = 16;
        let base_x = if is_toast {
            mon_l + (mon_w - w) / 2
        } else {
            match pos {
                OverlayPosition::TopLeft | OverlayPosition::BottomLeft => mon_l + edge_margin,
                OverlayPosition::TopCenter | OverlayPosition::BottomCenter => mon_l + (mon_w - w) / 2,
                OverlayPosition::TopRight | OverlayPosition::BottomRight => {
                    (mon_l + mon_w - w - edge_margin).max(mon_l)
                }
            }
        };
        let min_x = mon_l + 6;
        let max_x = (mon_l + mon_w - w - 6).max(min_x);
        let max_oy = (mon_h - h - 16).max(0);
        let clamped_oy = if is_toast { 0 } else { offset_y.clamp(0, max_oy) };

        let x = if is_toast {
            base_x
        } else {
            (base_x + offset_x).clamp(min_x, max_x)
        };
        let y = if from_top {
            mon_t + clamped_oy
        } else {
            (mon_t + mon_h - h - clamped_oy).max(mon_t)
        };

        // Honor user's `hide_from_screenshots` privacy setting strictly!
        if hide_from_ss {
            if !st.exclude_from_capture
                && unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } != 0
            {
                st.exclude_from_capture = true;
            }
        } else {
            let snipping = is_snipping_tool_active();
            let want_freeze = snipping
                || st.screenshot_frozen.load(Ordering::Acquire)
                || freeze_until.map(|u| now < u).unwrap_or(false);

            if want_freeze {
                if st.exclude_from_capture {
                    unsafe { SetWindowDisplayAffinity(hwnd, WDA_NONE) };
                    st.exclude_from_capture = false;
                }
                if !snipping && freeze_until.map(|u| now >= u).unwrap_or(true) {
                    st.screenshot_frozen.store(false, Ordering::Release);
                    st.shared.lock().screenshot_freeze_until = None;
                }
            } else if !st.exclude_from_capture
                && unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } != 0
            {
                st.exclude_from_capture = true;
            }
        }

        let dims_changed = (w, h) != (st.cur_w, st.cur_h) || (x, y) != (st.cur_x, st.cur_y);
        let is_notch = !is_toast && style == OverlayStyle::Notch;

        let start_cy = if from_top { -14.0 } else { h as f32 + 14.0 };
        if !st.visible {
            if is_toast {
                st.body_w = (TOAST_W - 24) as f32;
                st.body_h = (TOAST_H - 18) as f32;
                st.center_y = start_cy;
                st.notch_weld = 0.0;
            } else if is_notch {
                st.body_w = NOTCH_BUD_START_W;
                st.body_h = NOTCH_BUD_START_H;
                st.notch_weld = if clamped_oy <= NOTCH_WELD_EDGE_PX { 1.0 } else { 0.0 };
                st.center_y = if from_top {
                    NOTCH_BUD_START_H * 0.5
                } else {
                    h as f32 - NOTCH_BUD_START_H * 0.5
                };
            } else {
                st.body_w = BUD_START_W;
                st.body_h = BUD_START_H;
                st.center_y = start_cy;
                st.notch_weld = 0.0;
            }
            st.body_w_vel = 0.0;
            st.body_h_vel = 0.0;
            st.center_y_vel = 0.0;
            st.opacity = 0.0;
            st.hover_alpha = 0.0;
            st.hovered = false;
            st.hover_stop = false;
            st.hover_discard = false;
            st.cur_style = style;
            st.cur_from_top = from_top;
        } else {
            if from_top != st.cur_from_top {
                st.center_y = h as f32 - st.center_y;
                st.center_y_vel = -st.center_y_vel;
            }
            if is_notch && st.cur_style != OverlayStyle::Notch {
                st.notch_weld = 0.0;
            }
        }

        st.cur_w = w;
        st.cur_h = h;
        st.cur_x = x;
        st.cur_y = y;
        st.cur_style = if is_toast { OverlayStyle::Pill } else { style };
        st.cur_from_top = from_top;

        if is_notch {
            let target_weld = if clamped_oy <= NOTCH_WELD_EDGE_PX {
                1.0
            } else {
                1.0 - smoothstep(NOTCH_WELD_EDGE_PX as f32, 32.0, clamped_oy as f32)
            };
            st.notch_weld += (target_weld - st.notch_weld) * (dt * 14.0).min(1.0);
            if (st.notch_weld - target_weld).abs() < 0.002 {
                st.notch_weld = target_weld;
            }
        } else {
            st.notch_weld = 0.0;
        }

        let (style_w, style_h, style_cy) =
            scaled_style_metrics(style, st.hovered && !st.closing, from_top, h as f32, scale_f);
        let settled_cy = if is_toast { h as f32 * 0.5 } else { style_cy };

        let (target_w, target_h, target_cy, target_op) = if st.closing {
            if is_toast {
                let exit_cy = if from_top {
                    settled_cy - 10.0
                } else {
                    settled_cy + 10.0
                };
                ((TOAST_W - 24) as f32, (TOAST_H - 18) as f32, exit_cy, 0.0)
            } else if is_notch {
                let close_cy = if st.notch_weld > 0.05 {
                    if from_top { 0.0 } else { h as f32 }
                } else {
                    st.center_y
                };
                (NOTCH_CLOSE_TARGET_W, 0.0, close_cy, 0.0)
            } else if clamped_oy > 16 {
                // Dragged away from the screen edge -> fade & settle smoothly IN PLACE instead
                // of flying off the top of the invisible floating canvas!
                (style_w * 0.88, style_h * 0.88, st.center_y, 0.0)
            } else {
                (BUD_START_W * 0.85, BUD_START_H * 0.85, start_cy, 0.0)
            }
        } else if is_toast {
            ((TOAST_W - 24) as f32, (TOAST_H - 18) as f32, settled_cy, 1.0)
        } else if is_notch {
            let welded_cy = if from_top {
                style_h * 0.5
            } else {
                h as f32 - style_h * 0.5
            };
            let detached_cy = if from_top {
                style_h * 0.5 + 14.0
            } else {
                h as f32 - (style_h * 0.5 + 14.0)
            };
            let notch_cy = detached_cy + (welded_cy - detached_cy) * st.notch_weld;
            (style_w, style_h, notch_cy, 1.0)
        } else {
            (style_w, style_h, settled_cy, 1.0)
        };

        let (cy_omega, cy_damp) = if st.closing { (19.0, 1.18) } else { (17.5, 0.82) };
        let (w_omega, w_damp) = if st.closing { (19.5, 1.18) } else { (16.5, 0.82) };
        let (h_omega, h_damp) = if st.closing { (20.0, 1.20) } else { (17.5, 0.84) };

        if is_notch {
            spring_step(&mut st.body_h, &mut st.body_h_vel, target_h, h_omega, h_damp, dt_anim);
            if st.closing {
                // Strictly monotonic retraction straight back into the bezel — zero downward bounce!
                st.body_h_vel = st.body_h_vel.min(0.0);
                if st.body_h < 0.0 {
                    st.body_h = 0.0;
                    st.body_h_vel = 0.0;
                }
            }
            let notch_emerge = smoothstep(NOTCH_BUD_START_H, 22.0 * scale_f, st.body_h);
            let eff_target_w = if st.closing {
                target_w
            } else {
                NOTCH_BUD_START_W * scale_f + (target_w - NOTCH_BUD_START_W * scale_f) * notch_emerge
            };
            spring_step(&mut st.body_w, &mut st.body_w_vel, eff_target_w, w_omega, w_damp, dt_anim);
            if st.closing {
                st.body_w_vel = st.body_w_vel.min(0.0);
                if st.body_w < target_w {
                    st.body_w = target_w;
                    st.body_w_vel = 0.0;
                }
            }
            let welded_cy_now = if from_top {
                st.body_h.max(0.0) * 0.5
            } else {
                h as f32 - st.body_h.max(0.0) * 0.5
            };
            if st.notch_weld >= 0.995 && (st.center_y - welded_cy_now).abs() <= 4.0 {
                st.center_y = welded_cy_now;
                st.center_y_vel = 0.0;
            } else {
                spring_step(&mut st.center_y, &mut st.center_y_vel, target_cy, cy_omega, cy_damp, dt_anim);
            }
        } else {
            spring_step(&mut st.center_y, &mut st.center_y_vel, target_cy, cy_omega, cy_damp, dt_anim);
            if st.closing {
                if from_top {
                    st.center_y_vel = st.center_y_vel.min(0.0);
                    if st.center_y < target_cy {
                        st.center_y = target_cy;
                        st.center_y_vel = 0.0;
                    }
                } else {
                    st.center_y_vel = st.center_y_vel.max(0.0);
                    if st.center_y > target_cy {
                        st.center_y = target_cy;
                        st.center_y_vel = 0.0;
                    }
                }
            }
            let emergence = if from_top {
                smoothstep(4.0, 28.0, st.center_y)
            } else {
                smoothstep(4.0, 28.0, h as f32 - st.center_y)
            };
            let eff_target_w = if st.closing || is_toast {
                target_w
            } else {
                BUD_START_W + (target_w - BUD_START_W) * emergence
            };
            spring_step(&mut st.body_w, &mut st.body_w_vel, eff_target_w, w_omega, w_damp, dt_anim);
            spring_step(&mut st.body_h, &mut st.body_h_vel, target_h, h_omega, h_damp, dt_anim);
        }

        let op_speed = if st.closing { 13.0 } else { 12.0 };
        st.opacity += (target_op - st.opacity) * (dt_anim * op_speed).min(1.0);

        let target_hover = if st.hovered && !st.closing && !is_toast {
            1.0
        } else {
            0.0
        };
        st.hover_alpha += (target_hover - st.hover_alpha) * (dt_anim * 14.0).min(1.0);

        // Edge-welding meniscus neck: active when near edge (`clamped_oy <= 10`),
        // or smooth `notch_weld` (`1.0` at bezel -> `0.0` when dragged away) for Notch!
        let dist_from_edge = if from_top {
            st.center_y
        } else {
            h as f32 - st.center_y
        };
        let neck_k = if is_toast {
            0.0
        } else if is_notch {
            NOTCH_WELD_FULL_K * scale_f * st.notch_weld
        } else if clamped_oy > 10 {
            0.0
        } else {
            let base_k = (1.0 - smoothstep(12.0, 34.0, dist_from_edge)) * 22.0;
            if st.closing {
                base_k * st.opacity.clamp(0.0, 1.0)
            } else {
                base_k
            }
        };

        let cleared_edge = if is_toast {
            false
        } else if is_notch {
            st.body_h <= 0.6
        } else if from_top {
            st.center_y + st.body_h * 0.5 <= -1.5
        } else {
            st.center_y - st.body_h * 0.5 >= h as f32 + 1.5
        };

        if st.closing && (st.opacity < 0.03 || cleared_edge) {
            st.timer_active = false;
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            st.visible = false;
            st.closing = false;
            st.opacity = 0.0;
            st.center_y = start_cy;
            st.center_y_vel = 0.0;
            st.body_w_vel = 0.0;
            st.body_h_vel = 0.0;
            st.notch_weld = 1.0;
            st.backdrop = None;
            st.capturer.release();
            #[cfg(feature = "gpu-indicator")]
            st.gpu.release(hwnd, st.exclude_from_capture);
            return;
        }

        let t = st.wave_time;
        let (is_rec, is_tr, is_err) = match &render_mode {
            OverlayMode::Recording => (true, false, false),
            OverlayMode::Transcribing => (false, true, false),
            OverlayMode::Toast { is_error, .. } => (false, false, *is_error),
            OverlayMode::Hidden => (false, false, false),
        };
        // Resolve optional compact status chip underneath (or above if bottom-anchored) the pill
        let active_chip_label: Option<String> = if is_toast || chip_mode == OverlayStatusChipMode::Off
        {
            None
        } else if let Some(ref custom) = status_text {
            Some(custom.clone())
        } else if chip_mode == OverlayStatusChipMode::Always && is_rec {
            Some("Listening".to_string())
        } else if is_tr {
            Some("Working...".to_string())
        } else {
            None
        };
        let hide_chip_for_hover_tip = (st.hover_stop || st.hover_discard) && st.hover_alpha > 0.25;
        let show_chip_now = active_chip_label.is_some() && !hide_chip_for_hover_tip && !st.closing;

        if (is_toast || show_chip_now)
            && st.text_scratch.as_ref().map(|d| (d.w, d.h)) != Some((w, h))
        {
            st.text_scratch = unsafe { PersistentDib::new(w, h) };
        }

        let op_clamped = st.opacity.clamp(0.0, 1.0);
        let params = PillRenderParams {
            win_x: x,
            win_y: y,
            w: w as usize,
            h: h as usize,
            t,
            style: if is_toast { OverlayStyle::Pill } else { style },
            body_w: st.body_w,
            body_h: st.body_h,
            center_y: st.center_y,
            neck_k,
            from_top,
            opacity: op_clamped,
            hover_alpha: st.hover_alpha.clamp(0.0, 1.0),
            hover_stop_hot: st.hover_stop,
            hover_discard_hot: st.hover_discard,
            levels: &levels,
            rms,
            is_recording: is_rec,
            is_transcribing: is_tr,
            is_error_toast: is_err,
            backdrop: None,
        };

        #[cfg(feature = "gpu-indicator")]
        let gpu_frame = {
            // Text and interactive hover controls still use the layered renderer.
            // There can only be one duplication session per output in this process.
            if !is_toast
                && !show_chip_now
                && !st.hovered
                && st.hover_alpha < 0.01
                && st.exclude_from_capture
                && st.gpu.available()
            {
                st.capturer.release();
                st.backdrop = None;
                st.gpu.render(hwnd, &params)
            } else {
                st.gpu.release(hwnd, st.exclude_from_capture);
                false
            }
        };
        #[cfg(not(feature = "gpu-indicator"))]
        let gpu_frame = false;

        if !gpu_frame
            && (!st.visible || st.exclude_from_capture)
            && let Some(crop) =
                st.capturer
                    .poll_strip(x, y, w, h, OVERSCAN_PX, !st.visible || dims_changed)
        {
            st.backdrop = Some(crop);
        }

        unsafe {
            let periodic_topmost =
                now.saturating_duration_since(st.last_topmost_assert) >= Duration::from_millis(350);
            if !st.visible || dims_changed || force_topmost || periodic_topmost {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                if !st.visible {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                st.visible = true;
                st.last_topmost_assert = now;
            }
        }
        st.timer_active = true;
        if gpu_frame {
            return;
        }

        if st.dib.as_ref().map(|d| (d.w, d.h)) != Some((w, h)) {
            st.dib = unsafe { PersistentDib::new(w, h) };
        }

        let is_dark_bg = st
            .backdrop
            .as_ref()
            .map(|c| c.mean_luma < 0.48)
            .unwrap_or(true);

        if let Some(ref mut dib) = st.dib {
            let slice = unsafe { dib.slice_mut() };
            let params = PillRenderParams {
                backdrop: st.backdrop.as_ref(),
                ..params
            };
            render_morphing_pill_bgra(&params, slice);

            if let OverlayMode::Toast {
                ref message,
                is_error,
                ..
            } = render_mode
                && let Some(ref mut scratch) = st.text_scratch
            {
                unsafe {
                    composite_toast_text_bgra(
                        scratch,
                        st.font_toast,
                        message,
                        w,
                        h,
                        st.center_y,
                        is_dark_bg,
                        is_error,
                        op_clamped,
                        slice,
                    );
                }
            } else if show_chip_now
                && let Some(ref chip_msg) = active_chip_label
                && let Some(ref mut scratch) = st.text_scratch
            {
                let eff_cy = effective_center_y(
                    style,
                    st.center_y,
                    st.body_h,
                    if is_notch { st.notch_weld } else { 0.0 },
                    from_top,
                    h as f32,
                );
                let chip_cy = if from_top {
                    (eff_cy + st.body_h * 0.5 + 15.0).min(h as f32 - 12.0)
                } else {
                    (eff_cy - st.body_h * 0.5 - 15.0).max(12.0)
                };
                unsafe {
                    composite_status_chip_bgra(
                        scratch,
                        st.font_chip,
                        chip_msg,
                        w,
                        h,
                        chip_cy,
                        op_clamped,
                        slice,
                    );
                }
            }

            unsafe {
                let screen_dc = GetDC(ptr::null_mut());
                let dst_pt = POINT { x, y };
                let size = SIZE { cx: w, cy: h };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    &dst_pt,
                    &size,
                    dib.mem_dc,
                    &src_pt,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
                ReleaseDC(ptr::null_mut(), screen_dc);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn composite_toast_text_bgra(
        scratch: &mut PersistentDib,
        font_toast: *mut core::ffi::c_void,
        message: &str,
        w: i32,
        h: i32,
        center_y: f32,
        is_dark_bg: bool,
        is_error: bool,
        opacity: f32,
        dst_bgra: &mut [u8],
    ) {
        if opacity <= 0.01 {
            return;
        }
        unsafe {
            scratch.slice_mut().fill(0);

            SetBkMode(scratch.mem_dc, TRANSPARENT as i32);
            let old_f = SelectObject(scratch.mem_dc, font_toast);
            SetTextColor(scratch.mem_dc, rgb_colorref(255, 255, 255));
            let top = (center_y - 16.0).round() as i32;
            let bot = (center_y + 16.0).round() as i32;
            let mut r = RECT {
                left: 26,
                top: top.max(0),
                right: (w - 26).max(28),
                bottom: bot.min(h),
            };
            let wide: Vec<u16> = message.encode_utf16().collect();
            DrawTextW(
                scratch.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(scratch.mem_dc, old_f);

            let (tr, tg, tb) = super::toast_text_rgb(is_dark_bg, is_error);

            let y0 = r.top.clamp(0, h) as usize;
            let y1 = r.bottom.clamp(0, h) as usize;
            let x0 = r.left.clamp(0, w) as usize;
            let x1 = r.right.clamp(0, w) as usize;
            let uw = w as usize;
            let mask_buf = scratch.slice_mut();

            for py in y0..y1 {
                for px in x0..x1 {
                    let i = (py * uw + px) * 4;
                    let cov = mask_buf[i + 1] as f32 / 255.0;
                    if cov <= 0.004 {
                        continue;
                    }
                    let a = (cov * opacity * 0.98).clamp(0.0, 1.0);
                    let inv = 1.0 - a;
                    let db = dst_bgra[i] as f32 / 255.0;
                    let dg = dst_bgra[i + 1] as f32 / 255.0;
                    let dr = dst_bgra[i + 2] as f32 / 255.0;
                    let da = dst_bgra[i + 3] as f32 / 255.0;
                    dst_bgra[i] = ((tb * a + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx_or(i, 1)] = ((tg * a + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx_or(i, 2)] = ((tr * a + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx_or(i, 3)] = ((a + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn composite_status_chip_bgra(
        scratch: &mut PersistentDib,
        font_chip: *mut core::ffi::c_void,
        label: &str,
        w: i32,
        h: i32,
        chip_cy: f32,
        opacity: f32,
        dst_bgra: &mut [u8],
    ) {
        if opacity <= 0.02 || label.trim().is_empty() {
            return;
        }
        unsafe {
            scratch.slice_mut().fill(0);
            SetBkMode(scratch.mem_dc, TRANSPARENT as i32);
            let old_f = SelectObject(scratch.mem_dc, font_chip);
            let wide: Vec<u16> = label.encode_utf16().collect();

            let mut calc = RECT {
                left: 0,
                top: 0,
                right: (w - 28).max(40),
                bottom: 24,
            };
            DrawTextW(
                scratch.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut calc,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
            );
            let text_w = (calc.right - calc.left).clamp(24, (w - 30).max(24));
            let chip_hw = ((text_w as f32) * 0.5 + 11.0).min((w as f32) * 0.5 - 4.0);
            let chip_hh = 9.5f32;
            let cx = w as f32 * 0.5;

            // Paint dark monochrome frosted glass capsule behind the label
            let y0 = ((chip_cy - chip_hh - 2.0).floor() as isize).max(0) as usize;
            let y1 = ((chip_cy + chip_hh + 2.0).ceil() as isize).min(h as isize) as usize;
            let x0 = ((cx - chip_hw - 2.0).floor() as isize).max(0) as usize;
            let x1 = ((cx + chip_hw + 2.0).ceil() as isize).min(w as isize) as usize;
            let uw = w as usize;

            for py in y0..y1 {
                let ry = py as f32 + 0.5 - chip_cy;
                for px in x0..x1 {
                    let rx = px as f32 + 0.5 - cx;
                    let (d, _, _) = sd_capsule(rx, ry, chip_hw, chip_hh, chip_hh);
                    let cov = smoothstep(0.85, -0.85, d) * opacity;
                    if cov <= 0.004 {
                        continue;
                    }
                    let rim = (1.0 - ((-d).max(0.0) / 1.4).clamp(0.0, 1.0)) * 0.24;
                    let br = 0.06 + rim * 0.72;
                    let bg = 0.07 + rim * 0.74;
                    let bb = 0.09 + rim * 0.78;
                    let fg_a = cov * 0.86;
                    let inv = 1.0 - fg_a;
                    let idx = (py * uw + px) * 4;
                    let db = dst_bgra[idx] as f32 / 255.0;
                    let dg = dst_bgra[idx + 1] as f32 / 255.0;
                    let dr = dst_bgra[idx + 2] as f32 / 255.0;
                    let da = dst_bgra[idx + 3] as f32 / 255.0;
                    dst_bgra[idx] = ((bb * fg_a + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx + 1] = ((bg * fg_a + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx + 2] = ((br * fg_a + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[idx + 3] = ((fg_a + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }

            // Composite crisp antialiased white text on top of the frosted chip
            SetTextColor(scratch.mem_dc, rgb_colorref(255, 255, 255));
            let mut tr = RECT {
                left: ((cx - chip_hw + 7.0).round() as i32).max(2),
                top: ((chip_cy - chip_hh).round() as i32).max(0),
                right: ((cx + chip_hw - 7.0).round() as i32).min(w - 2),
                bottom: ((chip_cy + chip_hh + 1.0).round() as i32).min(h),
            };
            DrawTextW(
                scratch.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut tr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(scratch.mem_dc, old_f);

            let ty0 = tr.top.clamp(0, h) as usize;
            let ty1 = tr.bottom.clamp(0, h) as usize;
            let tx0 = tr.left.clamp(0, w) as usize;
            let tx1 = tr.right.clamp(0, w) as usize;
            let mask_buf = scratch.slice_mut();

            for py in ty0..ty1 {
                for px in tx0..tx1 {
                    let i = (py * uw + px) * 4;
                    let cov = mask_buf[i + 1] as f32 / 255.0;
                    if cov <= 0.004 {
                        continue;
                    }
                    let a = (cov * opacity * 0.94).clamp(0.0, 1.0);
                    let inv = 1.0 - a;
                    let db = dst_bgra[i] as f32 / 255.0;
                    let dg = dst_bgra[i + 1] as f32 / 255.0;
                    let dr = dst_bgra[i + 2] as f32 / 255.0;
                    let da = dst_bgra[i + 3] as f32 / 255.0;
                    dst_bgra[i] = ((0.99 * a + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 1] = ((0.97 * a + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 2] = ((0.96 * a + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 3] = ((a + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        }
    }

    #[inline]
    fn idx_or(i: usize, o: usize) -> usize {
        i + o
    }

    #[inline]
    fn rgb_colorref(r: u8, g: u8, b: u8) -> COLORREF {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    fn active_monitor_bounds() -> (i32, i32, i32, i32) {
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        unsafe {
            let fg = GetForegroundWindow();
            let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut info) != 0 {
                    let r = info.rcMonitor;
                    let mw = (r.right - r.left).max(320);
                    let mh = (r.bottom - r.top).max(240);
                    return (r.left, r.top, mw, mh);
                }
            }
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN).max(320),
                GetSystemMetrics(SM_CYSCREEN).max(240),
            )
        }
    }
}

/// Adaptive high-contrast ink color for floating overlay toast messages so text stays
/// razor-sharp on BOTH pure-white and pure-black desktop backgrounds.
#[inline]
pub(crate) fn toast_text_rgb(is_dark_bg: bool, is_error: bool) -> (f32, f32, f32) {
    if is_dark_bg {
        if is_error {
            (1.00, 0.93, 0.95)
        } else {
            (0.97, 0.98, 1.00)
        }
    } else if is_error {
        (0.62, 0.09, 0.14)
    } else {
        (0.07, 0.09, 0.13)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezel_notch_top_flush_shoulders_and_outside() {
        let cx = CANVAS_W as f32 * 0.5;
        let canvas_h = CANVAS_H as f32;
        let half_w = 74.0f32;
        let body_h = 32.0f32;
        let (cr, ear_r) = notch_radii(half_w, body_h, 1.0);
        assert!((6.0..=14.0).contains(&cr), "unexpected corner_r={cr}");
        assert!((10.0..=12.0).contains(&ear_r), "unexpected ear_r={ear_r}");

        // Flush against top bezel at (cx, 0.5): strictly inside with zero gap and no top seam line.
        let (d_top_center, nx_tc, ny_tc) =
            sd_bezel_notch(cx, 0.5, cx, half_w, body_h, cr, ear_r, true, canvas_h);
        assert!(d_top_center < -10.0, "expected strictly inside at (cx, 0.5), got {d_top_center}");
        assert!((nx_tc.hypot(ny_tc) - 1.0).abs() < 1e-3);

        // Concave outward-flaring shoulder pockets near y = 0 on both right and left sides.
        let (d_right_ear, nx_re, ny_re) = sd_bezel_notch(
            cx + half_w + 2.0,
            0.5,
            cx,
            half_w,
            body_h,
            cr,
            ear_r,
            true,
            canvas_h,
        );
        assert!(
            d_right_ear < 0.0,
            "expected strictly inside concave right shoulder, got {d_right_ear}"
        );
        assert!(
            nx_re > 0.0 && ny_re > 0.0,
            "expected outward-downward normal on right concave ear, got ({nx_re}, {ny_re})"
        );
        assert!((nx_re.hypot(ny_re) - 1.0).abs() < 1e-3);

        let (d_left_ear, nx_le, ny_le) = sd_bezel_notch(
            cx - half_w - 2.0,
            0.5,
            cx,
            half_w,
            body_h,
            cr,
            ear_r,
            true,
            canvas_h,
        );
        assert!((d_left_ear - d_right_ear).abs() < 1e-4);
        assert!((nx_le + nx_re).abs() < 1e-4 && (ny_le - ny_re).abs() < 1e-4);

        // Cleanly outside below the notch.
        let (d_below, _, ny_below) =
            sd_bezel_notch(cx, body_h + 3.0, cx, half_w, body_h, cr, ear_r, true, canvas_h);
        assert!(d_below > 2.5, "expected outside below notch, got {d_below}");
        assert!(ny_below > 0.99);

        // Cleanly outside beyond the concave shoulders and side wall.
        let (d_far_right, _, _) = sd_bezel_notch(
            cx + half_w + ear_r + 3.0,
            0.5,
            cx,
            half_w,
            body_h,
            cr,
            ear_r,
            true,
            canvas_h,
        );
        assert!(d_far_right > 2.5, "expected outside beyond right shoulder, got {d_far_right}");

        let (d_side_out, _, _) = sd_bezel_notch(
            cx + half_w + 4.0,
            body_h * 0.5,
            cx,
            half_w,
            body_h,
            cr,
            ear_r,
            true,
            canvas_h,
        );
        assert!(d_side_out > 3.0, "expected outside past vertical side wall, got {d_side_out}");
    }

    #[test]
    fn bezel_notch_bottom_mirrors_symmetrically() {
        let cx = CANVAS_W as f32 * 0.5;
        let canvas_h = CANVAS_H as f32;
        let half_w = 74.0f32;
        let body_h = 32.0f32;
        let (cr, ear_r) = notch_radii(half_w, body_h, 1.0);

        let probes = [
            (0.0, 0.5),
            (half_w + 2.0, 0.5),
            (-half_w - 2.0, 0.5),
            (half_w + ear_r + 3.0, 0.5),
            (0.0, body_h + 3.0),
            (half_w - 4.0, body_h - 4.0),
            (half_w + 4.0, body_h * 0.5),
        ];

        for (dx, y_from_edge) in probes {
            let (dt, nxt, nyt) = sd_bezel_notch(
                cx + dx,
                y_from_edge,
                cx,
                half_w,
                body_h,
                cr,
                ear_r,
                true,
                canvas_h,
            );
            let (db, nxb, nyb) = sd_bezel_notch(
                cx + dx,
                canvas_h - y_from_edge,
                cx,
                half_w,
                body_h,
                cr,
                ear_r,
                false,
                canvas_h,
            );
            assert!(
                (dt - db).abs() < 1e-4,
                "distance mirror mismatch at ({dx}, {y_from_edge}): top={dt}, bottom={db}"
            );
            assert!(
                (nxt - nxb).abs() < 1e-4 && (nyt + nyb).abs() < 1e-4,
                "normal mirror mismatch at ({dx}, {y_from_edge}): top=({nxt},{nyt}), bottom=({nxb},{nyb})"
            );
        }

        // Explicitly confirm bottom bezel contact at y = canvas_h - 0.5 is strictly inside.
        let (d_bot, _, _) = sd_bezel_notch(
            cx,
            canvas_h - 0.5,
            cx,
            half_w,
            body_h,
            cr,
            ear_r,
            false,
            canvas_h,
        );
        assert!(d_bot < -10.0);
    }

    #[test]
    fn render_top_and_bottom_welded_notch_flush_at_bezel() {
        let w = CANVAS_W as usize;
        let h = CANVAS_H as usize;
        let levels = [0.45f32; 16];
        let mut bgra = vec![0u8; w * h * 4];

        let top_params = PillRenderParams {
            win_x: 0,
            win_y: 0,
            w,
            h,
            t: 1.2,
            style: OverlayStyle::Notch,
            body_w: 148.0,
            body_h: 32.0,
            center_y: 16.0,
            neck_k: NOTCH_WELD_FULL_K,
            from_top: true,
            opacity: 1.0,
            hover_alpha: 0.0,
            hover_stop_hot: false,
            hover_discard_hot: false,
            levels: &levels,
            rms: 0.02,
            is_recording: true,
            is_transcribing: false,
            is_error_toast: false,
            backdrop: None,
        };
        render_morphing_pill_bgra(&top_params, &mut bgra);

        let cx_px = w / 2;
        let top_center_alpha = bgra[cx_px * 4 + 3];
        assert!(
            top_center_alpha >= 250,
            "expected solid flush alpha on row y=0 at x=cx, got {top_center_alpha}"
        );
        let top_ear_alpha = bgra[(cx_px + 76) * 4 + 3];
        assert!(
            top_ear_alpha > 180,
            "expected non-zero concave ear alpha on row y=0, got {top_ear_alpha}"
        );
        let far_edge_alpha = bgra[2 * 4 + 3];
        assert_eq!(
            far_edge_alpha, 0,
            "expected zero alpha on row y=0 far outside notch ears"
        );

        // Bottom-welded mirror renders flush on the final row y = h - 1 at x = cx.
        let bot_params = PillRenderParams {
            center_y: h as f32 - 16.0,
            from_top: false,
            ..top_params
        };
        render_morphing_pill_bgra(&bot_params, &mut bgra);
        let bot_center_alpha = bgra[((h - 1) * w + cx_px) * 4 + 3];
        assert!(
            bot_center_alpha >= 250,
            "expected solid flush alpha on row y=h-1 at x=cx, got {bot_center_alpha}"
        );
        assert_eq!(bgra[((h - 1) * w + 2) * 4 + 3], 0);
    }

    #[test]
    fn render_detached_notch_becomes_floating_pill() {
        let w = CANVAS_W as usize;
        let h = CANVAS_H as usize;
        let levels = [0.35f32; 16];
        let mut bgra = vec![0u8; w * h * 4];

        let detached = PillRenderParams {
            win_x: 0,
            win_y: 40,
            w,
            h,
            t: 0.9,
            style: OverlayStyle::Notch,
            body_w: 148.0,
            body_h: 32.0,
            center_y: 44.0,
            neck_k: 0.0,
            from_top: true,
            opacity: 1.0,
            hover_alpha: 0.0,
            hover_stop_hot: false,
            hover_discard_hot: false,
            levels: &levels,
            rms: 0.015,
            is_recording: true,
            is_transcribing: false,
            is_error_toast: false,
            backdrop: None,
        };
        render_morphing_pill_bgra(&detached, &mut bgra);

        let cx_px = w / 2;
        assert_eq!(
            bgra[cx_px * 4 + 3],
            0,
            "detached notch should not touch row y=0"
        );
        assert!(
            bgra[(44 * w + cx_px) * 4 + 3] >= 250,
            "detached notch center should render solidly"
        );
    }

    #[test]
    fn style_target_metrics_notch_matches_spec() {
        let ch = CANVAS_H as f32;
        assert_eq!(
            style_target_metrics(OverlayStyle::Notch, false, true, ch),
            (148.0, 32.0, 16.0)
        );
        assert_eq!(
            style_target_metrics(OverlayStyle::Notch, true, true, ch),
            (172.0, 40.0, 20.0)
        );
        assert_eq!(
            style_target_metrics(OverlayStyle::Notch, false, false, ch),
            (148.0, 32.0, ch - 16.0)
        );
        assert_eq!(
            style_target_metrics(OverlayStyle::Notch, true, false, ch),
            (172.0, 40.0, ch - 20.0)
        );
    }

    #[test]
    fn scaled_style_metrics_clamps_and_keeps_notch_flush() {
        let ch = CANVAS_H as f32;
        let (bw_sm, bh_sm, cy_sm) =
            scaled_style_metrics(OverlayStyle::Notch, false, true, ch, 0.75);
        assert!((bw_sm - 148.0 * 0.75).abs() < 0.01);
        assert!((bh_sm - 32.0 * 0.75).abs() < 0.01);
        assert!((cy_sm - bh_sm * 0.5).abs() < 0.01);

        let (bw_lg, bh_lg, cy_lg) =
            scaled_style_metrics(OverlayStyle::Notch, false, false, ch, 2.5);
        // Scale clamps safely at 1.5x
        assert!((bw_lg - 148.0 * 1.5).abs() < 0.01);
        assert!((bh_lg - 32.0 * 1.5).abs() < 0.01);
        assert!((cy_lg - (ch - bh_lg * 0.5)).abs() < 0.01);
    }

    #[test]
    fn session_drag_retention_keeps_position_within_same_session_and_resets_across_windows() {
        let t0 = Instant::now();
        // Resuming within 90s on the exact same target HWND keeps dragged offset
        assert!(should_preserve_drag_offset(
            0x1234,
            0x1234,
            Some(t0),
            t0 + Duration::from_secs(12),
            false,
        ));
        // Switching to a different target window resets back to Appearance home anchor
        assert!(!should_preserve_drag_offset(
            0x1234,
            0x5678,
            Some(t0),
            t0 + Duration::from_secs(5),
            false,
        ));
        // Idle past 90s resets back to Appearance home anchor even in same window
        assert!(!should_preserve_drag_offset(
            0x1234,
            0x1234,
            Some(t0),
            t0 + Duration::from_secs(95),
            false,
        ));
        // Resuming immediately while closing keeps dragged offset cleanly
        assert!(should_preserve_drag_offset(
            0x1234,
            0x1234,
            None,
            t0,
            true,
        ));
    }

    #[test]
    fn render_at_max_scale_150_and_wide_preview_draws_waveform() {
        let bins = [0.85f32; 16];
        for (w, h, scale) in [(372usize, 186usize, 1.50f32), (529usize, 186usize, 1.25f32)] {
            let (bw, bh, cy) =
                scaled_style_metrics(OverlayStyle::Pill, false, true, h as f32, scale);
            let mut bgra_rec = vec![0u8; w * h * 4];
            let mut bgra_idle = vec![0u8; w * h * 4];
            let p_rec = PillRenderParams {
                win_x: 0,
                win_y: 0,
                w,
                h,
                t: 1.4,
                style: OverlayStyle::Pill,
                body_w: bw,
                body_h: bh,
                center_y: cy,
                neck_k: 0.0,
                from_top: true,
                opacity: 1.0,
                hover_alpha: 0.0,
                hover_stop_hot: false,
                hover_discard_hot: false,
                levels: &bins,
                rms: 0.04,
                is_recording: true,
                is_transcribing: false,
                is_error_toast: false,
                backdrop: None,
            };
            let p_idle = PillRenderParams {
                is_recording: false,
                ..p_rec
            };
            render_morphing_pill_bgra(&p_rec, &mut bgra_rec);
            render_morphing_pill_bgra(&p_idle, &mut bgra_idle);

            let diff_px = bgra_rec
                .as_chunks::<4>()
                .0
                .iter()
                .zip(bgra_idle.as_chunks::<4>().0.iter())
                .filter(|(a, b)| {
                    a[3] > 20
                        && (a[0].abs_diff(b[0]) > 25
                            || a[1].abs_diff(b[1]) > 25
                            || a[2].abs_diff(b[2]) > 25)
                })
                .count();
            assert!(
                diff_px > 120,
                "Waveform disappeared at w={w}, scale={scale} (only {diff_px} differing pixels)"
            );
        }
    }

    #[test]
    fn toast_contrast_high_on_both_white_and_black_backdrops() {
        let w = 260usize;
        let h = 92usize;
        let bins = [0.0f32; 16];

        let make_backdrop = |val: u8, mean_luma: f32| crate::pill_capture::BackdropCrop {
            origin_x: 0,
            origin_y: 0,
            width: w as u32,
            height: h as u32,
            rgba: vec![val; w * h * 4],
            mean_luma,
        };

        let rel_luma = |r: f32, g: f32, b: f32| 0.2126 * r + 0.7152 * g + 0.0722 * b;

        for (is_dark_bg, bg_val, mean_luma) in [(false, 255u8, 1.0f32), (true, 0u8, 0.0f32)] {
            let crop = make_backdrop(bg_val, mean_luma);
            for is_error in [false, true] {
                let mut out = vec![0u8; w * h * 4];
                let p = PillRenderParams {
                    w,
                    h,
                    win_x: 0,
                    win_y: 0,
                    t: 0.5,
                    style: OverlayStyle::Pill,
                    body_w: 220.0,
                    body_h: 34.0,
                    center_y: h as f32 * 0.5,
                    neck_k: 0.0,
                    from_top: true,
                    opacity: 1.0,
                    hover_alpha: 0.0,
                    hover_stop_hot: false,
                    hover_discard_hot: false,
                    levels: &bins,
                    rms: 0.0,
                    is_recording: false,
                    is_transcribing: false,
                    is_error_toast: is_error,
                    backdrop: Some(&crop),
                };
                render_morphing_pill_bgra(&p, &mut out);
                let center_idx = ((h / 2) * w + (w / 2)) * 4;
                let bg_luma = rel_luma(
                    out[center_idx + 2] as f32 / 255.0,
                    out[center_idx + 1] as f32 / 255.0,
                    out[center_idx] as f32 / 255.0,
                );
                let (tr, tg, tb) = toast_text_rgb(is_dark_bg, is_error);
                let fg_luma = rel_luma(tr, tg, tb);
                let diff = (fg_luma - bg_luma).abs();
                assert!(
                    diff >= 0.58,
                    "Low toast contrast (is_dark_bg={is_dark_bg}, is_error={is_error}): fg={fg_luma:.2}, bg={bg_luma:.2}"
                );
            }
        }
    }
}
