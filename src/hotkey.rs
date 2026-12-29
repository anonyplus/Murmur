//! Global hotkey manager (`handy-keys`) + ultra-lightweight passive Win32 physical
//! input & screenshot observer:
//! - Handles global dictation shortcut (blocking, modifier-only, live UI rebinding)
//! - Arms global `Escape` cancel ONLY while actively recording/transcribing
//! - **Passive Screenshot Pre-Hook (`Win+Shift+S` / `PrintScreen`):** Detects screenshot
//!   capture triggers in <0.05 ms (without blocking them!) so the 60 FPS DXGI Liquid Glass
//!   pill can flip `WDA_NONE` BEFORE `ScreenClippingHost.exe` snapshots the screen!
//! - **Concurrent Manual Typing & Click Observer:** While actively recording, detects real
//!   physical user keystrokes and mouse clicks (filtering out `LLKHF_INJECTED`,
//!   `MURMUR_EXTRA_INFO`, and the dictation hotkey itself!) so `LiveTyper` seals its
//!   anchor and NEVER backspaces over manual user edits!

use anyhow::{Result, anyhow};
use handy_keys::{Hotkey, HotkeyId, HotkeyManager, HotkeyState, KeyboardListener, Modifiers};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    DictationPressed(Instant),
    DictationReleased(Instant),
    NoteDictationPressed(Instant),
    NoteDictationReleased(Instant),
    CancelPressed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassiveInputEvent {
    /// User pressed `Win+Shift+S` or `PrintScreen` — prepare pill for screenshot!
    ScreenshotTriggered,
    /// User physically typed a key or clicked the mouse while dictation is active.
    /// `ended_with_whitespace` is `true` for Space/Enter/Tab/Backspace/Arrows/MouseClick,
    /// `false` for normal characters.
    UserManualEdit {
        ended_with_whitespace: bool,
        is_mouse_click: bool,
    },
}

enum Cmd {
    SetDictation {
        binding: String,
        reply: Sender<Result<()>>,
    },
    SetNoteDictation {
        binding: String,
        reply: Sender<Result<()>>,
    },
    SetEscapeArmed(bool),
    Shutdown,
}

pub struct GlobalHotkeyService {
    tx: Mutex<Sender<Cmd>>,
    capturing: Arc<AtomicBool>,
    capture_preview: Arc<Mutex<String>>,
    #[cfg(windows)]
    observer: Option<win_input_observer::PassiveObserver>,
}

impl GlobalHotkeyService {
    pub fn start(
        initial_binding: &str,
        initial_note_binding: &str,
        on_action: Arc<dyn Fn(HotkeyAction) + Send + Sync>,
        on_passive: Arc<dyn Fn(PassiveInputEvent) + Send + Sync>,
    ) -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        let init_str = initial_binding.to_string();
        let init_note_str = initial_note_binding.to_string();

