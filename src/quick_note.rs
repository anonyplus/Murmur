//! Native Windows floating always-on-top **Liquid Glass Quick Note / Scratchpad** window.
//!
//! Designed for dedicated dictation directly into an editable scratchpad without injecting
//! keystrokes into background apps:
//! - Frameless Win11 DWM rounded-corner Studio Glass frame (`#0E1015` dark / `#F6F7FA` light)
//!   with a draggable header (`HTCAPTION`), 8-edge resize handles,
//!   and per-monitor DPI scaling (`WM_DPICHANGED`).
//! - Native Win32 multiline `"EDIT"` control with `"Segoe UI Variable Text"` typography,
//!   automatic Arabic RTL + English LTR bidirectional alignment, `Ctrl+A` select all,
//!   `Ctrl+C` / `Ctrl+V` clipboard support, and a pure-Rust multi-level **`NoteUndoStack`**
//!   (`Ctrl+Z` undo, `Ctrl+Y` / `Ctrl+Shift+Z` redo, 100 snapshots, 700 ms typing coalescing).
//! - Live utterance insertion anchor so dictating multiple sentences appends cleanly without
//!   overwriting prior paragraphs, while saving pre-dictation snapshots onto the undo stack.
//! - Header action bar: `Rec`/`Stop`, warm-gold `★` Star (syncs to SQLite History),
//!   `Copy` (with 1.6 s `"Copied ✓"` feedback), undoable `Clear`, and `×` Close.

use crate::settings::{ColorTheme, QuickNoteAppearance, QuickNoteCorner};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

/// Default maximum undo history depth for `NoteUndoStack`.
#[allow(dead_code)]
pub const DEFAULT_UNDO_CAPACITY: usize = 100;
/// Default coalescing window for rapid consecutive single-character typing edits.
#[allow(dead_code)]
pub const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(700);

#[derive(Clone)]
pub struct QuickNoteCallbacks {
    /// Fired when the user clicks the Record / Stop button in the Quick Note header.
    pub on_toggle_record: Arc<dyn Fn() + Send + Sync>,
    /// Fired when the user clicks Star (`★`) in the Quick Note header: `(history_id, current_text)`.
    pub on_toggle_star: Arc<dyn Fn(Option<i64>, String) + Send + Sync>,
    /// Fired when the user manually edits the note text (debounced or on focus loss/copy/close):
    /// `(history_id, updated_text)`.
    pub on_text_edited: Arc<dyn Fn(Option<i64>, String) + Send + Sync>,
}

#[cfg(windows)]
#[allow(dead_code)]
enum NoteCommand {
    OpenForDictation,
    Show,
    Hide,
    UpdateLiveText(String),
    CommitDictation {
        final_text: String,
        history_id: Option<i64>,
        starred: bool,
        status_msg: String,
    },
    SetRecordingState {
        recording: bool,
        transcribing: bool,
        status_msg: String,
    },
    SetStarred {
        history_id: Option<i64>,
        starred: bool,
    },
    ApplyTheme {
        dark_mode: bool,
        color_theme: ColorTheme,
        accent_rgb: (u8, u8, u8),
        appearance: QuickNoteAppearance,
    },
    Destroy,
}

struct SharedNoteState {
    enabled: bool,
    text: String,
    #[cfg(windows)]
    queue: VecDeque<NoteCommand>,
    #[cfg(not(windows))]
    visible: bool,
    #[cfg(not(windows))]
    stream_anchor: String,
    #[cfg(not(windows))]
    stream_active: bool,
    #[cfg(not(windows))]
    history_id: Option<i64>,
    #[cfg(not(windows))]
    starred: bool,
    #[cfg(not(windows))]
    recording: bool,
    #[cfg(not(windows))]
    transcribing: bool,
    #[cfg(not(windows))]
    dark_mode: bool,
    #[cfg(not(windows))]
    accent_rgb: (u8, u8, u8),
}

#[derive(Clone)]
pub struct QuickNoteWindow {
    shared: Arc<Mutex<SharedNoteState>>,
    #[cfg(windows)]
    hwnd_atomic: Arc<AtomicIsize>,
    #[cfg(windows)]
    visible_atomic: Arc<AtomicBool>,
}

impl QuickNoteWindow {
    #[allow(dead_code)]
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new(Mutex::new(SharedNoteState {
                enabled: false,
                text: String::new(),
                #[cfg(windows)]
                queue: VecDeque::new(),
                #[cfg(not(windows))]
                visible: false,
                #[cfg(not(windows))]
                stream_anchor: String::new(),
                #[cfg(not(windows))]
                stream_active: false,
                #[cfg(not(windows))]
                history_id: None,
                #[cfg(not(windows))]
                starred: false,
                #[cfg(not(windows))]
                recording: false,
                #[cfg(not(windows))]
                transcribing: false,
                #[cfg(not(windows))]
                dark_mode: true,
                #[cfg(not(windows))]
                accent_rgb: (230, 153, 79),
            })),
            #[cfg(windows)]
            hwnd_atomic: Arc::new(AtomicIsize::new(0)),
            #[cfg(windows)]
            visible_atomic: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn spawn(
        dark_mode: bool,
        color_theme: ColorTheme,
        accent_rgb: (u8, u8, u8),
        appearance: QuickNoteAppearance,
        callbacks: QuickNoteCallbacks,
    ) -> Self {
        let shared = Arc::new(Mutex::new(SharedNoteState {
            enabled: true,
            text: String::new(),
            #[cfg(windows)]
            queue: VecDeque::new(),
            #[cfg(not(windows))]
            visible: false,
            #[cfg(not(windows))]
            stream_anchor: String::new(),
            #[cfg(not(windows))]
            stream_active: false,
            #[cfg(not(windows))]
            history_id: None,
            #[cfg(not(windows))]
            starred: false,
            #[cfg(not(windows))]
            recording: false,
            #[cfg(not(windows))]
            transcribing: false,
            #[cfg(not(windows))]
            dark_mode,
            #[cfg(not(windows))]
            accent_rgb,
        }));

        #[cfg(not(windows))]
        let _ = (color_theme, appearance, callbacks);

        #[cfg(windows)]
        let hwnd_atomic = Arc::new(AtomicIsize::new(0));
        #[cfg(windows)]
        let visible_atomic = Arc::new(AtomicBool::new(false));

        #[cfg(windows)]
        {
            let sh = Arc::clone(&shared);
            let hw = Arc::clone(&hwnd_atomic);
            let vis = Arc::clone(&visible_atomic);
            // Spawn completely non-blocking so startup never waits for a hidden Quick Note HWND;
            // any early commands pushed to `shared.queue` are drained immediately once created!
            let _ = std::thread::Builder::new()
                .name("murmur-quick-note".into())
                .spawn(move || {
                    win32_note::run_quick_note_thread(
                        sh,
                        hw,
                        vis,
                        dark_mode,
                        color_theme,
                        accent_rgb,
                        appearance,
                        callbacks,
                    );
                });
        }

        Self {
            shared,
            #[cfg(windows)]
            hwnd_atomic,
            #[cfg(windows)]
            visible_atomic,
        }
    }

    #[allow(dead_code)]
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
        #[cfg(windows)]
        {
            self.visible_atomic.load(Ordering::Acquire)
        }
        #[cfg(not(windows))]
        {
            self.shared.lock().visible
        }
    }

    /// Show and focus the floating Quick Note window and prepare an utterance insertion anchor
    /// at the end of existing text so live streaming appends cleanly without overwriting prior paragraphs!
    pub fn open_for_dictation(&self) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                self.visible_atomic.store(true, Ordering::Release);
                s.queue.push_back(NoteCommand::OpenForDictation);
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            s.visible = true;
            s.stream_anchor = s.text.clone();
            s.stream_active = true;
        }
    }

    /// Show the Quick Note window without starting a new dictation span.
    #[allow(dead_code)]
    pub fn show(&self) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                self.visible_atomic.store(true, Ordering::Release);
                s.queue.push_back(NoteCommand::Show);
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let mut s = self.shared.lock();
            if s.enabled {
                s.visible = true;
            }
        }
    }

    #[allow(dead_code)]
    pub fn hide(&self) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                self.visible_atomic.store(false, Ordering::Release);
                s.queue.push_back(NoteCommand::Hide);
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            self.shared.lock().visible = false;
        }
    }

    /// Stream live interim/committed words into the current utterance span (replacing only the
    /// live span after the utterance anchor so previous text stays intact!).
    pub fn update_live_text(&self, text: &str) {
        #[cfg(windows)]
        {
            let normalized = from_win32_newlines(text);
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                if let Some(NoteCommand::UpdateLiveText(existing)) = s.queue.back_mut() {
                    *existing = normalized;
                } else {
                    s.queue.push_back(NoteCommand::UpdateLiveText(normalized));
                }
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            if !s.stream_active {
                s.stream_anchor = s.text.clone();
                s.stream_active = true;
            }
            let normalized = from_win32_newlines(text);
            s.text = compose_utterance_text(&s.stream_anchor, &normalized);
        }
    }

    /// Commit the finalized utterance text, attach `history_id` + `starred` state, and update status text.
    pub fn commit_dictation(
        &self,
        final_text: &str,
        history_id: Option<i64>,
        starred: bool,
        status_msg: &str,
    ) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                s.queue.push_back(NoteCommand::CommitDictation {
                    final_text: from_win32_newlines(final_text),
                    history_id,
                    starred,
                    status_msg: status_msg.to_string(),
                });
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let _ = status_msg;
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            let base = if s.stream_active {
                s.stream_anchor.clone()
            } else {
                s.text.clone()
            };
            let normalized = from_win32_newlines(final_text);
            s.text = compose_utterance_text(&base, &normalized);
            s.stream_active = false;
            s.recording = false;
            s.transcribing = false;
            if history_id.is_some() {
                s.history_id = history_id;
                s.starred = starred;
            }
        }
    }

    /// Update live recording/transcribing indicator badge in the header.
    pub fn set_recording_state(&self, recording: bool, transcribing: bool, status_msg: &str) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                s.queue.push_back(NoteCommand::SetRecordingState {
                    recording,
                    transcribing,
                    status_msg: status_msg.to_string(),
                });
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let _ = status_msg;
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            if recording && !s.recording && !s.stream_active {
                s.stream_anchor = s.text.clone();
                s.stream_active = true;
            }
            s.recording = recording;
            s.transcribing = transcribing;
        }
    }

    /// Sync starred badge & linked history_id (e.g. after `on_toggle_star` persists to SQLite).
    pub fn set_starred(&self, history_id: Option<i64>, starred: bool) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                s.queue.push_back(NoteCommand::SetStarred {
                    history_id,
                    starred,
                });
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            s.history_id = history_id;
            s.starred = starred;
        }
    }

    /// Sync Dark/Light mode, ColorTheme, accent RGB, and Quick Note Appearance live with Settings.
    pub fn apply_theme(
        &self,
        dark_mode: bool,
        color_theme: ColorTheme,
        accent_rgb: (u8, u8, u8),
        appearance: QuickNoteAppearance,
    ) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                s.queue.push_back(NoteCommand::ApplyTheme {
                    dark_mode,
                    color_theme,
                    accent_rgb,
                    appearance,
                });
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let _ = (color_theme, appearance);
            let mut s = self.shared.lock();
            if !s.enabled {
                return;
            }
            s.dark_mode = dark_mode;
            s.accent_rgb = accent_rgb;
        }
    }

    /// Read current text in the Quick Note editor.
    #[allow(dead_code)]
    pub fn current_text(&self) -> String {
        self.shared.lock().text.clone()
    }

    /// Shut down the background Quick Note window thread cleanly.
    #[allow(dead_code)]
    pub fn destroy(&self) {
        #[cfg(windows)]
        {
            {
                let mut s = self.shared.lock();
                if !s.enabled {
                    return;
                }
                s.enabled = false;
                self.visible_atomic.store(false, Ordering::Release);
                s.queue.push_back(NoteCommand::Destroy);
            }
            self.notify_thread();
        }
        #[cfg(not(windows))]
        {
            let mut s = self.shared.lock();
            s.enabled = false;
            s.visible = false;
        }
    }

    #[cfg(windows)]
    fn notify_thread(&self) {
        let h = self.hwnd_atomic.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    h as windows_sys::Win32::Foundation::HWND,
                    win32_note::WM_NOTE_SYNC,
                    0,
                    0,
                );
            }
        }
    }
}

