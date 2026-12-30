//! Global hotkey manager (`handy-keys`), universal custom shortcut parser/validator with
//! OS/app clash detection, and passive Win32 physical input & screenshot observer:
//! - Handles any custom shortcut (single key, modifier-only chord, mouse side buttons, or
//!   up to 4 modifiers + 1 primary key = 5 simultaneous keys) via live recording OR typing
//! - Temporarily suspends active hotkey firing while recording a new shortcut
//! - Detects conflicts against Windows OS/popular app bindings AND live `RegisterHotKey` probes
//! - Arms global `Escape` cancel ONLY while actively recording/transcribing
//! - Passive Screenshot Pre-Hook (`Win+Shift+S` / `PrintScreen`)
//! - Non-blocking physical typing & caret-navigation observer (`is_caret_navigation`)

use anyhow::{Result, anyhow};
use handy_keys::{Hotkey, HotkeyId, HotkeyManager, HotkeyState, KeyboardListener, Modifiers};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// Recommended defaults for Windows. Other programs can claim either shortcut.
pub const RECOMMENDED_DICTATION_HOTKEY: &str = "Ctrl+Shift+Space";
pub const RECOMMENDED_NOTE_HOTKEY: &str = "Ctrl+Alt+Space";

/// Maximum simultaneous keys in one Windows shortcut chord (4 modifiers + 1 primary key).
pub const MAX_SIMULTANEOUS_SHORTCUT_KEYS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictSeverity {
    /// OS-reserved, core editing shortcut, or duplicate of another Murmur shortcut.
    High,
    /// Commonly claimed by Windows shell, IME, browsers, PowerToys, or IDEs.
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyConflict {
    pub severity: ConflictSeverity,
    pub message: String,
}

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
    /// User physically typed a key or clicked/navigated the mouse while dictation is active.
    /// `is_caret_navigation` is `true` for clicks and Arrow/Home/End/PageUp/PageDown keys.
    UserManualEdit {
        ended_with_whitespace: bool,
        is_mouse_click: bool,
        is_caret_navigation: bool,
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

/// Normalize human-typed shortcut syntax (e.g. `"RightAlt"`, `"RAlt"`, `"Control + Shift + Space"`,
/// `"Mouse4"`, `"Win + H"`) into canonical Windows `handy-keys` notation and validate it.
pub fn parse_and_normalize_hotkey(raw: &str) -> Result<(Hotkey, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Shortcut cannot be empty"));
    }

    let mut mapped_parts: Vec<String> = Vec::new();
    for raw_part in trimmed.split('+') {
        let p = raw_part.trim();
        if p.is_empty() {
            continue;
        }
        let low = p.to_ascii_lowercase().replace([' ', '-', '_'], "");
        let canon = match low.as_str() {
            "rightalt" | "ralt" | "altright" | "altgr" | "rightoption" | "ropt" => "AltRight",
            "leftalt" | "lalt" | "altleft" | "leftoption" | "lopt" => "AltLeft",
            "rightctrl" | "rctrl" | "ctrlright" | "rightcontrol" => "CtrlRight",
            "leftctrl" | "lctrl" | "ctrlleft" | "leftcontrol" => "CtrlLeft",
            "rightshift" | "rshift" | "shiftright" => "ShiftRight",
            "leftshift" | "lshift" | "shiftleft" => "ShiftLeft",
            "rightwin" | "rwin" | "winright" | "rightcmd" | "rightsuper" | "rightmeta" => {
                "WinRight"
            }
            "leftwin" | "lwin" | "winleft" | "leftcmd" | "leftsuper" | "leftmeta" => "WinLeft",
            "ctrl" | "control" => "Ctrl",
            "alt" | "opt" | "option" => "Alt",
            "shift" => "Shift",
            "win" | "windows" | "super" | "meta" | "cmd" | "command" => "Win",
            "esc" | "escape" => "Escape",
            "space" | "spacebar" => "Space",
            "enter" | "return" => "Return",
            "del" | "delete" => "Delete",
            "bs" | "backspace" => "Backspace",
            "ins" | "insert" => "Insert",
            "pgup" | "pageup" => "PageUp",
            "pgdn" | "pagedown" => "PageDown",
            "caps" | "capslock" => "CapsLock",
            "scroll" | "scrolllock" => "ScrollLock",
            "pause" | "break" => "Pause",
            "mouse4" | "mousex1" | "xbutton1" | "backbutton" => "MouseX1",
            "mouse5" | "mousex2" | "xbutton2" | "forwardbutton" => "MouseX2",
            "mousemiddle" | "middleclick" => "MouseMiddle",
            _ => p,
        };
        mapped_parts.push(canon.to_string());
    }

    if mapped_parts.len() > MAX_SIMULTANEOUS_SHORTCUT_KEYS {
        return Err(anyhow!(
            "At most {MAX_SIMULTANEOUS_SHORTCUT_KEYS} simultaneous keys (4 modifiers + 1 key) are supported"
        ));
    }

    let joined = mapped_parts.join("+");
    let hk = joined
        .parse::<Hotkey>()
        .map_err(|e| anyhow!("Invalid shortcut '{raw}': {e}"))?;
    let formatted = format_windows_hotkey(hk.modifiers, hk.key);
    Ok((hk, formatted))
}

/// Inspect a shortcut for internal duplicates, well-known Windows/app conflicts, or live
/// OS `RegisterHotKey` ownership by another running application.
pub fn analyze_hotkey_conflict(
    binding: &str,
    other_murmur_binding: &str,
    probe_os: bool,
) -> Option<HotkeyConflict> {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Ok((hk, canon)) = parse_and_normalize_hotkey(trimmed) else {
        return Some(HotkeyConflict {
            severity: ConflictSeverity::High,
            message: "Unrecognized key syntax (e.g. Ctrl+Shift+Space, AltRight, F8)".into(),
        });
    };

    if !other_murmur_binding.trim().is_empty()
        && let Ok((other_hk, _)) = parse_and_normalize_hotkey(other_murmur_binding)
        && hk == other_hk
    {
        return Some(HotkeyConflict {
            severity: ConflictSeverity::High,
            message: "Already assigned to Murmur's other shortcut".into(),
        });
    }

    // Bare printable character keys without modifiers break normal typing everywhere!
    if hk.modifiers.is_empty()
        && let Some(key) = hk.key
    {
        let ks = key.to_string();
        let is_single_alnum = ks.len() == 1 && ks.bytes().all(|b| b.is_ascii_alphanumeric());
        let is_typing_key = matches!(
            ks.as_str(),
            "Space" | "Return" | "Tab" | "Backspace" | "Delete" | "Escape"
        );
        if is_single_alnum || is_typing_key {
            return Some(HotkeyConflict {
                severity: ConflictSeverity::High,
                message: format!(
                    "Bare '{ks}' blocks normal typing — add a modifier (e.g. Ctrl+Shift+{ks}) or use F8 / AltRight"
                ),
            });
        }
    }

    let low = canon.to_ascii_lowercase();
    let known: Option<(ConflictSeverity, &'static str)> = match low.as_str() {
        "ctrl+alt+delete" => Some((ConflictSeverity::High, "Reserved by Windows Security (SAS)")),
        "win+l" => Some((ConflictSeverity::High, "Reserved by Windows Lock Screen")),
        "alt+tab" | "alt+shift+tab" => Some((ConflictSeverity::High, "Windows app switcher")),
        "alt+f4" => Some((ConflictSeverity::High, "Closes the active Windows application")),
        "ctrl+shift+escape" => Some((ConflictSeverity::High, "Windows Task Manager")),
        "ctrl+c" | "ctrl+v" | "ctrl+x" | "ctrl+z" | "ctrl+y" | "ctrl+a" | "ctrl+s" | "ctrl+f"
        | "ctrl+w" | "ctrl+t" | "ctrl+n" | "ctrl+p" => Some((
            ConflictSeverity::High,
            "Core Windows/app editing shortcut — pick a combo with Shift/Alt or F-key",
        )),
        "ctrl+space" => Some((
            ConflictSeverity::Warning,
            "Commonly clashes with Windows IME toggle and VS Code IntelliSense",
        )),
        "alt+space" => Some((
            ConflictSeverity::Warning,
            "Clashes with Windows window menu, PowerToys Run, or launcher apps",
        )),
        "win+space" => Some((
            ConflictSeverity::Warning,
            "Reserved by Windows keyboard layout switcher",
        )),
        "win+h" => Some((
            ConflictSeverity::Warning,
            "Clashes with built-in Windows Voice Typing",
        )),
        "win+shift+s" => Some((
            ConflictSeverity::Warning,
            "Clashes with Windows Snipping Tool",
        )),
        "win+v" | "win+d" | "win+e" | "win+r" | "win+tab" => Some((
            ConflictSeverity::Warning,
            "Clashes with built-in Windows Shell shortcut",
        )),
        "f1" => Some((ConflictSeverity::Warning, "Opens Help in most apps")),
        "f5" => Some((ConflictSeverity::Warning, "Refreshes browsers and runs debuggers")),
        "f11" => Some((ConflictSeverity::Warning, "Toggles fullscreen in browsers")),
        "f12" => Some((ConflictSeverity::Warning, "Opens browser Developer Tools")),
        _ => None,
    };

    if let Some((severity, msg)) = known {
        return Some(HotkeyConflict {
            severity,
            message: msg.to_string(),
        });
    }

    // Live Windows OS probe: detect if ANOTHER running process registered this combo via RegisterHotKey!
    if probe_os && is_hotkey_claimed_by_other_os_app(hk) {
        return Some(HotkeyConflict {
            severity: ConflictSeverity::Warning,
            message: "Currently claimed by another running Windows app — may clash or fire in elevated windows".into(),
        });
    }

    None
}

#[cfg(windows)]
fn is_hotkey_claimed_by_other_os_app(hk: Hotkey) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    };
    let Some(key) = hk.key else {
        return false;
    };
    let Some(vk) = handy_key_to_vk(&key.to_string()) else {
        return false;
    };
    let mut fs_mods: u32 = MOD_NOREPEAT;
    if hk.modifiers.intersects(Modifiers::CTRL) {
        fs_mods |= MOD_CONTROL;
    }
    if hk.modifiers.intersects(Modifiers::OPT) {
        fs_mods |= MOD_ALT;
    }
    if hk.modifiers.intersects(Modifiers::SHIFT) {
        fs_mods |= MOD_SHIFT;
    }
    if hk.modifiers.intersects(Modifiers::CMD) {
        fs_mods |= MOD_WIN;
    }
    const PROBE_ID: i32 = 0x5B4D;
    unsafe {
        if RegisterHotKey(std::ptr::null_mut(), PROBE_ID, fs_mods, vk) != 0 {
            UnregisterHotKey(std::ptr::null_mut(), PROBE_ID);
            false
        } else {
            // ERROR_HOTKEY_ALREADY_REGISTERED (1409) means another app/shell owns this chord!
            let err = windows_sys::Win32::Foundation::GetLastError();
            err == 1409
        }
    }
}

