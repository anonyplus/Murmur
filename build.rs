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

/// Expose compile-time channel (`stable` | `nightly`), short Git SHA, and Unix commit/build
/// epoch timestamp so the in-app updater never downgrades a newer Stable or local build!
fn emit_build_metadata() {
    println!("cargo:rerun-if-env-changed=MURMUR_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=MURMUR_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=MURMUR_BUILD_EPOCH");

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
    let epoch = std::env::var("MURMUR_BUILD_EPOCH")
        .ok()
        .filter(|s| s.trim().parse::<i64>().is_ok())
        .or_else(|| {
            Command::new("git")
                .args(["show", "-s", "--format=%ct", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| s.parse::<i64>().is_ok())
        })
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_else(|_| "0".to_string())
        });

    println!("cargo:rustc-env=MURMUR_BUILD_CHANNEL={channel}");
    println!("cargo:rustc-env=MURMUR_BUILD_SHA={sha}");
    println!("cargo:rustc-env=MURMUR_BUILD_EPOCH={epoch}");
}

/// Generate a crisp multi-resolution Liquid Glass rainbow capsule `.ico` (`16`, `32`, `48`, `256`)
/// and embed it into `murmur.exe` as PE icon resource #1 on BOTH Windows MSVC (`rc.exe`) and
/// Windows GNU (`windres`) toolchains so Windows Taskbar, File Explorer, and Alt+Tab always
/// display the native Murmur icon cleanly!
fn embed_windows_app_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let Ok(out_dir) = std::env::var("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    let ico_path = out_dir.join("murmur.ico");
    let rc_path = out_dir.join("murmur.rc");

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

    if target_env == "msvc" {
        let res_path = out_dir.join("murmur.res");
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
                println!("cargo:warning=Embedded native multi-res Windows icon (MSVC rc.exe)");
                return;
            }
        }
    } else if target_env == "gnu" {
        let obj_path = out_dir.join("murmur_icon.o");
        if let Some(windres) = find_windres_exe() {
            let status = Command::new(&windres)
                .args([
                    "-O",
                    "coff",
                    "-i",
                    &rc_path.display().to_string(),
                    "-o",
                    &obj_path.display().to_string(),
                ])
                .status();
            if status.map(|s| s.success()).unwrap_or(false) && obj_path.exists() {
                println!("cargo:rustc-link-arg-bin=murmur={}", obj_path.display());
                println!("cargo:warning=Embedded native multi-res Windows icon (GNU windres)");
                return;
            }
        }
    }

    println!("cargo:warning=Could not embed PE icon resource (no rc.exe/windres for {target_env})");
}