// ---------- Pure-Rust Undo/Redo Stack & Text Utilities ----------

/// Multi-level undo/redo snapshot stack for the Quick Note editor.
///
/// Supports bounded snapshot capacity (default 100), rapid single-step keystroke coalescing
/// within 700 ms, and explicit checkpoint boundaries for dictation commits, pastes, and Clear.
#[derive(Debug, Clone)]
pub struct NoteUndoStack {
    current: String,
    undo_stack: VecDeque<String>,
    redo_stack: Vec<String>,
    max_capacity: usize,
    coalesce_window: Duration,
    last_edit_at: Option<Instant>,
    last_was_coalesceable: bool,
}

impl Default for NoteUndoStack {
    fn default() -> Self {
        Self::new(DEFAULT_UNDO_CAPACITY)
    }
}

#[allow(dead_code)]
impl NoteUndoStack {
    pub fn new(max_capacity: usize) -> Self {
        Self::with_coalesce_window(max_capacity, DEFAULT_COALESCE_WINDOW)
    }

    pub fn with_coalesce_window(max_capacity: usize, coalesce_window: Duration) -> Self {
        Self {
            current: String::new(),
            undo_stack: VecDeque::with_capacity(max_capacity.min(128)),
            redo_stack: Vec::new(),
            max_capacity,
            coalesce_window,
            last_edit_at: None,
            last_was_coalesceable: false,
        }
    }

    /// Push a discrete checkpoint snapshot (non-coalescing; used for Clear, dictation commit, etc.).
    pub fn push(&mut self, text: String) {
        self.push_at(text, Instant::now(), false);
    }

    /// Push an interactive typing edit, coalescing rapid single-character insertions/deletions
    /// within `coalesce_window` while splitting on newlines or multi-character pastes/cuts.
    pub fn push_typing(&mut self, text: String, now: Instant) {
        let old_chars = self.current.chars().count();
        let new_chars = text.chars().count();
        let char_delta = new_chars.abs_diff(old_chars);
        let newline_changed = text.bytes().filter(|&b| b == b'\n').count()
            != self.current.bytes().filter(|&b| b == b'\n').count();
        let allow_coalesce = char_delta <= 1 && !newline_changed;
        self.push_at(text, now, allow_coalesce);
    }

    /// Push a text snapshot at an explicit timestamp `now`, optionally coalescing into the
    /// active typing burst if `allow_coalesce` is true and within `coalesce_window`.
    pub fn push_at(&mut self, text: String, now: Instant, allow_coalesce: bool) {
        if text == self.current {
            return;
        }
        self.redo_stack.clear();

        let should_coalesce = allow_coalesce
            && self.last_was_coalesceable
            && !self.undo_stack.is_empty()
            && self
                .last_edit_at
                .is_some_and(|prev| now.saturating_duration_since(prev) < self.coalesce_window);

        if should_coalesce {
            self.current = text;
            self.last_edit_at = Some(now);
            return;
        }

        if self.max_capacity > 0 {
            if self.undo_stack.len() >= self.max_capacity {
                self.undo_stack.pop_front();
            }
            let prev = std::mem::replace(&mut self.current, text);
            self.undo_stack.push_back(prev);
        } else {
            self.current = text;
        }

        if allow_coalesce {
            self.last_edit_at = Some(now);
            self.last_was_coalesceable = true;
        } else {
            self.last_edit_at = None;
            self.last_was_coalesceable = false;
        }
    }

    /// Step backward one snapshot (`Ctrl+Z`), returning the restored text if available.
    pub fn undo(&mut self) -> Option<String> {
        let prev = self.undo_stack.pop_back()?;
        let cur = std::mem::replace(&mut self.current, prev);
        self.redo_stack.push(cur);
        self.last_edit_at = None;
        self.last_was_coalesceable = false;
        Some(self.current.clone())
    }

    /// Step forward one snapshot (`Ctrl+Y` / `Ctrl+Shift+Z`), returning the restored text if available.
    pub fn redo(&mut self) -> Option<String> {
        let next = self.redo_stack.pop()?;
        if self.max_capacity > 0 {
            if self.undo_stack.len() >= self.max_capacity {
                self.undo_stack.pop_front();
            }
            let cur = std::mem::replace(&mut self.current, next);
            self.undo_stack.push_back(cur);
        } else {
            self.current = next;
        }
        self.last_edit_at = None;
        self.last_was_coalesceable = false;
        Some(self.current.clone())
    }

    #[allow(dead_code)]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[allow(dead_code)]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[allow(dead_code)]
    pub fn current(&self) -> &str {
        &self.current
    }
}

/// Convert `\n` / `\r` line endings into Windows `EDIT`-compatible `\r\n` without doubling existing `\r\n`.
#[allow(dead_code)]
pub fn to_win32_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\r\n");
            }
            '\n' => out.push_str("\r\n"),
            _ => out.push(ch),
        }
    }
    out
}

/// Normalize Windows `\r\n` (or stray `\r`) back into canonical `\n` for Murmur & SQLite storage.
pub fn from_win32_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Compose an existing note prefix (`stream_anchor`) with a new live or finalized utterance.
///
/// - Empty prefix -> returns trimmed-start utterance cleanly.
/// - Empty utterance -> returns `prefix` unchanged (no stray trailing spaces).
/// - Prefix ending in whitespace (`' '`, `'\t'`, `'\n'`) -> appends utterance directly without double spacing.
/// - Mid-paragraph append -> inserts a single space unless the utterance begins with closing punctuation.
pub fn compose_utterance_text(prefix: &str, utterance: &str) -> String {
    let u = utterance.trim_start();
    if u.is_empty() {
        return prefix.to_string();
    }
    if prefix.is_empty() {
        return u.to_string();
    }
    let ends_with_ws = prefix.chars().last().is_some_and(char::is_whitespace);
    let starts_with_punct = u.starts_with(|ch: char| {
        matches!(
            ch,
            '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،' | '؛' | ')' | ']' | '}'
        )
    });
    if ends_with_ws || starts_with_punct {
        format!("{prefix}{u}")
    } else {
        format!("{prefix} {u}")
    }
}

/// Detect dominant paragraph writing direction using UAX #9 first-strong character heuristic.
/// Returns `Some(true)` for RTL (Arabic / Hebrew / Syriac / Thaana), `Some(false)` for LTR,
/// or `None` if text contains no strong directional letters yet.
#[allow(dead_code)]
pub fn detect_rtl_direction(text: &str) -> Option<bool> {
    for ch in text.chars() {
        let cp = ch as u32;
        // Hebrew, Arabic, Syriac, Arabic Supplement, Thaana, NKo, Samaritan, Mandaic,
        // Arabic Extended-A/B, Arabic Presentation Forms-A/B.
        let is_rtl = matches!(
            cp,
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
        );
        if is_rtl {
            return Some(true);
        }
        if ch.is_alphabetic() {
            return Some(false);
        }
    }
    None
}

/// Count Unicode words and scalar characters for the footer live counter.
#[allow(dead_code)]
pub fn count_words_and_chars(text: &str) -> (usize, usize) {
    (text.split_whitespace().count(), text.chars().count())
}

// ---------- Native Windows 11 Liquid Glass Floating Quick Note Window ----------

#[cfg(windows)]
mod win32_note {
    use super::*;
    use std::ptr;
    use std::sync::mpsc::{self, Sender};
    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
        CreateCompatibleDC, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush,
        DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
        DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FF_SWISS,
        FW_MEDIUM, FW_REGULAR, FW_SEMIBOLD, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH,
        HDC, HFONT, InvalidateRect, LineTo, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint, MoveToEx, NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
        Polygon, RoundRect, SRCCOPY, ScreenToClient, SelectObject, SetBkColor,
        SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Controls::{
        EM_LIMITTEXT, EM_LINESCROLL, EM_SCROLLCARET, EM_SETMARGINS, EM_SETSEL, WM_MOUSELEAVE,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
        TrackMouseEvent, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, CS_HREDRAW, CS_VREDRAW, CallWindowProcW, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, EN_KILLFOCUS,
        ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, ES_WANTRETURN, GWL_EXSTYLE, GWLP_USERDATA,
        GWLP_WNDPROC, GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW,
        GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
        HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
        IDC_HAND, IsWindowVisible, KillTimer, LWA_ALPHA, LoadCursorW, MINMAXINFO, MSG, MoveWindow,
        PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetCursor,
        SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
        SetWindowLongW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, WA_INACTIVE,
        WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
        WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE,
        WM_NCDESTROY, WM_NCHITTEST, WM_NCPAINT, WM_PAINT, WM_SETCURSOR, WM_SETFOCUS, WM_SETFONT,
        WM_SIZE, WM_TIMER, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_EX_LAYERED,
        WS_EX_RIGHT, WS_EX_RTLREADING, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
        WS_VISIBLE,
    };

    pub const WM_NOTE_SYNC: u32 = WM_APP + 51;
    const WM_NOTE_EDIT_ACTION: u32 = WM_APP + 52;

    const EDIT_ACTION_UNDO: usize = 1;
    const EDIT_ACTION_REDO: usize = 2;

    const TIMER_DEBOUNCE_EDIT: usize = 1;
    const TIMER_COPY_FEEDBACK: usize = 2;
    const TIMER_PULSE: usize = 3;

    const DEBOUNCE_EDIT_MS: u32 = 600;
    const COPY_FEEDBACK_MS: u32 = 1600;
    const PULSE_INTERVAL_MS: u32 = 80;

    // Logical pixel geometry (96 DPI baseline)
    const INITIAL_W: i32 = 460;
    const INITIAL_H: i32 = 320;
    const MIN_W: i32 = 320;
    const MIN_H: i32 = 210;
    const MAX_W: i32 = 960;
    const MAX_H: i32 = 760;
    const HEADER_H: i32 = 44;
    const FOOTER_H: i32 = 28;
    const RESIZE_BORDER: i32 = 6;

    enum CallbackEvent {
        ToggleRecord,
        ToggleStar(Option<i64>, String),
        TextEdited(Option<i64>, String),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum HeaderButton {
        Record,
        Star,
        Copy,
        Clear,
        Close,
    }

    #[derive(Clone, Copy)]
    struct ButtonHit {
        kind: HeaderButton,
        rect: RECT,
    }

    #[inline]
    fn scale(px: i32, dpi: u32) -> i32 {
        ((px * dpi as i32) + 48) / 96
    }

    #[inline]
    const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    #[inline]
    const fn rgb_tuple(c: (u8, u8, u8)) -> COLORREF {
        rgb(c.0, c.1, c.2)
    }