#[cfg(not(windows))]
fn is_hotkey_claimed_by_other_os_app(_hk: Hotkey) -> bool {
    false
}

#[cfg(windows)]
fn handy_key_to_vk(key_name: &str) -> Option<u32> {
    if key_name.len() == 1 {
        let b = key_name.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b as u32);
        }
    }
    if let Some(num) = key_name.strip_prefix('F')
        && let Ok(n) = num.parse::<u32>()
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    match key_name {
        "Space" => Some(0x20),
        "Return" => Some(0x0D),
        "Tab" => Some(0x09),
        "Backspace" => Some(0x08),
        "Delete" => Some(0x2E),
        "Insert" => Some(0x2D),
        "Home" => Some(0x24),
        "End" => Some(0x23),
        "PageUp" => Some(0x21),
        "PageDown" => Some(0x22),
        "Escape" => Some(0x1B),
        "Pause" => Some(0x13),
        "ScrollLock" => Some(0x91),
        "CapsLock" => Some(0x14),
        _ => None,
    }
}

// The listener owns the capture until queued key events have drained. A
// cancelled listener must never save a result or clear a newer recording.
#[derive(Default)]
struct CaptureState(AtomicU8);

impl CaptureState {
    const IDLE: u8 = 0;
    const RECORDING: u8 = 1;
    const CANCELLED: u8 = 2;