        thread::Builder::new()
            .name("global-hotkey".into())
            .spawn(move || {
                let manager = match HotkeyManager::new_with_blocking() {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("HotkeyManager failed: {e}")));
                        return;
                    }
                };

                let mut dictation_id: Option<HotkeyId> = None;
                let mut note_dictation_id: Option<HotkeyId> = None;
                let mut escape_id: Option<HotkeyId> = None;

                if let Ok(hk) = init_str.parse::<Hotkey>() {
                    match manager.register(hk) {
                        Ok(id) => {
                            dictation_id = Some(id);
                            log::info!("Registered global hotkey: {init_str}");
                        }
                        Err(e) => log::warn!("Could not register initial hotkey '{init_str}': {e}"),
                    }
                }
                if !init_note_str.trim().is_empty()
                    && !init_note_str.eq_ignore_ascii_case(&init_str)
                    && let Ok(hk) = init_note_str.parse::<Hotkey>()
                {
                    match manager.register(hk) {
                        Ok(id) => {
                            note_dictation_id = Some(id);
                            log::info!("Registered Quick Note hotkey: {init_note_str}");
                        }
                        Err(e) => {
                            log::warn!(
                                "Could not register Quick Note hotkey '{init_note_str}': {e}"
                            );
                        }
                    }
                }
                let _ = ready_tx.send(Ok(()));

                loop {
                    while let Some(ev) = manager.try_recv() {
                        let ev_at = Instant::now();
                        if Some(ev.id) == dictation_id {
                            match ev.state {
                                HotkeyState::Pressed => {
                                    log::info!("Global hotkey pressed");
                                    on_action(HotkeyAction::DictationPressed(ev_at));
                                }
                                HotkeyState::Released => {
                                    log::info!("Global hotkey released");
                                    on_action(HotkeyAction::DictationReleased(ev_at));
                                }
                            }
                        } else if Some(ev.id) == note_dictation_id {
                            match ev.state {
                                HotkeyState::Pressed => {
                                    log::info!("Quick Note global hotkey pressed");
                                    on_action(HotkeyAction::NoteDictationPressed(ev_at));
                                }
                                HotkeyState::Released => {
                                    log::info!("Quick Note global hotkey released");
                                    on_action(HotkeyAction::NoteDictationReleased(ev_at));
                                }
                            }
                        } else if Some(ev.id) == escape_id && ev.state == HotkeyState::Pressed {
                            log::info!("Global cancel hotkey (Esc) pressed");
                            on_action(HotkeyAction::CancelPressed);
                        }
                    }

                    match cmd_rx.recv_timeout(Duration::from_millis(5)) {
                        Ok(Cmd::SetDictation { binding, reply }) => {
                            if let Some(old) = dictation_id.take() {
                                let _ = manager.unregister(old);
                            }
                            let res = binding
                                .parse::<Hotkey>()
                                .map_err(|e| anyhow!("Invalid hotkey '{binding}': {e}"))
                                .and_then(|hk| {
                                    manager
                                        .register(hk)
                                        .map_err(|e| anyhow!("Register '{binding}' failed: {e}"))
                                })
                                .map(|id| {
                                    dictation_id = Some(id);
                                    log::info!("Updated global hotkey: {binding}");
                                });
                            let _ = reply.send(res);
                        }
                        Ok(Cmd::SetNoteDictation { binding, reply }) => {
                            if let Some(old) = note_dictation_id.take() {
                                let _ = manager.unregister(old);
                            }
                            let res = if binding.trim().is_empty() {
                                Ok(())
                            } else {
                                binding
                                    .parse::<Hotkey>()
                                    .map_err(|e| anyhow!("Invalid Quick Note hotkey '{binding}': {e}"))
                                    .and_then(|hk| {
                                        manager.register(hk).map_err(|e| {
                                            anyhow!("Register Quick Note hotkey '{binding}' failed: {e}")
                                        })
                                    })
                                    .map(|id| {
                                        note_dictation_id = Some(id);
                                        log::info!("Updated Quick Note hotkey: {binding}");
                                    })
                            };
                            let _ = reply.send(res);
                        }
                        Ok(Cmd::SetEscapeArmed(arm)) => {
                            if arm && escape_id.is_none() {
                                if let Ok(esc) = "Escape".parse::<Hotkey>()
                                    && let Ok(id) = manager.register(esc) {
                                        escape_id = Some(id);
                                    }
                            } else if !arm
                                && let Some(id) = escape_id.take() {
                                    let _ = manager.unregister(id);
                                }
                        }
                        Ok(Cmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }

                if let Some(id) = dictation_id {
                    let _ = manager.unregister(id);
                }
                if let Some(id) = note_dictation_id {
                    let _ = manager.unregister(id);
                }
                if let Some(id) = escape_id {
                    let _ = manager.unregister(id);
                }
            })?;

        ready_rx
            .recv()
            .map_err(|_| anyhow!("Hotkey thread exited early"))??;

        #[cfg(windows)]
        let observer = win_input_observer::PassiveObserver::spawn(on_passive).ok();
        #[cfg(not(windows))]
        let _ = on_passive;

        Ok(Self {
            tx: Mutex::new(cmd_tx),
            capturing: Arc::new(AtomicBool::new(false)),
            capture_preview: Arc::new(Mutex::new(String::new())),
            #[cfg(windows)]
            observer,
        })
    }

    pub fn set_dictation_hotkey(&self, binding: &str) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .lock()
            .send(Cmd::SetDictation {
                binding: binding.to_string(),
                reply: reply_tx,
            })
            .map_err(|_| anyhow!("Hotkey service stopped"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("No reply from hotkey service"))?
    }

    pub fn set_note_hotkey(&self, binding: &str) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .lock()
            .send(Cmd::SetNoteDictation {
                binding: binding.to_string(),
                reply: reply_tx,
            })
            .map_err(|_| anyhow!("Hotkey service stopped"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("No reply from hotkey service"))?
    }

    /// Arm/disarm the global `Escape` cancel shortcut AND toggle active dictation
    /// manual-input/mouse observation (zero mouse-hook overhead when idle!).
    pub fn set_escape_armed(&self, armed: bool) {
        let _ = self.tx.lock().send(Cmd::SetEscapeArmed(armed));
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.set_dictation_active(armed);
        }
    }

    /// Inform the passive observer of the floating pill HWND so clicks on the pill
    /// itself don't count as manual textbox clicks.
    pub fn set_overlay_hwnd(&self, hwnd: isize) {
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.set_overlay_hwnd(hwnd);
        }
        #[cfg(not(windows))]
        let _ = hwnd;
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    /// Live preview string of currently held keys during shortcut recording (e.g. `"Ctrl+Alt+…"`).
    pub fn capture_preview_text(&self) -> String {
        self.capture_preview.lock().clone()
    }

    /// Cancel an active shortcut recording cleanly.
    pub fn cancel_capture(&self) {
        self.capturing.store(false, Ordering::SeqCst);
        self.capture_preview.lock().clear();
    }

    /// Capture ANY pressed key combination (multi-modifier + key, function key, single key,
    /// or modifier-only chord released cleanly) for Settings UI hotkey rebinding!
    ///
    /// Unlike naive keydown capture (which exits on the first `Ctrl` keydown before you can
    /// finish pressing `Ctrl+Shift+D`), this waits through modifier presses, displays live
    /// held modifiers, and commits immediately on any non-modifier key (or on full release
    /// if a modifier-only combo was held). Pressing bare `Escape` cancels.
    pub fn capture_next_hotkey(
        &self,
        on_progress: Arc<dyn Fn() + Send + Sync>,
        on_captured: Arc<dyn Fn(Option<String>) + Send + Sync>,
    ) {
        if self.capturing.swap(true, Ordering::SeqCst) {
            return;
        }
        self.capture_preview.lock().clear();
        let capturing = Arc::clone(&self.capturing);
        let preview = Arc::clone(&self.capture_preview);
        thread::Builder::new()
            .name("hotkey-capture".into())
            .spawn(move || {
                let mut result: Option<String> = None;
                let mut best_mod_only: Option<String> = None;
                let mut max_mod_bits = 0u32;

                if let Ok(listener) = KeyboardListener::new() {
                    let deadline = std::time::Instant::now() + Duration::from_secs(12);
                    while capturing.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                        while let Some(ev) = listener.try_recv() {
                            if ev.is_key_down {
                                if let Ok(hk) = ev.as_hotkey() {
                                    if let Some(key) = hk.key {
                                        // Bare Escape cancels cleanly; Ctrl/Alt+Escape or any other combo commits!
                                        if hk.modifiers.is_empty()
                                            && key.to_string().eq_ignore_ascii_case("Escape")
                                        {
                                            capturing.store(false, Ordering::SeqCst);
                                            result = None;
                                            break;
                                        }
                                        let norm_mods = normalize_either_side_modifiers(hk.modifiers);
                                        let formatted = format_windows_hotkey(norm_mods, Some(key));
                                        result = Some(formatted);
                                        capturing.store(false, Ordering::SeqCst);
                                        break;
                                    } else if !hk.modifiers.is_empty() {
                                        // Pure modifier held so far — keep waiting for the main key!
                                        let bits = hk.modifiers.bits().count_ones();
                                        let disp = format_windows_hotkey(
                                            normalize_either_side_modifiers(hk.modifiers),
                                            None,
                                        );
                                        if bits >= max_mod_bits {
                                            max_mod_bits = bits;
                                            best_mod_only = Some(format_windows_hotkey(
                                                if bits == 1 {
                                                    hk.modifiers
                                                } else {
                                                    normalize_either_side_modifiers(hk.modifiers)
                                                },
                                                None,
                                            ));
                                        }
                                        *preview.lock() = format!("{disp}+…");
                                        on_progress();
                                    }
                                }
                            } else if ev.modifiers.is_empty() && best_mod_only.is_some() {
                                // All keys released after holding a modifier-only chord (e.g. Ctrl+Win or Right Alt)!
                                result = best_mod_only.take();
                                capturing.store(false, Ordering::SeqCst);
                                break;
                            }
                        }
                        if !capturing.load(Ordering::SeqCst) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(12));
                    }
                }
                preview.lock().clear();
                capturing.store(false, Ordering::SeqCst);
                on_captured(result);
            })
            .ok();
    }

    pub fn shutdown(&self) {
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.shutdown();
        }
        let _ = self.tx.lock().send(Cmd::Shutdown);
    }
}

