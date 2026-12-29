use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    emit_build_metadata();
    stage_transcribe_runtime_libs();
    stage_vc_runtime_dlls();
    embed_windows_app_icon();
}

/// Expose compile-time channel (`stable` | `nightly`) and short Git SHA for the in-app updater.
fn emit_build_metadata() {
    println!("cargo:rerun-if-env-changed=MURMUR_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=MURMUR_BUILD_SHA");

    let channel = std::env::var("MURMUR_BUILD_CHANNEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "stable".to_string());
    let sha = std::env::var("MURMUR_BUILD_SHA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short=7", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "local".to_string());

    println!("cargo:rustc-env=MURMUR_BUILD_CHANNEL={channel}");
    println!("cargo:rustc-env=MURMUR_BUILD_SHA={sha}");
}

/// Generate a crisp multi-resolution Liquid Glass orb `.ico` (`16`, `32`, `48`, `256`)
/// and embed it into `murmur.exe` as PE icon resource #1 so Windows Taskbar,
/// File Explorer, and Alt+Tab always display the native Murmur icon cleanly!
fn embed_windows_app_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let Ok(out_dir) = std::env::var("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    let ico_path = out_dir.join("murmur.ico");
    let rc_path = out_dir.join("murmur.rc");
    let res_path = out_dir.join("murmur.res");

    let ico_bytes = build_multi_res_ico(&[16, 32, 48, 256]);
    if std::fs::write(&ico_path, ico_bytes).is_err() {
        return;
    }
    let rc_content = format!(
        "1 ICON \"{}\"\n",
        ico_path.display().to_string().replace('\\', "\\\\")
    );
    if std::fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    if let Some(rc_exe) = find_rc_exe() {
        let status = Command::new(&rc_exe)
            .args([
                "/nologo",
                "/fo",
                &res_path.display().to_string(),
                &rc_path.display().to_string(),
            ])
            .status();
        if status.map(|s| s.success()).unwrap_or(false) && res_path.exists() {
            println!("cargo:rustc-link-arg-bin=murmur={}", res_path.display());
            println!("cargo:warning=Embedded native multi-res Windows icon into murmur.exe");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    // 1. Check PATH directly
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    // 2. Search standard Windows 10/11 SDK locations (newest version first)
    let kits_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits_root) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for v in versions {
            let candidate = v.join("x64").join("rc.exe");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Pure-Rust multi-resolution ICO encoder (32-bit BGRA DIB + AND mask for each size).
fn build_multi_res_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let rgba = render_orb_icon_rgba(sz);
        let bmp = encode_ico_dib(sz, &rgba);
        images.push((sz, bmp));
    }

    let count = images.len() as u16;
    let mut out = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (count as u32) * 16;
    for (sz, bmp) in &images {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += bmp.len() as u32;
    }
    for (_, bmp) in &images {
        out.extend_from_slice(bmp);
    }
    out
}

fn encode_ico_dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let w = size as usize;
    let h = size as usize;
    let xor_bytes = w * h * 4;
    let and_row = w.div_ceil(32) * 4;
    let and_bytes = and_row * h;

    let mut out = Vec::with_capacity(40 + xor_bytes + and_bytes);
    // BITMAPINFOHEADER (40 bytes, biHeight = 2 * h for ICO XOR+AND)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((xor_bytes + and_bytes) as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixels
    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * 4;
            out.push(rgba[i + 2]);
            out.push(rgba[i + 1]);
            out.push(rgba[i]);
            out.push(rgba[i + 3]);
        }
    }
    // Bottom-up 1-bpp AND mask (bit=1 where alpha==0)
    for y in (0..h).rev() {
        let mut row = vec![0u8; and_row];
        for x in 0..w {
            let a = rgba[(y * w + x) * 4 + 3];
            if a == 0 {
                row[x / 8] |= 1u8 << (7 - (x % 8));
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

/// Signature Murmur Smoked Obsidian + Warm Studio Amber-Copper 3-Bar Acoustic Emblem
/// (matches `tray::render_orb_rgba`, renders razor-sharp at 16, 32, 48, 64, and 256 px).
fn render_orb_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 * 0.5;
    let radius = half - (size as f32 * 0.045).max(1.0);

    // Three vertical studio meter bars (x_center, half_width, half_height) in normalized [-1, 1]
    const BARS: [(f32, f32, f32); 3] = [
        (-0.34, 0.095, 0.25),
        (0.00, 0.105, 0.48),
        (0.34, 0.095, 0.33),
    ];

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / radius;
            let dy = (y as f32 + 0.5 - half) / radius;
            let r = dx.hypot(dy);
            if r > 1.06 {
                continue;
            }
            let aa = ((1.03 - r) * radius * 0.85).clamp(0.0, 1.0);

            // Deep smoked obsidian crystal base with subtle warm upper reflection
            let top_grad = ((-dy + 1.0) * 0.5).clamp(0.0, 1.0);
            let mut cr = 0.065 + 0.055 * top_grad;
            let mut cg = 0.058 + 0.044 * top_grad;
            let mut cb = 0.068 + 0.040 * top_grad;

            // Soft warm amber ambient core glow behind the 3 studio bars
            let amb = (-(dx * dx * 2.2 + dy * dy * 2.2)).exp();
            cr += 0.32 * amb;
            cg += 0.17 * amb;
            cb += 0.06 * amb;

            // Crisp warm amber-copper 3-bar studio acoustic emblem
            let px_unit = 1.0 / radius;
            for (bi, &(bx, bhw, bhh)) in BARS.iter().enumerate() {
                let qx = (dx - bx).abs();
                let qy = (dy.abs() - (bhh - bhw).max(0.0)).max(0.0);
                let d_bar = qx.hypot(qy) - bhw;
                let cov = ((px_unit * 0.9 - d_bar) / (px_unit * 1.8)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let boost = if bi == 1 { 1.0 } else { 0.86 };
                    let br = 0.96 * boost;
                    let bg = 0.66 * boost;
                    let bb = 0.34 * boost;
                    cr = cr * (1.0 - cov) + br * cov;
                    cg = cg * (1.0 - cov) + bg * cov;
                    cb = cb * (1.0 - cov) + bb * cov;
                }
            }

            // Crisp smoked crystal rim with subtle warm top catchlight
            let rim = ((r - 0.82) / 0.18).clamp(0.0, 1.0).powf(2.0);
            let top_spec = ((-dy - 0.10).max(0.0) * 1.35).min(1.0);
            let spec = rim * (0.34 + 0.62 * top_spec);
            cr += spec * 0.94;
            cg += spec * 0.82;
            cb += spec * 0.68;

            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = (cr.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 1] = (cg.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 2] = (cb.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 3] = (aa * 255.0) as u8;
        }
    }
    rgba
}

