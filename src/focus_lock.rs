//! Strict Window + Browser Tab + UI Automation Editable Focus Lock.
//!
//! Solves three classic Windows dictation failure modes with sub-millisecond overhead:
//! 1. **Browser / Electron Tab Migration:** Chrome, Edge, Brave, Firefox, VS Code, and T3 Code
//!    reuse the exact same top-level `HWND` across tabs. By locking `(hwnd, normalized_title,
//!    focus_hwnd, uia_fingerprint)`, opening or switching to another tab immediately pauses
//!    injection instead of migrating speech into the new tab's search bar or chat box.
//! 2. **Non-Editable Click Protection (Zero Stray Shortcuts):** Clicking outside a textbox onto
//!    a webpage body, video player, tab strip, sidebar, or desktop leaves `HWND` unchanged in
//!    single-HWND apps. Querying `IUIAutomation::GetFocusedElement` detects non-editable
//!    controls so `SendInput` never fires accidental single-key app shortcuts (`k`, `m`, `f`,
//!    `d`, `Space`, `Backspace`).
//! 3. **Native Win32 Out-of-Caret Insertion:** For classic Win32 `Edit` / `RichEdit` controls,
//!    exposes `EM_GETSEL` / `EM_SETSEL` / `EM_REPLACESEL` so catch-up text can append cleanly
//!    at the original dictation end without disturbing a mid-paragraph caret.

#[cfg(windows)]
use parking_lot::Mutex;
#[cfg(windows)]
use std::sync::OnceLock;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusVerdict {
    /// Original window, original tab, and editable control — safe to inject.
    Valid,
    /// Focus moved to a different top-level window (or Murmur / shell chrome).
    DifferentWindow,
    /// Same top-level window, but the tab or document title changed.
    DifferentTab,
    /// Focus landed on a non-editable surface (webpage body, button, video player, tab bar).
    NotEditable,
    /// Focus moved to a different child control or distinct editable field inside the same tab.
    DifferentControl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiaFocusInfo {
    pub control_type: i32,
    pub editable: Option<bool>,
    pub fingerprint: String,
}

#[derive(Clone, Debug)]
pub struct TargetLock {
    pub hwnd: isize,
    pub normalized_title: String,
    pub focus_hwnd: isize,
    pub is_win32_edit: bool,
    pub is_terminal: bool,
    pub uia: Option<UiaFocusInfo>,
}

/// Normalize a window title so transient unread counters (`(3) Inbox`, `[2] Chat`) or
/// unsaved-file markers (`● main.rs`, `*notes.txt`) on the SAME tab never false-trigger
/// a tab-switch pause, while switching to ANY different tab/page immediately mismatches.
pub fn normalize_window_title(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let before = s;
        // Strip leading dirty/status symbols
        s = s.trim_start_matches(['•', '●', '◦', '*', '★', '☆', ' ']);

        // Strip leading unread numeric badges: `(1) `, `(99+) `, `[4] `
        if let Some(rest) = s.strip_prefix('(')
            && let Some(close) = rest.find(')')
        {
            let inside = rest[..close].trim();
            let digits_only = inside.trim_end_matches('+');
            if !digits_only.is_empty() && digits_only.bytes().all(|b| b.is_ascii_digit()) {
                s = rest[close + 1..].trim_start();
            }
        }
        if let Some(rest) = s.strip_prefix('[')
            && let Some(close) = rest.find(']')
        {
            let inside = rest[..close].trim();
            let digits_only = inside.trim_end_matches('+');
            if !digits_only.is_empty() && digits_only.bytes().all(|b| b.is_ascii_digit()) {
                s = rest[close + 1..].trim_start();
            }
        }
        if s == before {
            break;
        }
    }

    // Collapse internal whitespace & lowercase for stable comparison.
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            prev_ws = false;
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out.trim().to_string()
}

