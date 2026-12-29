//! In-app GitHub Releases updater with **Stable** & **Nightly** channels, cryptographic
//! SHA-256 verification against `SHA256SUMS.txt`, and dual-mode apply (Inno Setup silent
//! upgrade for Installed mode + `Data/`-preserving ZIP swap for Portable mode).

use crate::portable::PortablePaths;
use crate::settings::UpdateChannel;
use anyhow::{Context, Result};
use parking_lot::Mutex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const GITHUB_REPO: &str = "anonyplus/Murmur";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_CHANNEL: &str = env!("MURMUR_BUILD_CHANNEL");
pub const BUILD_SHA: &str = env!("MURMUR_BUILD_SHA");

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct AvailableUpdate {
    pub tag: String,
    pub display_label: String,
    pub asset_name: String,
    pub asset_url: String,
    pub sums_url: Option<String>,
    pub release_url: String,
    pub published_at: String,
}

pub struct UpdateCallbacks {
    pub wake_ui: Arc<dyn Fn() + Send + Sync>,
    pub on_notice: Arc<dyn Fn(String, bool) + Send + Sync>,
    pub can_auto_install: Arc<dyn Fn() -> bool + Send + Sync>,
    pub on_request_exit: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Clone, Debug, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_at: String,
    },
    Available(AvailableUpdate),
    Downloading {
        tag: String,
        progress: f32,
    },
    Installing {
        tag: String,
    },
    Error(String),
}

pub struct AppUpdater {
    state: Arc<Mutex<UpdateStatus>>,
}

