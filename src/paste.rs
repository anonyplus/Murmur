//! Serialized, fail-safe clipboard & text injection engine.
//!
//! Preserves existing clipboard **text OR screenshots/images**, waits for held
//! hotkey modifiers (`Ctrl`/`Alt`/`Shift`/`Win`) to release so `Ctrl+V` never
//! collides with the activation shortcut, and always restores the user's prior
//! clipboard — even on paste errors.

use crate::settings::PasteMethod;
use anyhow::{Result, anyhow};
use arboard::{Clipboard, ImageData};
use enigo::{Direction, Enigo, Key, Keyboard, Settings as EnigoSettings};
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
            let mut enigo =
                Enigo::new(&EnigoSettings::default()).map_err(|e| anyhow!("Enigo init: {e}"))?;
            enigo
                .text(trimmed)
                .map_err(|e| anyhow!("Direct typing failed: {e}"))?;
            Ok(())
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

            // 4. Send synthetic paste keystroke.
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

fn send_paste_chord(with_shift: bool) -> Result<()> {
    let mut enigo =
        Enigo::new(&EnigoSettings::default()).map_err(|e| anyhow!("Enigo init failed: {e}"))?;

    enigo
        .key(Key::Control, Direction::Press)
        .map_err(|e| anyhow!("Ctrl press failed: {e}"))?;
    if with_shift {
        let _ = enigo.key(Key::Shift, Direction::Press);
    }
    let v_res = enigo.key(Key::Unicode('v'), Direction::Click);
    if with_shift {
        let _ = enigo.key(Key::Shift, Direction::Release);
    }
    let _ = enigo.key(Key::Control, Direction::Release);

    v_res.map_err(|e| anyhow!("Paste keystroke failed: {e}"))?;
    Ok(())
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
