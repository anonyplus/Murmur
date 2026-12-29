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

/// Convert normalized hue `[0, 1)` to vivid sRGB `(r, g, b)` for optical glass dispersion
/// and iridescent rainbow acoustic wave ribbons.
#[inline]
fn icon_spectrum(t: f32) -> (f32, f32, f32) {
    let h = t.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.25),
        1 => (x, 1.0, 0.45),
        2 => (0.20, 1.0, 0.72 + 0.28 * x),
        3 => (0.22, 0.55 + 0.45 * x, 1.0),
        4 => (0.55 + 0.45 * x, 0.30, 1.0),
        _ => (1.0, 0.26, 0.48 + 0.52 * x),
    };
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

                    // Soft ambient elevation shadow outside capsule (helps legibility on light taskbars)
                    if d > 0.0 {
                        let sh_d = (dx.abs() - straight_x).max(0.0).hypot((dy - 0.06).abs()) - r_cap;
                        if sh_d > 0.0 && sh_d < 0.16 {
                            let sa = (1.0 - sh_d / 0.16).powf(2.2) * 0.34;
                            acc_a += sa;
                        }
                        continue;
                    }

                    // Deep neutral smoked glass interior (palette-agnostic on every theme!)
                    let top_grad = ((-dy / hh + 1.0) * 0.5).clamp(0.0, 1.0);
                    let dome = (1.0 - (dx * dx * 0.48 + (dy + 0.12) * (dy + 0.12) * 1.1)).max(0.0);
                    let mut cr = 0.052 + 0.062 * top_grad + 0.032 * dome;
                    let mut cg = 0.060 + 0.072 * top_grad + 0.038 * dome;
                    let mut cb = 0.095 + 0.095 * top_grad + 0.055 * dome;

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

                    // Ribbon 1: Cyan -> Emerald -> Warm Gold
                    let (r1, g1, b1) = icon_spectrum(0.46 + dx * 0.28);
                    let glow1 = (-(d1 * d1) / 0.032).exp() * 0.56 * env;
                    let core1 = (-(d1 * d1) / 0.0042).exp() * 0.92 * env;

                    // Ribbon 2: Violet -> Magenta -> Coral
                    let (r2, g2, b2) = icon_spectrum(0.76 + dx * 0.26);
                    let glow2 = (-(d2 * d2) / 0.032).exp() * 0.54 * env;
                    let core2 = (-(d2 * d2) / 0.0042).exp() * 0.88 * env;

                    // Ribbon 3: Pearlescent white harmonic core thread
                    let core3 = (-(d3 * d3) / 0.0034).exp() * 0.72 * env;

                    cr += r1 * (glow1 + core1) + r2 * (glow2 + core2) + core3 * 0.95;
                    cg += g1 * (glow1 + core1) + g2 * (glow2 + core2) + core3 * 0.97;
                    cb += b1 * (glow1 + core1) + b2 * (glow2 + core2) + core3 * 1.00;

                    // Luminous pearlescent center convergence boost where ribbons cross
                    let cross = (core1 * core2 * 2.2).min(0.65);
                    cr += cross;
                    cg += cross;
                    cb += cross;

                    // Optical chromatic-dispersion rainbow Fresnel rim around the glass capsule!
                    let edge_in = (-d).max(0.0);
                    let rim = (1.0 - (edge_in / 0.14).clamp(0.0, 1.0)).powf(2.2);
                    let angle = dy.atan2(dx) / std::f32::consts::TAU;
                    let (rr, rg, rb) = icon_spectrum(angle + 0.15);
                    let top_arc = ((-dy / hh - 0.12).max(0.0) * 1.35).min(1.0);
                    let rim_prism = rim * 0.50;
                    let rim_spec = rim * (0.20 + 0.62 * top_arc);
                    cr += rr * rim_prism + rim_spec;
                    cg += rg * rim_prism + rim_spec;
                    cb += rb * rim_prism + rim_spec;

                    // Crisp 1 px smoked outer bevel so the capsule pops sharply on light taskbars too
                    let outer_bevel = (1.0 - (edge_in / 0.032).clamp(0.0, 1.0)).powf(1.8);
                    cr *= 1.0 - 0.38 * outer_bevel;
                    cg *= 1.0 - 0.36 * outer_bevel;
                    cb *= 1.0 - 0.32 * outer_bevel;

                    // Delicate inner upper-glass highlight band
                    let hl_y = dy + hh * 0.64;
                    let hl_env = (1.0 - (dx / 0.66).powi(2)).max(0.0);
                    let hl = (-(hl_y * hl_y) / 0.012).exp() * hl_env * 0.22;
                    cr += hl;
                    cg += hl;
                    cb += hl;

                    // Premultiply-friendly accumulation (alpha = 1.0 inside capsule)
                    acc_r += cr.clamp(0.0, 1.0);
                    acc_g += cg.clamp(0.0, 1.0);
                    acc_b += cb.clamp(0.0, 1.0);
                    acc_a += 1.0;
                }
            }

            let a = (acc_a * INV_N).clamp(0.0, 1.0);
            let idx = ((y * size + x) * 4) as usize;
            if a > 0.002 {
                // Unpremultiply RGB for straight RGBA output (Windows ICO & winit expect straight RGBA)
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