/// Convert side-specific flags (`CtrlLeft`) into ergonomic either-side flags (`Ctrl`) for multi-key combos.
fn normalize_either_side_modifiers(m: Modifiers) -> Modifiers {
    let mut out = Modifiers::empty();
    if m.intersects(Modifiers::CTRL) {
        out |= Modifiers::CTRL;
    }
    if m.intersects(Modifiers::OPT) {
        out |= Modifiers::OPT;
    }
    if m.intersects(Modifiers::SHIFT) {
        out |= Modifiers::SHIFT;
    }
    if m.intersects(Modifiers::CMD) {
        out |= Modifiers::CMD;
    }
    if m.contains(Modifiers::FN) {
        out |= Modifiers::FN;
    }
    out
}

/// Format a `handy-keys` hotkey using natural Windows labels (`Alt`, `Win`, `Ctrl`, `Shift`)
/// that parse cleanly back via `str::parse::<Hotkey>()`.
fn format_windows_hotkey(mods: Modifiers, key: Option<handy_keys::Key>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if mods.contains(Modifiers::CTRL) {
        parts.push("Ctrl".into());
    } else if mods.contains(Modifiers::CTRL_LEFT) {
        parts.push("CtrlLeft".into());
    } else if mods.contains(Modifiers::CTRL_RIGHT) {
        parts.push("CtrlRight".into());
    }
    if mods.contains(Modifiers::OPT) {
        parts.push("Alt".into());
    } else if mods.contains(Modifiers::OPT_LEFT) {
        parts.push("AltLeft".into());
    } else if mods.contains(Modifiers::OPT_RIGHT) {
        parts.push("AltRight".into());
    }
    if mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".into());
    } else if mods.contains(Modifiers::SHIFT_LEFT) {
        parts.push("ShiftLeft".into());
    } else if mods.contains(Modifiers::SHIFT_RIGHT) {
        parts.push("ShiftRight".into());
    }
    if mods.contains(Modifiers::CMD) {
        parts.push("Win".into());
    } else if mods.contains(Modifiers::CMD_LEFT) {
        parts.push("WinLeft".into());
    } else if mods.contains(Modifiers::CMD_RIGHT) {
        parts.push("WinRight".into());
    }
    if let Some(k) = key {
        parts.push(k.to_string());
    }
    parts.join("+")
}