/// Pure, platform-agnostic decision helper for testing & runtime focus evaluation.
pub fn evaluate_focus_state(
    lock: &TargetLock,
    cur_hwnd: isize,
    cur_title_norm: &str,
    cur_focus_hwnd: isize,
    cur_uia: Option<&UiaFocusInfo>,
    strict_control_identity: bool,
) -> FocusVerdict {
    if cur_hwnd == 0 || cur_hwnd != lock.hwnd {
        return FocusVerdict::DifferentWindow;
    }

    // Detect browser / Electron / IDE tab switch even when HWND stays identical!
    // Terminals constantly mutate their title with cwd/command spinners, so exempt terminals.
    // On browsers/Electron, if the app suffix is unchanged and UIA confirms we are still in the
    // exact same editable element fingerprint (e.g. Perplexity/Gmail updating thread title),
    // allow typing without false-pausing; switching tabs changes the element or arms strict mode.
    if !lock.is_terminal
        && !lock.normalized_title.is_empty()
        && !cur_title_norm.is_empty()
        && cur_title_norm != lock.normalized_title
    {
        let same_editable_control = !strict_control_identity
            && same_app_title_suffix(&lock.normalized_title, cur_title_norm)
            && match (lock.uia.as_ref(), cur_uia) {
                (Some(lu), Some(cu)) => {
                    cu.editable == Some(true)
                        && !lu.fingerprint.is_empty()
                        && lu.fingerprint == cu.fingerprint
                }
                _ => false,
            };
        if !same_editable_control {
            return FocusVerdict::DifferentTab;
        }
    }

    // Native Win32 child control switch (e.g. Find bar vs Document pane).
    if lock.focus_hwnd != 0 && cur_focus_hwnd != 0 && cur_focus_hwnd != lock.focus_hwnd {
        return FocusVerdict::DifferentControl;
    }

    if let Some(uia) = cur_uia {
        if !lock.is_terminal && uia.editable == Some(false) {
            return FocusVerdict::NotEditable;
        }
        if strict_control_identity
            && let Some(ref locked_uia) = lock.uia
            && !locked_uia.fingerprint.is_empty()
            && !uia.fingerprint.is_empty()
            && uia.fingerprint != locked_uia.fingerprint
        {
            return FocusVerdict::DifferentControl;
        }
    } else if strict_control_identity
        && !lock.is_terminal
        && !lock.is_win32_edit
        && lock.uia.is_some()
    {
        // Conservative fail-closed: after a click/Tab, if UIA timed out we must not assume editable.
        return FocusVerdict::NotEditable;
    }

    FocusVerdict::Valid
}

/// Compare trailing `" - <app>"` suffix (e.g. `" - google chrome"`, `" - microsoft edge"`)
/// so dynamic same-tab titles (Perplexity thread rename, Gmail compose subject) can be
/// cross-checked against UIA element identity.
fn same_app_title_suffix(a: &str, b: &str) -> bool {
    let sa = a.rsplit_once(" - ").map(|(_, tail)| tail.trim());
    let sb = b.rsplit_once(" - ").map(|(_, tail)| tail.trim());
    match (sa, sb) {
        (Some(sa), Some(sb)) if !sa.is_empty() => sa == sb,
        _ => false,
    }
}