impl AppUpdater {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(UpdateStatus::Idle)),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        self.state.lock().clone()
    }

    pub fn reset_if_channel_changed(&self) {
        let mut st = self.state.lock();
        if !matches!(*st, UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. }) {
            *st = UpdateStatus::Idle;
        }
    }

    /// Query GitHub Releases asynchronously for the chosen channel (`Stable` or `Nightly`).
    /// When `auto_install` is true and an update is found, immediately chains download +
    /// SHA-256 verification + apply while `can_auto_install()` returns true (idle dictation).
    pub fn check_async(
        self: &Arc<Self>,
        channel: UpdateChannel,
        paths: PortablePaths,
        auto_install: bool,
        manual: bool,
        cb: UpdateCallbacks,
    ) {
        {
            let mut st = self.state.lock();
            if matches!(
                *st,
                UpdateStatus::Checking
                    | UpdateStatus::Downloading { .. }
                    | UpdateStatus::Installing { .. }
            ) {
                return;
            }
            *st = UpdateStatus::Checking;
        }
        (cb.wake_ui)();

        let this = Arc::clone(self);
        std::thread::Builder::new()
            .name("murmur-update-check".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                let res = fetch_update_for_channel(channel, paths.is_portable);
                if manual {
                    // Keep the Checking state visible briefly (~320 ms min) so manual checks
                    // feel deliberate and never flash like a 1-frame UI glitch!
                    let elapsed = started.elapsed();
                    if elapsed < Duration::from_millis(320) {
                        std::thread::sleep(Duration::from_millis(320) - elapsed);
                    }
                }
                match res {
                    Ok(Some(avail)) => {
                        let label = avail.display_label.clone();
                        *this.state.lock() = UpdateStatus::Available(avail.clone());
                        (cb.wake_ui)();
                        if auto_install && (cb.can_auto_install)() {
                            (cb.on_notice)(format!("Auto-updating Murmur to {label}..."), false);
                            this.install_blocking(avail, paths, cb);
                        } else {
                            (cb.on_notice)(
                                format!("Update ready: {label} (install in Settings)"),
                                false,
                            );
                        }
                    }
                    Ok(None) => {
                        let now = chrono::Local::now().format("%H:%M").to_string();
                        *this.state.lock() = UpdateStatus::UpToDate { checked_at: now };
                        if manual {
                            (cb.on_notice)(
                                format!("Murmur {} is up to date", current_build_label()),
                                false,
                            );
                        }
                        (cb.wake_ui)();
                    }
                    Err(e) => {
                        log::warn!("Update check failed: {e:#}");
                        let err_msg = short_error(&e.to_string());
                        *this.state.lock() = UpdateStatus::Error(err_msg.clone());
                        if manual {
                            (cb.on_notice)(format!("Update check failed: {err_msg}"), true);
                        }
                        (cb.wake_ui)();
                    }
                }
            })
            .ok();
    }

    /// Download, SHA-256 verify, and apply a discovered update asynchronously.
    pub fn install_async(
        self: &Arc<Self>,
        avail: AvailableUpdate,
        paths: PortablePaths,
        cb: UpdateCallbacks,
    ) {
        {
            let mut st = self.state.lock();
            if matches!(
                *st,
                UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. }
            ) {
                return;
            }
            *st = UpdateStatus::Downloading {
                tag: avail.tag.clone(),
                progress: 0.0,
            };
        }
        (cb.wake_ui)();

        let this = Arc::clone(self);
        std::thread::Builder::new()
            .name("murmur-update-install".into())
            .spawn(move || {
                this.install_blocking(avail, paths, cb);
            })
            .ok();
    }

    fn install_blocking(&self, avail: AvailableUpdate, paths: PortablePaths, cb: UpdateCallbacks) {
        let stage_dir = std::env::temp_dir().join(format!(
            "murmur-update-{}-{}",
            avail.tag.replace(['/', '\\', ':'], "_"),
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&stage_dir);
        if let Err(e) = fs::create_dir_all(&stage_dir) {
            *self.state.lock() = UpdateStatus::Error(format!("Temp dir failed: {e}"));
            (cb.wake_ui)();
            return;
        }

        let dest = stage_dir.join(&avail.asset_name);
        let dl_res = download_with_progress(&avail.asset_url, &dest, |p| {
            *self.state.lock() = UpdateStatus::Downloading {
                tag: avail.tag.clone(),
                progress: p,
            };
            (cb.wake_ui)();
        });

        let actual_sha = match dl_res {
            Ok(sha) => sha,
            Err(e) => {
                let _ = fs::remove_dir_all(&stage_dir);
                let msg = short_error(&e.to_string());
                *self.state.lock() = UpdateStatus::Error(msg.clone());
                (cb.on_notice)(format!("Update download failed: {msg}"), true);
                (cb.wake_ui)();
                return;
            }
        };

        // Cryptographically verify SHA-256 against release `SHA256SUMS.txt` whenever present!
        if let Some(ref sums_url) = avail.sums_url {
            match fetch_text(sums_url) {
                Ok(sums_body) => {
                    if let Some(expected) = parse_sha256_sums(&sums_body, &avail.asset_name)
                        && !expected.eq_ignore_ascii_case(&actual_sha)
                    {
                        let _ = fs::remove_dir_all(&stage_dir);
                        let msg = "SHA-256 checksum mismatch — aborted for safety".to_string();
                        log::error!(
                            "Update SHA-256 mismatch for {}: expected {expected}, got {actual_sha}",
                            avail.asset_name
                        );
                        *self.state.lock() = UpdateStatus::Error(msg.clone());
                        (cb.on_notice)(msg, true);
                        (cb.wake_ui)();
                        return;
                    }
                }
                Err(e) => {
                    let _ = fs::remove_dir_all(&stage_dir);
                    let msg = format!("Could not verify SHA256SUMS: {}", short_error(&e.to_string()));
                    *self.state.lock() = UpdateStatus::Error(msg.clone());
                    (cb.on_notice)(msg, true);
                    (cb.wake_ui)();
                    return;
                }
            }
        }

        *self.state.lock() = UpdateStatus::Installing {
            tag: avail.tag.clone(),
        };
        (cb.wake_ui)();

        match launch_update_installer(&dest, &stage_dir, &paths) {
            Ok(()) => {
                (cb.on_notice)(
                    format!("Installing {} — restarting Murmur...", avail.display_label),
                    false,
                );
                std::thread::sleep(Duration::from_millis(350));
                (cb.on_request_exit)();
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&stage_dir);
                let msg = short_error(&e.to_string());
                *self.state.lock() = UpdateStatus::Error(msg.clone());
                (cb.on_notice)(format!("Update install failed: {msg}"), true);
                (cb.wake_ui)();
            }
        }
    }
}