fn find_windres_exe() -> Option<PathBuf> {
    for cand in [
        "windres",
        "x86_64-w64-mingw32-windres",
        r"C:\msys64\mingw64\bin\windres.exe",
        r"C:\msys64\ucrt64\bin\windres.exe",
    ] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Some(PathBuf::from(cand));
        }
    }
    None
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
    // Bottom-up 1-bpp AND mask (bit=1 where pixel is fully/nearly transparent so Windows
    // never shows a white/grey halo fringe around 16–32 px tray & taskbar icons!)
    for y in (0..h).rev() {
        let mut row = vec![0u8; and_row];
        for x in 0..w {
            let a = rgba[(y * w + x) * 4 + 3];
            if a < 20 {
                row[x / 8] |= 1u8 << (7 - (x % 8));
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

/// Smooth C-infinity spectral rainbow (cool cyan -> sapphire -> violet -> magenta -> rose,
/// with zero muddy orange seam jumps!).
#[inline]
fn icon_spectrum(t: f32) -> (f32, f32, f32) {
    let a = std::f32::consts::TAU * t;
    let r = (0.54 + 0.46 * a.cos()).clamp(0.0, 1.0);
    let g = (0.54 + 0.46 * (a - 2.094_395_2).cos()).clamp(0.0, 1.0);
    let b = (0.54 + 0.46 * (a - 4.188_790_3).cos()).clamp(0.0, 1.0);
    (r, g, b)
}

/// Signature Murmur **Liquid Glass Rainbow Capsule Wave** emblem (4×4 MSAA supersampled SDF,
/// razor-sharp at 16, 32, 48, 64, and 256 px on both dark and light Windows 11 taskbars!).
fn render_orb_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 * 0.5;
    let scale = half;
    let hw = 0.94f32;
    let hh = 0.62f32;
    let r_cap = hh;
    let straight_x = hw - r_cap;

    // 4×4 stratified supersampling for crisp edges & silky rainbow waves even at 16–32 px
    const SUB: usize = 4;
    const INV_N: f32 = 1.0 / (SUB * SUB) as f32;

    for y in 0..size {
        for x in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..SUB {
                let fy = y as f32 + (sy as f32 + 0.5) / SUB as f32;
                let dy = (fy - half) / scale;
                for sx in 0..SUB {
                    let fx = x as f32 + (sx as f32 + 0.5) / SUB as f32;
                    let dx = (fx - half) / scale;

                    let qx = (dx.abs() - straight_x).max(0.0);
                    let qy = dy.abs();
                    let d = qx.hypot(qy) - r_cap;

                    // Crisp clean cutout outside capsule (no gray halo fringe on 16/32 px icons!)
                    if d > 0.0 {
                        continue;
                    }

                    // Deep obsidian smoked-glass interior
                    let top_grad = ((-dy / hh + 1.0) * 0.5).clamp(0.0, 1.0);
                    let dome = (1.0 - (dx * dx * 0.48 + (dy + 0.12) * (dy + 0.12) * 1.1)).max(0.0);
                    let mut cr = 0.048 + 0.056 * top_grad + 0.028 * dome;
                    let mut cg = 0.056 + 0.066 * top_grad + 0.036 * dome;
                    let mut cb = 0.092 + 0.094 * top_grad + 0.058 * dome;

                    // Subtle dark top bevel shading inside upper edge for optical glass depth
                    let top_shadow = ((-d) / 0.18).clamp(0.0, 1.0);
                    let top_tint = (1.0 - top_shadow) * ((-dy / hh).max(0.0));
                    cr *= 1.0 - 0.28 * top_tint;
                    cg *= 1.0 - 0.24 * top_tint;
                    cb *= 1.0 - 0.16 * top_tint;

                    // Flowing iridescent rainbow-to-white acoustic wave ribbons inside capsule!
                    let env = (1.0 - (dx / 0.84).powi(2)).max(0.0).powf(1.15);
                    let y1 = 0.28 * env * (dx * 3.75).sin();
                    let y2 = -0.25 * env * (dx * 3.25 + 0.85).sin();
                    let y3 = 0.11 * env * (dx * 5.0 - 0.45).cos();

                    let d1 = (dy - y1).abs();
                    let d2 = (dy - y2).abs();
                    let d3 = (dy - y3).abs();

                    // Ribbon 1: Mint-Cyan -> Azure -> Violet
                    let (r1, g1, b1) = icon_spectrum(0.48 + dx * 0.26);
                    let glow1 = (-(d1 * d1) / 0.032).exp() * 0.56 * env;
                    let core1 = (-(d1 * d1) / 0.0042).exp() * 0.92 * env;

                    // Ribbon 2: Violet -> Magenta -> Rose-Pink
                    let (r2, g2, b2) = icon_spectrum(0.74 + dx * 0.24);
                    let glow2 = (-(d2 * d2) / 0.032).exp() * 0.54 * env;
                    let core2 = (-(d2 * d2) / 0.0042).exp() * 0.88 * env;

                    // Ribbon 3: Pearlescent white harmonic core thread
                    let core3 = (-(d3 * d3) / 0.0034).exp() * 0.74 * env;

                    // Gently soften the center of the glowing ribbons so the foreground 3-bar mark pops
                    let wave_calm = 1.0 - 0.30 * (-(dx * dx) / 0.18).exp();
                    cr += (r1 * (glow1 + core1) + r2 * (glow2 + core2) + core3 * 0.96) * wave_calm;
                    cg += (g1 * (glow1 + core1) + g2 * (glow2 + core2) + core3 * 0.98) * wave_calm;
                    cb += (b1 * (glow1 + core1) + b2 * (glow2 + core2) + core3 * 1.00) * wave_calm;

                    // Luminous pearlescent center convergence boost where ribbons cross
                    let cross = (core1 * core2 * 1.7).min(0.45) * wave_calm;
                    cr += cross;
                    cg += cross;
                    cb += cross;

                    // Optical cool-prismatic Fresnel rim around the glass capsule
                    let edge_in = (-d).max(0.0);
                    let rim = (1.0 - (edge_in / 0.14).clamp(0.0, 1.0)).powf(2.2);
                    let angle = dy.atan2(dx) / std::f32::consts::TAU;
                    let (rr, rg, rb) = icon_spectrum(angle + 0.55);
                    let top_arc = ((-dy / hh - 0.12).max(0.0) * 1.35).min(1.0);
                    let rim_prism = rim * 0.48;
                    let rim_spec = rim * (0.18 + 0.58 * top_arc);
                    cr += rr * rim_prism + rim_spec;
                    cg += rg * rim_prism + rim_spec;
                    cb += rb * rim_prism + rim_spec;

                    // Crisp 1 px smoked outer bevel so the capsule pops sharply on light taskbars too
                    let outer_bevel = (1.0 - (edge_in / 0.036).clamp(0.0, 1.0)).powf(1.8);
                    cr *= 1.0 - 0.36 * outer_bevel;
                    cg *= 1.0 - 0.34 * outer_bevel;
                    cb *= 1.0 - 0.30 * outer_bevel;

                    // Delicate inner upper-glass highlight band
                    let hl_y = dy + hh * 0.64;
                    let hl_env = (1.0 - (dx / 0.66).powi(2)).max(0.0);
                    let hl = (-(hl_y * hl_y) / 0.012).exp() * hl_env * 0.22;
                    cr += hl;
                    cg += hl;
                    cb += hl;

                    // Foreground acoustic mark: 3 luminous pure-white asymmetric vertical bars (8 : 15 : 10.5)
                    const BARS: [(f32, f32); 3] = [(-0.22, 0.175), (0.00, 0.330), (0.22, 0.232)];
                    const BAR_R: f32 = 0.056;
                    let mut bar_d = f32::MAX;
                    let mut sh_d = f32::MAX;
                    for &(bx, bh) in &BARS {
                        let sy_bar = (bh - BAR_R).max(0.0);
                        bar_d = bar_d.min((dx - bx).hypot((dy.abs() - sy_bar).max(0.0)) - BAR_R);
                        sh_d = sh_d.min(
                            (dx - bx).hypot(((dy - 0.028).abs() - sy_bar).max(0.0)) - BAR_R,
                        );
                    }
                    if sh_d < 0.15 {
                        let sh = (1.0 - (sh_d.max(0.0) / 0.15)).powi(2) * 0.64;
                        cr *= 1.0 - sh;
                        cg *= 1.0 - sh;
                        cb *= 1.0 - sh;
                    }
                    if bar_d < 0.0 {
                        let sheen = ((-dy / 0.36 + 1.0) * 0.5).clamp(0.0, 1.0);
                        cr = 0.93 + 0.07 * sheen;
                        cg = 0.945 + 0.055 * sheen;
                        cb = 0.97 + 0.03 * sheen;
                    }

                    acc_r += cr.clamp(0.0, 1.0);
                    acc_g += cg.clamp(0.0, 1.0);
                    acc_b += cb.clamp(0.0, 1.0);
                    acc_a += 1.0;
                }
            }

            let a = (acc_a * INV_N).clamp(0.0, 1.0);
            let idx = ((y * size + x) * 4) as usize;
            if a > 0.04 {
                let inv_a = 1.0 / (acc_a * INV_N);
                rgba[idx] = ((acc_r * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 1] = ((acc_g * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 2] = ((acc_b * INV_N * inv_a).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[idx + 3] = (a * 255.0) as u8;
            }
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
            // Skip cancelled/niche Xeon-only CPU DLLs (cannonlake/skylakex/cascadelake — saves ~3.7 MB;
            // all consumer Intel/AMD CPUs dispatch cleanly to haswell AVX2, icelake AVX-512, or alderlake!).
            let skip_redundant_cpu = lower.contains("cannonlake")
                || lower.contains("skylakex")
                || lower.contains("cascadelake");
            if !is_runtime || skip_redundant_cpu {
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
            // Only stage the 3 VC++ CRT DLLs actually imported by transcribe.dll & ggml*.dll
            // (drops 6 unused redistributable DLLs saving ~0.62 MB!).
            let wanted = matches!(
                lower.as_str(),
                "msvcp140.dll" | "vcruntime140.dll" | "vcruntime140_1.dll"
            );
            if wanted {
                let _ = std::fs::copy(&src, dest.join(name));
                if let Some(ref prof_dir) = target_profile_dir {
                    let _ = std::fs::copy(&src, prof_dir.join(name));
                }
            }
        }
    }
}