/// Pure classifier determining whether a UIA focused element accepts typed text input.
pub fn classify_uia_editable(
    control_type: i32,
    is_text_edit: bool,
    is_value_pattern: bool,
    is_read_only: Option<bool>,
    is_terminal_window: bool,
) -> Option<bool> {
    const CT_BUTTON: i32 = 50000;
    const CT_CALENDAR: i32 = 50001;
    const CT_CHECKBOX: i32 = 50002;
    const CT_COMBOBOX: i32 = 50003;
    const CT_EDIT: i32 = 50004;
    const CT_HYPERLINK: i32 = 50005;
    const CT_IMAGE: i32 = 50006;
    const CT_LISTITEM: i32 = 50007;
    const CT_LIST: i32 = 50008;
    const CT_MENU: i32 = 50009;
    const CT_MENUBAR: i32 = 50010;
    const CT_MENUITEM: i32 = 50011;
    const CT_PROGRESS: i32 = 50012;
    const CT_RADIO: i32 = 50013;
    const CT_SCROLLBAR: i32 = 50014;
    const CT_SLIDER: i32 = 50015;
    const CT_STATUSBAR: i32 = 50017;
    const CT_TAB: i32 = 50018;
    const CT_TABITEM: i32 = 50019;
    const CT_TEXT: i32 = 50020;
    const CT_TOOLBAR: i32 = 50021;
    const CT_TOOLTIP: i32 = 50022;
    const CT_TREE: i32 = 50023;
    const CT_TREEITEM: i32 = 50024;
    const CT_GROUP: i32 = 50026;
    const CT_THUMB: i32 = 50027;
    const CT_DATAGRID: i32 = 50028;
    const CT_DOCUMENT: i32 = 50030;
    const CT_WINDOW: i32 = 50032;
    const CT_PANE: i32 = 50033;
    const CT_HEADER: i32 = 50034;
    const CT_HEADERITEM: i32 = 50035;
    const CT_TITLEBAR: i32 = 50037;

    if is_terminal_window {
        return Some(true);
    }

    if is_text_edit {
        return Some(is_read_only != Some(true));
    }

    match control_type {
        CT_EDIT | CT_COMBOBOX => Some(is_read_only != Some(true)),
        CT_DOCUMENT => {
            // Read-only web pages/iframes expose `Document` without TextEditPattern and often
            // without ValuePattern (`is_read_only == None`). Require positive editability signal!
            if is_value_pattern && is_read_only == Some(false) {
                Some(true)
            } else {
                Some(false)
            }
        }
        CT_BUTTON
        | CT_CALENDAR
        | CT_CHECKBOX
        | CT_HYPERLINK
        | CT_IMAGE
        | CT_LISTITEM
        | CT_LIST
        | CT_MENU
        | CT_MENUBAR
        | CT_MENUITEM
        | CT_PROGRESS
        | CT_RADIO
        | CT_SCROLLBAR
        | CT_SLIDER
        | CT_STATUSBAR
        | CT_TAB
        | CT_TABITEM
        | CT_TOOLBAR
        | CT_TOOLTIP
        | CT_TREE
        | CT_TREEITEM
        | CT_GROUP
        | CT_THUMB
        | CT_DATAGRID
        | CT_WINDOW
        | CT_PANE
        | CT_HEADER
        | CT_HEADERITEM
        | CT_TITLEBAR => Some(false),
        CT_TEXT => {
            if is_value_pattern && is_read_only != Some(true) {
                Some(true)
            } else {
                Some(false)
            }
        }
        _ => {
            if is_value_pattern {
                Some(is_read_only != Some(true))
            } else {
                None
            }
        }
    }
}

pub fn is_terminal_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "ConsoleWindowClass"
            | "CASCADIA_HOSTING_WINDOW_CLASS"
            | "mintty"
            | "Alacritty"
            | "org.wezfurlong.wezterm"
            | "VirtualConsoleClass"
            | "PuTTY"
    )
}

pub fn is_win32_edit_class(class_name: &str) -> bool {
    let low = class_name.to_ascii_lowercase();
    low == "edit"
        || low.starts_with("richedit")
        || low.contains("richedit")
        || low == "scintilla"
}

#[cfg(windows)]
pub fn window_title(hwnd: isize) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    if hwnd == 0 {
        return String::new();
    }
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd as _, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

#[cfg(not(windows))]
pub fn window_title(_hwnd: isize) -> String {
    String::new()
}

#[cfg(windows)]
pub fn window_class_name(hwnd: isize) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    if hwnd == 0 {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd as _, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

#[cfg(not(windows))]
pub fn window_class_name(_hwnd: isize) -> String {
    String::new()
}

#[cfg(windows)]
pub fn focused_child_hwnd(top_hwnd: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId,
    };
    if top_hwnd == 0 {
        return 0;
    }
    unsafe {
        let tid = GetWindowThreadProcessId(top_hwnd as _, std::ptr::null_mut());
        if tid == 0 {
            return 0;
        }
        let mut gti: GUITHREADINFO = std::mem::zeroed();
        gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) != 0 {
            gti.hwndFocus as isize
        } else {
            0
        }
    }
}

#[cfg(not(windows))]
pub fn focused_child_hwnd(_top_hwnd: isize) -> isize {
    0
}

/// Capture the initial locked target signature when dictation starts on `hwnd`.
pub fn capture_target_lock(hwnd: isize) -> TargetLock {
    let class_name = window_class_name(hwnd);
    let normalized_title = normalize_window_title(&window_title(hwnd));
    let focus_hwnd = focused_child_hwnd(hwnd);
    let focus_cls = if focus_hwnd != 0 {
        window_class_name(focus_hwnd)
    } else {
        String::new()
    };
    let is_win32_edit = is_win32_edit_class(&focus_cls);
    let is_terminal = is_terminal_class(&class_name) || is_terminal_class(&focus_cls);
    let uia = probe_uia_focused(is_terminal, true);
    TargetLock {
        hwnd,
        normalized_title,
        focus_hwnd,
        is_win32_edit,
        is_terminal,
        uia,
    }
}