/// Human-friendly current build label (`v0.2.0` or `v0.2.0-nightly (abc1234)`).
pub fn current_build_label() -> String {
    if BUILD_CHANNEL.eq_ignore_ascii_case("nightly") {
        format!("v{CURRENT_VERSION}-nightly ({BUILD_SHA})")
    } else {
        format!("v{CURRENT_VERSION}")
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    target_commitish: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

fn http_client(timeout: Duration) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("Murmur/{CURRENT_VERSION}"))
        .timeout(timeout)
        .build()
        .context("build HTTP client")
}

fn fetch_text(url: &str) -> Result<String> {
    let client = http_client(Duration::from_secs(20))?;
    let resp = client.get(url).send()?.error_for_status()?;
    Ok(resp.text()?)
}

fn download_with_progress(
    url: &str,
    dest: &Path,
    mut on_progress: impl FnMut(f32),
) -> Result<String> {
    let client = http_client(Duration::from_secs(180))?;
    let mut resp = client.get(url).send()?.error_for_status()?;
    let total = resp.content_length().unwrap_or(0);

    let mut file = File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_pct = 0.0f32;

    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        if total > 0 {
            let pct = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
            if pct - last_pct >= 0.02 || pct >= 1.0 {
                last_pct = pct;
                on_progress(pct);
            }
        }
    }
    file.flush()?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn fetch_update_for_channel(
    channel: UpdateChannel,
    is_portable: bool,
) -> Result<Option<AvailableUpdate>> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases?per_page=15");
    let client = http_client(Duration::from_secs(15))?;
    let raw = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()?
        .error_for_status()?
        .text()?;
    let releases: Vec<GhRelease> = serde_json::from_str(&raw)?;

    Ok(select_release(
        &releases,
        channel,
        is_portable,
        CURRENT_VERSION,
        BUILD_CHANNEL,
        BUILD_SHA,
    ))
}

fn select_release(
    releases: &[GhRelease],
    channel: UpdateChannel,
    is_portable: bool,
    local_ver: &str,
    local_channel: &str,
    local_sha: &str,
) -> Option<AvailableUpdate> {
    let non_draft: Vec<&GhRelease> = releases.iter().filter(|r| !r.draft).collect();

    let candidate = match channel {
        UpdateChannel::Stable => {
            let latest_stable = non_draft
                .iter()
                .copied()
                .filter(|r| !r.prerelease && parse_semver(&r.tag_name).is_some())
                .max_by(|a, b| {
                    parse_semver(&a.tag_name)
                        .unwrap()
                        .cmp(&parse_semver(&b.tag_name).unwrap())
                })?;

            let on_nightly = local_channel.eq_ignore_ascii_case("nightly");
            if on_nightly || is_semver_newer(&latest_stable.tag_name, local_ver) {
                Some(latest_stable)
            } else {
                None
            }
        }
        UpdateChannel::Nightly => {
            // Prefer the rolling `nightly` prerelease if it points to a different commit SHA,
            // or fall back to a newer stable release if one outpaces nightly.
            if let Some(nightly) = non_draft
                .iter()
                .copied()
                .find(|r| r.tag_name.eq_ignore_ascii_case("nightly") || r.prerelease)
            {
                let remote_sha = extract_nightly_sha(nightly);
                let already_same_nightly = local_channel.eq_ignore_ascii_case("nightly")
                    && remote_sha
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(local_sha));
                if !already_same_nightly {
                    Some(nightly)
                } else {
                    None
                }
            } else {
                // No nightly published yet -> offer any newer stable release.
                non_draft
                    .iter()
                    .copied()
                    .filter(|r| !r.prerelease && is_semver_newer(&r.tag_name, local_ver))
                    .max_by(|a, b| {
                        parse_semver(&a.tag_name)
                            .unwrap()
                            .cmp(&parse_semver(&b.tag_name).unwrap())
                    })
            }
        }
    }?;

    let (asset, sums) = pick_release_assets(candidate, is_portable)?;
    let display_label = if candidate.tag_name.eq_ignore_ascii_case("nightly") {
        match extract_nightly_sha(candidate) {
            Some(sha) => format!("Nightly ({sha})"),
            None => "Nightly".to_string(),
        }
    } else {
        candidate.tag_name.clone()
    };

    Some(AvailableUpdate {
        tag: candidate.tag_name.clone(),
        display_label,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        sums_url: sums.map(|a| a.browser_download_url.clone()),
        release_url: candidate.html_url.clone(),
        published_at: candidate.published_at.clone().unwrap_or_default(),
    })
}