    #[inline]
    fn blend_rgb(bg: (u8, u8, u8), fg: (u8, u8, u8), alpha: f32) -> (u8, u8, u8) {
        let a = alpha.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        (
            (bg.0 as f32 * inv + fg.0 as f32 * a).round() as u8,
            (bg.1 as f32 * inv + fg.1 as f32 * a).round() as u8,
            (bg.2 as f32 * inv + fg.2 as f32 * a).round() as u8,
        )
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    struct ThemePalette {
        frame_bg: (u8, u8, u8),
        editor_bg: (u8, u8, u8),
        editor_fg: (u8, u8, u8),
        editor_border: (u8, u8, u8),
        divider: (u8, u8, u8),
        text_primary: (u8, u8, u8),
        text_secondary: (u8, u8, u8),
        text_muted: (u8, u8, u8),
        btn_bg: (u8, u8, u8),
        btn_border: (u8, u8, u8),
        btn_hover_bg: (u8, u8, u8),
        btn_hover_border: (u8, u8, u8),
        btn_pressed_bg: (u8, u8, u8),
    }

    fn build_palette(dark: bool, theme: ColorTheme) -> ThemePalette {
        // Match Murmur's main Studio Glass dashboard palettes closely (subtle tonal depth,
        // calm obsidian/chalk backgrounds, crisp chamfered edges, zero harsh opaque boxes!).
        let frame_bg = match (theme, dark) {
            (ColorTheme::StudioAmber, true) => (14, 13, 15),
            (ColorTheme::StudioAmber, false) => (243, 239, 232),
            (ColorTheme::MineralJade, true) => (10, 15, 18),
            (ColorTheme::MineralJade, false) => (237, 242, 245),
            (ColorTheme::Rosewood, true) => (16, 12, 15),
            (ColorTheme::Rosewood, false) => (244, 238, 241),
            (ColorTheme::Monochrome, true) => (12, 13, 16),
            (ColorTheme::Monochrome, false) => (244, 245, 248),
        };
        if dark {
            let editor_bg = blend_rgb(frame_bg, (255, 255, 255), 0.036);
            ThemePalette {
                frame_bg,
                editor_bg,
                editor_fg: (241, 244, 250),
                editor_border: blend_rgb(frame_bg, (255, 255, 255), 0.095),
                divider: blend_rgb(frame_bg, (255, 255, 255), 0.070),
                text_primary: (243, 245, 250),
                text_secondary: (152, 160, 176),
                text_muted: (106, 114, 130),
                btn_bg: blend_rgb(frame_bg, (255, 255, 255), 0.055),
                btn_border: blend_rgb(frame_bg, (255, 255, 255), 0.12),
                btn_hover_bg: blend_rgb(frame_bg, (255, 255, 255), 0.105),
                btn_hover_border: blend_rgb(frame_bg, (255, 255, 255), 0.22),
                btn_pressed_bg: blend_rgb(frame_bg, (255, 255, 255), 0.14),
            }
        } else {
            let editor_bg = blend_rgb(frame_bg, (255, 255, 255), 0.62);
            ThemePalette {
                frame_bg,
                editor_bg,
                editor_fg: (18, 22, 30),
                editor_border: blend_rgb(frame_bg, (0, 0, 0), 0.095),
                divider: blend_rgb(frame_bg, (0, 0, 0), 0.075),
                text_primary: (18, 22, 30),
                text_secondary: (84, 92, 108),
                text_muted: (122, 130, 146),
                btn_bg: blend_rgb(frame_bg, (0, 0, 0), 0.042),
                btn_border: blend_rgb(frame_bg, (0, 0, 0), 0.11),
                btn_hover_bg: blend_rgb(frame_bg, (0, 0, 0), 0.080),
                btn_hover_border: blend_rgb(frame_bg, (0, 0, 0), 0.18),
                btn_pressed_bg: blend_rgb(frame_bg, (0, 0, 0), 0.115),
            }
        }
    }

    unsafe fn create_editor(hwnd: HWND, font: HFONT) -> HWND {
        unsafe {
            let edit_cls = to_wide_null("EDIT");
            let empty_str = to_wide_null("");
            let edit_style = WS_CHILD
                | WS_VISIBLE
                | (ES_MULTILINE as u32)
                | (ES_AUTOVSCROLL as u32)
                | (ES_WANTRETURN as u32)
                | (ES_NOHIDESEL as u32);
            let edit_hwnd = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                empty_str.as_ptr(),
                edit_style,
                0,
                0,
                100,
                100,
                hwnd,
                ptr::null_mut(),
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            );

            if !edit_hwnd.is_null() {
                SendMessageW(edit_hwnd, WM_SETFONT, font as usize, 0);
                // Remove Win32's default ~30 KB EDIT text limit.
                SendMessageW(edit_hwnd, EM_LIMITTEXT, 0, 0);

                // Subclass child EDIT for Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z / Ctrl+A support.
                let proc_addr = edit_subclass_proc as *const () as isize;
                let orig_proc = SetWindowLongPtrW(edit_hwnd, GWLP_WNDPROC, proc_addr);
                let sub_data = Box::new(EditSubclassData {
                    wheel_delta: 0,
                    parent_hwnd: hwnd,
                    orig_proc,
                });
                SetWindowLongPtrW(edit_hwnd, GWLP_USERDATA, Box::into_raw(sub_data) as isize);
            }

            edit_hwnd
        }
    }

    #[test]
    fn note_editor_scrolls_without_a_native_frame_or_scrollbar() {
        use windows_sys::Win32::UI::Controls::EM_GETFIRSTVISIBLELINE;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, SPI_GETWHEELSCROLLLINES, SystemParametersInfoW, WS_BORDER, WS_VSCROLL,
        };
        unsafe {
            let parent = CreateWindowExW(
                0,
                to_wide_null("STATIC").as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                240,
                120,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            assert!(!parent.is_null());
            let edit = create_editor(parent, ptr::null_mut());
            assert!(!edit.is_null());
            assert_eq!(
                GetWindowLongW(edit, GWL_STYLE) as u32 & (WS_BORDER | WS_VSCROLL),
                0
            );
            SetWindowTextW(edit, to_wide_null(&"test\r\n".repeat(50)).as_ptr());
            SendMessageW(edit, EM_LINESCROLL, 0, -100);
            let first = || SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
            let half = (-60i16 as u16 as usize) << 16;
            SendMessageW(edit, WM_MOUSEWHEEL, half, 0);
            assert_eq!(first(), 0);
            SendMessageW(edit, WM_MOUSEWHEEL, half, 0);
            let mut lines = 3u32;
            SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0);
            assert_eq!(first() > 0, lines != 0);
            DestroyWindow(parent);
        }
    }

    struct EditSubclassData {
        wheel_delta: i32,
        parent_hwnd: HWND,
        orig_proc: isize,
    }

