//! Serialized, fail-safe clipboard & pure-Win32 text injection engine (zero `enigo` dependency!).
//!
//! Preserves existing clipboard **text OR screenshots/images**, waits for held
//! hotkey modifiers (`Ctrl`/`Alt`/`Shift`/`Win`) to release so `Ctrl+V` never
//! collides with the activation shortcut, stamps `MURMUR_EXTRA_INFO` onto every
//! synthetic `SendInput` event, and always restores the user's prior clipboard.

use crate::live_typer::MURMUR_EXTRA_INFO;
use crate::settings::PasteMethod;
use anyhow::{Result, anyhow};
use arboard::{Clipboard, ImageData};
use parking_lot::Mutex;
use std::borrow::Cow;
use std::time::{Duration, Instant};

static PASTE_LOCK: Mutex<()> = Mutex::new(());

enum SavedClipboard {
    Text(String),
    Image {
        width: usize,
        height: usize,
        bytes: Vec<u8>,
    },
    Empty,
}

/// Copy plain text straight to the system clipboard (used by History Copy button).
pub fn copy_to_clipboard(text: &str) -> Result<()> {
    let _guard = PASTE_LOCK.lock();
    let mut cb = Clipboard::new().map_err(|e| anyhow!("Clipboard open failed: {e}"))?;
    cb.set_text(text.to_string())
        .map_err(|e| anyhow!("Clipboard write failed: {e}"))?;
    Ok(())
}

/// Deliver transcribed text to the currently focused application cleanly.
pub fn deliver_text(
    text: &str,
    method: PasteMethod,
    restore_clipboard: bool,
    restore_delay_ms: u64,
) -> Result<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let _guard = PASTE_LOCK.lock();

    match method {
        PasteMethod::ClipboardOnly => {
            let mut cb = Clipboard::new().map_err(|e| anyhow!("Clipboard open failed: {e}"))?;
            cb.set_text(trimmed.to_string())
                .map_err(|e| anyhow!("Clipboard write failed: {e}"))?;
            Ok(())
        }
        PasteMethod::DirectType => {
            wait_for_modifiers_release(Duration::from_millis(450));
            send_unicode_text(trimmed)
        }
        PasteMethod::CtrlV | PasteMethod::CtrlShiftV => {
            let mut cb = Clipboard::new().map_err(|e| anyhow!("Clipboard open failed: {e}"))?;

            // 1. Save prior clipboard (text or screenshot image) if requested.
            let saved = if restore_clipboard {
                if let Ok(t) = cb.get_text() {
                    SavedClipboard::Text(t)
                } else if let Ok(img) = cb.get_image() {
                    SavedClipboard::Image {
                        width: img.width,
                        height: img.height,
                        bytes: img.bytes.into_owned(),
                    }
                } else {
                    SavedClipboard::Empty
                }
            } else {
                SavedClipboard::Empty
            };

            // 2. Write transcript to clipboard.
            cb.set_text(trimmed.to_string())
                .map_err(|e| anyhow!("Clipboard write failed: {e}"))?;
            drop(cb);

            // 3. Wait briefly so user's held hotkey modifiers don't clash with Ctrl+V.
            wait_for_modifiers_release(Duration::from_millis(450));
            std::thread::sleep(Duration::from_millis(25));

            // 4. Send synthetic paste keystroke via pure Win32 SendInput.
            let paste_res = send_paste_chord(method == PasteMethod::CtrlShiftV);

            // 5. Restore original clipboard (even if paste keystroke failed!).
            if restore_clipboard {
                std::thread::sleep(Duration::from_millis(restore_delay_ms.clamp(60, 1000)));
                if let Ok(mut cb2) = Clipboard::new() {
                    match saved {
                        SavedClipboard::Text(t) => {
                            let _ = cb2.set_text(t);
                        }
                        SavedClipboard::Image {
                            width,
                            height,
                            bytes,
                        } => {
                            let _ = cb2.set_image(ImageData {
                                width,
                                height,
                                bytes: Cow::Owned(bytes),
                            });
                        }
                        SavedClipboard::Empty => {}
                    }
                }
            }

            paste_res
        }
    }
}

#[cfg(windows)]
fn send_paste_chord(with_shift: bool) -> Result<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL,
        VK_SHIFT,
    };

    let vk_event = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: MURMUR_EXTRA_INFO,
            },
        },
    };

    let mut inputs = Vec::with_capacity(6);
    inputs.push(vk_event(VK_CONTROL, false));
    if with_shift {
        inputs.push(vk_event(VK_SHIFT, false));
    }
    inputs.push(vk_event(b'V' as u16, false));
    inputs.push(vk_event(b'V' as u16, true));
    if with_shift {
        inputs.push(vk_event(VK_SHIFT, true));
    }
    inputs.push(vk_event(VK_CONTROL, true));

    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent as usize != inputs.len() {
        return Err(anyhow!("SendInput paste chord blocked (sent {sent}/{})", inputs.len()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn send_paste_chord(_with_shift: bool) -> Result<()> {
    Err(anyhow!("Synthetic paste chord not implemented on this platform"))
}

#[cfg(windows)]
fn send_unicode_text(text: &str) -> Result<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
        VK_RETURN,
    };

    let utf16: Vec<u16> = text.encode_utf16().collect();
    if utf16.is_empty() {
        return Ok(());
    }
    let mut inputs = Vec::with_capacity(utf16.len() * 2);
    for &unit in &utf16 {
        if unit == b'\r' as u16 {
            continue;
        }
        if unit == b'\n' as u16 {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RETURN,
                        wScan: 0,
                        dwFlags: 0,
                        time: 0,
                        dwExtraInfo: MURMUR_EXTRA_INFO,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RETURN,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: MURMUR_EXTRA_INFO,
                    },
                },
            });
            continue;
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: MURMUR_EXTRA_INFO,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: MURMUR_EXTRA_INFO,
                },
            },
        });
    }

    for chunk in inputs.chunks(64) {
        let sent = unsafe {
            SendInput(
                chunk.len() as u32,
                chunk.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize != chunk.len() {
            return Err(anyhow!("Direct Unicode typing blocked"));
        }
        if inputs.len() > 64 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn send_unicode_text(_text: &str) -> Result<()> {
    Err(anyhow!("Direct Unicode typing not implemented on this platform"))
}

/// Wait up to `max_wait` for physical modifier keys (`Ctrl`, `Alt`, `Shift`, `Win`)
/// to be released after a push-to-talk shortcut release.
#[cfg(windows)]
fn wait_for_modifiers_release(max_wait: Duration) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    let start = Instant::now();
    let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    while start.elapsed() < max_wait {
        let any_down = keys
            .iter()
            .any(|&vk| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 });
        if !any_down {
            break;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[cfg(not(windows))]
fn wait_for_modifiers_release(_max_wait: Duration) {}