fn pick_release_assets(rel: &GhRelease, is_portable: bool) -> Option<(&GhAsset, Option<&GhAsset>)> {
    let primary = if is_portable {
        rel.assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-portable.zip"))
    } else {
        rel.assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            .or_else(|| {
                rel.assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with("-portable.zip"))
            })
    }?;

    let sums = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"));

    Some((primary, sums))
}

fn extract_nightly_sha(rel: &GhRelease) -> Option<String> {
    // Check title/body for `commit: <7-40 hex>` first (emitted cleanly by nightly.yml!).
    for text in [rel.name.as_deref(), rel.body.as_deref()]
        .into_iter()
        .flatten()
    {
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            if let Some(pos) = lower.find("commit:") {
                let tail = line[pos + "commit:".len()..].trim();
                let token: String = tail
                    .chars()
                    .skip_while(|c| !c.is_ascii_hexdigit())
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if token.len() >= 7 {
                    return Some(token[..7].to_string());
                }
            }
        }
    }
    rel.target_commitish
        .as_deref()
        .filter(|s| s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|s| s[..7].to_string())
}

pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_semver_newer(remote_tag: &str, local_ver: &str) -> bool {
    match (parse_semver(remote_tag), parse_semver(local_ver)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

pub fn parse_sha256_sums(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let fname = parts.next()?.trim_start_matches('*');
        if fname.eq_ignore_ascii_case(asset_name)
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn short_error(raw: &str) -> String {
    let first = raw.lines().next().unwrap_or(raw).trim();
    if first.chars().count() > 72 {
        let mut s: String = first.chars().take(69).collect();
        s.push_str("...");
        s
    } else {
        first.to_string()
    }
}

#[cfg(windows)]
fn launch_update_installer(asset_path: &Path, stage_dir: &Path, paths: &PortablePaths) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let lower = asset_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if lower.ends_with(".exe") {
        std::process::Command::new(asset_path)
            .args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
            .spawn()
            .context("launch Murmur Setup installer")?;
        return Ok(());
    }

    if lower.ends_with(".zip") {
        let pid = std::process::id();
        let exe_dir = &paths.exe_dir;
        let exe_path: PathBuf = exe_dir.join("murmur.exe");
        let ps_path = stage_dir.join("apply_portable_update.ps1");

        let esc = |p: &Path| p.display().to_string().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'\n\
             $targetPid = {pid}\n\
             for ($i = 0; $i -lt 150; $i++) {{\n\
                 if (-not (Get-Process -Id $targetPid -ErrorAction SilentlyContinue)) {{ break }}\n\
                 Start-Sleep -Milliseconds 100\n\
             }}\n\
             Start-Sleep -Milliseconds 250\n\
             $extractDir = Join-Path '{stage}' 'extracted'\n\
             Expand-Archive -Path '{zip}' -DestinationPath $extractDir -Force\n\
             foreach ($item in Get-ChildItem -Path $extractDir -File) {{\n\
                 if ($item.Name -ieq 'portable.mode') {{ continue }}\n\
                 Copy-Item -Path $item.FullName -Destination (Join-Path '{exe_dir}' $item.Name) -Force\n\
             }}\n\
             Start-Process -FilePath '{exe_path}' -WorkingDirectory '{exe_dir}'\n\
             Start-Sleep -Milliseconds 400\n\
             Remove-Item -Path '{stage}' -Recurse -Force -ErrorAction SilentlyContinue\n",
            stage = esc(stage_dir),
            zip = esc(asset_path),
            exe_dir = esc(exe_dir),
            exe_path = esc(&exe_path),
        );
        fs::write(&ps_path, script)?;

        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                &ps_path.display().to_string(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("launch portable update applier")?;
        return Ok(());
    }

    anyhow::bail!("Unsupported update asset: {}", asset_path.display())
}

#[cfg(not(windows))]
fn launch_update_installer(
    _asset_path: &Path,
    _stage_dir: &Path,
    _paths: &PortablePaths,
) -> Result<()> {
    anyhow::bail!("Automatic update installation is currently implemented for Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_tags_and_prerelease_suffixes() {
        assert!(is_semver_newer("v0.2.0", "0.1.0"));
        assert!(is_semver_newer("v1.0.0", "0.9.9"));
        assert!(!is_semver_newer("v0.2.0", "0.2.0"));
        assert!(!is_semver_newer("v0.1.9", "0.2.0"));
        assert_eq!(parse_semver("v0.2.1-beta.1"), Some((0, 2, 1)));
    }

    #[test]
    fn sha256_sums_parser_extracts_matching_asset() {
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let body = format!("{h1}  Murmur-v0.2.0-windows-x64-setup.exe\n{h2}  Murmur-v0.2.0-windows-x64-portable.zip\n");
        assert_eq!(
            parse_sha256_sums(&body, "Murmur-v0.2.0-windows-x64-portable.zip"),
            Some(h2)
        );
        assert_eq!(
            parse_sha256_sums(&body, "missing.exe"),
            None
        );
    }

    #[test]
    fn channel_selection_distinguishes_stable_and_nightly() {
        let releases = vec![
            GhRelease {
                tag_name: "nightly".into(),
                name: Some("Murmur Nightly (commit: 1234abc)".into()),
                body: Some("Automated nightly build.\ncommit: 1234abc".into()),
                draft: false,
                prerelease: true,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/nightly".into(),
                published_at: Some("2026-12-29T03:00:00Z".into()),
                target_commitish: Some("main".into()),
                assets: vec![
                    GhAsset {
                        name: "Murmur-nightly-windows-x64-portable.zip".into(),
                        browser_download_url: "https://example.invalid/nightly.zip".into(),
                    },
                    GhAsset {
                        name: "SHA256SUMS.txt".into(),
                        browser_download_url: "https://example.invalid/SHA256SUMS.txt".into(),
                    },
                ],
            },
            GhRelease {
                tag_name: "v0.3.0".into(),
                name: Some("Murmur v0.3.0".into()),
                body: None,
                draft: false,
                prerelease: false,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/v0.3.0".into(),
                published_at: Some("2026-12-28T12:00:00Z".into()),
                target_commitish: None,
                assets: vec![GhAsset {
                    name: "Murmur-v0.3.0-windows-x64-setup.exe".into(),
                    browser_download_url: "https://example.invalid/setup.exe".into(),
                }],
            },
        ];

        let st = select_release(&releases, UpdateChannel::Stable, false, "0.2.0", "stable", "aaa1111")
            .expect("stable should see v0.3.0");
        assert_eq!(st.tag, "v0.3.0");
        assert_eq!(st.asset_name, "Murmur-v0.3.0-windows-x64-setup.exe");

        let ni = select_release(&releases, UpdateChannel::Nightly, true, "0.2.0", "stable", "aaa1111")
            .expect("nightly should see nightly zip");
        assert_eq!(ni.tag, "nightly");
        assert_eq!(ni.display_label, "Nightly (1234abc)");

        // Same nightly commit already installed -> no duplicate prompt!
        assert!(select_release(&releases, UpdateChannel::Nightly, true, "0.2.0", "nightly", "1234abc").is_none());
    }
}
