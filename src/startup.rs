//! OS auto-launch at sign-in integration.
//!
//! - **Windows:** Pure Win32 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry
//!   (`Murmur` → `"<exe_path>" --tray`), requiring zero administrator privileges and working
//!   identically for both Installed (WinGet/Setup) and Portable modes.
//! - **Linux / macOS (future PR targets):** Write `~/.config/autostart/murmur.desktop`
//!   (XDG Autostart) or `~/Library/LaunchAgents/io.github.anonyplus.murmur.plist`.

use anyhow::Result;
use std::path::Path;

/// Format the quoted startup command line launched at OS sign-in.
pub fn format_startup_command(exe_path: &Path) -> String {
    format!("\"{}\" --tray", exe_path.display())
}

#[cfg(windows)]
mod imp {
    use super::format_startup_command;
    use anyhow::{Context, Result};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "Murmur";

    fn wide_z(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn legacy_startup_shortcut_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup")
                .join("Murmur.lnk"),
        )
    }

    pub fn is_startup_enabled() -> bool {
        if legacy_startup_shortcut_path().is_some_and(|p| p.exists()) {
            return true;
        }
        let subkey = wide_z(RUN_SUBKEY);
        let value = wide_z(VALUE_NAME);
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return false;
        }
        let mut ty: u32 = 0;
        let mut bytes: u32 = 0;
        let qrc = unsafe {
            RegQueryValueExW(
                hkey,
                value.as_ptr(),
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut bytes,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        qrc == ERROR_SUCCESS && ty == REG_SZ && bytes > 2
    }

    pub fn set_startup_enabled(enabled: bool) -> Result<()> {
        let subkey = wide_z(RUN_SUBKEY);
        let value = wide_z(VALUE_NAME);
        let mut hkey: HKEY = std::ptr::null_mut();

        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            anyhow::bail!("Failed to open HKCU Run registry key (Win32 error {rc})");
        }

        let res = if enabled {
            let exe = std::env::current_exe().context("resolve current executable path")?;
            let cmd = format_startup_command(&exe);
            let cmd_wide = wide_z(&cmd);
            let byte_len = (cmd_wide.len() * std::mem::size_of::<u16>()) as u32;
            let s_rc = unsafe {
                RegSetValueExW(
                    hkey,
                    value.as_ptr(),
                    0,
                    REG_SZ,
                    cmd_wide.as_ptr() as *const u8,
                    byte_len,
                )
            };
            if s_rc != ERROR_SUCCESS {
                Err(anyhow::anyhow!(
                    "Failed to write HKCU Run startup value (Win32 error {s_rc})"
                ))
            } else {
                Ok(())
            }
        } else {
            let d_rc = unsafe { RegDeleteValueW(hkey, value.as_ptr()) };
            // Also clean up any Startup-folder shortcut created by the Inno Setup installer.
            if let Some(lnk) = legacy_startup_shortcut_path()
                && lnk.exists()
            {
                let _ = std::fs::remove_file(lnk);
            }
            if d_rc == ERROR_SUCCESS || d_rc == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(anyhow::anyhow!(
                    "Failed to remove HKCU Run startup value (Win32 error {d_rc})"
                ))
            }
        };

        unsafe {
            RegCloseKey(hkey);
        }
        res
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::Result;

    pub fn is_startup_enabled() -> bool {
        false
    }

    pub fn set_startup_enabled(_enabled: bool) -> Result<()> {
        anyhow::bail!("Auto-launch on startup is not implemented on this OS yet")
    }
}

pub fn is_startup_enabled() -> bool {
    imp::is_startup_enabled()
}

pub fn set_startup_enabled(enabled: bool) -> Result<()> {
    imp::set_startup_enabled(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_quotes_paths_with_spaces() {
        let p = Path::new(r"C:\Program Files\Murmur\murmur.exe");
        assert_eq!(
            format_startup_command(p),
            r#""C:\Program Files\Murmur\murmur.exe" --tray"#
        );
    }
}