    unsafe fn call_orig_wndproc(
        orig_proc: isize,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = orig_proc as *const ();
        let proc_fn: WNDPROC = if ptr.is_null() {
            None
        } else {
            Some(unsafe {
                std::mem::transmute::<
                    *const (),
                    unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
                >(ptr)
            })
        };
        unsafe { CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam) }
    }

    unsafe extern "system" fn edit_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let data_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut EditSubclassData;
        if data_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let (parent_hwnd, orig_proc) = unsafe { ((*data_ptr).parent_hwnd, (*data_ptr).orig_proc) };

        match msg {
            WM_MOUSEWHEEL => {
                // The multiline EDIT has no scrollbar. Accumulate precision wheel deltas
                // and preserve the user's Windows lines-per-notch setting.
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SPI_GETWHEELSCROLLLINES, SystemParametersInfoW,
                };
                let delta = unsafe { (*data_ptr).wheel_delta } + (wparam >> 16) as i16 as i32;
                unsafe {
                    (*data_ptr).wheel_delta = delta % 120;
                }
                let steps = delta / 120;
                if steps != 0 {
                    let mut lines = 3u32;
                    unsafe {
                        SystemParametersInfoW(
                            SPI_GETWHEELSCROLLLINES,
                            0,
                            (&raw mut lines).cast(),
                            0,
                        );
                        if lines == u32::MAX {
                            use windows_sys::Win32::UI::WindowsAndMessaging::{
                                SB_PAGEDOWN, SB_PAGEUP, WM_VSCROLL,
                            };
                            for _ in 0..steps.unsigned_abs() {
                                SendMessageW(
                                    hwnd,
                                    WM_VSCROLL,
                                    if steps > 0 { SB_PAGEUP } else { SB_PAGEDOWN } as usize,
                                    0,
                                );
                            }
                        } else {
                            SendMessageW(
                                hwnd,
                                EM_LINESCROLL,
                                0,
                                -(steps as isize) * lines as isize,
                            );
                        }
                    }
                }
                return 0;
            }
            WM_KEYDOWN => {
                let ctrl = (unsafe { GetKeyState(VK_CONTROL as i32) } as u16 & 0x8000) != 0;
                let shift = (unsafe { GetKeyState(VK_SHIFT as i32) } as u16 & 0x8000) != 0;
                let alt = (unsafe { GetKeyState(VK_MENU as i32) } as u16 & 0x8000) != 0;

                // Check `!alt` so international AltGr (Ctrl+Alt) keystrokes are never intercepted!
                if ctrl && !alt {
                    if wparam == b'Z' as usize && !shift {
                        unsafe {
                            SendMessageW(parent_hwnd, WM_NOTE_EDIT_ACTION, EDIT_ACTION_UNDO, 0);
                        }
                        return 0;
                    }
                    if (wparam == b'Y' as usize && !shift) || (wparam == b'Z' as usize && shift) {
                        unsafe {
                            SendMessageW(parent_hwnd, WM_NOTE_EDIT_ACTION, EDIT_ACTION_REDO, 0);
                        }
                        return 0;
                    }
                    if wparam == b'A' as usize && !shift {
                        unsafe {
                            SendMessageW(hwnd, EM_SETSEL, 0, -1);
                        }
                        return 0;
                    }
                }
            }
            WM_CHAR => {
                // Suppress warning beeps emitted by Win32 EDIT for intercepted Ctrl+A/Y/Z control chars.
                let ctrl = (unsafe { GetKeyState(VK_CONTROL as i32) } as u16 & 0x8000) != 0;
                let alt = (unsafe { GetKeyState(VK_MENU as i32) } as u16 & 0x8000) != 0;
                if ctrl && !alt && matches!(wparam, 0x01 | 0x19 | 0x1A) {
                    return 0;
                }
            }
            WM_NCDESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let _ = Box::from_raw(data_ptr);
                }
                return unsafe { call_orig_wndproc(orig_proc, hwnd, msg, wparam, lparam) };
            }
            _ => {}
        }

        unsafe { call_orig_wndproc(orig_proc, hwnd, msg, wparam, lparam) }
    }

    struct Fonts {
        title: HFONT,
        ui: HFONT,
        meta: HFONT,
        edit: HFONT,
    }

    impl Fonts {
        unsafe fn create(dpi: u32, font_size_tier: u8) -> Self {
            let edit_px = match font_size_tier {
                0 => 13,
                2 => 17,
                _ => 15,
            };
            unsafe {
                Self {
                    title: make_font(scale(14, dpi), FW_SEMIBOLD),
                    ui: make_font(scale(12, dpi), FW_MEDIUM),
                    meta: make_font(scale(11, dpi), FW_REGULAR),
                    edit: make_font(scale(edit_px, dpi), FW_REGULAR),
                }
            }
        }
    }

    impl Drop for Fonts {
        fn drop(&mut self) {
            unsafe {
                if !self.title.is_null() {
                    DeleteObject(self.title);
                }
                if !self.ui.is_null() {
                    DeleteObject(self.ui);
                }
                if !self.meta.is_null() {
                    DeleteObject(self.meta);
                }
                if !self.edit.is_null() {
                    DeleteObject(self.edit);
                }
            }
        }
    }

    unsafe fn make_font(px: i32, weight: u32) -> HFONT {
        let face = to_wide_null("Segoe UI Variable Text");
        unsafe {
            CreateFontW(
                -px.max(9),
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
                CLEARTYPE_QUALITY as u32,
                FF_SWISS as u32,
                face.as_ptr(),
            )
        }
    }

    struct WindowState {
        shared: Arc<Mutex<SharedNoteState>>,
        hwnd_atomic: Arc<AtomicIsize>,
        visible_atomic: Arc<AtomicBool>,
        cb_tx: Sender<CallbackEvent>,
        hwnd: HWND,
        edit_hwnd: HWND,
        dpi: u32,
        dark_mode: bool,
        color_theme: ColorTheme,
        accent_rgb: (u8, u8, u8),
        appearance: QuickNoteAppearance,
        fonts: Fonts,
        edit_bg_brush: HBRUSH,
        cursor_hand: *mut core::ffi::c_void,
        has_placed: bool,
        saved_rect: Option<RECT>,
        // Document & dictation state
        current_text: String,
        stream_anchor: String,
        stream_active: bool,
        last_streamed_live: String,
        undo_stack: NoteUndoStack,
        history_id: Option<i64>,
        starred: bool,
        recording: bool,
        transcribing: bool,
        status_msg: String,
        edit_rtl: bool,
        updating_programmatically: bool,
        dirty: bool,
        // Transient UI chrome state
        copied_feedback: bool,
        pulse_timer_active: bool,
        pulse_tick: u32,
        hovered_btn: Option<HeaderButton>,
        pressed_btn: Option<HeaderButton>,
        tracking_mouse: bool,
    }

    impl Drop for WindowState {
        fn drop(&mut self) {
            unsafe {
                if !self.edit_bg_brush.is_null() {
                    DeleteObject(self.edit_bg_brush);
                }
            }
        }
    }

    impl WindowState {
        fn palette(&self) -> ThemePalette {
            build_palette(self.dark_mode, self.color_theme)
        }

        fn header_buttons(&self, client_w: i32) -> [ButtonHit; 5] {
            let dpi = self.dpi;
            let header_h = scale(HEADER_H, dpi);
            let btn_h = scale(26, dpi);
            let top = (header_h - btn_h) / 2;
            let bottom = top + btn_h;
            let gap = scale(4, dpi);
            let mut right = client_w - scale(10, dpi);

            let close_w = scale(26, dpi);
            let close_rc = RECT {
                left: right - close_w,
                top,
                right,
                bottom,
            };
            right = close_rc.left - gap;

            let clear_w = scale(42, dpi);
            let clear_rc = RECT {
                left: right - clear_w,
                top,
                right,
                bottom,
            };
            right = clear_rc.left - gap;

            let copy_w = if self.copied_feedback {
                scale(66, dpi)
            } else {
                scale(42, dpi)
            };
            let copy_rc = RECT {
                left: right - copy_w,
                top,
                right,
                bottom,
            };
            right = copy_rc.left - gap;

            let star_w = scale(28, dpi);
            let star_rc = RECT {
                left: right - star_w,
                top,
                right,
                bottom,
            };
            right = star_rc.left - gap;

            let rec_w = scale(52, dpi);
            let rec_rc = RECT {
                left: right - rec_w,
                top,
                right,
                bottom,
            };

            [
                ButtonHit {
                    kind: HeaderButton::Record,
                    rect: rec_rc,
                },
                ButtonHit {
                    kind: HeaderButton::Star,
                    rect: star_rc,
                },
                ButtonHit {
                    kind: HeaderButton::Copy,
                    rect: copy_rc,
                },
                ButtonHit {
                    kind: HeaderButton::Clear,
                    rect: clear_rc,
                },
                ButtonHit {
                    kind: HeaderButton::Close,
                    rect: close_rc,
                },
            ]
        }

        fn hit_test_header_button(&self, client_w: i32, x: i32, y: i32) -> Option<HeaderButton> {
            for b in self.header_buttons(client_w) {
                if x >= b.rect.left && x < b.rect.right && y >= b.rect.top && y < b.rect.bottom {
                    return Some(b.kind);
                }
            }
            None
        }

        unsafe fn apply_dwm_attributes(&self) {
            unsafe {
                let corner = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    &corner as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );

                let dark_flag: i32 = i32::from(self.dark_mode);
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    &dark_flag as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );

                let border_col: COLORREF = 0xffff_fffe; // DWMWA_COLOR_NONE
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_BORDER_COLOR as u32,
                    &border_col as *const COLORREF as *const core::ffi::c_void,
                    std::mem::size_of::<COLORREF>() as u32,
                );

                // Smooth configurable Studio Glass translucency (`68%..=100%`)
                let alpha = (self.appearance.opacity.clamp(0.68, 1.0) * 255.0).round() as u8;
                let _ = SetLayeredWindowAttributes(self.hwnd, 0, alpha, LWA_ALPHA);

                // Dynamic always-on-top pin preference
                let z_after = if self.appearance.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                SetWindowPos(
                    self.hwnd,
                    z_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );

                self.apply_corner_region();
            }
        }

        unsafe fn apply_corner_region(&self) {
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rc) == 0 {
                    return;
                }
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w <= 0 || h <= 0 {
                    return;
                }
                match self.appearance.corner_style {
                    QuickNoteCorner::Crisp => {
                        // Native Win11 DWM rounded corner + crisp OS drop shadow
                        let _ = SetWindowRgn(self.hwnd, ptr::null_mut(), 1);
                    }
                    QuickNoteCorner::Rounded | QuickNoteCorner::ExtraRounded => {
                        let r = scale(self.appearance.corner_style.radius_px(), self.dpi);
                        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, r * 2, r * 2);
                        if !rgn.is_null() {
                            // Windows owns `rgn` once `SetWindowRgn` succeeds!
                            if SetWindowRgn(self.hwnd, rgn, 1) == 0 {
                                DeleteObject(rgn);
                            }
                        }
                    }
                }
            }
        }

        unsafe fn layout_editor(&self) {
            if self.edit_hwnd.is_null() {
                return;
            }
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rc) == 0 {
                    return;
                }
                let dpi = self.dpi;
                let pad_x = scale(14, dpi);
                let top = scale(HEADER_H, dpi) + scale(6, dpi);
                let bottom = (rc.bottom - scale(FOOTER_H, dpi) - scale(6, dpi)).max(top + 20);
                let w = (rc.right - pad_x * 2).max(40);
                let h = (bottom - top).max(20);
                MoveWindow(self.edit_hwnd, pad_x, top, w, h, 1);

                let margin = (scale(8, dpi).clamp(2, 32) as usize) & 0xFFFF;
                let margins_lparam = ((margin << 16) | margin) as isize;
                SendMessageW(
                    self.edit_hwnd,
                    EM_SETMARGINS,
                    (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                    margins_lparam,
                );
            }
        }

        unsafe fn invalidate_header(&self) {
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rc) != 0 {
                    rc.bottom = scale(HEADER_H, self.dpi) + scale(2, self.dpi);
                    InvalidateRect(self.hwnd, &rc, 0);
                }
            }
        }

        unsafe fn invalidate_footer(&self) {
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rc) != 0 {
                    rc.top = (rc.bottom - scale(FOOTER_H, self.dpi) - scale(2, self.dpi)).max(0);
                    InvalidateRect(self.hwnd, &rc, 0);
                }
            }
        }

        unsafe fn invalidate_all(&self) {
            unsafe {
                InvalidateRect(self.hwnd, ptr::null(), 0);
                if !self.edit_hwnd.is_null() {
                    InvalidateRect(self.edit_hwnd, ptr::null(), 1);
                }
            }
        }

        unsafe fn update_pulse_timer(&mut self) {
            let need_pulse = self.recording || self.transcribing;
            if need_pulse && !self.pulse_timer_active {
                unsafe {
                    SetTimer(self.hwnd, TIMER_PULSE, PULSE_INTERVAL_MS, None);
                }
                self.pulse_timer_active = true;
            } else if !need_pulse && self.pulse_timer_active {
                unsafe {
                    KillTimer(self.hwnd, TIMER_PULSE);
                }
                self.pulse_timer_active = false;
                self.pulse_tick = 0;
            }
        }

        unsafe fn sync_edit_direction(&mut self, text: &str) {
            let Some(is_rtl) = detect_rtl_direction(text) else {
                return;
            };
            if is_rtl == self.edit_rtl || self.edit_hwnd.is_null() {
                return;
            }
            self.edit_rtl = is_rtl;
            unsafe {
                let ex = GetWindowLongW(self.edit_hwnd, GWL_EXSTYLE) as u32;
                let rtl_bits = WS_EX_RTLREADING | WS_EX_RIGHT;
                let next = if is_rtl {
                    ex | rtl_bits
                } else {
                    ex & !rtl_bits
                };
                if next != ex {
                    SetWindowLongW(self.edit_hwnd, GWL_EXSTYLE, next as i32);
                    SetWindowPos(
                        self.edit_hwnd,
                        ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    InvalidateRect(self.edit_hwnd, ptr::null(), 1);
                }
            }
        }

        unsafe fn set_edit_text(&mut self, text_lf: &str, move_caret_to_end: bool) {
            self.current_text = text_lf.to_string();
            self.shared.lock().text = self.current_text.clone();

            if !self.edit_hwnd.is_null() {
                let win_text = to_win32_newlines(text_lf);
                let mut wide: Vec<u16> = win_text.encode_utf16().collect();
                let utf16_len = wide.len();
                wide.push(0);

                self.updating_programmatically = true;
                unsafe {
                    SetWindowTextW(self.edit_hwnd, wide.as_ptr());
                }
                self.updating_programmatically = false;

                unsafe {
                    self.sync_edit_direction(text_lf);
                }

                if move_caret_to_end {
                    unsafe {
                        SendMessageW(self.edit_hwnd, EM_SETSEL, utf16_len, utf16_len as isize);
                        SendMessageW(self.edit_hwnd, EM_SCROLLCARET, 0, 0);
                    }
                }
            }

            unsafe {
                self.invalidate_footer();
            }
        }

        unsafe fn read_edit_text(&self) -> String {
            if self.edit_hwnd.is_null() {
                return self.current_text.clone();
            }
            unsafe {
                let len = GetWindowTextLengthW(self.edit_hwnd);
                if len <= 0 {
                    return String::new();
                }
                let mut buf = vec![0u16; len as usize + 1];
                let copied = GetWindowTextW(self.edit_hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if copied <= 0 {
                    return String::new();
                }
                let raw = String::from_utf16_lossy(&buf[..copied as usize]);
                from_win32_newlines(&raw)
            }
        }

        unsafe fn flush_pending_edit(&mut self) {
            unsafe {
                KillTimer(self.hwnd, TIMER_DEBOUNCE_EDIT);
            }
            if self.dirty {
                self.dirty = false;
                let _ = self
                    .cb_tx
                    .send(CallbackEvent::TextEdited(self.history_id, self.current_text.clone()));
            }
        }

        unsafe fn schedule_debounced_edit(&mut self) {
            self.dirty = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_DEBOUNCE_EDIT, DEBOUNCE_EDIT_MS, None);
            }
        }

        unsafe fn on_user_edit_change(&mut self) {
            if self.updating_programmatically {
                return;
            }
            let text = unsafe { self.read_edit_text() };
            if text == self.current_text {
                return;
            }
            self.undo_stack.push_typing(text.clone(), Instant::now());
            self.current_text = text.clone();
            if self.stream_active && self.last_streamed_live.is_empty() {
                self.stream_anchor = text.clone();
            }
            self.shared.lock().text = text.clone();

            unsafe {
                self.sync_edit_direction(&text);
                self.schedule_debounced_edit();
                self.invalidate_footer();
            }
        }

        unsafe fn perform_undo(&mut self) {
            if let Some(restored) = self.undo_stack.undo() {
                self.stream_active = false;
                self.last_streamed_live.clear();
                unsafe {
                    self.set_edit_text(&restored, true);
                    self.schedule_debounced_edit();
                }
            }
        }

        unsafe fn perform_redo(&mut self) {
            if let Some(restored) = self.undo_stack.redo() {
                self.stream_active = false;
                self.last_streamed_live.clear();
                unsafe {
                    self.set_edit_text(&restored, true);
                    self.schedule_debounced_edit();
                }
            }
        }

        unsafe fn ensure_positioned(&mut self) {
            unsafe {
                if !self.has_placed {
                    let mut pt = POINT { x: 0, y: 0 };
                    let _ = GetCursorPos(&mut pt);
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

                    let dpi = {
                        let d = GetDpiForWindow(self.hwnd);
                        if d == 0 { 96 } else { d }
                    };
                    self.dpi = dpi;
                    let w = scale(INITIAL_W, dpi);
                    let h = scale(INITIAL_H, dpi);
                    let work_w = (work.right - work.left).max(w);
                    let work_h = (work.bottom - work.top).max(h);
                    let margin = scale(20, dpi);
                    // Upper-center-right placement so it stays visible yet clear of center focus.
                    let x_raw = work.left + (work_w * 58 / 100) - (w / 2);
                    let y_raw = work.top + (work_h * 16 / 100);
                    let x = x_raw.clamp(work.left + margin, (work.right - w - margin).max(work.left));
                    let y = y_raw.clamp(work.top + margin, (work.bottom - h - margin).max(work.top));

                    SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        w,
                        h,
                        SWP_NOACTIVATE,
                    );
                    self.saved_rect = Some(RECT {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    });
                    self.has_placed = true;
                    self.layout_editor();
                } else if let Some(rc) = self.saved_rect {
                    // Verify saved window rect stays within a connected monitor's work area.
                    let center = POINT {
                        x: (rc.left + rc.right) / 2,
                        y: (rc.top + rc.bottom) / 2,
                    };
                    let hmon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    let work = if GetMonitorInfoW(hmon, &mut mi) != 0 {
                        mi.rcWork
                    } else {
                        rc
                    };
                    let w = (rc.right - rc.left).max(scale(MIN_W, self.dpi));
                    let h = (rc.bottom - rc.top).max(scale(MIN_H, self.dpi));
                    let x = rc.left.clamp(work.left, (work.right - w).max(work.left));
                    let y = rc.top.clamp(work.top, (work.bottom - h).max(work.top));
                    SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
                }
            }
        }

        unsafe fn show_and_focus(&mut self, move_caret_to_end: bool) {
            unsafe {
                self.ensure_positioned();

                let fg = GetForegroundWindow();
                let fg_tid = if !fg.is_null() {
                    GetWindowThreadProcessId(fg, ptr::null_mut())
                } else {
                    0
                };
                let cur_tid = GetCurrentThreadId();
                let attached =
                    fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;

                ShowWindow(self.hwnd, SW_SHOW);
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = BringWindowToTop(self.hwnd);
                let _ = SetForegroundWindow(self.hwnd);
                if !self.edit_hwnd.is_null() {
                    let _ = SetFocus(self.edit_hwnd);
                    if move_caret_to_end {
                        let len = GetWindowTextLengthW(self.edit_hwnd).max(0) as usize;
                        SendMessageW(self.edit_hwnd, EM_SETSEL, len, len as isize);
                        SendMessageW(self.edit_hwnd, EM_SCROLLCARET, 0, 0);
                    }
                }

                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, 0);
                }

                self.visible_atomic.store(true, Ordering::Release);
                self.invalidate_all();
            }
        }

        unsafe fn hide_window(&mut self) {
            unsafe {
                self.flush_pending_edit();
                if IsWindowVisible(self.hwnd) != 0 {
                    let mut rc: RECT = std::mem::zeroed();
                    if GetWindowRect(self.hwnd, &mut rc) != 0 {
                        self.saved_rect = Some(rc);
                    }
                }
                ShowWindow(self.hwnd, SW_HIDE);
                self.visible_atomic.store(false, Ordering::Release);
            }
        }

        unsafe fn handle_button_click(&mut self, btn: HeaderButton) {
            match btn {
                HeaderButton::Record => {
                    let _ = self.cb_tx.send(CallbackEvent::ToggleRecord);
                    if !self.edit_hwnd.is_null() {
                        unsafe {
                            let _ = SetFocus(self.edit_hwnd);
                        }
                    }
                }
                HeaderButton::Star => {
                    unsafe {
                        self.flush_pending_edit();
                    }
                    if !self.current_text.trim().is_empty() || self.history_id.is_some() {
                        self.starred = !self.starred;
                        unsafe {
                            self.invalidate_header();
                        }
                    }
                    let _ = self
                        .cb_tx
                        .send(CallbackEvent::ToggleStar(self.history_id, self.current_text.clone()));
                    if !self.edit_hwnd.is_null() {
                        unsafe {
                            let _ = SetFocus(self.edit_hwnd);
                        }
                    }
                }
                HeaderButton::Copy => {
                    unsafe {
                        self.flush_pending_edit();
                    }
                    if !self.current_text.is_empty() {
                        if let Err(e) = crate::paste::copy_to_clipboard(&self.current_text) {
                            log::warn!("Quick Note copy failed: {e}");
                        } else {
                            self.copied_feedback = true;
                            unsafe {
                                SetTimer(self.hwnd, TIMER_COPY_FEEDBACK, COPY_FEEDBACK_MS, None);
                                self.invalidate_header();
                            }
                        }
                    }
                    if !self.edit_hwnd.is_null() {
                        unsafe {
                            let _ = SetFocus(self.edit_hwnd);
                        }
                    }
                }
                HeaderButton::Clear => {
                    unsafe {
                        self.flush_pending_edit();
                    }
                    if !self.current_text.is_empty() {
                        // Push empty snapshot so accidental Clear can be undone cleanly via Ctrl+Z!
                        self.undo_stack.push(String::new());
                    }
                    self.history_id = None;
                    self.starred = false;
                    self.stream_anchor.clear();
                    self.stream_active = false;
                    self.last_streamed_live.clear();
                    self.status_msg = "Cleared".into();
                    unsafe {
                        self.set_edit_text("", true);
                        self.invalidate_header();
                        if !self.edit_hwnd.is_null() {
                            let _ = SetFocus(self.edit_hwnd);
                        }
                    }
                }
                HeaderButton::Close => unsafe {
                    self.hide_window();
                },
            }
        }

        unsafe fn process_command(&mut self, cmd: NoteCommand) {
            match cmd {
                NoteCommand::OpenForDictation => {
                    self.stream_anchor = self.current_text.clone();
                    self.stream_active = true;
                    self.last_streamed_live.clear();
                    unsafe {
                        self.show_and_focus(true);
                    }
                }
                NoteCommand::Show => unsafe {
                    self.show_and_focus(false);
                },
                NoteCommand::Hide => unsafe {
                    self.hide_window();
                },
                NoteCommand::UpdateLiveText(live) => {
                    if !self.stream_active {
                        self.stream_anchor = self.current_text.clone();
                        self.stream_active = true;
                    }
                    self.last_streamed_live = live.clone();
                    let combined = compose_utterance_text(&self.stream_anchor, &live);
                    if combined != self.current_text {
                        unsafe {
                            self.set_edit_text(&combined, true);
                        }
                    }
                }
                NoteCommand::CommitDictation {
                    final_text,
                    history_id,
                    starred,
                    status_msg,
                } => {
                    let base = if self.stream_active {
                        self.stream_anchor.clone()
                    } else {
                        self.current_text.clone()
                    };
                    let committed = compose_utterance_text(&base, &final_text);
                    if committed != base {
                        // Ensure pre-dictation baseline is preserved so Ctrl+Z undoes the dictated chunk!
                        if self.undo_stack.current() != base {
                            self.undo_stack.push(base);
                        }
                        self.undo_stack.push(committed.clone());
                    }
                    if history_id.is_some() {
                        self.history_id = history_id;
                        self.starred = starred;
                    } else if self.history_id.is_none() {
                        self.starred = starred;
                    }
                    self.stream_active = false;
                    self.last_streamed_live.clear();
                    self.recording = false;
                    self.transcribing = false;
                    if !status_msg.is_empty() {
                        self.status_msg = status_msg;
                    }
                    unsafe {
                        self.update_pulse_timer();
                        self.set_edit_text(&committed, true);
                        self.invalidate_header();
                    }
                }
                NoteCommand::SetRecordingState {
                    recording,
                    transcribing,
                    status_msg,
                } => {
                    let started_now = recording && !self.recording;
                    if started_now && !self.stream_active {
                        self.stream_anchor = self.current_text.clone();
                        self.stream_active = true;
                        self.last_streamed_live.clear();
                    }
                    self.recording = recording;
                    self.transcribing = transcribing;
                    if !status_msg.is_empty() {
                        self.status_msg = status_msg;
                    } else if recording {
                        self.status_msg = "Listening...".into();
                    } else if transcribing {
                        self.status_msg = "Transcribing...".into();
                    } else {
                        self.status_msg = "Ready".into();
                    }
                    unsafe {
                        self.update_pulse_timer();
                        self.invalidate_header();
                    }
                }
                NoteCommand::SetStarred {
                    history_id,
                    starred,
                } => {
                    self.history_id = history_id;
                    self.starred = starred;
                    unsafe {
                        self.invalidate_header();
                    }
                }
                NoteCommand::ApplyTheme {
                    dark_mode,
                    color_theme,
                    accent_rgb,
                    appearance,
                } => {
                    let font_changed = appearance.font_size != self.appearance.font_size;
                    self.dark_mode = dark_mode;
                    self.color_theme = color_theme;
                    self.accent_rgb = accent_rgb;
                    self.appearance = appearance;
                    let pal = self.palette();
                    unsafe {
                        let new_brush = CreateSolidBrush(rgb_tuple(pal.editor_bg));
                        if !new_brush.is_null() {
                            if !self.edit_bg_brush.is_null() {
                                DeleteObject(self.edit_bg_brush);
                            }
                            self.edit_bg_brush = new_brush;
                        }
                        if font_changed {
                            let new_fonts = Fonts::create(self.dpi, self.appearance.font_size);
                            if !self.edit_hwnd.is_null() {
                                SendMessageW(
                                    self.edit_hwnd,
                                    WM_SETFONT,
                                    new_fonts.edit as usize,
                                    1,
                                );
                            }
                            self.fonts = new_fonts;
                        }
                        self.apply_dwm_attributes();
                        self.invalidate_all();
                    }
                }
                NoteCommand::Destroy => unsafe {
                    self.flush_pending_edit();
                    DestroyWindow(self.hwnd);
                },
            }
        }

        unsafe fn drain_commands(&mut self) {
            loop {
                let next = self.shared.lock().queue.pop_front();
                let Some(cmd) = next else {
                    break;
                };
                let is_destroy = matches!(cmd, NoteCommand::Destroy);
                unsafe {
                    self.process_command(cmd);
                }
                if is_destroy {
                    break;
                }
            }
        }

        unsafe fn paint(&self, hdc: HDC, client_rc: RECT) {
            let w = client_rc.right - client_rc.left;
            let h = client_rc.bottom - client_rc.top;
            if w <= 0 || h <= 0 {
                return;
            }
            unsafe {
                let mem_dc = CreateCompatibleDC(hdc);
                if mem_dc.is_null() {
                    return;
                }
                let bmp = CreateCompatibleBitmap(hdc, w, h);
                if bmp.is_null() {
                    DeleteDC(mem_dc);
                    return;
                }
                let old_bmp = SelectObject(mem_dc, bmp);

                self.paint_frame_contents(mem_dc, w, h);
                BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);

                SelectObject(mem_dc, old_bmp);
                DeleteObject(bmp);
                DeleteDC(mem_dc);
            }
        }

        unsafe fn paint_frame_contents(&self, dc: HDC, w: i32, h: i32) {
            let dpi = self.dpi;
            let pal = self.palette();
            let header_h = scale(HEADER_H, dpi);
            let footer_h = scale(FOOTER_H, dpi);

            unsafe {
                // 1. Studio Glass outer frame background
                let frame_rc = RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                let bg_brush = CreateSolidBrush(rgb_tuple(pal.frame_bg));
                FillRect(dc, &frame_rc, bg_brush);
                DeleteObject(bg_brush);

                // 3. Recessed rounded glass editor well matching Murmur's subtle_surface cards
                let well_x = scale(12, dpi);
                let well_top = header_h + scale(2, dpi);
                let well_bottom = (h - footer_h - scale(2, dpi)).max(well_top + 10);
                let well_r = match self.appearance.corner_style {
                    QuickNoteCorner::Crisp => scale(8, dpi),
                    QuickNoteCorner::Rounded => scale(12, dpi),
                    QuickNoteCorner::ExtraRounded => scale(16, dpi),
                };
                draw_rounded_rect(
                    dc,
                    RECT {
                        left: well_x,
                        top: well_top,
                        right: (w - well_x).max(well_x + 10),
                        bottom: well_bottom,
                    },
                    well_r,
                    rgb_tuple(pal.editor_bg),
                    rgb_tuple(pal.editor_border),
                );

                // 4. Subtle header & footer hairline dividers
                let div_brush = CreateSolidBrush(rgb_tuple(pal.divider));
                let h_div = RECT {
                    left: scale(14, dpi),
                    top: header_h - 1,
                    right: (w - scale(14, dpi)).max(scale(14, dpi)),
                    bottom: header_h,
                };
                FillRect(dc, &h_div, div_brush);
                let f_div = RECT {
                    left: scale(14, dpi),
                    top: h - footer_h,
                    right: (w - scale(14, dpi)).max(scale(14, dpi)),
                    bottom: h - footer_h + 1,
                };
                FillRect(dc, &f_div, div_brush);
                DeleteObject(div_brush);

                // 5. Header right action buttons
                let buttons = self.header_buttons(w);
                let buttons_left = buttons[0].rect.left;
                for btn in buttons {
                    self.paint_header_button(dc, btn, &pal);
                }

                // 6. Header left: Murmur signature 3-bar acoustic logo mark + lowercase "quick note"
                let mark_x = scale(16, dpi);
                let mark_cy = header_h / 2;
                let phase = (self.pulse_tick as f32) * 0.34;
                let bar_rgb = if self.recording {
                    (242, 95, 92) // Crimson #F25F5C
                } else if self.transcribing {
                    (245, 165, 36) // Warm amber finalizing pulse
                } else {
                    self.accent_rgb
                };
                let bar_hs: [i32; 3] = if self.recording {
                    [
                        scale((8.0 + 4.5 * phase.sin().abs()).round() as i32, dpi),
                        scale((12.0 + 5.0 * (phase + 1.1).sin().abs()).round() as i32, dpi),
                        scale((9.0 + 4.5 * (phase + 2.2).sin().abs()).round() as i32, dpi),
                    ]
                } else if self.transcribing {
                    [
                        scale((8.0 + 3.0 * phase.sin().abs()).round() as i32, dpi),
                        scale((14.0 + 3.0 * (phase + 0.9).sin().abs()).round() as i32, dpi),
                        scale((10.0 + 3.0 * (phase + 1.8).sin().abs()).round() as i32, dpi),
                    ]
                } else {
                    [scale(8, dpi), scale(14, dpi), scale(10, dpi)]
                };
                let bw = scale(3, dpi).max(2);
                let bgap = scale(5, dpi).max(4);
                for (i, bh) in bar_hs.iter().enumerate() {
                    let bx = mark_x + (i as i32) * bgap;
                    let col = if i == 1 {
                        bar_rgb
                    } else {
                        blend_rgb(pal.frame_bg, bar_rgb, 0.78)
                    };
                    let br = RECT {
                        left: bx,
                        top: mark_cy - bh / 2,
                        right: bx + bw,
                        bottom: mark_cy + (bh + 1) / 2,
                    };
                    draw_rounded_rect(dc, br, bw / 2 + 1, rgb_tuple(col), rgb_tuple(col));
                }

                SetBkMode(dc, TRANSPARENT as i32);
                let title_left = mark_x + bgap * 3 + scale(6, dpi);
                let title_w = scale(74, dpi);
                let max_title_right = (buttons_left - scale(6, dpi)).max(title_left);
                let title_right = (title_left + title_w).min(max_title_right);

                let old_font = SelectObject(dc, self.fonts.title);
                SetTextColor(dc, rgb_tuple(pal.text_primary));
                let mut title_rc = RECT {
                    left: title_left,
                    top: 0,
                    right: title_right,
                    bottom: header_h,
                };
                let title_wstr = to_wide_null("quick note");
                DrawTextW(
                    dc,
                    title_wstr.as_ptr(),
                    (title_wstr.len() - 1) as i32,
                    &mut title_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );

                // Compact status label beside title when room permits
                let status_left = title_right + scale(4, dpi);
                let status_right = buttons_left - scale(8, dpi);
                if status_right - status_left > scale(28, dpi) && !self.status_msg.is_empty() {
                    SelectObject(dc, self.fonts.meta);
                    let status_col = if self.recording {
                        (242, 95, 92)
                    } else if self.transcribing {
                        self.accent_rgb
                    } else {
                        pal.text_secondary
                    };
                    SetTextColor(dc, rgb_tuple(status_col));
                    let mut st_rc = RECT {
                        left: status_left,
                        top: scale(1, dpi),
                        right: status_right,
                        bottom: header_h,
                    };
                    let st_wstr = to_wide_null(&self.status_msg);
                    DrawTextW(
                        dc,
                        st_wstr.as_ptr(),
                        (st_wstr.len() - 1) as i32,
                        &mut st_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }

                // 7. Footer bar: quiet shortcut hint on left + live "{words} words · {chars} chars" on right
                SelectObject(dc, self.fonts.meta);
                SetTextColor(dc, rgb_tuple(pal.text_muted));

                let (words, chars) = count_words_and_chars(&self.current_text);
                let counter_text = format!("{words} words · {chars} chars");
                let counter_w = scale(136, dpi);
                let pad_x = scale(12, dpi);
                let counter_left = (w - pad_x - counter_w).max(pad_x);

                let hint_text = if w >= scale(420, dpi) {
                    "Ctrl+Z Undo · Ctrl+Y Redo · Drag header to move"
                } else {
                    "Ctrl+Z Undo · Ctrl+Y Redo"
                };

                if counter_left > pad_x + scale(40, dpi) {
                    let mut hint_rc = RECT {
                        left: pad_x,
                        top: h - footer_h,
                        right: counter_left - scale(6, dpi),
                        bottom: h,
                    };
                    let hint_w = to_wide_null(hint_text);
                    DrawTextW(
                        dc,
                        hint_w.as_ptr(),
                        (hint_w.len() - 1) as i32,
                        &mut hint_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }

                let mut cnt_rc = RECT {
                    left: counter_left,
                    top: h - footer_h,
                    right: w - pad_x,
                    bottom: h,
                };
                let cnt_w = to_wide_null(&counter_text);
                DrawTextW(
                    dc,
                    cnt_w.as_ptr(),
                    (cnt_w.len() - 1) as i32,
                    &mut cnt_rc,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                SelectObject(dc, old_font);
            }
        }

        unsafe fn paint_header_button(&self, dc: HDC, btn: ButtonHit, pal: &ThemePalette) {
            let hovered = self.hovered_btn == Some(btn.kind);
            let pressed = self.pressed_btn == Some(btn.kind);
            let radius = scale(7, self.dpi);

            let (fill_rgb, border_rgb, fg_rgb) = match btn.kind {
                HeaderButton::Record => {
                    if self.recording {
                        let base = (242, 95, 92);
                        let fill = if pressed {
                            blend_rgb(base, (0, 0, 0), 0.16)
                        } else if hovered {
                            blend_rgb(base, (255, 255, 255), 0.10)
                        } else {
                            base
                        };
                        (fill, blend_rgb(fill, (255, 255, 255), 0.22), (255, 255, 255))
                    } else {
                        let alpha = if pressed {
                            if self.dark_mode { 0.34 } else { 0.28 }
                        } else if hovered {
                            if self.dark_mode { 0.26 } else { 0.20 }
                        } else if self.dark_mode {
                            0.18
                        } else {
                            0.13
                        };
                        let fill = blend_rgb(pal.frame_bg, self.accent_rgb, alpha);
                        let border = blend_rgb(pal.frame_bg, self.accent_rgb, alpha + 0.30);
                        let fg = if self.dark_mode {
                            blend_rgb((245, 247, 252), self.accent_rgb, 0.45)
                        } else {
                            blend_rgb((18, 22, 32), self.accent_rgb, 0.65)
                        };
                        (fill, border, fg)
                    }
                }
                HeaderButton::Star => {
                    if self.starred {
                        let gold = (251, 191, 36); // #FBBF24
                        let alpha = if pressed {
                            0.30
                        } else if hovered {
                            0.24
                        } else {
                            0.16
                        };
                        (
                            blend_rgb(pal.frame_bg, gold, alpha),
                            blend_rgb(pal.frame_bg, gold, alpha + 0.28),
                            gold,
                        )
                    } else {
                        let fill = if pressed {
                            pal.btn_pressed_bg
                        } else if hovered {
                            pal.btn_hover_bg
                        } else {
                            pal.btn_bg
                        };
                        let border = if hovered || pressed {
                            pal.btn_hover_border
                        } else {
                            pal.btn_border
                        };
                        (fill, border, pal.text_secondary)
                    }
                }
                HeaderButton::Copy => {
                    if self.copied_feedback {
                        let emerald = if self.dark_mode {
                            (52, 211, 153)
                        } else {
                            (5, 150, 105)
                        };
                        (
                            blend_rgb(pal.frame_bg, emerald, 0.18),
                            blend_rgb(pal.frame_bg, emerald, 0.46),
                            emerald,
                        )
                    } else {
                        let fill = if pressed {
                            pal.btn_pressed_bg
                        } else if hovered {
                            pal.btn_hover_bg
                        } else {
                            pal.btn_bg
                        };
                        let border = if hovered || pressed {
                            pal.btn_hover_border
                        } else {
                            pal.btn_border
                        };
                        (fill, border, pal.text_primary)
                    }
                }
                HeaderButton::Clear => {
                    let fill = if pressed {
                        pal.btn_pressed_bg
                    } else if hovered {
                        pal.btn_hover_bg
                    } else {
                        pal.btn_bg
                    };
                    let border = if hovered || pressed {
                        pal.btn_hover_border
                    } else {
                        pal.btn_border
                    };
                    (fill, border, pal.text_secondary)
                }
                HeaderButton::Close => {
                    if hovered || pressed {
                        let coral = (242, 95, 92);
                        let alpha = if pressed { 0.34 } else { 0.22 };
                        (
                            blend_rgb(pal.frame_bg, coral, alpha),
                            blend_rgb(pal.frame_bg, coral, alpha + 0.26),
                            if self.dark_mode {
                                (255, 152, 150)
                            } else {
                                (204, 42, 46)
                            },
                        )
                    } else {
                        (pal.btn_bg, pal.btn_border, pal.text_secondary)
                    }
                }
            };

            unsafe {
                draw_rounded_rect(dc, btn.rect, radius, rgb_tuple(fill_rgb), rgb_tuple(border_rgb));

                let cx = (btn.rect.left + btn.rect.right) / 2;
                let cy = (btn.rect.top + btn.rect.bottom) / 2;

                match btn.kind {
                    HeaderButton::Star => {
                        let r_out = scale(7, self.dpi) as f32;
                        draw_star_icon(dc, cx, cy, r_out, self.starred, rgb_tuple(fg_rgb));
                    }
                    HeaderButton::Close => {
                        let half = scale(4, self.dpi).max(3);
                        draw_close_icon(dc, cx, cy, half, rgb_tuple(fg_rgb));
                    }
                    HeaderButton::Record | HeaderButton::Copy | HeaderButton::Clear => {
                        let label = match btn.kind {
                            HeaderButton::Record => {
                                if self.recording {
                                    "Stop"
                                } else if self.transcribing {
                                    "..."
                                } else {
                                    "Rec"
                                }
                            }
                            HeaderButton::Copy => {
                                if self.copied_feedback {
                                    "Copied ✓"
                                } else {
                                    "Copy"
                                }
                            }
                            HeaderButton::Clear => "Clear",
                            HeaderButton::Star | HeaderButton::Close => "",
                        };
                        let old_f = SelectObject(dc, self.fonts.ui);
                        SetBkMode(dc, TRANSPARENT as i32);
                        SetTextColor(dc, rgb_tuple(fg_rgb));
                        let mut r = btn.rect;
                        let w_label = to_wide_null(label);
                        DrawTextW(
                            dc,
                            w_label.as_ptr(),
                            (w_label.len() - 1) as i32,
                            &mut r,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        SelectObject(dc, old_f);
                    }
                }
            }
        }
    }

    unsafe fn draw_rounded_rect(
        dc: HDC,
        rc: RECT,
        radius: i32,
        fill: COLORREF,
        border: COLORREF,
    ) {
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, border);
            let brush = CreateSolidBrush(fill);
            let old_p = SelectObject(dc, pen);
            let old_b = SelectObject(dc, brush);
            let d = radius * 2;
            RoundRect(dc, rc.left, rc.top, rc.right, rc.bottom, d, d);
            SelectObject(dc, old_p);
            SelectObject(dc, old_b);
            DeleteObject(pen);
            DeleteObject(brush);
        }
    }

    unsafe fn draw_star_icon(
        dc: HDC,
        cx: i32,
        cy: i32,
        r_out: f32,
        filled: bool,
        color: COLORREF,
    ) {
        let r_in = r_out * 0.43;
        let mut pts = [POINT { x: 0, y: 0 }; 10];
        for (i, pt) in pts.iter_mut().enumerate() {
            let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
            let r = if i % 2 == 0 { r_out } else { r_in };
            pt.x = (cx as f32 + r * angle.cos()).round() as i32;
            pt.y = (cy as f32 + r * angle.sin()).round() as i32;
        }
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, color);
            let old_p = SelectObject(dc, pen);
            if filled {
                let brush = CreateSolidBrush(color);
                let old_b = SelectObject(dc, brush);
                Polygon(dc, pts.as_ptr(), pts.len() as i32);
                SelectObject(dc, old_b);
                DeleteObject(brush);
            } else {
                let null_b = GetStockObject(NULL_BRUSH);
                let old_b = SelectObject(dc, null_b);
                Polygon(dc, pts.as_ptr(), pts.len() as i32);
                SelectObject(dc, old_b);
            }
            SelectObject(dc, old_p);
            DeleteObject(pen);
        }
    }

    unsafe fn draw_close_icon(dc: HDC, cx: i32, cy: i32, half: i32, color: COLORREF) {
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, color);
            let old_p = SelectObject(dc, pen);
            let mut prev = POINT { x: 0, y: 0 };
            MoveToEx(dc, cx - half, cy - half, &mut prev);
            LineTo(dc, cx + half + 1, cy + half + 1);
            MoveToEx(dc, cx + half, cy - half, &mut prev);
            LineTo(dc, cx - half - 1, cy + half + 1);
            SelectObject(dc, old_p);
            DeleteObject(pen);
        }
    }

    unsafe extern "system" fn quick_note_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;

        if msg == WM_NCACTIVATE {
            return 1;
        }
        if msg == WM_NCCALCSIZE || msg == WM_NCPAINT {
            // Suppress default Win32 titlebar while retaining DWM rounded corners & shadow.
            return 0;
        }

        if state_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let st = unsafe { &mut *state_ptr };

        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                unsafe {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    st.paint(hdc, rc);
                    EndPaint(hwnd, &ps);
                }
                0
            }
            WM_CTLCOLOREDIT => {
                let hdc = wparam as HDC;
                let pal = st.palette();
                unsafe {
                    SetTextColor(hdc, rgb_tuple(pal.editor_fg));
                    SetBkColor(hdc, rgb_tuple(pal.editor_bg));
                }
                st.edit_bg_brush as LRESULT
            }
            WM_NCHITTEST => {
                let sx = (lparam & 0xFFFF) as i16 as i32;
                let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT { x: sx, y: sy };
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    ScreenToClient(hwnd, &mut pt);
                    GetClientRect(hwnd, &mut rc);
                }
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                let b = scale(RESIZE_BORDER, st.dpi);

                let on_left = pt.x < b;
                let on_right = pt.x >= w - b;
                let on_top = pt.y < b;
                let on_bottom = pt.y >= h - b;

                if on_top && on_left {
                    return HTTOPLEFT as LRESULT;
                }
                if on_top && on_right {
                    return HTTOPRIGHT as LRESULT;
                }
                if on_bottom && on_left {
                    return HTBOTTOMLEFT as LRESULT;
                }
                if on_bottom && on_right {
                    return HTBOTTOMRIGHT as LRESULT;
                }
                if on_left {
                    return HTLEFT as LRESULT;
                }
                if on_right {
                    return HTRIGHT as LRESULT;
                }
                if on_top {
                    return HTTOP as LRESULT;
                }
                if on_bottom {
                    return HTBOTTOM as LRESULT;
                }

                let header_h = scale(HEADER_H, st.dpi);
                if pt.y < header_h {
                    if st.hit_test_header_button(w, pt.x, pt.y).is_some() {
                        return HTCLIENT as LRESULT;
                    }
                    return HTCAPTION as LRESULT;
                }
                HTCLIENT as LRESULT
            }
            WM_GETMINMAXINFO => {
                if lparam != 0 {
                    let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                    mmi.ptMinTrackSize = POINT {
                        x: scale(MIN_W, st.dpi),
                        y: scale(MIN_H, st.dpi),
                    };
                    mmi.ptMaxTrackSize = POINT {
                        x: scale(MAX_W, st.dpi),
                        y: scale(MAX_H, st.dpi),
                    };
                }
                0
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam & 0xFFFF) as u32;
                if new_dpi >= 72 {
                    st.dpi = new_dpi;
                    unsafe {
                        let new_fonts = Fonts::create(new_dpi, st.appearance.font_size);
                        if !st.edit_hwnd.is_null() {
                            SendMessageW(st.edit_hwnd, WM_SETFONT, new_fonts.edit as usize, 1);
                        }
                        // Drop old fonts strictly AFTER child EDIT switches to new_fonts.edit!
                        st.fonts = new_fonts;
                        if lparam != 0 {
                            let suggested = &*(lparam as *const RECT);
                            SetWindowPos(
                                hwnd,
                                ptr::null_mut(),
                                suggested.left,
                                suggested.top,
                                suggested.right - suggested.left,
                                suggested.bottom - suggested.top,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        st.apply_corner_region();
                        st.layout_editor();
                        st.invalidate_all();
                    }
                }
                0
            }
            WM_SIZE => {
                unsafe {
                    st.apply_corner_region();
                    st.layout_editor();
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            }
            WM_EXITSIZEMOVE => {
                unsafe {
                    let mut rc: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut rc) != 0 {
                        st.saved_rect = Some(rc);
                    }
                }
                0
            }
            WM_SETFOCUS => {
                if !st.edit_hwnd.is_null() {
                    unsafe {
                        let _ = SetFocus(st.edit_hwnd);
                    }
                }
                0
            }
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                    unsafe {
                        st.flush_pending_edit();
                    }
                }
                0
            }
            WM_SETCURSOR => {
                let hit = (lparam & 0xFFFF) as u32;
                if hit == HTCLIENT && st.hovered_btn.is_some() {
                    unsafe {
                        SetCursor(st.cursor_hand);
                    }
                    return 1;
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam & 0xFFFF) as i16 as i32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetClientRect(hwnd, &mut rc);
                }
                let hit = st.hit_test_header_button(rc.right - rc.left, lx, ly);
                if hit != st.hovered_btn {
                    st.hovered_btn = hit;
                    unsafe {
                        st.invalidate_header();
                    }
                }
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        TrackMouseEvent(&mut tme);
                    }
                    st.tracking_mouse = true;
                }
                0
            }
            WM_MOUSELEAVE => {
                st.tracking_mouse = false;
                if st.hovered_btn.take().is_some() {
                    unsafe {
                        st.invalidate_header();
                    }
                }
                0
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam & 0xFFFF) as i16 as i32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetClientRect(hwnd, &mut rc);
                }
                if let Some(btn) = st.hit_test_header_button(rc.right - rc.left, lx, ly) {
                    st.pressed_btn = Some(btn);
                    unsafe {
                        SetCapture(hwnd);
                        st.invalidate_header();
                    }
                    return 0;
                }
                if !st.edit_hwnd.is_null() {
                    unsafe {
                        let _ = SetFocus(st.edit_hwnd);
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                if let Some(pressed) = st.pressed_btn.take() {
                    unsafe {
                        ReleaseCapture();
                    }
                    let lx = (lparam & 0xFFFF) as i16 as i32;
                    let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                    let mut rc: RECT = unsafe { std::mem::zeroed() };
                    unsafe {
                        GetClientRect(hwnd, &mut rc);
                    }
                    let hit = st.hit_test_header_button(rc.right - rc.left, lx, ly);
                    unsafe {
                        st.invalidate_header();
                    }
                    if hit == Some(pressed) {
                        unsafe {
                            st.handle_button_click(pressed);
                        }
                    }
                }
                0
            }
            WM_CAPTURECHANGED => {
                if st.pressed_btn.take().is_some() {
                    unsafe {
                        st.invalidate_header();
                    }
                }
                0
            }
            WM_COMMAND => {
                let ctrl_hwnd = lparam as HWND;
                let notif = ((wparam >> 16) & 0xFFFF) as u32;
                if ctrl_hwnd == st.edit_hwnd {
                    if notif == EN_CHANGE {
                        unsafe {
                            st.on_user_edit_change();
                        }
                    } else if notif == EN_KILLFOCUS {
                        unsafe {
                            st.flush_pending_edit();
                        }
                    }
                }
                0
            }
            WM_TIMER => {
                match wparam {
                    TIMER_DEBOUNCE_EDIT => unsafe {
                        st.flush_pending_edit();
                    },
                    TIMER_COPY_FEEDBACK => {
                        unsafe {
                            KillTimer(hwnd, TIMER_COPY_FEEDBACK);
                        }
                        st.copied_feedback = false;
                        unsafe {
                            st.invalidate_header();
                        }
                    }
                    TIMER_PULSE => {
                        st.pulse_tick = st.pulse_tick.wrapping_add(1);
                        unsafe {
                            st.invalidate_header();
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_NOTE_SYNC => {
                unsafe {
                    st.drain_commands();
                }
                0
            }
            WM_NOTE_EDIT_ACTION => {
                match wparam {
                    EDIT_ACTION_UNDO => unsafe {
                        st.perform_undo();
                    },
                    EDIT_ACTION_REDO => unsafe {
                        st.perform_redo();
                    },
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                // Hide cleanly instead of destroying the thread so re-opening is instant!
                unsafe {
                    st.hide_window();
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TIMER_DEBOUNCE_EDIT);
                    KillTimer(hwnd, TIMER_COPY_FEEDBACK);
                    KillTimer(hwnd, TIMER_PULSE);
                    st.flush_pending_edit();
                }
                st.hwnd_atomic.store(0, Ordering::Release);
                st.visible_atomic.store(false, Ordering::Release);
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            WM_NCDESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let _ = Box::from_raw(state_ptr);
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_quick_note_thread(
        shared: Arc<Mutex<SharedNoteState>>,
        hwnd_atomic: Arc<AtomicIsize>,
        visible_atomic: Arc<AtomicBool>,
        dark_mode: bool,
        color_theme: ColorTheme,
        accent_rgb: (u8, u8, u8),
        appearance: QuickNoteAppearance,
        callbacks: QuickNoteCallbacks,
    ) {
        // Dedicated FIFO callback thread so slow audio/SQLite work never blocks UI message pumping.
        let (cb_tx, cb_rx) = mpsc::channel::<CallbackEvent>();
        let cb_handle = std::thread::Builder::new()
            .name("murmur-quick-note-cb".into())
            .spawn(move || {
                while let Ok(ev) = cb_rx.recv() {
                    match ev {
                        CallbackEvent::ToggleRecord => (callbacks.on_toggle_record)(),
                        CallbackEvent::ToggleStar(id, text) => (callbacks.on_toggle_star)(id, text),
                        CallbackEvent::TextEdited(id, text) => (callbacks.on_text_edited)(id, text),
                    }
                }
            })
            .ok();

        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cursor_arrow = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            let cursor_hand = LoadCursorW(ptr::null_mut(), IDC_HAND);
            let cls_name = to_wide_null("MurmurQuickNoteWindow");
            let title_name = to_wide_null("Murmur Quick Note");

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(quick_note_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: ptr::null_mut(),
                hCursor: cursor_arrow,
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: cls_name.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            let ex_topmost = if appearance.always_on_top {
                WS_EX_TOPMOST
            } else {
                0
            };
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | ex_topmost | WS_EX_TOOLWINDOW,
                cls_name.as_ptr(),
                title_name.as_ptr(),
                WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
                0,
                0,
                INITIAL_W,
                INITIAL_H,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                log::warn!("Failed to create Quick Note window");
                return;
            }

            let dpi = {
                let d = GetDpiForWindow(hwnd);
                if d == 0 { 96 } else { d }
            };

            let fonts = Fonts::create(dpi, appearance.font_size);
            let edit_hwnd = create_editor(hwnd, fonts.edit);

            let pal = build_palette(dark_mode, color_theme);
            let edit_bg_brush = CreateSolidBrush(rgb_tuple(pal.editor_bg));

            let state = Box::new(WindowState {
                shared: Arc::clone(&shared),
                hwnd_atomic: Arc::clone(&hwnd_atomic),
                visible_atomic: Arc::clone(&visible_atomic),
                cb_tx,
                hwnd,
                edit_hwnd,
                dpi,
                dark_mode,
                color_theme,
                accent_rgb,
                appearance,
                fonts,
                edit_bg_brush,
                cursor_hand,
                has_placed: false,
                saved_rect: None,
                current_text: String::new(),
                stream_anchor: String::new(),
                stream_active: false,
                last_streamed_live: String::new(),
                undo_stack: NoteUndoStack::default(),
                history_id: None,
                starred: false,
                recording: false,
                transcribing: false,
                status_msg: "Ready".into(),
                edit_rtl: false,
                updating_programmatically: false,
                dirty: false,
                copied_feedback: false,
                pulse_timer_active: false,
                pulse_tick: 0,
                hovered_btn: None,
                pressed_btn: None,
                tracking_mouse: false,
            });

            state.apply_dwm_attributes();
            state.layout_editor();

            // Trigger frame recalculation so WM_NCCALCSIZE takes effect cleanly before first show.
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                scale(INITIAL_W, dpi),
                scale(INITIAL_H, dpi),
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );

            let state_raw = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_raw as isize);

            hwnd_atomic.store(hwnd as isize, Ordering::Release);

            // Drain any commands enqueued before the loop began.
            (*state_raw).drain_commands();

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // Wait briefly for callback worker to drain final flushed edits after WM_NCDESTROY drops cb_tx.
        if let Some(handle) = cb_handle {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_stack_multiple_edits_undo_and_redo() {
        let mut stack = NoteUndoStack::new(100);
        assert!(!stack.can_undo());
        assert!(!stack.can_redo());

        stack.push("First".into());
        stack.push("First second".into());
        stack.push("First second third".into());

        assert!(stack.can_undo());
        assert!(!stack.can_redo());
        assert_eq!(stack.current(), "First second third");

        assert_eq!(stack.undo().as_deref(), Some("First second"));
        assert!(stack.can_redo());
        assert_eq!(stack.undo().as_deref(), Some("First"));
        assert_eq!(stack.undo().as_deref(), Some(""));
        assert_eq!(stack.undo(), None);
        assert!(!stack.can_undo());

        assert_eq!(stack.redo().as_deref(), Some("First"));
        assert_eq!(stack.redo().as_deref(), Some("First second"));
        assert_eq!(stack.redo().as_deref(), Some("First second third"));
        assert_eq!(stack.redo(), None);
        assert!(!stack.can_redo());
    }

    #[test]
    fn undo_stack_new_edit_clears_redo_stack() {
        let mut stack = NoteUndoStack::new(100);
        stack.push("Alpha".into());
        stack.push("Alpha Beta".into());

        assert_eq!(stack.undo().as_deref(), Some("Alpha"));
        assert!(stack.can_redo());

        // Branching with a new edit invalidates the redo timeline.
        stack.push("Alpha Gamma".into());
        assert!(!stack.can_redo());
        assert_eq!(stack.redo(), None);
        assert_eq!(stack.undo().as_deref(), Some("Alpha"));
    }

    #[test]
    fn undo_stack_enforces_max_capacity() {
        let cap = 5;
        let mut stack = NoteUndoStack::new(cap);
        for i in 1..=12 {
            stack.push(format!("v{i}"));
        }

        let mut undone = Vec::new();
        while let Some(s) = stack.undo() {
            undone.push(s);
        }
        assert_eq!(undone.len(), cap);
        assert_eq!(undone, vec!["v11", "v10", "v9", "v8", "v7"]);
    }

    #[test]
    fn undo_stack_coalesces_rapid_typing_and_splits_after_window() {
        let mut stack = NoteUndoStack::with_coalesce_window(100, Duration::from_millis(700));
        let t0 = Instant::now();

        stack.push_typing("H".into(), t0);
        stack.push_typing("He".into(), t0 + Duration::from_millis(120));
        stack.push_typing("Hel".into(), t0 + Duration::from_millis(240));
        stack.push_typing("Hell".into(), t0 + Duration::from_millis(360));
        stack.push_typing("Hello".into(), t0 + Duration::from_millis(480));

        // Pause beyond 700 ms -> starts a new undo boundary.
        let t1 = t0 + Duration::from_millis(1300);
        stack.push_typing("Hello ".into(), t1);
        stack.push_typing("Hello!".into(), t1 + Duration::from_millis(100));

        assert_eq!(stack.undo().as_deref(), Some("Hello"));
        assert_eq!(stack.undo().as_deref(), Some(""));
        assert_eq!(stack.undo(), None);
    }

    #[test]
    fn undo_stack_clear_can_be_undone() {
        let mut stack = NoteUndoStack::new(100);
        let t0 = Instant::now();
        stack.push_typing("Important note".into(), t0);
        // Clear creates a non-coalescing checkpoint immediately even within 700 ms.
        stack.push(String::new());

        assert_eq!(stack.current(), "");
        assert_eq!(stack.undo().as_deref(), Some("Important note"));
    }

    #[test]
    fn newline_roundtrip_lf_and_crlf() {
        assert_eq!(to_win32_newlines("hello\nworld"), "hello\r\nworld");
        // Idempotent when already CRLF.
        assert_eq!(to_win32_newlines("hello\r\nworld"), "hello\r\nworld");
        assert_eq!(to_win32_newlines("a\rb\n\nc"), "a\r\nb\r\n\r\nc");

        assert_eq!(from_win32_newlines("hello\r\nworld"), "hello\nworld");
        assert_eq!(from_win32_newlines("hello\nworld"), "hello\nworld");
        assert_eq!(from_win32_newlines("a\rb\r\n\r\nc"), "a\nb\n\nc");

        let sample = "Line 1\nمرحبا بالعالم\n\nLine 4";
        assert_eq!(from_win32_newlines(&to_win32_newlines(sample)), sample);
    }

    #[test]
    fn compose_utterance_text_cases() {
        // Empty prefix
        assert_eq!(compose_utterance_text("", "Hello world"), "Hello world");
        // Trailing space
        assert_eq!(compose_utterance_text("Hello ", "world"), "Hello world");
        // Trailing newline
        assert_eq!(
            compose_utterance_text("First line\n", "Second line"),
            "First line\nSecond line"
        );
        // Mid-paragraph append
        assert_eq!(
            compose_utterance_text("First sentence.", "Second sentence."),
            "First sentence. Second sentence."
        );
        // Leading punctuation attaches cleanly without stray space
        assert_eq!(compose_utterance_text("Hello", ", world!"), "Hello, world!");
        // Empty utterance leaves prefix untouched
        assert_eq!(compose_utterance_text("Existing text", ""), "Existing text");
        // Arabic RTL append
        assert_eq!(
            compose_utterance_text("السلام عليكم", "ورحمة الله"),
            "السلام عليكم ورحمة الله"
        );
    }

    #[test]
    fn detect_rtl_direction_arabic_and_english() {
        assert_eq!(detect_rtl_direction("مرحبا بك في ميرمر"), Some(true));
        assert_eq!(detect_rtl_direction("123 مرحبا"), Some(true));
        assert_eq!(detect_rtl_direction("Hello مرحبا"), Some(false));
        assert_eq!(detect_rtl_direction("Quick Note test"), Some(false));
        assert_eq!(detect_rtl_direction("   12345 !?  "), None);
    }

    #[test]
    fn word_and_char_counting_bilingual() {
        assert_eq!(count_words_and_chars(""), (0, 0));
        assert_eq!(count_words_and_chars("Hello world"), (2, 11));
        assert_eq!(count_words_and_chars("مرحبا بالعالم"), (2, 13));
    }
}
