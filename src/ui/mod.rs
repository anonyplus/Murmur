//! Frameless Native Desktop Dashboard powered by `rust-glass` and `studio-glass`.
//!
//! All reusable desktop UI components (chamfered 30 px buttons/inputs/pickers/segments,
//! single-convention rocker switches, calibrated 5-tick faders, zero-glitch surfaces,
//! gliding top navigation bar, split-rail items, inline confirmation bars, and countdown
//! undo toasts) live in the open-source [`studio_glass`] crate.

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
use rust_glass::prelude::*;
use rust_glass::{Quality, Waker};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

// Re-export reusable desktop UI primitives from `studio-glass` v0.3 cleanly across all Murmur views.
pub use studio_glass::{
    ConfirmOutcome, PaletteSpec, StudioBtn as MurmurBtn, StudioPalette, UndoBarAction,
    accent_secondary, active_palette, anim_tuning, centered_workspace, draw_studio_canvas,
    draw_undo_toast_bar, fixed_width_label, hairline, micro_section_label, pref_row, pref_row_h,
    silent_scroll, split_rail_item, studio_anchor_grid, studio_badge,
    studio_button as murmur_button, studio_button_id, studio_button_min_w as murmur_button_min_w,
    studio_collapsible, studio_confirm_bar, studio_info_button, studio_palette_swatches,
    studio_password_input, studio_picker_id, studio_row, studio_search_input, studio_segment_id,
    studio_slider_id, studio_surface_id as subtle_surface_id,
    studio_text_input, studio_toggle_id, sync_studio_theme, top_glass_nav,
};

/// Convert Murmur's persistent [`ColorTheme`] setting into [`studio_glass::StudioPalette`].
pub fn to_studio_palette(theme: ColorTheme) -> StudioPalette {
    match theme {
        ColorTheme::Monochrome => StudioPalette::Monochrome,
        ColorTheme::StudioAmber => StudioPalette::StudioAmber,
        ColorTheme::MineralJade => StudioPalette::MineralJade,
        ColorTheme::Rosewood => StudioPalette::Rosewood,
    }
}

/// Convert [`studio_glass::StudioPalette`] back into Murmur's [`ColorTheme`].
pub fn from_studio_palette(pal: StudioPalette) -> ColorTheme {
    match pal {
        StudioPalette::Monochrome => ColorTheme::Monochrome,
        StudioPalette::StudioAmber => ColorTheme::StudioAmber,
        StudioPalette::MineralJade => ColorTheme::MineralJade,
        StudioPalette::Rosewood => ColorTheme::Rosewood,
    }
}

/// Palette lookup delegating directly to `studio-glass`.
pub fn palette(theme: ColorTheme, dark: bool) -> PaletteSpec {
    studio_glass::palette(to_studio_palette(theme), dark)
}

/// Exact RGB triplet of the active palette accent (used by native Win32 windows like Quick Note).
pub fn palette_accent_rgb(theme: ColorTheme, dark: bool) -> (u8, u8, u8) {
    studio_glass::palette_accent_rgb(to_studio_palette(theme), dark)
}

#[cfg(windows)]
static SYSTEM_THEME_DIRTY: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static ORIG_MAIN_WNDPROC: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static GLOBAL_UI_WAKER: Mutex<Option<Waker>> = Mutex::new(None);

const TOP_BAR_HEIGHT: f32 = 58.0;
const EDGE_PAD: f32 = 22.0;

// ---------- Native Frameless Window Helpers (Windows 11 DWM Rounded Corners + Resize + Drag) ----------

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
            let ss = lparam as *mut STYLESTRUCT;
            if !ss.is_null() {
                unsafe {
                    (*ss).styleNew |= WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
                }
            }
        }
        WM_NCCALCSIZE if wparam != 0 => {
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
        let pref: u32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            33,
            &pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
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

/// Open a native Windows file picker on a background thread for selecting local `.gguf` or `.tzf` models.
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
    OpenModelsPrompt,
    Toast(Option<Icon>, String),
    Quit,
}

#[derive(Clone, Debug)]
pub struct PendingHistoryUndo {
    pub entries: Vec<HistoryEntry>,
    pub created_at: Instant,
    pub duration: Duration,
    pub label: String,
}

