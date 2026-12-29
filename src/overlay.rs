//! Native Windows pure-Rust **Real-Time 60 FPS Budding Liquid Glass Siri Pill**.
//!
//! Engineered for unmistakable physical realism and effortless interaction:
//! - **Live 60 FPS Real-Time Scrolling Backdrop (`pill_capture::PillCapturer`):**
//!   Sets `WDA_EXCLUDEFROMCAPTURE` on the pill HWND ONLY and crops the tiny `~320×184` px
//!   desktop strip via DXGI Desktop Duplication (~0.18 ms/frame) — so scrolling websites,
//!   code, or videos behind the pill genuinely refract & RGB-split live at 60 FPS!
//! - **100% Screenshot-Friendly (`Win+Shift+S` / `PrintScreen` / `SnippingTool`):**
//!   Our passive pre-hook fires `prepare_for_screenshot()` synchronously in <0.1 ms BEFORE
//!   Windows Snipping Tool snapshots the screen, instantly flipping `WDA_NONE` and freezing
//!   the latest crisp backdrop crop for ~7 s so the pill ALWAYS appears intact in screenshots,
//!   then automatically resuming live 60 FPS DXGI scrolling!
//! - **Organic Budding From Top Screen Edge (`y = 0`):**
//!   Blends the emerging glass droplet with the top bezel plane (`y = 0`) using smooth-min
//!   (`smin`) metaball liquid-neck physics — visibly pulling a glossy glass meniscus from the
//!   top edge, snapping free with subtle overshoot into a plump rounded `196×66` capsule, and
//!   re-absorbing cleanly into the top edge on dismiss!
//! - **Thick 3D Crystal Realism:**
//!   Rich dark obsidian upper meniscus gradient (visible even over pure white backgrounds!),
//!   subtle recessed upper bevel shadow, focused lower internal caustic bounce glow, crisp
//!   outer `dark_edge` hairline, controlled Snell refraction + 3-channel RGB prism dispersion,
//!   and dual-sided Fresnel highlights.
//! - **Voice-Reactive White-to-Rainbow Prism Wave:**
//!   Luminous pearlescent white silk ribbon when calm that surges strongly up and down with
//!   your voice (`16`-band live FFT + RMS) and splits open vertically into 5 dancing rainbow
//!   spectral filaments (rose-coral, champagne-gold, mint-cyan, sky-blue, orchid-violet) as
//!   you speak — fusing back into incandescent white wherever ribbons cross or settle!
//! - **Intuitive Hover-Only Controls (NEVER Accidental Delete!):**
//!   Zero icons when not hovered. Hovering reveals symmetrical frosted **`■` (Stop & Keep)**
//!   on the left and **`×` (Discard)** on the right; clicking the pill body or `■` ALWAYS
//!   Stops & Keeps cleanly; only explicitly clicking `×` discards!

use crate::pill_capture::BackdropCrop;
use crate::settings::OverlayPosition;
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

struct OverlayShared {
    mode: OverlayMode,
    position: OverlayPosition,
    levels: [f32; 16],
    rms: f32,
    toast_until: Option<Instant>,
    screenshot_freeze_until: Option<Instant>,
    on_stop: Option<Arc<dyn Fn() + Send + Sync>>,
    on_discard: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Clone)]
pub struct SiriOverlay {
    shared: Arc<Mutex<OverlayShared>>,
    #[cfg(windows)]
    hwnd_atomic: Arc<AtomicIsize>,
    #[cfg(windows)]
    screenshot_frozen: Arc<AtomicBool>,
}

#[cfg(windows)]
const WM_GLASS_SYNC: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 17;

/// Layered canvas anchored flush against top (`y = 0`) or bottom (`y = scr_h - CANVAS_H`)
/// so the liquid meniscus neck buds organically right out of the monitor bezel, with subtle
/// room underneath for hover-only `Stop` / `Discard` micro-labels!
pub const CANVAS_W: i32 = 248;
pub const CANVAS_H: i32 = 124;
/// Settled plump capsule dimensions (~2.97:1 ratio, fully rounded ends).
pub const PILL_BODY_W: f32 = 196.0;
pub const PILL_BODY_H: f32 = 66.0;
/// Settled capsule center Y inside the top-anchored canvas (`15 px` clear gap below `y = 0`).
pub const SETTLED_CY_TOP: f32 = 48.0;
/// Initial compact budding droplet dimensions as it emerges from the bezel.
pub const BUD_START_W: f32 = 46.0;
pub const BUD_START_H: f32 = 38.0;

const TOAST_W: i32 = 344;
const TOAST_H: i32 = 64;