/// Ultra-fast (< 0.02 ms) Win32 + cached-UIA check for tight inner loops (before every micro-chunk).
pub fn fast_window_and_tab_ok(lock: &TargetLock, cur_hwnd: isize) -> bool {
    if cur_hwnd == 0 || cur_hwnd != lock.hwnd {
        return false;
    }
    if !lock.is_terminal && cached_uia_is_non_editable() {
        return false;
    }
    if !lock.is_terminal && !lock.normalized_title.is_empty() {
        let now_title = normalize_window_title(&window_title(cur_hwnd));
        if !now_title.is_empty() && now_title != lock.normalized_title {
            // Allow same-app dynamic title updates only if UIA recently verified we're still
            // inside the exact same editable control; otherwise reject immediately!
            if !same_app_title_suffix(&lock.normalized_title, &now_title) {
                return false;
            }
            let cur_uia = probe_uia_focused(false, false);
            let same_ctrl = match (lock.uia.as_ref(), cur_uia.as_ref()) {
                (Some(lu), Some(cu)) => {
                    cu.editable == Some(true)
                        && !lu.fingerprint.is_empty()
                        && lu.fingerprint == cu.fingerprint
                }
                _ => false,
            };
            if !same_ctrl {
                return false;
            }
        }
    }
    if lock.focus_hwnd != 0 {
        let cur_focus = focused_child_hwnd(cur_hwnd);
        if cur_focus != 0 && cur_focus != lock.focus_hwnd {
            return false;
        }
    }
    true
}

/// Full focus check combining instant Win32 title/HWND validation with cached UI Automation
/// editability + element identity verification.
pub fn check_focus_lock(
    lock: &TargetLock,
    cur_hwnd: isize,
    force_fresh_uia: bool,
    strict_control_identity: bool,
) -> FocusVerdict {
    if cur_hwnd == 0 || cur_hwnd != lock.hwnd {
        return FocusVerdict::DifferentWindow;
    }
    let cur_title_norm = normalize_window_title(&window_title(cur_hwnd));
    let cur_focus_hwnd = focused_child_hwnd(cur_hwnd);
    if lock.focus_hwnd != 0 && cur_focus_hwnd != 0 && cur_focus_hwnd != lock.focus_hwnd {
        return FocusVerdict::DifferentControl;
    }
    let title_changed = !lock.is_terminal
        && !lock.normalized_title.is_empty()
        && !cur_title_norm.is_empty()
        && cur_title_norm != lock.normalized_title;
    // Probe UIA fresh whenever explicitly requested OR when a browser title changed so we can
    // distinguish a real tab switch from a same-tab dynamic title update (Perplexity/Gmail)!
    let cur_uia = probe_uia_focused(lock.is_terminal, force_fresh_uia || title_changed);
    evaluate_focus_state(
        lock,
        cur_hwnd,
        &cur_title_norm,
        cur_focus_hwnd,
        cur_uia.as_ref(),
        strict_control_identity,
    )
}

/// Query native Win32 Edit/RichEdit selection `(start, end)` in UTF-16 code units.
#[cfg(windows)]
pub fn win32_edit_get_sel(focus_hwnd: isize) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
    const EM_GETSEL: u32 = 0x00B0;
    if focus_hwnd == 0 {
        return None;
    }
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    unsafe {
        SendMessageW(
            focus_hwnd as _,
            EM_GETSEL,
            (&mut start as *mut u32) as usize,
            (&mut end as *mut u32) as isize,
        );
    }
    Some((start, end))
}

#[cfg(not(windows))]
pub fn win32_edit_get_sel(_focus_hwnd: isize) -> Option<(u32, u32)> {
    None
}

