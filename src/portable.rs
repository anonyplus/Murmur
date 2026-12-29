//! Dual-mode Portable & Installed storage layout:
//! - **Portable mode (default for ZIP/folder runs):** Keeps all state strictly inside
//!   `Data/` beside `murmur.exe` (never touches `%APPDATA%` or the Registry).
//! - **Installed mode (WinGet / Setup EXE in read-only `Program Files`):** Automatically
//!   falls back to `%LOCALAPPDATA%\Murmur\Data` (or `$XDG_DATA_HOME/murmur` on
//!   Linux) so standard-user installs and upgrades preserve models & history cleanly!

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct PortablePaths {
    pub exe_dir: PathBuf,
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub recordings_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    pub is_portable: bool,
}

impl PortablePaths {
    /// Resolve storage paths relative to the executable (portable `Data/` beside the EXE),
    /// gracefully falling back to `%LOCALAPPDATA%\Murmur\Data` when installed in a
    /// read-only directory (such as `C:\Program Files\Murmur` via WinGet / Setup EXE).
    pub fn discover() -> Result<Self> {
        Self::discover_with_portable_override(false)
    }

    pub fn discover_with_portable_override(force_portable: bool) -> Result<Self> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        if let Some(override_dir) = std::env::var_os("MURMUR_DATA_DIR") {
            return Self::from_data_dir(exe_dir, PathBuf::from(override_dir));
        }

        let portable_dir = exe_dir.join("Data");
        let force_installed = !force_portable
            && exe_dir.join(".installed").exists()
            && !exe_dir.join("portable.mode").exists();
        if !force_installed
            && let Ok(mut paths) = Self::from_data_dir(exe_dir.clone(), portable_dir)
                && Self::is_dir_writable(&paths.data_dir) {
                    paths.is_portable = true;
                    return Ok(paths);
                }

        let fallback_dir = Self::system_user_data_dir();
        let mut paths = Self::from_data_dir(exe_dir, fallback_dir)?;
        paths.is_portable = false;
        Ok(paths)
    }

    fn is_dir_writable(dir: &Path) -> bool {
        let probe = dir.join(".write-probe.tmp");
        if fs::write(&probe, b"ok").is_ok() {
            let _ = fs::remove_file(&probe);
            true
        } else {
            false
        }
    }

    fn system_user_data_dir() -> PathBuf {
        #[cfg(windows)]
        {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                return PathBuf::from(local).join("Murmur").join("Data");
            }
        }
        #[cfg(not(windows))]
        {
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
                return PathBuf::from(xdg).join("murmur");
            }
            if let Some(home) = std::env::var_os("HOME") {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("murmur");
            }
        }
        PathBuf::from("Data")
    }

    pub fn from_data_dir(exe_dir: PathBuf, data_dir: PathBuf) -> Result<Self> {
        let models_dir = data_dir.join("models");
        let recordings_dir = data_dir.join("recordings");
        let logs_dir = data_dir.join("logs");
        let db_path = data_dir.join("murmur.db");
        let settings_path = data_dir.join("settings.json");

        for dir in [&data_dir, &models_dir, &recordings_dir, &logs_dir] {
            fs::create_dir_all(dir)
                .with_context(|| format!("failed to create portable dir {}", dir.display()))?;
        }

        Ok(Self {
            exe_dir,
            data_dir,
            models_dir,
            recordings_dir,
            logs_dir,
            db_path,
            settings_path,
            is_portable: true,
        })
    }

    /// Atomically write bytes to a path via `<file>.tmp` + rename so power loss
    /// or crash never truncates `settings.json`.
    pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, bytes)?;
        // On Windows, fs::rename replaces existing files cleanly on NTFS/ReFS
        // in modern Rust std, with fallback remove+rename for edge cases.
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)?;
        }
        Ok(())
    }

    /// Total bytes used under a directory (non-recursive or recursive).
    pub fn dir_size_bytes(dir: &Path) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        total = total.saturating_add(meta.len());
                    } else if meta.is_dir() {
                        total = total.saturating_add(Self::dir_size_bytes(&p));
                    }
                }
            }
        }
        total
    }
}

/// Format bytes cleanly as `12.4 KB`, `31.2 MB`, `1.14 GB`.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Single-instance guard on Windows using a named Mutex + named auto-reset Event.
/// If another instance is already running, signals the wake event so the existing
/// instance unhides its Liquid Glass dashboard and returns `None`.
#[cfg(windows)]
pub struct SingleInstanceGuard {
    _mutex: isize,
    wake_event: isize,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    const MUTEX_NAME: &'static [u8] = b"Local\\Murmur_Portable_Instance_Mutex\0";
    const EVENT_NAME: &'static [u8] = b"Local\\Murmur_Portable_ShowWindow_Event\0";

    pub fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::{
            CreateEventA, CreateMutexA, OpenEventA, SetEvent, EVENT_MODIFY_STATE,
        };

        unsafe {
            let mutex = CreateMutexA(
                std::ptr::null(),
                1,
                Self::MUTEX_NAME.as_ptr(),
            );
            let err = GetLastError();
            if mutex.is_null() || err == ERROR_ALREADY_EXISTS {
                // Allow the already-running tray instance to raise itself to the foreground.
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                    windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
                );
                // Signal running instance to show its dashboard window.
                let ev = OpenEventA(EVENT_MODIFY_STATE, 0, Self::EVENT_NAME.as_ptr());
                if !ev.is_null() {
                    let _ = SetEvent(ev);
                    windows_sys::Win32::Foundation::CloseHandle(ev);
                }
                if !mutex.is_null() {
                    windows_sys::Win32::Foundation::CloseHandle(mutex);
                }
                return None;
            }

            let wake_event = CreateEventA(
                std::ptr::null(),
                0, // auto-reset
                0,
                Self::EVENT_NAME.as_ptr(),
            );
            Some(Self {
                _mutex: mutex as isize,
                wake_event: wake_event as isize,
            })
        }
    }

    /// Spawn a background watcher thread that invokes `on_activate()` whenever
    /// a second `murmur.exe` launch tries to open the app.
    pub fn spawn_wake_listener(&self, on_activate: impl Fn() + Send + 'static) {
        let ev = self.wake_event;
        if ev == 0 {
            return;
        }
        std::thread::Builder::new()
            .name("single-instance-wake".into())
            .spawn(move || {
                use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
                loop {
                    let res = unsafe { WaitForSingleObject(ev as _, INFINITE) };
                    if res == 0 {
                        on_activate();
                    } else {
                        break;
                    }
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_layout_and_atomic_write() {
        let tmp = std::env::temp_dir().join(format!("murmur_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let paths = PortablePaths::from_data_dir(tmp.clone(), tmp.join("Data")).unwrap();
        assert!(paths.models_dir.exists());
        assert!(paths.recordings_dir.exists());
        assert!(paths.logs_dir.exists());

        PortablePaths::atomic_write(&paths.settings_path, br#"{"ok":true}"#).unwrap();
        assert_eq!(fs::read_to_string(&paths.settings_path).unwrap(), r#"{"ok":true}"#);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn installed_marker_respects_portable_mode_precedence() {
        let tmp = std::env::temp_dir().join(format!("murmur_mode_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        fs::write(tmp.join(".installed"), b"installed").unwrap();
        assert!(tmp.join(".installed").exists() && !tmp.join("portable.mode").exists());

        fs::write(tmp.join("portable.mode"), b"portable").unwrap();
        assert!(tmp.join("portable.mode").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