/// Stage transcribe-cpp's shared runtime DLLs and loadable ggml CPU backend modules
/// into `transcribe-libs/` so `build-portable.ps1` (and cargo runs) find them right
/// beside `murmur.exe`.
fn stage_transcribe_runtime_libs() {
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_RUNTIME_DIR");
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_MODULE_DIR");

    let Some(runtime_dir) = std::env::var_os("DEP_TRANSCRIBE_CPP_RUNTIME_DIR") else {
        return;
    };

    let mut dirs = BTreeSet::new();
    dirs.insert(PathBuf::from(runtime_dir));
    if let Some(module_dir) = std::env::var_os("DEP_TRANSCRIBE_CPP_MODULE_DIR") {
        dirs.insert(PathBuf::from(module_dir));
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dest = manifest.join("transcribe-libs");
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).expect("create transcribe-libs dir");

    let target_profile_dir = std::env::var("OUT_DIR")
        .ok()
        .and_then(|out| {
            PathBuf::from(out)
                .ancestors()
                .nth(3)
                .map(|p| p.to_path_buf())
        });

    let mut count = 0usize;
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let src = entry.path();
            let Some(name) = src.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_lowercase();
            let is_runtime = (lower.ends_with(".dll")
                || lower.ends_with(".so")
                || lower.contains(".so.")
                || lower.ends_with(".dylib"))
                && (lower.starts_with("transcribe")
                    || lower.starts_with("libtranscribe")
                    || lower.starts_with("ggml")
                    || lower.starts_with("libggml"));
            if !is_runtime {
                continue;
            }
            std::fs::copy(&src, dest.join(name))
                .unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
            if let Some(ref prof_dir) = target_profile_dir {
                let _ = std::fs::copy(&src, prof_dir.join(name));
            }
            count += 1;
        }
    }
    println!("cargo:warning=Staged {count} transcribe-cpp runtime DLL(s)");
}

/// Optionally stage VC++ runtime DLLs alongside the portable binary when
/// `MURMUR_VC_REDIST_DIRS` is set.
fn stage_vc_runtime_dlls() {
    println!("cargo:rerun-if-env-changed=MURMUR_VC_REDIST_DIRS");
    let Some(redist_dirs) = std::env::var_os("MURMUR_VC_REDIST_DIRS") else {
        return;
    };

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dest = manifest.join("transcribe-libs");
    std::fs::create_dir_all(&dest).expect("create transcribe-libs dir");

    let target_profile_dir = std::env::var("OUT_DIR")
        .ok()
        .and_then(|out| {
            PathBuf::from(out)
                .ancestors()
                .nth(3)
                .map(|p| p.to_path_buf())
        });

    for dir in std::env::split_paths(&redist_dirs) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let src = entry.path();
            let Some(name) = src.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_lowercase();
            let wanted = lower.ends_with(".dll")
                && (lower.starts_with("msvcp140")
                    || lower.starts_with("vcruntime140")
                    || lower.starts_with("vcomp140"));
            if wanted {
                let _ = std::fs::copy(&src, dest.join(name));
                if let Some(ref prof_dir) = target_profile_dir {
                    let _ = std::fs::copy(&src, prof_dir.join(name));
                }
            }
        }
    }
}