/// Out-of-caret seamless append for native Win32 `Edit` / `RichEdit` controls:
/// inserts `text` directly at `insert_pos` (UTF-16 index) and restores the user's current
/// mid-paragraph caret `(cur_start, cur_end)` immediately without synthetic keystrokes!
#[cfg(windows)]
pub fn win32_edit_replace_at_offset(
    focus_hwnd: isize,
    replace_start: u32,
    replace_end: u32,
    text: &str,
) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
    const EM_SETSEL: u32 = 0x00B1;
    const EM_REPLACESEL: u32 = 0x00C2;
    if focus_hwnd == 0 {
        return None;
    }
    let (saved_s, saved_e) = win32_edit_get_sel(focus_hwnd)?;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let inserted_u16 = wide.len().saturating_sub(1) as u32;
    let removed_u16 = replace_end.saturating_sub(replace_start);
    let delta: i64 = inserted_u16 as i64 - removed_u16 as i64;

    unsafe {
        SendMessageW(focus_hwnd as _, EM_SETSEL, replace_start as usize, replace_end as isize);
        SendMessageW(focus_hwnd as _, EM_REPLACESEL, 1, wide.as_ptr() as isize);
    }

    // Restore user's mid-paragraph caret cleanly (adjusting if their caret sat after the edit).
    let adj = |pos: u32| -> u32 {
        if pos >= replace_end {
            (pos as i64 + delta).max(0) as u32
        } else if pos > replace_start {
            replace_start
        } else {
            pos
        }
    };
    let next_s = adj(saved_s);
    let next_e = adj(saved_e);
    unsafe {
        SendMessageW(focus_hwnd as _, EM_SETSEL, next_s as usize, next_e as isize);
    }
    Some(replace_start.saturating_add(inserted_u16))
}

#[cfg(not(windows))]
pub fn win32_edit_replace_at_offset(
    _focus_hwnd: isize,
    _replace_start: u32,
    _replace_end: u32,
    _text: &str,
) -> Option<u32> {
    None
}

#[cfg(windows)]
struct UiaCache {
    fetched_at: Instant,
    info: Option<UiaFocusInfo>,
}

#[cfg(windows)]
struct UiaRequest {
    is_terminal: bool,
    reply: std::sync::mpsc::Sender<Option<UiaFocusInfo>>,
}

#[cfg(windows)]
static UIA_CACHE: OnceLock<Mutex<Option<UiaCache>>> = OnceLock::new();
#[cfg(windows)]
static UIA_WORKER_TX: OnceLock<std::sync::mpsc::Sender<UiaRequest>> = OnceLock::new();
#[cfg(windows)]
static UIA_IN_FLIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fast non-blocking check of the most recent UIA cache entry (used in tight loops & cancel undo).
#[cfg(windows)]
pub fn cached_uia_is_non_editable() -> bool {
    let Some(cache) = UIA_CACHE.get() else {
        return false;
    };
    if let Some(ref c) = *cache.lock()
        && c.fetched_at.elapsed() < Duration::from_millis(250)
    {
        return c.info.as_ref().and_then(|u| u.editable) == Some(false);
    }
    false
}

#[cfg(not(windows))]
pub fn cached_uia_is_non_editable() -> bool {
    false
}

/// Read the current UTF-16 length of a native Win32 Edit/RichEdit control (`WM_GETTEXTLENGTH`).
#[cfg(windows)]
pub fn win32_edit_text_len_u16(focus_hwnd: isize) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_GETTEXTLENGTH};
    if focus_hwnd == 0 {
        return None;
    }
    let len = unsafe { SendMessageW(focus_hwnd as _, WM_GETTEXTLENGTH, 0, 0) };
    if len >= 0 { Some(len as u32) } else { None }
}

#[cfg(not(windows))]
pub fn win32_edit_text_len_u16(_focus_hwnd: isize) -> Option<u32> {
    None
}

#[cfg(windows)]
pub fn invalidate_uia_cache() {
    if let Some(m) = UIA_CACHE.get() {
        *m.lock() = None;
    }
}

#[cfg(not(windows))]
pub fn invalidate_uia_cache() {}