#[cfg(windows)]
mod win_input_observer {
    use super::PassiveInputEvent;
    use crate::live_typer::MURMUR_EXTRA_INFO;
    use parking_lot::Mutex;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Arc, OnceLock};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
        VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
        VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
        VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, GetWindowRect, HHOOK, IsWindowVisible,
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW,
        SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
        WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
    };

    const WM_SYNC_MOUSE_HOOK: u32 = WM_APP + 61;

    type PassiveCallback = Arc<dyn Fn(PassiveInputEvent) + Send + Sync>;

    static DICTATION_ACTIVE: AtomicBool = AtomicBool::new(false);
    static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static CALLBACK_SLOT: OnceLock<Mutex<Option<PassiveCallback>>> = OnceLock::new();
    /// Dedicated non-blocking channel so `WH_KEYBOARD_LL` & `WH_MOUSE_LL` NEVER acquire
    /// `CALLBACK_SLOT` / `LiveTyper` / disk logger locks synchronously inside Windows' input hook!
    static ASYNC_EDIT_TX: OnceLock<std::sync::mpsc::Sender<PassiveInputEvent>> = OnceLock::new();

    pub struct PassiveObserver {
        thread_id: Arc<AtomicU32>,
    }

    impl PassiveObserver {
        pub fn spawn(cb: Arc<dyn Fn(PassiveInputEvent) + Send + Sync>) -> anyhow::Result<Self> {
            let slot = CALLBACK_SLOT.get_or_init(|| Mutex::new(None));
            *slot.lock() = Some(cb);

            let _ = ASYNC_EDIT_TX.get_or_init(|| {
                let (tx, rx) = std::sync::mpsc::channel::<PassiveInputEvent>();
                let _ = std::thread::Builder::new()
                    .name("murmur-input-dispatch".into())
                    .spawn(move || {
                        while let Ok(ev) = rx.recv() {
                            // Coalesce burst typing/click notifications while preserving latest state
                            let mut latest = ev;
                            while let Ok(next) = rx.try_recv() {
                                latest = next;
                            }
                            if let Some(slot) = CALLBACK_SLOT.get() {
                                let cb = slot.lock().clone();
                                if let Some(f) = cb {
                                    f(latest);
                                }
                            }
                        }
                    });
                tx
            });

            let tid = Arc::new(AtomicU32::new(0));
            let tid_bg = Arc::clone(&tid);

            std::thread::Builder::new()
                .name("murmur-input-observer".into())
                .spawn(move || unsafe {
                    let cur_tid = GetCurrentThreadId();
                    tid_bg.store(cur_tid, Ordering::Release);

                    let hmod = GetModuleHandleW(ptr::null());
                    let kbd_hook: HHOOK =
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hmod, 0);
                    let mut mouse_hook: HHOOK = ptr::null_mut();

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        if msg.message == WM_SYNC_MOUSE_HOOK {
                            let want_mouse = DICTATION_ACTIVE.load(Ordering::Acquire);
                            if want_mouse && mouse_hook.is_null() {
                                mouse_hook =
                                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
                            } else if !want_mouse && !mouse_hook.is_null() {
                                UnhookWindowsHookEx(mouse_hook);
                                mouse_hook = ptr::null_mut();
                            }
                            continue;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    if !mouse_hook.is_null() {
                        UnhookWindowsHookEx(mouse_hook);
                    }
                    if !kbd_hook.is_null() {
                        UnhookWindowsHookEx(kbd_hook);
                    }
                })?;

            Ok(Self { thread_id: tid })
        }

        pub fn set_dictation_active(&self, active: bool) {
            DICTATION_ACTIVE.store(active, Ordering::Release);
            let tid = self.thread_id.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    PostThreadMessageW(tid, WM_SYNC_MOUSE_HOOK, 0, 0);
                }
            }
        }

        pub fn set_overlay_hwnd(&self, hwnd: isize) {
            OVERLAY_HWND.store(hwnd, Ordering::Release);
        }

        pub fn shutdown(&self) {
            DICTATION_ACTIVE.store(false, Ordering::Release);
            let tid = self.thread_id.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    PostThreadMessageW(tid, WM_QUIT, 0, 0);
                }
            }
        }
    }

    fn emit_sync(ev: PassiveInputEvent) {
        if let Some(slot) = CALLBACK_SLOT.get() {
            let cb = slot.lock().clone();
            if let Some(f) = cb {
                f(ev);
            }
        }
    }

    /// Non-blocking off-hook dispatch for `UserManualEdit` so keyboard/mouse hooks always
    /// return to Windows in <0.01 ms with ZERO typing or window-switching lag!
    fn emit_async(ev: PassiveInputEvent) {
        if let Some(tx) = ASYNC_EDIT_TX.get() {
            let _ = tx.send(ev);
        }
    }

    #[inline]
    unsafe fn key_down(vk: u16) -> bool {
        unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
    }

    unsafe extern "system" fn kbd_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let vk = info.vkCode as u16;
            let injected = (info.flags & LLKHF_INJECTED) != 0
                || info.dwExtraInfo == MURMUR_EXTRA_INFO;

            // 1. Passive screenshot capture trigger (PrintScreen or Win+Shift+S)!
            //    Fires synchronously in <0.05 ms BEFORE Windows Snipping Tool captures!
            let is_screenshot = vk == VK_SNAPSHOT
                || (vk == b'S' as u16
                    && unsafe {
                        (key_down(VK_LWIN) || key_down(VK_RWIN))
                            && (key_down(VK_SHIFT) || key_down(VK_LSHIFT) || key_down(VK_RSHIFT))
                    });
            if is_screenshot {
                emit_sync(PassiveInputEvent::ScreenshotTriggered);
            }

            // 2. While dictation is active, observe real physical user typing so LiveTyper
            //    seals its anchor and NEVER backspaces over manual user edits!
            if !injected && DICTATION_ACTIVE.load(Ordering::Relaxed) {
                let is_pure_modifier = matches!(
                    vk,
                    VK_CONTROL
                        | VK_LCONTROL
                        | VK_RCONTROL
                        | VK_SHIFT
                        | VK_LSHIFT
                        | VK_RSHIFT
                        | VK_MENU
                        | VK_LMENU
                        | VK_RMENU
                        | VK_LWIN
                        | VK_RWIN
                        | VK_ESCAPE
                );
                let ctrl_or_alt_or_win = unsafe {
                    key_down(VK_CONTROL)
                        || key_down(VK_MENU)
                        || key_down(VK_LWIN)
                        || key_down(VK_RWIN)
                };
                // Ignore pure modifiers and command shortcuts (like Ctrl+Space stop or Alt+Tab!)
                if !is_pure_modifier && !ctrl_or_alt_or_win {
                    let ended_with_ws = matches!(
                        vk,
                        VK_SPACE
                            | VK_RETURN
                            | VK_TAB
                            | VK_BACK
                            | VK_DELETE
                            | VK_LEFT
                            | VK_RIGHT
                            | VK_UP
                            | VK_DOWN
                            | VK_HOME
                            | VK_END
                            | VK_PRIOR
                            | VK_NEXT
                    );
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: ended_with_ws,
                        is_mouse_click: false,
                    });
                } else if ctrl_or_alt_or_win && matches!(vk, 0x56 | 0x58 | 0x5A | 0x41) {
                    // User pasted, cut, undid, or selected all manually -> protect immediately!
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: true,
                        is_mouse_click: false,
                    });
                }
            }
        }
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0
            && (wparam as u32 == WM_LBUTTONDOWN || wparam as u32 == WM_RBUTTONDOWN)
            && DICTATION_ACTIVE.load(Ordering::Relaxed)
        {
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            let pt: POINT = info.pt;

            // Ignore clicks inside our own floating indicator (those are Stop/Discard/Drag controls!)
            let mut on_pill = false;
            let pill_h = OVERLAY_HWND.load(Ordering::Relaxed);
            if pill_h != 0 {
                unsafe {
                    if IsWindowVisible(pill_h as _) != 0 {
                        let mut rc = RECT {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        };
                        if GetWindowRect(pill_h as _, &mut rc) != 0
                            && pt.x >= rc.left
                            && pt.x <= rc.right
                            && pt.y >= rc.top
                            && pt.y <= rc.bottom
                        {
                            on_pill = true;
                        }
                    }
                }
            }
            if !on_pill {
                emit_async(PassiveInputEvent::UserManualEdit {
                    ended_with_whitespace: true,
                    is_mouse_click: true,
                });
            }
        }
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }
}