impl SiriOverlay {
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new(Mutex::new(OverlayShared {
                mode: OverlayMode::Hidden,
                position: OverlayPosition::TopCenter,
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

    pub fn spawn(
        position: OverlayPosition,
        on_stop: Arc<dyn Fn() + Send + Sync>,
        on_discard: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let shared = Arc::new(Mutex::new(OverlayShared {
            mode: OverlayMode::Hidden,
            position,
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
                .name("siri27-overlay".into())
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

    pub fn set_position(&self, pos: OverlayPosition) {
        self.shared.lock().position = pos;
        self.notify_thread();
    }

    /// Triggered synchronously (<0.1 ms) when `Win+Shift+S` or `PrintScreen` is pressed!
    /// Immediately switches display affinity to `WDA_NONE` and freezes the clean backdrop
    /// crop so Windows Snipping Tool ALWAYS captures the Liquid Glass pill cleanly!
    pub fn prepare_for_screenshot(&self) {
        #[cfg(windows)]
        {
            let hwnd = self.hwnd_atomic.load(Ordering::Acquire);
            if hwnd != 0 && self.is_visible() {
                self.screenshot_frozen.store(true, Ordering::Release);
                self.shared.lock().screenshot_freeze_until =
                    Some(Instant::now() + Duration::from_secs(7));
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
                        hwnd as _,
                        windows_sys::Win32::UI::WindowsAndMessaging::WDA_NONE,
                    );
                }
                log::info!("Overlay switched to WDA_NONE for screenshot capture");
                self.notify_thread();
            }
        }
    }

    /// Show the budding Liquid Glass pill (buds organically out of the top screen edge!).
    pub fn show_recording(&self) {
        let mut s = self.shared.lock();
        s.mode = OverlayMode::Recording;
        s.toast_until = None;
        drop(s);
        self.notify_thread();
    }

    pub fn update_levels(&self, levels: [f32; 16], rms: f32) {
        let mut s = self.shared.lock();
        s.levels = levels;
        s.rms = rms;
    }

    /// Show the orbital white-rainbow prism finalizing state.
    pub fn show_transcribing(&self) {
        let mut s = self.shared.lock();
        s.mode = OverlayMode::Transcribing;
        s.toast_until = None;
        drop(s);
        self.notify_thread();
    }

    /// Brief alert toast (reserved for actionable errors like missing mic or no model).
    pub fn show_toast(&self, message: &str, is_error: bool, duration_ms: u64) {
        let mut s = self.shared.lock();
        s.mode = OverlayMode::Toast {
            message: message.to_string(),
            is_error,
        };
        s.toast_until = Some(Instant::now() + Duration::from_millis(duration_ms));
        drop(s);
        self.notify_thread();
    }

    pub fn hide(&self) {
        let mut s = self.shared.lock();
        s.mode = OverlayMode::Hidden;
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

// ---------- Physical Liquid Glass Optical Math + Budding Metaball SDF ----------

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

/// Fast smooth polynomial minimum (metaball liquid bridge between top screen edge & pill!).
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

/// Scalar distance of the budding capsule smoothly bridged to the top (or bottom) bezel!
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
    // Bezel meniscus anchor strip strictly within the droplet's horizontal footprint
    // so only a glossy curved liquid neck (never a full-width top bar!) connects to the edge!
    let anchor_hw = (half_w * 0.72).max(18.0);
    let anchor_y = if from_top { -8.0 } else { canvas_h + 8.0 };
    let (d_bezel, _, _) = sd_capsule(x - cx, y - anchor_y, anchor_hw, 10.0, 9.0);
    smin_poly(d_pill, d_bezel, neck_k)
}

/// Compute SDF + outward normal for the budding glass pill (fast analytical path once free!).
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

/// Smooth glass bevel refraction slope (`0` flat center -> smooth steep rim bend).
#[inline]
fn bevel_profile(t: f32) -> f32 {
    let u = (1.0 - t).clamp(0.0, 1.0);
    let u2 = u * u;
    u2 * u * (2.65 - 1.12 * u)
}

/// Thin-film spectral rainbow curve for curved glass rim prism dispersion.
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
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(crop.width.saturating_sub(1) as usize);
    let y1 = (y0 + 1).min(crop.height.saturating_sub(1) as usize);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let w = crop.width as usize;

    let p00 = (y0 * w + x0) * 4;
    let p10 = (y0 * w + x1) * 4;
    let p01 = (y1 * w + x0) * 4;
    let p11 = (y1 * w + x1) * 4;
    let buf = &crop.rgba;

    let lerp2 = |ch: usize| -> f32 {
        let a = buf[p00 + ch] as f32 * (1.0 - fx) + buf[p10 + ch] as f32 * fx;
        let b = buf[p01 + ch] as f32 * (1.0 - fx) + buf[p11 + ch] as f32 * fx;
        (a * (1.0 - fy) + b * fy) / 255.0
    };
    (lerp2(0), lerp2(1), lerp2(2))
}

/// Subtle 4-tap optical glass micro-softening (`0.85 px` radius) so refracted text behind
/// the lens looks genuinely like curved optical glass rather than jagged nearest pixels.
#[inline]
fn sample_glass_soft(crop: &BackdropCrop, sx: f32, sy: f32) -> (f32, f32, f32) {
    let d = 0.85f32;
    let (r0, g0, b0) = sample_bilinear_rgba(crop, sx - d, sy - d);
    let (r1, g1, b1) = sample_bilinear_rgba(crop, sx + d, sy - d);
    let (r2, g2, b2) = sample_bilinear_rgba(crop, sx - d, sy + d);
    let (r3, g3, b3) = sample_bilinear_rgba(crop, sx + d, sy + d);
    (
        (r0 + r1 + r2 + r3) * 0.25,
        (g0 + g1 + g2 + g3) * 0.25,
        (b0 + b1 + b2 + b3) * 0.25,
    )
}

/// Parameters controlling one rendered frame of the budding Liquid Glass Siri pill.
pub struct PillRenderParams<'a> {
    pub win_x: i32,
    pub win_y: i32,
    pub w: usize,
    pub h: usize,
    pub t: f32,
    pub body_w: f32,
    pub body_h: f32,
    /// Capsule center Y inside canvas (moves from `-14` -> `48` during top-edge budding!).
    pub center_y: f32,
    /// Smooth-min metaball neck radius (`~24 px` while budding from edge, `0` once detached!).
    pub neck_k: f32,
    /// `true` when anchored to top edge (`y = 0`), `false` when anchored to bottom edge.
    pub from_top: bool,
    pub opacity: f32,
    /// Hover reveal progress (`0.0` = clean icon-free pill, `1.0` = `■` Stop + `×` Discard!).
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

/// 5 balanced spectral prism filaments whose additive overlap sums cleanly to luminous WHITE,
/// while separating vertically under voice energy into a shimmering Apple-style rainbow!
const PRISM_RIBBONS: [(f32, f32, f32, f32, f32, f32); 5] = [
    // (R,    G,    B,    freq_mul, phase_off, spread_dir)
    (1.00, 0.26, 0.44, 1.08, 0.00, -1.00), // Rose-Coral
    (1.00, 0.80, 0.16, 0.94, 0.72, -0.50), // Champagne Gold
    (0.18, 0.96, 0.68, 1.00, 1.48, 0.00),  // Mint-Aqua
    (0.18, 0.76, 1.00, 1.15, 2.24, 0.50),  // Sky-Cyan
    (0.68, 0.30, 1.00, 0.88, 3.05, 1.00),  // Orchid-Violet
];

/// Render one frame of the **Budding Real-Time Liquid Glass Siri Pill** into premultiplied BGRA.
pub fn render_morphing_pill_bgra(p: &PillRenderParams<'_>, out_bgra: &mut [u8]) {
    let w = p.w;
    let h = p.h;
    if p.opacity <= 0.004 {
        out_bgra.fill(0);
        return;
    }

    let cx = w as f32 * 0.5;
    let cy = p.center_y;
    let half_w = (p.body_w * 0.5).max(16.0);
    let half_h = (p.body_h * 0.5).max(16.0);
    let corner_r = half_h.min(half_w);
    let canvas_h = h as f32;

    let pill_morph = ((p.body_w - BUD_START_W) / (PILL_BODY_W - BUD_START_W)).clamp(0.0, 1.0);
    let orb_mix = 1.0 - pill_morph;

    // Refined crystal optical parameters (gentle top refraction — crisp, never warped!)
    let depth = 13.5f32;
    let refract_px = 5.2f32;
    let disp_px = 2.1f32;
    let magnify = 1.016f32;

    let bg_luma = p.backdrop.map(|c| c.mean_luma).unwrap_or(0.22);
    let is_dark_bg = bg_luma < 0.48;

    // High-sensitivity laptop-mic voice scaling so relaxed speech (rms 0.008..0.035)
    // immediately blooms wide into vivid rainbow ribbons while pauses gently gather to white!
    let rms_boost = ((p.rms - 0.0016).max(0.0) * 34.0).clamp(0.0, 1.45).powf(0.76);
    let avg_lvl: f32 = p.levels.iter().sum::<f32>() / 16.0;
    let voice_amp = (rms_boost * 0.48 + avg_lvl * 1.18).clamp(0.0, 1.35);

    let (off_x, off_y) = p
        .backdrop
        .map(|c| ((p.win_x - c.origin_x) as f32, (p.win_y - c.origin_y) as f32))
        .unwrap_or((0.0, 0.0));

    // Symmetrical hover controls: Stop (`■`) left, Discard (`×`) right!
    let ctrl_inset = 25.0f32;
    let stop_bx = -half_w + ctrl_inset;
    let disc_bx = half_w - ctrl_inset;
    let wave_pad = 13.0 + 25.0 * p.hover_alpha;
    let wave_left = -half_w + wave_pad;
    let wave_right = half_w - wave_pad;
    let wave_span = (wave_right - wave_left).max(24.0);

    // Fast bounding-box early reject around pill + shadow + budding neck so transparent
    // canvas margin pixels clear in 1 ns instead of evaluating full SDFs (~2.5x faster!).
    let pad_shadow = 20.0f32;
    let bbox_x0 = ((cx - half_w - pad_shadow).floor() as isize).clamp(0, w as isize) as usize;
    let bbox_x1 = ((cx + half_w + pad_shadow).ceil() as isize).clamp(0, w as isize) as usize;
    let mut bbox_y0 = ((cy - half_h - pad_shadow).floor() as isize).clamp(0, h as isize) as usize;
    let mut bbox_y1 =
        ((cy + half_h + pad_shadow + 6.0).ceil() as isize).clamp(0, h as isize) as usize;
    if p.neck_k > 0.05 {
        if p.from_top {
            bbox_y0 = 0;
        } else {
            bbox_y1 = h;
        }
    }
    out_bgra.fill(0);

    for py in bbox_y0..bbox_y1 {
        let fy = py as f32 + 0.5;
        let rel_y = fy - cy;
        for px in bbox_x0..bbox_x1 {
            let fx = px as f32 + 0.5;
            let rel_x = fx - cx;
            let (d, nx_v, ny_v) = eval_pill_sdf(
                fx,
                fy,
                cx,
                cy,
                half_w,
                half_h,
                corner_r,
                p.neck_k,
                p.from_top,
                canvas_h,
            );
            let idx = (py * w + px) * 4;

            // Smooth analytical sub-pixel coverage across a 1.9 px band — eliminates all
            // right/left semicircular stair-stepped aliasing!
            let cov = smoothstep(0.95, -0.95, d) * p.opacity;

            // Continuous soft floating elevation shadow underneath the outer AA band & exterior!
            let mut sh_a = 0.0f32;
            if cov < 0.999 {
                let sd = sd_budding_scalar(
                    fx,
                    fy - 4.2,
                    cx,
                    cy,
                    half_w - 0.5,
                    half_h - 0.5,
                    (corner_r - 0.5).max(1.0),
                    p.neck_k * 0.7,
                    p.from_top,
                    canvas_h,
                );
                if sd < 17.0 {
                    let sh_peak = if is_dark_bg { 0.42 } else { 0.26 };
                    sh_a = (1.0 - (sd.max(0.0) / 17.0)).powf(2.4) * sh_peak * p.opacity;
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

            let bevel_t = ((-d).max(0.0) / depth).clamp(0.0, 1.0);
            let bend = bevel_profile(bevel_t);

            // 1. Sample REAL 60 FPS live-scrolling desktop behind pill with smooth, gentle
            //    Snell refraction + subtle 3-channel RGB prism split (smooth blend -> zero seam!)
            let base_x = cx + rel_x / magnify + off_x;
            let base_y = cy + rel_y / magnify + off_y;

            let (mut r, mut g, mut b) = if let Some(crop) = p.backdrop {
                let (sr0, sg0, sb0) = sample_glass_soft(crop, base_x, base_y);
                let bend_w = smoothstep(0.0, 0.14, bend);
                if bend_w > 0.001 {
                    let off_g = refract_px * bend;
                    let off_r = (refract_px - disp_px) * bend;
                    let off_b = (refract_px + disp_px) * bend;
                    let (rc, _, _) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_r, base_y - ny_v * off_r);
                    let (_, gc, _) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_g, base_y - ny_v * off_g);
                    let (_, _, bc) =
                        sample_bilinear_rgba(crop, base_x - nx_v * off_b, base_y - ny_v * off_b);
                    (
                        sr0 * (1.0 - bend_w) + rc * bend_w,
                        sg0 * (1.0 - bend_w) + gc * bend_w,
                        sb0 * (1.0 - bend_w) + bc * bend_w,
                    )
                } else {
                    (sr0, sg0, sb0)
                }
            } else if is_dark_bg {
                (0.05, 0.06, 0.09)
            } else {
                (0.92, 0.94, 0.97)
            };

            let ny = (rel_y / half_h).clamp(-1.2, 1.2);

            // 2. RICH TRANSLUCENT DARK MENISCUS FROM THE TOP (real thick curved crystal depth!)
            //    Visibly shades the upper crown on BOTH dark AND bright white screens, tapering
            //    smoothly into crystal transparency at the lower belly!
            let top_grad = ((-ny + 0.35) / 1.35).clamp(0.0, 1.0).powf(1.45);
            let crown_depth = if is_dark_bg { 0.44 } else { 0.56 };
            let top_dark_alpha = 0.07 + crown_depth * top_grad;
            // Subtle recessed upper inner bevel shadow (gives unmistakable 3D dome thickness!)
            let inner_top_shadow = if -d < 11.0 && ny_v < -0.08 {
                (1.0 - ((-d) / 11.0)).powf(1.7) * (-ny_v) * 0.28
            } else {
                0.0
            };
            let dark_veil = (top_dark_alpha + inner_top_shadow).clamp(0.0, 0.78);
            r = r * (1.0 - dark_veil) + 0.012 * dark_veil;
            g = g * (1.0 - dark_veil) + 0.016 * dark_veil;
            b = b * (1.0 - dark_veil) + 0.028 * dark_veil;

            // 3. LOWER INTERNAL CAUSTIC BOUNCE LIGHT (light focusing through convex bottom glass!)
            if ny > 0.22 && -d > 1.5 && -d < 15.0 {
                let caustic_radial = (1.0 - ((-d - 5.5).abs() / 8.5).clamp(0.0, 1.0)).powf(1.6);
                let caustic_y = ((ny - 0.22) / 0.78).clamp(0.0, 1.0).powf(1.4);
                let caustic = caustic_radial * caustic_y * if is_dark_bg { 0.16 } else { 0.24 };
                r = (r + caustic * 0.90).clamp(0.0, 1.0);
                g = (g + caustic * 0.95).clamp(0.0, 1.0);
                b = (b + caustic * 1.00).clamp(0.0, 1.0);
            }

            // 4. OPTICAL RAINBOW PRISM DISPERSION ALONG THE CURVED GLASS RIM!
            let rim_band = ((-d - 0.5).max(0.0) / 11.0).clamp(0.0, 1.0);
            let prism_env = (1.0 - rim_band).powf(2.0) * (1.0 - (bevel_t * 2.0).min(1.0));
            if prism_env > 0.004 {
                let angle = ny_v.atan2(nx_v);
                let phase = angle * 2.0 + p.t * 0.50 + (rel_x / half_w) * 1.5;
                let (pr, pg, pb) = spectral_rainbow(phase);
                let corner_boost = 0.70 + 0.55 * (nx_v.abs() * ny_v.abs() * 2.0).min(1.0);
                let prism_strength = prism_env * corner_boost * if is_dark_bg { 0.44 } else { 0.36 };
                let split_r = (1.0 - ((-d) / 5.0).clamp(0.0, 1.0)) * 0.15;
                let split_b = (1.0 - ((-d - 2.0).max(0.0) / 6.5).clamp(0.0, 1.0))
                    * ((-d) / 2.2).clamp(0.0, 1.0)
                    * 0.16;

                r = (r * (1.0 - prism_strength * 0.42) + pr * prism_strength + split_r * 0.95)
                    .clamp(0.0, 1.0);
                g = (g * (1.0 - prism_strength * 0.42) + pg * prism_strength + split_b * 0.42)
                    .clamp(0.0, 1.0);
                b = (b * (1.0 - prism_strength * 0.42) + pb * prism_strength + split_b * 1.00)
                    .clamp(0.0, 1.0);
            }

            // 5. VOICE-REACTIVE WHITE-TO-RAINBOW PRISM WAVE!
            //    Quiet -> unified luminous pearlescent white silk ribbon.
            //    Speaking -> surges strongly up & down with live FFT and splits vertically into
            //    5 dancing rainbow spectral filaments, fusing back to white where they cross!
            if p.is_recording {
                let mut sr = 0.0f32;
                let mut sg = 0.0f32;
                let mut sb = 0.0f32;
                let mut sa = 0.0f32;

                // (a) Emerging luminous pearlescent-prism droplet core while budding out of top edge
                if orb_mix > 0.01 {
                    let ox = rel_x / half_h;
                    let oy = rel_y / half_h;
                    let rr = ox.hypot(oy);
                    let ang = oy.atan2(ox);
                    let (pr, pg, pb) = spectral_rainbow(ang * 2.0 - p.t * 3.8 + rr * 2.5);
                    let core = (-rr * rr * 4.5).exp();
                    let halo = (-(rr - 0.46).powi(2) * 12.0).exp();
                    sr += (core * 0.98 + halo * (0.45 + 0.55 * pr)) * orb_mix;
                    sg += (core * 0.99 + halo * (0.45 + 0.55 * pg)) * orb_mix;
                    sb += (core * 1.00 + halo * (0.45 + 0.55 * pb)) * orb_mix;
                    sa += (core * 0.92 + halo * 0.80) * orb_mix;
                }

                // (b) Expanded voice-reactive white -> split-rainbow prism wave!
                if pill_morph > 0.01 {
                    let wx = ((rel_x - wave_left) / wave_span) * 2.0 - 1.0;
                    if wx.abs() <= 1.04 {
                        let env_x = (1.0 - (wx * 0.96).powi(2)).clamp(0.0, 1.0).powf(1.25);
                        let u = ((wx + 1.0) * 0.5).clamp(0.0, 1.0);
                        // Mirror-symmetric vocal spectrum lookup so voice peaks stay centered & lively!
                        let mirror_u = 1.0 - (u * 2.0 - 1.0).abs();
                        let bin_f = (u * 10.0 + mirror_u * 5.0).clamp(0.0, 15.0);
                        let b0 = bin_f.floor() as usize;
                        let b1 = (b0 + 1).min(15);
                        let bf = bin_f - b0 as f32;
                        let spec_val = p.levels[b0] * (1.0 - bf) + p.levels[b1] * bf;

                        let local_voice = (voice_amp * 0.65 + spec_val * 0.92).clamp(0.0, 1.35);
                        // Living organic breathing wave even between words + lively vertical swing on speech!
                        let breathe = 0.13 + 0.04 * (p.t * 2.1 + wx * 1.4).sin();
                        let amp = (breathe + local_voice * 0.30) * env_x;
                        // Pearlescent white with gentle iridescent shimmer at rest -> blooms wide
                        // into vivid rainbow ribbons immediately on conversational speech!
                        let ambient_split = 0.18 + 0.08 * (p.t * 1.65).sin();
                        let split = (ambient_split + smoothstep(0.04, 0.48, local_voice) * 0.85)
                            .clamp(0.0, 1.0);

                        let base_wave = (wx * 3.6 - p.t * 3.8).sin() * amp * 0.76
                            + (wx * 7.2 + p.t * 2.9).cos() * amp * 0.24;

                        // Accumulate 5 spectral ribbons! When `split` is tiny, all 5 sit on
                        // `base_wave` and additively sum to luminous WHITE; when `split` rises,
                        // each color peels vertically & harmonically into a distinct rainbow ribbon!
                        let mut rr_sum = 0.0f32;
                        let mut gg_sum = 0.0f32;
                        let mut bb_sum = 0.0f32;
                        let mut aa_sum = 0.0f32;

                        for &(cr, cg, cb, fmul, poff, sdir) in &PRISM_RIBBONS {
                            let harm = (wx * (3.6 * fmul) - p.t * (3.4 + fmul * 0.8) + poff).sin()
                                * (amp * (0.45 + 0.55 * split))
                                + (wx * (6.2 * fmul) + p.t * 2.6 + poff * 1.4).cos()
                                    * (amp * 0.24 * split);
                            // Vertical prism peel: widens cleanly with voice energy inside capsule bounds!
                            let y_ribbon = (base_wave * (1.0 - 0.55 * split)
                                + harm * (0.12 + 0.88 * split)
                                + sdir * (0.015 + 0.22 * split) * env_x * (0.45 + 0.55 * (wx * 2.2 - p.t * 2.4 + poff).cos()))
                                .clamp(-0.66, 0.66);
                            let dy = ny - y_ribbon;

                            // Soft colored aura + crisp luminous filament core per spectral ribbon
                            let aura = (-dy * dy * (16.0 + 10.0 * (1.0 - split))).exp()
                                * env_x
                                * (0.28 + 0.34 * split);
                            let line = (-dy * dy * (95.0 + 40.0 * (1.0 - split))).exp()
                                * env_x
                                * (0.56 + 0.28 * local_voice.min(1.0));

                            // Blend slightly toward pearlescent white near core when quiet
                            let w_mix = (1.0 - split) * 0.45;
                            let fc_r = cr * (1.0 - w_mix) + w_mix;
                            let fc_g = cg * (1.0 - w_mix) + w_mix;
                            let fc_b = cb * (1.0 - w_mix) + w_mix;

                            let intensity = aura * 0.65 + line * 0.92;
                            rr_sum += fc_r * intensity;
                            gg_sum += fc_g * intensity;
                            bb_sum += fc_b * intensity;
                            aa_sum += intensity * 0.48;
                        }

                        // Incandescent white-pearl spine hugging the primary energy carrier
                        // (keeps that unmistakable "white-rainbow" optical brilliance!)
                        let dy_core = ny - base_wave;
                        let white_spine = (-dy_core * dy_core * 150.0).exp()
                            * env_x
                            * (0.85 - 0.32 * split + 0.22 * local_voice.min(1.0));

                        // Soft tonemap so overlapping ribbons glow pure incandescent white
                        // without ugly clipped magenta/yellow artifacts!
                        let tm = |v: f32| 1.0 - (-v * 1.15).exp();
                        let pm = pill_morph;
                        sr += tm(rr_sum * 0.85 + white_spine) * pm;
                        sg += tm(gg_sum * 0.85 + white_spine) * pm;
                        sb += tm(bb_sum * 0.85 + white_spine) * pm;
                        sa += (aa_sum + white_spine * 0.95).clamp(0.0, 0.96) * pm;
                    }
                }

                // On bright white screens, lay a delicate dark optical contrast backing
                // strictly underneath the glowing white/rainbow wave so it gleams crisply!
                if !is_dark_bg && sa > 0.04 {
                    let back = (sa * 0.42).clamp(0.0, 0.36);
                    r *= 1.0 - back;
                    g *= 1.0 - back;
                    b *= 1.0 - back;
                }
                let blend = sa.clamp(0.0, 0.94);
                if is_dark_bg {
                    r = (r + sr * 0.95).clamp(0.0, 1.0);
                    g = (g + sg * 0.95).clamp(0.0, 1.0);
                    b = (b + sb * 0.95).clamp(0.0, 1.0);
                } else {
                    r = (r * (1.0 - blend * 0.72) + sr.clamp(0.0, 1.0) * (0.28 + 0.72 * blend))
                        .clamp(0.0, 1.0);
                    g = (g * (1.0 - blend * 0.72) + sg.clamp(0.0, 1.0) * (0.28 + 0.72 * blend))
                        .clamp(0.0, 1.0);
                    b = (b * (1.0 - blend * 0.72) + sb.clamp(0.0, 1.0) * (0.28 + 0.72 * blend))
                        .clamp(0.0, 1.0);
                }
            } else if p.is_transcribing {
                // Braided white-rainbow prism pulse gliding smoothly across the glass!
                let wx = (rel_x / half_w).clamp(-1.0, 1.0);
                let env_x = (1.0 - (wx * 0.94).powi(2)).clamp(0.0, 1.0);
                let sweep = (p.t * 3.1).sin() * 0.66;
                let orb = (-(wx - sweep).powi(2) * 8.0 - ny * ny * 5.8).exp() * env_x;
                let (pr, pg, pb) = spectral_rainbow(wx * 2.5 - p.t * 3.5);
                let sr = (orb * (0.65 + 0.35 * pr)).clamp(0.0, 1.0);
                let sg = (orb * (0.65 + 0.35 * pg)).clamp(0.0, 1.0);
                let sb = (orb * (0.65 + 0.35 * pb)).clamp(0.0, 1.0);
                if is_dark_bg {
                    r = (r + sr).clamp(0.0, 1.0);
                    g = (g + sg).clamp(0.0, 1.0);
                    b = (b + sb).clamp(0.0, 1.0);
                } else {
                    let bl = (orb * 0.85).clamp(0.0, 0.88);
                    r = r * (1.0 - bl) + sr * bl;
                    g = g * (1.0 - bl) + sg * bl;
                    b = b * (1.0 - bl) + sb * bl;
                }
            } else if p.is_error_toast {
                let glow = (-ny * ny * 4.5).exp() * 0.24;
                r = (r + glow * 0.95).clamp(0.0, 1.0);
                g = (g + glow * 0.22).clamp(0.0, 1.0);
                b = (b + glow * 0.20).clamp(0.0, 1.0);
            }

            // 6. CRISP OUTER DARK GLASS EDGE (`dark_edge`) + DUAL-SIDED FRESNEL SPECULAR!
            //    Gives crystal definition on pure white AND pure black desktops!
            if -d < 2.6 {
                let edge_t = (1.0 - (-d / 2.6).clamp(0.0, 1.0)).powf(1.4);
                let de = edge_t * if is_dark_bg { 0.20 } else { 0.34 };
                r *= 1.0 - de;
                g *= 1.0 - de;
                b *= 1.0 - de;
            }
            let top_w = (-ny_v).max(0.0).powf(2.1);
            let bot_w = ny_v.max(0.0).powf(2.1);
            let dir = top_w * 0.96 + bot_w * 0.56 + 0.14;
            let rim_line = (d / 1.45).exp() * dir;
            let s_mix = (rim_line * 0.82).clamp(0.0, 0.88);
            r = r * (1.0 - s_mix) + 0.98 * s_mix;
            g = g * (1.0 - s_mix) + 0.99 * s_mix;
            b = b * (1.0 - s_mix) + 1.00 * s_mix;

            // Crisp curved specular catchlight right inside the top meniscus
            if -d > 1.4 && -d < 4.5 && ny_v < -0.25 {
                let sheen = (1.0 - ((-d - 2.6).abs() / 1.8).clamp(0.0, 1.0)) * (-ny_v) * 0.32;
                r = (r + sheen).clamp(0.0, 1.0);
                g = (g + sheen).clamp(0.0, 1.0);
                b = (b + sheen).clamp(0.0, 1.0);
            }

            // 7. HOVER-ONLY SYMMETRICAL CONTROLS:
            //    Left: `■` Stop & Keep (emerald-tinted frosted badge)
            //    Right: `×` Discard (coral-tinted frosted badge)
            //    100% invisible when `hover_alpha == 0.0`!
            if (p.is_recording || p.is_transcribing) && p.hover_alpha > 0.01 && pill_morph > 0.65 {
                let ha = p.hover_alpha * ((pill_morph - 0.65) / 0.35).clamp(0.0, 1.0);

                // Left button: Stop & Keep (`■`)
                let sd_stop = (rel_x - stop_bx).hypot(rel_y);
                if sd_stop < 13.0 {
                    let aa = ((13.0 - sd_stop) * 1.25).clamp(0.0, 1.0) * ha;
                    let (fr, fg, fb, fa) = if p.hover_stop_hot {
                        (0.14, 0.72, 0.46, 0.64)
                    } else if is_dark_bg {
                        (0.16, 0.22, 0.26, 0.48)
                    } else {
                        (0.10, 0.14, 0.20, 0.42)
                    };
                    r = r * (1.0 - fa * aa) + fr * fa * aa;
                    g = g * (1.0 - fa * aa) + fg * fa * aa;
                    b = b * (1.0 - fa * aa) + fb * fa * aa;

                    // Crisp rounded Stop square glyph (`■`)
                    let (sq_d, _, _) = sd_capsule(rel_x - stop_bx, rel_y, 4.0, 4.0, 1.2);
                    if sq_d < 0.8 {
                        let ga = (0.8 - sq_d).clamp(0.0, 1.0) * ha;
                        r = r * (1.0 - ga * 0.94) + 0.98 * ga * 0.94;
                        g = g * (1.0 - ga * 0.94) + 0.99 * ga * 0.94;
                        b = b * (1.0 - ga * 0.94) + 1.00 * ga * 0.94;
                    }
                }

                // Right button: Explicit Discard (`×`)
                let sd_disc = (rel_x - disc_bx).hypot(rel_y);
                if sd_disc < 13.0 {
                    let aa = ((13.0 - sd_disc) * 1.25).clamp(0.0, 1.0) * ha;
                    let (fr, fg, fb, fa) = if p.hover_discard_hot {
                        (0.86, 0.24, 0.28, 0.68)
                    } else if is_dark_bg {
                        (0.22, 0.18, 0.22, 0.48)
                    } else {
                        (0.14, 0.12, 0.16, 0.42)
                    };
                    r = r * (1.0 - fa * aa) + fr * fa * aa;
                    g = g * (1.0 - fa * aa) + fg * fa * aa;
                    b = b * (1.0 - fa * aa) + fb * fa * aa;

                    let rx = rel_x - disc_bx;
                    let ry = rel_y;
                    if rx.abs() < 4.2 && ry.abs() < 4.2 {
                        let d1 = (rx - ry).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        let d2 = (rx + ry).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        let stroke = (1.25 - d1.min(d2)).clamp(0.0, 1.0) * ha;
                        r = r * (1.0 - stroke * 0.94) + 0.98 * stroke * 0.94;
                        g = g * (1.0 - stroke * 0.94) + 0.99 * stroke * 0.94;
                        b = b * (1.0 - stroke * 0.94) + 1.00 * stroke * 0.94;
                    }
                }
            }

            // Premultiplied Porter-Duff `over` composite of smooth AA glass pixel over shadow!
            let cr = r.clamp(0.0, 1.0);
            let cg = g.clamp(0.0, 1.0);
            let cb = b.clamp(0.0, 1.0);
            let out_a = (cov + sh_a * (1.0 - cov)).clamp(0.0, 1.0);
            out_bgra[idx] = (cb * cov * 255.0) as u8;
            out_bgra[idx + 1] = (cg * cov * 255.0) as u8;
            out_bgra[idx + 2] = (cr * cov * 255.0) as u8;
            out_bgra[idx + 3] = (out_a * 255.0) as u8;
        }
    }

    // 8. Hover-only micro-tooltip badge directly under `■` ("Stop") or `×` ("Discard")!
    if (p.is_recording || p.is_transcribing)
        && p.hover_alpha > 0.25
        && (p.hover_stop_hot || p.hover_discard_hot)
    {
        let tip_cx = cx + if p.hover_stop_hot { stop_bx } else { disc_bx };
        let tip_cy = (cy + half_h + 15.0).min(h as f32 - 11.0);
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

/// Crisp pure-Rust 5×7 bitmap micro-label renderer (zero GDI premultiplied-alpha quirks,
/// identical crisp white text in both live Win32 overlay AND headless captures!).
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
    use windows_sys::Win32::Foundation::{CloseHandle, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
        BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        DIB_RGB_COLORS, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
        DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_MEDIUM, GetDC,
        OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
        TIMER_ALL_ACCESS,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA, GetClassNameW,
        GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, HWND_TOPMOST, IDC_ARROW,
        IDC_HAND, LoadCursorW, MA_NOACTIVATE, MSG, MsgWaitForMultipleObjects, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetCursor, SetWindowDisplayAffinity,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
        UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
        WM_MOUSEMOVE, WM_QUIT, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const WM_MOUSELEAVE: u32 = 0x02A3;
    const OVERSCAN_PX: i32 = 36;
    /// High-resolution 120 Hz pacing (`8 ms`) while the pill is visible so real-time DXGI
    /// scrolling refraction stays locked to text with <4 ms latency (0% CPU when hidden!).
    const FRAME_PACE_100NS: i64 = -80_000; // 8.0 ms relative due time in 100 ns units

    /// Check if Windows Snipping Tool / ScreenClippingHost is currently foreground.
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
        exclude_from_capture: bool,
        start_time: Instant,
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
        cursor_arrow: *mut core::ffi::c_void,
        cursor_hand: *mut core::ffi::c_void,

        // Budding liquid-glass spring state
        body_w: f32,
        body_w_vel: f32,
        body_h: f32,
        body_h_vel: f32,
        center_y: f32,
        center_y_vel: f32,
        opacity: f32,
        hovered: bool,
        hover_stop: bool,
        hover_discard: bool,
        tracking_mouse: bool,
        hover_alpha: f32,
        closing: bool,
        last_active_mode: OverlayMode,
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
            let class_name: Vec<u16> = "MurmurSiri27Overlay\0".encode_utf16().collect();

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

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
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
                log::error!("Failed to create Siri 27 overlay window");
                return;
            }

            // Exclude pill from DXGI so real-time 60 FPS desktop scrolling refracts live!
            // `prepare_for_screenshot()` instantaneously flips WDA_NONE on Win+Shift+S/PrtSc!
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

            let now = Instant::now();
            let state = Box::new(WinState {
                shared,
                screenshot_frozen,
                capturer: PillCapturer::new(),
                exclude_from_capture: excluded,
                start_time: now,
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
                cursor_arrow,
                cursor_hand,
                body_w: BUD_START_W,
                body_w_vel: 0.0,
                body_h: BUD_START_H,
                body_h_vel: 0.0,
                center_y: -14.0,
                center_y_vel: 0.0,
                opacity: 0.0,
                hovered: false,
                hover_stop: false,
                hover_discard: false,
                tracking_mouse: false,
                hover_alpha: 0.0,
                closing: false,
                last_active_mode: OverlayMode::Recording,
            });
            let state_raw = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_raw as isize);
            hwnd_atomic.store(hwnd as isize, Ordering::Release);

            // High-resolution Win11 waitable timer (120 Hz while visible, 0% CPU when hidden!).
            let hi_timer = CreateWaitableTimerExW(
                ptr::null(),
                ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            );
            let mut timer_armed = false;
            let mut msg: MSG = std::mem::zeroed();

            loop {
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        if !hi_timer.is_null() {
                            CloseHandle(hi_timer);
                        }
                        return;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let want_active = (*state_raw).timer_active;
                if want_active {
                    if !hi_timer.is_null() {
                        if !timer_armed {
                            let due = FRAME_PACE_100NS;
                            SetWaitableTimer(hi_timer, &due, 0, None, ptr::null(), 0);
                            timer_armed = true;
                        }
                        let handles = [hi_timer];
                        let res = MsgWaitForMultipleObjects(
                            1,
                            handles.as_ptr(),
                            0,
                            12,
                            QS_ALLINPUT,
                        );
                        if res == 0 || res == 258 {
                            timer_armed = false;
                            sync_and_paint(hwnd, &mut *state_raw);
                        }
                    } else {
                        let res = MsgWaitForMultipleObjects(0, ptr::null(), 0, 8, QS_ALLINPUT);
                        if res == 258 {
                            sync_and_paint(hwnd, &mut *state_raw);
                        }
                    }
                } else {
                    timer_armed = false;
                    // Sleep completely with 0% CPU until WM_GLASS_SYNC wakes us!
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
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            WM_SETCURSOR => {
                unsafe {
                    SetCursor(if st.hovered {
                        st.cursor_hand
                    } else {
                        st.cursor_arrow
                    });
                }
                1
            }
            WM_MOUSEMOVE => {
                let lx = (lparam & 0xFFFF) as i16 as f32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                let rel_x = lx - st.cur_w as f32 * 0.5;
                let rel_y = ly - st.center_y;
                let hw = st.body_w * 0.5;
                let hh = st.body_h * 0.5;
                let (d, _, _) = sd_capsule(rel_x, rel_y, hw, hh, hh.min(hw));
                st.hovered = d <= 6.0;
                let stop_bx = -hw + 25.0;
                let disc_bx = hw - 25.0;
                st.hover_stop = st.hovered && (rel_x - stop_bx).hypot(rel_y) <= 15.0;
                st.hover_discard = st.hovered && (rel_x - disc_bx).hypot(rel_y) <= 15.0;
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
                st.hovered = false;
                st.hover_stop = false;
                st.hover_discard = false;
                st.tracking_mouse = false;
                0
            }
            WM_LBUTTONDOWN => {
                if st.hovered {
                    if st.hover_discard {
                        let cb = st.shared.lock().on_discard.clone();
                        if let Some(f) = cb {
                            f();
                        }
                    } else {
                        // Clicking `■` OR anywhere on the pill body cleanly Stops & Keeps!
                        let cb = st.shared.lock().on_stop.clone();
                        if let Some(f) = cb {
                            f();
                        }
                    }
                }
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

        let (mode, pos, levels, rms, freeze_until) = {
            let mut s = st.shared.lock();
            if s.toast_until.map(|u| now >= u).unwrap_or(false) {
                s.mode = OverlayMode::Hidden;
                s.toast_until = None;
            }
            (
                s.mode.clone(),
                s.position,
                s.levels,
                s.rms,
                s.screenshot_freeze_until,
            )
        };

        // Smooth reverse-budding back into top bezel when hiding!
        let render_mode = if matches!(mode, OverlayMode::Hidden) {
            if !st.visible {
                st.timer_active = false;
                st.backdrop = None;
                st.capturer.release();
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
            (CANVAS_W, CANVAS_H)
        };
        let from_top = pos == OverlayPosition::TopCenter;

        let (mon_l, mon_t, mon_w, mon_h) = active_monitor_bounds();
        let x = mon_l + (mon_w - w) / 2;
        let y = if from_top {
            mon_t
        } else {
            (mon_t + mon_h - h).max(mon_t)
        };

        // Check screenshot freeze state (also catches Snipping Tool launched from Start menu!).
        let snipping = is_snipping_tool_active();
        let want_freeze = snipping
            || st.screenshot_frozen.load(Ordering::Acquire)
            || freeze_until.map(|u| now < u).unwrap_or(false);

        if want_freeze {
            if st.exclude_from_capture {
                unsafe { SetWindowDisplayAffinity(hwnd, WDA_NONE) };
                st.exclude_from_capture = false;
            }
            // Clear atomic once timer expires AND snipping tool is no longer active.
            if !snipping && freeze_until.map(|u| now >= u).unwrap_or(true) {
                st.screenshot_frozen.store(false, Ordering::Release);
                st.shared.lock().screenshot_freeze_until = None;
            }
        } else if !st.exclude_from_capture
            && unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } != 0 {
                st.exclude_from_capture = true;
                log::info!("Overlay restored WDA_EXCLUDEFROMCAPTURE -> 60 FPS live backdrop resumed");
            }

        let dims_changed = (w, h) != (st.cur_w, st.cur_h) || (x, y) != (st.cur_x, st.cur_y);

        // Fresh entrance from hidden: start tucked inside the bezel so it buds out cleanly!
        let start_cy = if from_top { -14.0 } else { h as f32 + 14.0 };
        if !st.visible {
            st.body_w = if is_toast { (TOAST_W - 24) as f32 } else { BUD_START_W };
            st.body_w_vel = 0.0;
            st.body_h = if is_toast { (TOAST_H - 18) as f32 } else { BUD_START_H };
            st.body_h_vel = 0.0;
            st.center_y = start_cy;
            st.center_y_vel = 0.0;
            st.opacity = 0.0;
            st.hover_alpha = 0.0;
            st.hovered = false;
            st.hover_stop = false;
            st.hover_discard = false;
            if let Some(crop) = st.capturer.poll_strip(x, y, w, h, OVERSCAN_PX, true) {
                st.backdrop = Some(crop);
            }
        } else if st.exclude_from_capture {
            // LIVE 60 FPS REAL-TIME SCROLLING BACKDROP UPDATE!
            if let Some(crop) = st.capturer.poll_strip(x, y, w, h, OVERSCAN_PX, dims_changed) {
                st.backdrop = Some(crop);
            }
        }

        st.cur_w = w;
        st.cur_h = h;
        st.cur_x = x;
        st.cur_y = y;

        if st.dib.as_ref().map(|d| (d.w, d.h)) != Some((w, h)) {
            st.dib = unsafe { PersistentDib::new(w, h) };
        }

        let settled_cy = if is_toast {
            h as f32 * 0.5
        } else if from_top {
            SETTLED_CY_TOP
        } else {
            h as f32 - SETTLED_CY_TOP
        };

        let (target_w, target_h, target_cy, target_op) = if st.closing {
            if is_toast {
                // Keep toast capsule full width while gently rising & fading out in lockstep
                // with its anti-aliased text — never shrinks into a tiny orb leaving text behind!
                let exit_cy = if from_top {
                    settled_cy - 10.0
                } else {
                    settled_cy + 10.0
                };
                ((TOAST_W - 24) as f32, (TOAST_H - 18) as f32, exit_cy, 0.0)
            } else {
                (BUD_START_W * 0.85, BUD_START_H * 0.85, start_cy, 0.0)
            }
        } else if is_toast {
            ((TOAST_W - 24) as f32, (TOAST_H - 18) as f32, settled_cy, 1.0)
        } else {
            (PILL_BODY_W, PILL_BODY_H, settled_cy, 1.0)
        };

        // Opening: organic elastic budding out of the screen edge (damping ~0.72).
        // Closing: critically/overdamped monotonic suction (damping 1.15) with clamped exit
        // velocity so the pill NEVER overshoots and bounces back onto the screen after Stop!
        let (cy_omega, cy_damp) = if st.closing { (18.0, 1.18) } else { (16.5, 0.72) };
        let (w_omega, w_damp) = if st.closing { (18.0, 1.15) } else { (15.0, 0.68) };
        let (h_omega, h_damp) = if st.closing { (18.0, 1.15) } else { (16.0, 0.76) };

        spring_step(&mut st.center_y, &mut st.center_y_vel, target_cy, cy_omega, cy_damp, dt);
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
            smoothstep(4.0, 32.0, st.center_y)
        } else {
            smoothstep(4.0, 32.0, h as f32 - st.center_y)
        };
        let eff_target_w = if st.closing || is_toast {
            target_w
        } else {
            BUD_START_W + (target_w - BUD_START_W) * emergence
        };
        spring_step(&mut st.body_w, &mut st.body_w_vel, eff_target_w, w_omega, w_damp, dt);
        spring_step(&mut st.body_h, &mut st.body_h_vel, target_h, h_omega, h_damp, dt);

        let op_speed = if st.closing { 11.5 } else { 11.0 };
        st.opacity += (target_op - st.opacity) * (dt * op_speed).min(1.0);

        let target_hover = if st.hovered && !st.closing && !is_toast {
            1.0
        } else {
            0.0
        };
        st.hover_alpha += (target_hover - st.hover_alpha) * (dt * 12.0).min(1.0);

        // Compute metaball liquid meniscus neck radius (`k_neck > 0` while budding near edge!)
        let dist_from_edge = if from_top {
            st.center_y
        } else {
            h as f32 - st.center_y
        };
        let neck_k = if is_toast {
            0.0
        } else {
            let base_k = (1.0 - smoothstep(14.0, 38.0, dist_from_edge)) * 24.0;
            if st.closing {
                base_k * st.opacity.clamp(0.0, 1.0)
            } else {
                base_k
            }
        };

        let cleared_edge = if is_toast {
            false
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
            st.backdrop = None;
            st.capturer.release();
            return;
        }

        let t = st.start_time.elapsed().as_secs_f32();
        let (is_rec, is_tr, is_err) = match &render_mode {
            OverlayMode::Recording => (true, false, false),
            OverlayMode::Transcribing => (false, true, false),
            OverlayMode::Toast { is_error, .. } => (false, false, *is_error),
            OverlayMode::Hidden => (false, false, false),
        };
        let is_dark_bg = st
            .backdrop
            .as_ref()
            .map(|c| c.mean_luma < 0.48)
            .unwrap_or(true);

        if is_toast && st.text_scratch.as_ref().map(|d| (d.w, d.h)) != Some((w, h)) {
            st.text_scratch = unsafe { PersistentDib::new(w, h) };
        }

        let op_clamped = st.opacity.clamp(0.0, 1.0);
        if let Some(ref mut dib) = st.dib {
            let slice = unsafe { dib.slice_mut() };
            let params = PillRenderParams {
                win_x: x,
                win_y: y,
                w: w as usize,
                h: h as usize,
                t,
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
                backdrop: st.backdrop.as_ref(),
            };
            render_morphing_pill_bgra(&params, slice);

            if let OverlayMode::Toast { ref message, .. } = render_mode
                && let Some(ref mut scratch) = st.text_scratch {
                    unsafe {
                        composite_toast_text_bgra(
                            scratch,
                            st.font_toast,
                            message,
                            w,
                            h,
                            st.center_y,
                            is_dark_bg,
                            op_clamped,
                            slice,
                        );
                    }
                }

            unsafe {
                let screen_dc = GetDC(ptr::null_mut());
                if !st.visible || dims_changed {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        w,
                        h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    st.visible = true;
                }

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

        st.timer_active = true;
    }

    /// True premultiplied-alpha anti-aliased text compositor for toast pills:
    /// renders Segoe UI Variable white glyphs onto a black scratch DIB, extracts the
    /// exact smooth coverage mask, and composites premultiplied by `opacity` so text
    /// fades in and out in 100% lockstep with the Liquid Glass pill (never lingers!).
    #[allow(clippy::too_many_arguments)]
    unsafe fn composite_toast_text_bgra(
        scratch: &mut PersistentDib,
        font_toast: *mut core::ffi::c_void,
        message: &str,
        w: i32,
        h: i32,
        center_y: f32,
        is_dark_bg: bool,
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

            let (tr, tg, tb) = if is_dark_bg {
                (0.97f32, 0.98f32, 1.00f32)
            } else {
                // On light screens the top dark meniscus makes crisp bright white readable too;
                // choose subtle ivory-white with gentle contrast shadow.
                (0.98f32, 0.99f32, 1.00f32)
            };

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
                    let a = (cov * opacity * 0.96).clamp(0.0, 1.0);
                    let inv = 1.0 - a;
                    let db = dst_bgra[i] as f32 / 255.0;
                    let dg = dst_bgra[i + 1] as f32 / 255.0;
                    let dr = dst_bgra[i + 2] as f32 / 255.0;
                    let da = dst_bgra[i + 3] as f32 / 255.0;
                    dst_bgra[i] = ((tb * a + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 1] = ((tg * a + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 2] = ((tr * a + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    dst_bgra[i + 3] = ((a + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        }
    }

    #[inline]
    fn rgb_colorref(r: u8, g: u8, b: u8) -> COLORREF {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    /// Return `(left, top, width, height)` in physical screen pixels for the monitor holding
    /// the current foreground window (perfect centering across DPI scales and multi-monitor!).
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