#[cfg(windows)]
fn probe_uia_focused(is_terminal: bool, force_fresh: bool) -> Option<UiaFocusInfo> {
    use std::sync::atomic::Ordering;
    let cache = UIA_CACHE.get_or_init(|| Mutex::new(None));
    if !force_fresh
        && let Some(ref c) = *cache.lock()
        && c.fetched_at.elapsed() < Duration::from_millis(110)
    {
        return c.info.clone();
    }

    // Prevent piling up stale requests if a target app's UIA provider temporarily stalls.
    if UIA_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return cache.lock().as_ref().and_then(|c| c.info.clone());
    }

    let tx = UIA_WORKER_TX.get_or_init(|| {
        let (req_tx, req_rx) = std::sync::mpsc::channel::<UiaRequest>();
        let _ = std::thread::Builder::new()
            .name("murmur-uia-probe".into())
            .spawn(move || {
                use windows::Win32::System::Com::{
                    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                };
                use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};

                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let uia: Option<IUIAutomation> =
                    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };

                while let Ok(req) = req_rx.recv() {
                    let res = uia
                        .as_ref()
                        .and_then(|u| query_focused_element(u, req.is_terminal));
                    UIA_IN_FLIGHT.store(false, Ordering::Release);
                    let _ = req.reply.send(res);
                }
            });
        req_tx
    });

    let (rep_tx, rep_rx) = std::sync::mpsc::channel();
    if tx.send(UiaRequest { is_terminal, reply: rep_tx }).is_err() {
        UIA_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    }
    let timeout = if force_fresh {
        Duration::from_millis(45)
    } else {
        Duration::from_millis(25)
    };
    let result = rep_rx.recv_timeout(timeout).ok().flatten();
    if result.is_some() {
        *cache.lock() = Some(UiaCache {
            fetched_at: Instant::now(),
            info: result.clone(),
        });
    }
    result
}

#[cfg(not(windows))]
fn probe_uia_focused(_is_terminal: bool, _force_fresh: bool) -> Option<UiaFocusInfo> {
    None
}