    fn begin(&self) -> bool {
        self.0.compare_exchange(Self::IDLE, Self::RECORDING, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    fn busy(&self) -> bool {
        self.0.load(Ordering::Acquire) != Self::IDLE
    }

    fn recording(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::RECORDING
    }

    fn cancel(&self) {
        let _ = self.0.compare_exchange(Self::RECORDING, Self::CANCELLED, Ordering::AcqRel, Ordering::Acquire);
    }

    fn finish(&self) -> bool {
        self.0.swap(Self::IDLE, Ordering::AcqRel) == Self::RECORDING
    }
}

pub struct GlobalHotkeyService {
    tx: Mutex<Sender<Cmd>>,
    capturing: Arc<CaptureState>,
    suspended: Arc<AtomicBool>,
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
        let capturing = Arc::new(CaptureState::default());
        let capturing_thread = Arc::clone(&capturing);
        let suspended = Arc::new(AtomicBool::new(false));
        let suspended_thread = Arc::clone(&suspended);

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

                if let Ok((hk, canon)) = parse_and_normalize_hotkey(&init_str) {
                    match manager.register(hk) {
                        Ok(id) => {
                            dictation_id = Some(id);
                            log::info!("Registered global hotkey: {canon}");
                        }
                        Err(e) => log::warn!("Could not register initial hotkey '{canon}': {e}"),
                    }
                }
                if !init_note_str.trim().is_empty()
                    && let Ok((hk, canon)) = parse_and_normalize_hotkey(&init_note_str)
                    && parse_and_normalize_hotkey(&init_str)
                        .map(|(main_hk, _)| main_hk != hk)
                        .unwrap_or(true)
                {
                    match manager.register(hk) {
                        Ok(id) => {
                            note_dictation_id = Some(id);
                            log::info!("Registered Quick Note hotkey: {canon}");
                        }
                        Err(e) => {
                            log::warn!("Could not register Quick Note hotkey '{canon}': {e}");
                        }
                    }
                }
                let _ = ready_tx.send(Ok(()));

                loop {
                    while let Some(ev) = manager.try_recv() {
                        // Never fire dictation actions while recording or typing a new shortcut!
                        if capturing_thread.busy()
                            || suspended_thread.load(Ordering::Acquire)
                        {
                            continue;
                        }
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
                            let res = parse_and_normalize_hotkey(&binding)
                                .and_then(|(hk, canon)| {
                                    manager
                                        .register(hk)
                                        .map_err(|e| anyhow!("Register '{canon}' failed: {e}"))
                                        .map(|id| (id, canon))
                                })
                                .map(|(id, canon)| {
                                    dictation_id = Some(id);
                                    log::info!("Updated global hotkey: {canon}");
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
                                parse_and_normalize_hotkey(&binding)
                                    .and_then(|(hk, canon)| {
                                        manager
                                            .register(hk)
                                            .map_err(|e| {
                                                anyhow!(
                                                    "Register Quick Note hotkey '{canon}' failed: {e}"
                                                )
                                            })
                                            .map(|id| (id, canon))
                                    })
                                    .map(|(id, canon)| {
                                        note_dictation_id = Some(id);
                                        log::info!("Updated Quick Note hotkey: {canon}");
                                    })
                            };
                            let _ = reply.send(res);
                        }
                        Ok(Cmd::SetEscapeArmed(arm)) => {
                            if arm && escape_id.is_none() {
                                if let Ok(esc) = "Escape".parse::<Hotkey>()
                                    && let Ok(id) = manager.register(esc)
                                {
                                    escape_id = Some(id);
                                }
                            } else if !arm
                                && let Some(id) = escape_id.take()
                            {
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
            capturing,
            suspended,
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

    pub fn set_escape_armed(&self, armed: bool) {
        let _ = self.tx.lock().send(Cmd::SetEscapeArmed(armed));
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.set_dictation_active(armed);
        }
    }

    pub fn set_overlay_hwnd(&self, hwnd: isize) {
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.set_overlay_hwnd(hwnd);
        }
        #[cfg(not(windows))]
        let _ = hwnd;
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing.busy()
    }

    /// Suspend active global hotkey firing (e.g. while typing a custom shortcut in Settings).
    pub fn set_suspended(&self, suspend: bool) {
        self.suspended.store(suspend, Ordering::SeqCst);
    }

    pub fn capture_preview_text(&self) -> String {
        self.capture_preview.lock().clone()
    }

    pub fn cancel_capture(&self) {
        self.capturing.cancel();
        self.capture_preview.lock().clear();
    }

    /// Capture ANY pressed key combination (multi-modifier + key up to 5 simultaneous keys,
    /// function key, single key, mouse side button, or modifier-only chord released cleanly).
    /// Suspends active Murmur hotkey firing while recording (and across a short drain grace)
    /// so pressing existing bindings never starts dictation accidentally.
    pub fn capture_next_hotkey(
        &self,
        on_progress: Arc<dyn Fn() + Send + Sync>,
        on_captured: Arc<dyn Fn(Option<String>) + Send + Sync>,
    ) {
        if !self.capturing.begin() {
            return;
        }
        self.capture_preview.lock().clear();
        let capturing = Arc::clone(&self.capturing);
        let preview = Arc::clone(&self.capture_preview);
        let worker = thread::Builder::new()
            .name("hotkey-capture".into())
            .spawn(move || {
                let mut result: Option<String> = None;
                let mut best_mod_only: Option<String> = None;
                let mut max_mod_bits = 0u32;

                if let Ok(listener) = KeyboardListener::new() {
                    let deadline = std::time::Instant::now() + Duration::from_secs(12);
                    let mut captured_done = false;
                    while capturing.recording() && std::time::Instant::now() < deadline {
                        while let Some(ev) = listener.try_recv() {
                            if ev.is_key_down {
                                if let Ok(hk) = ev.as_hotkey() {
                                    if let Some(key) = hk.key {
                                        if hk.modifiers.is_empty()
                                            && key.to_string().eq_ignore_ascii_case("Escape")
                                        {
                                            result = None;
                                            captured_done = true;
                                            break;
                                        }
                                        let norm_mods = normalize_either_side_modifiers(hk.modifiers);
                                        let formatted = format_windows_hotkey(norm_mods, Some(key));
                                        result = Some(formatted);
                                        captured_done = true;
                                        break;
                                    } else if !hk.modifiers.is_empty() {
                                        let bits = hk.modifiers.bits().count_ones();
                                        let disp = format_windows_hotkey(
                                            if bits == 1 {
                                                hk.modifiers
                                            } else {
                                                normalize_either_side_modifiers(hk.modifiers)
                                            },
                                            None,
                                        );
                                        if bits >= max_mod_bits {
                                            max_mod_bits = bits;
                                            best_mod_only = Some(disp.clone());
                                        }
                                        *preview.lock() = format!("{disp}+…");
                                        on_progress();
                                    }
                                }
                            } else if ev.modifiers.is_empty() && best_mod_only.is_some() {
                                result = best_mod_only.take();
                                captured_done = true;
                                break;
                            }
                        }
                        if captured_done || !capturing.recording() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(12));
                    }
                }
                preview.lock().clear();
                // Keep `capturing == true` for a brief drain window so `global-hotkey`'s
                // 5 ms loop flushes any queued Pressed/Released events from the recorded chord
                // before re-enabling normal dictation firing!
                thread::sleep(Duration::from_millis(140));
                on_captured(if capturing.finish() { result } else { None });
            });
        if let Err(error) = worker {
            self.capturing.finish();
            log::warn!("Could not start shortcut capture: {error}");
        }
    }

    pub fn shutdown(&self) {
        #[cfg(windows)]
        if let Some(ref obs) = self.observer {
            obs.shutdown();
        }
        let _ = self.tx.lock().send(Cmd::Shutdown);
    }
}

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
                            // Preserve any caret-navigation/mouse flag when coalescing bursts!
                            let mut latest = ev;
                            while let Ok(next) = rx.try_recv() {
                        if let (
                            PassiveInputEvent::UserManualEdit {
                                is_mouse_click: prev_mouse,
                                is_caret_navigation: prev_nav,
                                ..
                            },
                            PassiveInputEvent::UserManualEdit {
                                ended_with_whitespace,
                                is_mouse_click,
                                is_caret_navigation,
                            },
                        ) = (latest, next)
                        {
                            latest = PassiveInputEvent::UserManualEdit {
                                ended_with_whitespace,
                                is_mouse_click: prev_mouse || is_mouse_click,
                                is_caret_navigation: prev_nav || is_caret_navigation,
                            };
                        } else {
                            latest = next;
                        }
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

            let is_screenshot = vk == VK_SNAPSHOT
                || (vk == b'S' as u16
                    && unsafe {
                        (key_down(VK_LWIN) || key_down(VK_RWIN))
                            && (key_down(VK_SHIFT) || key_down(VK_LSHIFT) || key_down(VK_RSHIFT))
                    });
            if is_screenshot {
                emit_sync(PassiveInputEvent::ScreenshotTriggered);
            }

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
                if !is_pure_modifier && !ctrl_or_alt_or_win {
                    let is_nav = matches!(
                        vk,
                        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT
                    );
                    let is_field_switch = vk == VK_TAB;
                    let ended_with_ws = is_nav
                        || matches!(vk, VK_SPACE | VK_RETURN | VK_TAB | VK_BACK | VK_DELETE);
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: ended_with_ws,
                        is_mouse_click: is_field_switch,
                        is_caret_navigation: is_nav,
                    });
                } else if ctrl_or_alt_or_win
                    && matches!(vk, 0x56 | 0x58 | 0x5A | 0x41 | VK_BACK | VK_DELETE)
                {
                    // Ctrl+V/X/Z/A, Ctrl+Backspace, Ctrl+Delete edit text -> seal anchor cleanly
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: true,
                        is_mouse_click: false,
                        is_caret_navigation: false,
                    });
                } else if ctrl_or_alt_or_win
                    && matches!(vk, 0x54 | 0x57 | 0x4C | VK_TAB)
                {
                    // Ctrl+T / Ctrl+W / Ctrl+L / Ctrl+Tab switch browser tabs or focus address bar
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: true,
                        is_mouse_click: true,
                        is_caret_navigation: false,
                    });
                } else if ctrl_or_alt_or_win
                    && matches!(
                        vk,
                        VK_LEFT
                            | VK_RIGHT
                            | VK_UP
                            | VK_DOWN
                            | VK_HOME
                            | VK_END
                            | VK_PRIOR
                            | VK_NEXT
                    )
                {
                    // Ctrl+Arrow / Ctrl+Home / Ctrl+PageUp/Down moves cursor mid-paragraph!
                    emit_async(PassiveInputEvent::UserManualEdit {
                        ended_with_whitespace: true,
                        is_mouse_click: false,
                        is_caret_navigation: true,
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
                    is_caret_navigation: true,
                });
            }
        }
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_during_the_key_drain_discards_the_result() {
        let state = super::CaptureState::default();
        assert!(state.begin());
        state.cancel();
        assert!(!state.recording());
        assert!(state.busy());
        assert!(!state.begin());
        assert!(!state.finish());
        assert!(state.begin());
        assert!(state.finish());
        assert!(!state.busy());
    }

    #[test]
    fn custom_shortcut_parser_handles_human_aliases_and_rejects_excess_keys() {
        let (_, c1) = parse_and_normalize_hotkey("RightAlt").unwrap();
        assert_eq!(c1, "AltRight");

        let (_, c2) = parse_and_normalize_hotkey("control + shift + space").unwrap();
        assert_eq!(c2, "Ctrl+Shift+Space");

        let (_, c3) = parse_and_normalize_hotkey("Ctrl+Alt+Shift+Win+F9").unwrap();
        assert_eq!(c3, "Ctrl+Alt+Shift+Win+F9");

        let (_, c4) = parse_and_normalize_hotkey("Mouse4").unwrap();
        assert_eq!(c4, "MouseX1");

        // 6 keys exceeds the Windows 4-modifier + 1-key simultaneous limit
        assert!(parse_and_normalize_hotkey("Ctrl+Alt+Shift+Win+A+B").is_err());
    }

    #[test]
    fn conflict_detector_flags_os_app_and_internal_clashes() {
        // Internal clash
        let dup = analyze_hotkey_conflict("Ctrl+Shift+Space", "ctrl+shift+space", false).unwrap();
        assert_eq!(dup.severity, ConflictSeverity::High);

        // Bare letter blocks typing
        let bare = analyze_hotkey_conflict("K", "", false).unwrap();
        assert_eq!(bare.severity, ConflictSeverity::High);

        // OS / IDE / IME clashes
        assert_eq!(
            analyze_hotkey_conflict("Ctrl+Space", "", false).unwrap().severity,
            ConflictSeverity::Warning
        );
        assert_eq!(
            analyze_hotkey_conflict("Ctrl+C", "", false).unwrap().severity,
            ConflictSeverity::High
        );
        assert_eq!(
            analyze_hotkey_conflict("Win+L", "", false).unwrap().severity,
            ConflictSeverity::High
        );

        // Clean recommended shortcuts have no built-in clashes
        assert!(analyze_hotkey_conflict(RECOMMENDED_DICTATION_HOTKEY, RECOMMENDED_NOTE_HOTKEY, false).is_none());
        assert!(analyze_hotkey_conflict("AltRight", RECOMMENDED_NOTE_HOTKEY, false).is_none());
        assert!(analyze_hotkey_conflict("F8", RECOMMENDED_NOTE_HOTKEY, false).is_none());
    }
}