type AsyncBootStats = (Vec<HistoryEntry>, StorageStats, (usize, u64));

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
    boot_started_at: Instant,
    boot_logged: bool,
    async_boot_stats: Arc<Mutex<Option<AsyncBootStats>>>,

    // Page & Settings-pane transition springs
    page_reveal: Spring,
    pub settings_pane_reveal: Spring,
    pub last_settings_tab: usize,

    // Cached History UI state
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
    pub confirm_clear_all_history: bool,
    pub old_unstarred_30d: (usize, u64),
    pub pending_history_undo: Option<PendingHistoryUndo>,
    pub mic_devices: Vec<String>,
    mic_devices_loaded: bool,

    // Vocabulary, Settings & Models UI state
    pub settings_tab: usize,
    pub capturing_note_hotkey: bool,
    pub hotkey_editing_main: bool,
    pub hotkey_editing_note: bool,
    pub hotkey_text_buf: String,
    pub note_hotkey_text_buf: String,
    pub show_no_model_banner: bool,
    pub indicator_preview_img: Option<ImageId>,
    pub indicator_preview_last_t: f64,
    pub indicator_preview_key: Option<(u8, u16, u8, bool, u32)>,
    pub indicator_preview_backdrop: Option<((usize, usize, bool), crate::pill_capture::BackdropCrop)>,
    pub last_tray_hotkey: String,
    pub vocab_tab: usize,
    pub vocab_search: String,
    pub vocab_show_help: bool,
    pub vocab_show_commands_help: bool,
    pub vocab_show_all_terms: bool,
    pub vocab_show_all_rules: bool,
    pub vocab_creating_pack: bool,
    pub vocab_inspect_builtin: Option<&'static str>,
    pub vocab_last_builtin: Option<&'static str>,
    pub vocab_inspect_custom: Option<usize>,
    pub vocab_last_custom: Option<usize>,
    pub cmd_inspect_builtin: Option<&'static str>,
    pub cmd_last_builtin: Option<&'static str>,
    pub cmd_inspect_custom: Option<usize>,
    pub cmd_last_custom: Option<usize>,
    pub cmd_creating_pack: bool,
    pub cmd_new_pack_name: String,
    pub cmd_new_trigger: String,
    pub cmd_new_output: String,
    pub cmd_new_action_idx: usize,
    pub vocab_builtin_new_term: String,
    pub vocab_builtin_new_spoken: String,
    pub vocab_builtin_new_written: String,
    pub vocab_import_path: Arc<Mutex<Option<PathBuf>>>,
    pub vocab_export_req: Arc<Mutex<Option<VocabExportRequest>>>,
    pub new_pack_name: String,
    pub pack_new_term: String,
    pub pack_new_spoken: String,
    pub pack_new_written: String,
    pub new_term_input: String,
    pub new_rule_spoken: String,
    pub new_rule_written: String,
    pub custom_models_scanned: bool,
    pub model_guide: models_view::ModelGuide,
    pub family_pickers: [usize; 7],
    pub family_expanded: [Option<bool>; 7],
    pub custom_models_expanded: Option<bool>,
    pub custom_model_path_input: String,
    pub picked_model_path: Arc<Mutex<Option<PathBuf>>>,
    pub model_import: Arc<Mutex<crate::catalog::ModelImport>>,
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
    pub fn new(
        core: Arc<AppCore>,
        enable_tray: bool,
        initially_visible: bool,
        boot_started_at: Instant,
    ) -> Self {
        let host_queue = Arc::new(Mutex::new(VecDeque::new()));
        let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let tray_slot: Arc<Mutex<Option<TrayController>>> = Arc::new(Mutex::new(None));
        let async_boot_stats: Arc<Mutex<Option<AsyncBootStats>>> = Arc::new(Mutex::new(None));

        // Fast-path boot: fetch only the top 48 rows synchronously (<1 ms) so the window paints
        // immediately; compute recursive disk storage_stats + full history off the UI thread!
        let (history_items, storage_stats, old_unstarred_30d) = if enable_tray {
            let initial_items = core.history.list("", false, 48);
            let h_bg = Arc::clone(&core.history);
            let slot_bg = Arc::clone(&async_boot_stats);
            let wk_bg = Arc::clone(&waker_slot);
            std::thread::Builder::new()
                .name("murmur-boot-stats".into())
                .spawn(move || {
                    let full = h_bg.list("", false, 2000);
                    let stats = h_bg.stats();
                    let old30 = h_bg.count_unstarred_older_than_days(30);
                    *slot_bg.lock() = Some((full, stats, old30));
                    if let Some(ref w) = *wk_bg.lock() {
                        w.wake();
                    }
                })
                .ok();
            let quick_stats = StorageStats {
                total_entries: initial_items.len(),
                starred_entries: initial_items.iter().filter(|e| e.starred).count(),
                ..StorageStats::default()
            };
            (initial_items, quick_stats, (0, 0))
        } else {
            (
                core.history.list("", false, 2000),
                core.history.stats(),
                core.history.count_unstarred_older_than_days(30),
            )
        };

        let win_vis = Arc::new(AtomicBool::new(initially_visible));
        let allow_exit = Arc::new(AtomicBool::new(false));
        {
            let hq = Arc::clone(&host_queue);
            let wk = Arc::clone(&waker_slot);
            let vis_exit = Arc::clone(&win_vis);
            let core_exit = Arc::clone(&core);
            let tray_exit = Arc::clone(&tray_slot);
            let allow_exit_cb = Arc::clone(&allow_exit);
            core.set_exit_callback(Arc::new(move || {
                allow_exit_cb.store(true, Ordering::SeqCst);
                let direct_clean_exit = || {
                    log::info!("Executing clean exit for update/shutdown");
                    core_exit.history.checkpoint();
                    if let Some(hk) = core_exit.hotkeys() {
                        hk.shutdown();
                    }
                    core_exit.quick_note.destroy();
                    core_exit.overlay.hide();
                    if let Some(ref t) = *tray_exit.lock() {
                        t.destroy_now();
                    }
                    std::process::exit(0);
                };
                if !vis_exit.load(Ordering::Acquire) {
                    // Hidden in tray: Windows doesn't pump WM_PAINT for hidden windows, so
                    // exit cleanly right away instead of deadlocking the portable updater!
                    direct_clean_exit();
                } else {
                    hq.lock().push_back(HostRequest::Quit);
                    if let Some(ref w) = *wk.lock() {
                        w.wake();
                    }
                    // Safety fallback: if UI loop hasn't exited within 1.5 s, exit directly.
                    let c_fb = Arc::clone(&core_exit);
                    let t_fb = Arc::clone(&tray_exit);
                    std::thread::Builder::new()
                        .name("murmur-exit-watchdog".into())
                        .spawn(move || {
                            std::thread::sleep(Duration::from_millis(1500));
                            c_fb.history.checkpoint();
                            if let Some(hk) = c_fb.hotkeys() {
                                hk.shutdown();
                            }
                            c_fb.quick_note.destroy();
                            c_fb.overlay.hide();
                            if let Some(ref t) = *t_fb.lock() {
                                t.destroy_now();
                            }
                            std::process::exit(0);
                        })
                        .ok();
                }
            }));
        }
        {
            let hq = Arc::clone(&host_queue);
            let wk = Arc::clone(&waker_slot);
            let hwnd_open = Arc::clone(&core.main_hwnd);
            core.set_open_models_callback(Arc::new(move || {
                hq.lock().push_back(HostRequest::OpenModelsPrompt);
                crate::tray::force_show_main_window(hwnd_open.load(Ordering::Acquire));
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
            let win_vis_wake = Arc::clone(&win_vis);
            core.set_ui_waker(Arc::new(move || {
                if win_vis_wake.load(Ordering::Relaxed)
                    && let Some(ref w) = *wk.lock()
                {
                    w.wake();
                }
            }));
            let initial_hotkey = core.settings.lock().hotkey.clone();
            Self {
                core,
                page: Page::History,
                host_queue,
                tray: tray_slot,
                enable_tray,
                window_visible: initially_visible,
                window_visible_atomic: win_vis,
                allow_exit,
                main_hwnd: 0,
                last_dwm_palette: None,
                cached_system_dark: crate::settings::detect_system_dark_mode(),
                last_sys_theme_poll: 0.0,
                boot_started_at,
                boot_logged: false,
                async_boot_stats,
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
                confirm_clear_all_history: false,
                old_unstarred_30d,
                pending_history_undo: None,
                mic_devices: Vec::new(),
                mic_devices_loaded: false,
                settings_tab: 0,
                capturing_note_hotkey: false,
                hotkey_editing_main: false,
                hotkey_editing_note: false,
                hotkey_text_buf: String::new(),
                note_hotkey_text_buf: String::new(),
                show_no_model_banner: false,
                indicator_preview_img: None,
                indicator_preview_last_t: -1.0,
                indicator_preview_key: None,
                indicator_preview_backdrop: None,
                last_tray_hotkey: initial_hotkey,
                vocab_tab: 0,
                vocab_search: String::new(),
                vocab_show_help: false,
                vocab_show_commands_help: false,
                vocab_show_all_terms: false,
                vocab_show_all_rules: false,
                vocab_creating_pack: false,
                vocab_inspect_builtin: None,
                vocab_last_builtin: None,
                vocab_inspect_custom: None,
                vocab_last_custom: None,
                cmd_inspect_builtin: None,
                cmd_last_builtin: None,
                cmd_inspect_custom: None,
                cmd_last_custom: None,
                cmd_creating_pack: false,
                cmd_new_pack_name: String::new(),
                cmd_new_trigger: String::new(),
                cmd_new_output: String::new(),
                cmd_new_action_idx: 0,
                vocab_builtin_new_term: String::new(),
                vocab_builtin_new_spoken: String::new(),
                vocab_builtin_new_written: String::new(),
                vocab_import_path: Arc::new(Mutex::new(None)),
                vocab_export_req: Arc::new(Mutex::new(None)),
                new_pack_name: String::new(),
                pack_new_term: String::new(),
                pack_new_spoken: String::new(),
                pack_new_written: String::new(),
                new_term_input: String::new(),
                new_rule_spoken: String::new(),
                new_rule_written: String::new(),
                custom_models_scanned: false,
                model_guide: models_view::ModelGuide::default(),
                family_pickers: [0; 7],
                family_expanded: [None; 7],
                custom_models_expanded: None,
                custom_model_path_input: String::new(),
                picked_model_path: Arc::new(Mutex::new(None)),
                model_import: Arc::default(),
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

    pub fn schedule_debounced_save(&mut self, now: f64) {
        self.debounced_save_at = Some(now + 0.25);
    }

    pub fn push_history_undo(&mut self, entries: Vec<HistoryEntry>, label: String) {
        if entries.is_empty() {
            return;
        }
        self.flush_pending_history_undo();
        self.pending_history_undo = Some(PendingHistoryUndo {
            entries,
            created_at: Instant::now(),
            duration: Duration::from_secs(5),
            label,
        });
    }

    pub fn flush_pending_history_undo(&mut self) {
        if let Some(prev) = self.pending_history_undo.take() {
            self.core.history.finalize_deleted_audio(&prev.entries);
        }
    }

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

        match draw_undo_toast_bar(ctx, Id::new("history-undo-popup"), &label, frac, rem_secs) {
            UndoBarAction::Undo => {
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
            }
            UndoBarAction::Dismiss => {
                self.flush_pending_history_undo();
                self.refresh_history();
            }
            UndoBarAction::None => {}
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
            // Cancel any in-flight shortcut recording or Type-to-edit session when leaving Settings!
            if self.page == Page::Settings {
                if let Some(hk) = self.core.hotkeys() {
                    hk.cancel_capture();
                    hk.set_suspended(false);
                }
                self.hotkey_editing_main = false;
                self.hotkey_editing_note = false;
            }
            self.page = next;
            self.page_reveal = Spring::new(0.0);
            self.confirm_clear_all_history = false;
            match next {
                Page::History => self.refresh_history(),
                Page::Models => self.custom_models_scanned = false,
                Page::Settings => self.ensure_mic_devices(),
                Page::Vocabulary => {}
            }
        }
    }

    fn sync_theme(&mut self, ctx: &mut Context) {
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
        sync_studio_theme(
            ctx,
            to_studio_palette(color_theme),
            dark_mode,
            glass_tint,
            liq,
            anim_speed,
        );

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
                HostRequest::OpenModelsPrompt => {
                    self.window_visible = true;
                    self.window_visible_atomic.store(true, Ordering::Release);
                    self.show_no_model_banner = true;
                    self.switch_page(Page::Models);
                    ctx.show_window();
                    apply_native_taskbar_icon(self.main_hwnd);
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

        let drag_id = Id::new("frameless-topbar-drag");
        let main_hwnd = self.main_hwnd;

        region(ctx, "top-bar", bar_rect, |ui| {
            let drag_resp = ui.interact(drag_id, bar_rect, Sense::Press);
            if drag_resp.double_clicked && main_hwnd != 0 {
                want_toggle_maximize = true;
            } else if drag_resp.pressed && main_hwnd != 0 {
                begin_native_window_drag(main_hwnd);
            }

            let cy = bar_rect.center().y;
            let dark = ui.ctx.theme.dark;

            // LEFT: 3-bar live acoustic mark + wordmark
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
                let wm_col = ui.surface.text_color().fade(0.76 + 0.22 * hov);

                let mut p = ui.painter();
                let cy_m = mark_box.center().y;
                for (i, &bh) in bar_heights.iter().enumerate() {
                    let bx = mark_box.min.x + 2.0 + i as f32 * 5.5;
                    let br = Rect::from_center_size(vec2(bx + 1.4, cy_m), vec2(2.8, bh));
                    if i == 1 || snap.stage == CoordinatorStage::Recording {
                        p.shadow(br.expand(1.5), Corner::Capsule, 6.0, bar_col.alpha(0.45));
                    }
                    p.fill(
                        br,
                        Corner::Capsule,
                        bar_col.fade(if i == 1 { 1.0 } else { 0.80 }),
                    );
                }
                let wm_rect = Rect::from_min_size(
                    vec2(mark_box.min.x + 24.0, cy_m - wm_layout.size.y * 0.5),
                    wm_layout.size,
                );
                p.text_centered(wm_rect, &wm_layout, wm_col, 1.0);
            });

            // CENTER: Gliding glass navigation deck
            let nav_item_w = if bar_rect.width() < 840.0 { 78.0 } else { 88.0 };
            let nav_w = nav_item_w * Page::LABELS.len() as f32 + 8.0;
            let nav_rect = Rect::from_center_size(vec2(bar_rect.center().x, cy), vec2(nav_w, 38.0));
            ui.in_rect("top-nav-center", nav_rect, |ui| {
                let mut idx = self.page as usize;
                if top_glass_nav(ui, &mut idx, Page::LABELS, nav_item_w) {
                    next_page = Page::ALL[idx];
                }
            });

            // RIGHT: `⋯` App Menu + Theme + `–` + `□` + `×`
            let right_w = 172.0;
            let right_rect = Rect::from_min_size(
                vec2(bar_rect.max.x - EDGE_PAD - right_w, cy - 14.0),
                vec2(right_w, 28.0),
            );
            ui.row_in_rect("win-controls", right_rect, |ui| {
                ui.spacing = 6.0;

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
                let th = ui
                    .ctx
                    .animate_bool(theme_id.with("h"), tr.hovered, anim_tuning(0.11));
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

                // Minimize (`–`)
                let min_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let min_id = ui.make_id("btn-min");
                let mr = ui.interact(min_id, min_r, Sense::Click);
                if mr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if mr.clicked {
                    want_minimize = true;
                }
                let mh = ui
                    .ctx
                    .animate_bool(min_id.with("h"), mr.hovered, anim_tuning(0.11));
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

                // Maximize / Restore (`□`)
                let max_r = ui.allocate_fixed(vec2(28.0, 28.0));
                let max_id = ui.make_id("btn-max");
                let xr = ui.interact(max_id, max_r, Sense::Click);
                if xr.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if xr.clicked {
                    want_toggle_maximize = true;
                }
                let xh = ui
                    .ctx
                    .animate_bool(max_id.with("h"), xr.hovered, anim_tuning(0.11));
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
                        let back = Rect::from_center_size(vec2(c.x + 1.5, c.y - 1.5), vec2(7.5, 7.5));
                        let front = Rect::from_center_size(vec2(c.x - 1.5, c.y + 1.5), vec2(7.5, 7.5));
                        p.stroke(back, 1.5, 1.2, xcol.fade(0.65));
                        p.stroke(front, 1.5, 1.3, xcol);
                    } else {
                        let sq = Rect::from_center_size(c, vec2(9.2, 9.2));
                        p.stroke(sq, 1.6, 1.35, xcol);
                    }
                }

                // Smart Close (`×`)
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
                let ch = ui
                    .ctx
                    .animate_bool(cls_id.with("h"), cr.hovered, anim_tuning(0.11));
                let ccol = ui.surface.secondary_color().lerp(
                    if will_quit {
                        if dark {
                            Color::hex(0xFCA5A5)
                        } else {
                            Color::hex(0xDC2626)
                        }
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
        window.set_decorations(false);
        window.set_resizable(true);

        #[cfg(windows)]
        {
            use rust_glass::winit::platform::windows::WindowExtWindows;
            use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use rust_glass::winit::window::Icon as WinitIcon;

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
        if !self.boot_logged {
            self.boot_logged = true;
            log::info!(
                "Murmur first UI frame painted in {} ms",
                self.boot_started_at.elapsed().as_millis()
            );
        }

        // Consume deferred startup storage_stats + full history cleanly once background thread completes!
        if let Some((full_items, stats, old30)) = self.async_boot_stats.lock().take() {
            if self.history_search.trim().is_empty() && self.history_filter == 0 {
                self.history_items = full_items;
            }
            self.storage_stats = stats;
            self.old_unstarred_30d = old30;
        }

        self.process_host_queue(ctx);
        self.sync_theme(ctx);
        draw_studio_canvas(ctx);

        if self.core.take_history_dirty() {
            self.refresh_history();
        }

        let snap = self.core.ui_snapshot();
        if let Some((ref msg, is_err)) = snap.last_notice
            && self.last_seen_notice.as_deref() != Some(msg.as_str())
        {
            self.last_seen_notice = Some(msg.clone());
            let icon = if is_err {
                Some(Icon::Warning)
            } else {
                Some(Icon::Check)
            };
            ctx.toast(icon, msg.clone());
        }

        let ctrl_q = ctx
            .input
            .keys
            .iter()
            .any(|(k, m)| *k == rust_glass::input::Key::Char('q') && m.command);
        if ctrl_q {
            self.push_host_request(HostRequest::Quit);
        }

        if self
            .page_reveal
            .step_within(1.0, anim_tuning(0.14), ctx.dt, 0.005)
        {
            ctx.request_repaint();
        }
        let rev = self.page_reveal.value.clamp(0.0, 1.0);
        let page_alpha = 0.65 + 0.35 * rev;

        if let Some(due) = self.debounced_save_at {
            if ctx.time >= due {
                self.debounced_save_at = None;
                self.core.save_settings();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64((due - ctx.time).max(0.02)));
            }
        }

        let downloading_any = self.core.downloads.has_active_downloads();
        let live_appearance_preview = self.page == Page::Settings && self.settings_tab == 1;
        if !live_appearance_preview && let Some(old_img) = self.indicator_preview_img.take() {
            ctx.remove_image(old_img);
            self.indicator_preview_key = None;
            self.indicator_preview_backdrop = None;
        }
        // Keep system tray menu hotkey label synced even after background Record capture!
        let cur_hk = self.core.settings.lock().hotkey.clone();
        if cur_hk != self.last_tray_hotkey {
            self.last_tray_hotkey = cur_hk;
            self.sync_tray_menu_state();
        }
        if self.window_visible {
            if snap.stage != CoordinatorStage::Idle || downloading_any {
                ctx.request_repaint_after(Duration::from_millis(16));
            } else if live_appearance_preview {
                // Smooth 30 FPS for the live Appearance optical & indicator preview (half the GPU work of 60 FPS!)
                ctx.request_repaint_after(Duration::from_millis(33));
            }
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

        self.draw_top_bar(ctx, top_rect, &snap);
        self.draw_undo_popup(ctx);
    }
}