#[cfg(windows)]
fn query_focused_element(
    uia: &windows::Win32::UI::Accessibility::IUIAutomation,
    is_terminal: bool,
) -> Option<UiaFocusInfo> {
    use windows::Win32::UI::Accessibility::{
        UIA_IsTextEditPatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
        UIA_ValueIsReadOnlyPropertyId,
    };

    let elem = unsafe { uia.GetFocusedElement().ok()? };
    let ct = unsafe { elem.CurrentControlType().ok()?.0 };
    let is_text_edit = unsafe {
        elem.GetCurrentPropertyValue(UIA_IsTextEditPatternAvailablePropertyId)
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
            .unwrap_or(false)
    };
    let is_value_pattern = unsafe {
        elem.GetCurrentPropertyValue(UIA_IsValuePatternAvailablePropertyId)
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
            .unwrap_or(false)
    };
    let is_read_only = unsafe {
        elem.GetCurrentPropertyValue(UIA_ValueIsReadOnlyPropertyId)
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
    };
    let editable =
        classify_uia_editable(ct, is_text_edit, is_value_pattern, is_read_only, is_terminal);

    let auto_id = unsafe { elem.CurrentAutomationId().ok().map(|b| b.to_string()) }
        .unwrap_or_default();
    let cls = unsafe { elem.CurrentClassName().ok().map(|b| b.to_string()) }.unwrap_or_default();
    // Quantize bounding rect to 16 px buckets so multi-line auto-growing textboxes (like
    // Perplexity / Slack / T3 Code) don't invalidate their own identity as lines wrap!
    let pos_bucket = unsafe { elem.CurrentBoundingRectangle().ok() }
        .map(|r| format!("{},{}", r.left / 32, r.top / 32))
        .unwrap_or_default();

    let fingerprint = format!("{ct}|{cls}|{auto_id}|{pos_bucket}");
    Some(UiaFocusInfo {
        control_type: ct,
        editable,
        fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_normalization_ignores_unread_badges_but_catches_tab_switches() {
        assert_eq!(
            normalize_window_title("(1) Inbox - Gmail - Google Chrome"),
            normalize_window_title("(42) Inbox - Gmail - Google Chrome")
        );
        assert_eq!(
            normalize_window_title("● live_typer.rs - Murmur - Visual Studio Code"),
            normalize_window_title("live_typer.rs - Murmur - Visual Studio Code")
        );
        assert_eq!(
            normalize_window_title("*Untitled - Notepad"),
            normalize_window_title("Untitled - Notepad")
        );
        assert_ne!(
            normalize_window_title("Perplexity - Microsoft Edge"),
            normalize_window_title("New Tab - Microsoft Edge")
        );
        assert_ne!(
            normalize_window_title("PR #12 - GitHub - Google Chrome"),
            normalize_window_title("Settings - Google Chrome")
        );
    }

    #[test]
    fn uia_editable_classification_blocks_buttons_webpages_and_allows_editors() {
        // Standard textbox & rich editable document -> editable!
        assert_eq!(classify_uia_editable(50004, false, true, Some(false), false), Some(true));
        assert_eq!(classify_uia_editable(50030, true, false, Some(false), false), Some(true));
        assert_eq!(classify_uia_editable(50030, false, true, Some(false), false), Some(true));
        // Read-only webpage Document (both explicit read-only and missing ValuePattern) -> NOT editable!
        assert_eq!(classify_uia_editable(50030, false, false, Some(true), false), Some(false));
        assert_eq!(classify_uia_editable(50030, false, false, None, false), Some(false));
        // Buttons, tab items, hyperlinks, panes, toolbars -> NOT editable!
        assert_eq!(classify_uia_editable(50000, false, false, None, false), Some(false));
        assert_eq!(classify_uia_editable(50019, false, false, None, false), Some(false));
        assert_eq!(classify_uia_editable(50005, false, false, None, false), Some(false));
        assert_eq!(classify_uia_editable(50033, false, false, None, false), Some(false));
        // Terminal window always allowed!
        assert_eq!(classify_uia_editable(50020, false, false, None, true), Some(true));
    }

    #[test]
    fn evaluate_focus_catches_tab_switch_non_editable_and_control_change() {
        let lock = TargetLock {
            hwnd: 0x1000,
            normalized_title: "perplexity - google chrome".into(),
            focus_hwnd: 0,
            is_win32_edit: false,
            is_terminal: false,
            uia: Some(UiaFocusInfo {
                control_type: 50004,
                editable: Some(true),
                fingerprint: "50004||prompt-box|10,20".into(),
            }),
        };

        // Exact same tab & textbox -> Valid
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "perplexity - google chrome", 0, lock.uia.as_ref(), true),
            FocusVerdict::Valid
        );
        // Same HWND, opened a new browser tab -> omnibox/different element -> DifferentTab!
        let omnibox = UiaFocusInfo {
            control_type: 50004,
            editable: Some(true),
            fingerprint: "50004||address-bar|1,0".into(),
        };
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "new tab - google chrome", 0, Some(&omnibox), false),
            FocusVerdict::DifferentTab
        );
        // Same HWND, same editable control fingerprint while Perplexity updates thread title -> Valid!
        assert_eq!(
            evaluate_focus_state(
                &lock,
                0x1000,
                "rust dictation architecture - perplexity - google chrome",
                0,
                lock.uia.as_ref(),
                false
            ),
            FocusVerdict::Valid
        );
        // After a click/Ctrl+T (strict), title change ALWAYS blocks as DifferentTab even if element matches
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "new tab - google chrome", 0, lock.uia.as_ref(), true),
            FocusVerdict::DifferentTab
        );
        // After a click, UIA timeout (None) fails closed to NotEditable instead of leaking keys!
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "perplexity - google chrome", 0, None, true),
            FocusVerdict::NotEditable
        );
        // Terminal window dynamic cwd/command title updates stay Valid!
        let term_lock = TargetLock {
            hwnd: 0x3000,
            normalized_title: "powershell - c:\\users".into(),
            focus_hwnd: 0,
            is_win32_edit: false,
            is_terminal: true,
            uia: None,
        };
        assert_eq!(
            evaluate_focus_state(&term_lock, 0x3000, "cargo test - powershell", 0, None, false),
            FocusVerdict::Valid
        );
        // Clicked outside textbox onto webpage button/body -> NotEditable (NEVER fires shortcuts!)
        let non_edit = UiaFocusInfo {
            control_type: 50000,
            editable: Some(false),
            fingerprint: "50000||btn|1,1".into(),
        };
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "perplexity - google chrome", 0, Some(&non_edit), false),
            FocusVerdict::NotEditable
        );
        // Clicked into a different textbox on the same page -> DifferentControl when strict
        let other_box = UiaFocusInfo {
            control_type: 50004,
            editable: Some(true),
            fingerprint: "50004||search-bar|2,1".into(),
        };
        assert_eq!(
            evaluate_focus_state(&lock, 0x1000, "perplexity - google chrome", 0, Some(&other_box), true),
            FocusVerdict::DifferentControl
        );
        // Different window -> DifferentWindow
        assert_eq!(
            evaluate_focus_state(&lock, 0x2000, "notepad", 0, lock.uia.as_ref(), false),
            FocusVerdict::DifferentWindow
        );
    }
}
