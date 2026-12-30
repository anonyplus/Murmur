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
pub const BUILD_EPOCH_STR: &str = env!("MURMUR_BUILD_EPOCH");

fn local_build_epoch() -> i64 {
    BUILD_EPOCH_STR.trim().parse::<i64>().unwrap_or(0)
}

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
    pub on_overlay_alert: Arc<dyn Fn(String, bool) + Send + Sync>,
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
                            let msg = format!("Auto-updating Murmur to {label}...");
                            (cb.on_notice)(msg.clone(), false);
                            (cb.on_overlay_alert)(msg, false);
                            this.install_blocking(avail, paths, cb);
                        } else {
                            let msg = format!("Update ready: {label} (install in Settings → System)");
                            (cb.on_notice)(msg.clone(), false);
                            if !manual {
                                (cb.on_overlay_alert)(msg, false);
                            }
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

        // Cryptographically verify SHA-256 against release `SHA256SUMS.txt` (fail closed!)
        let Some(ref sums_url) = avail.sums_url else {
            let _ = fs::remove_dir_all(&stage_dir);
            let msg = "Release is missing SHA256SUMS.txt — aborted for safety".to_string();
            log::error!("Update aborted: {} has no SHA256SUMS.txt asset", avail.tag);
            *self.state.lock() = UpdateStatus::Error(msg.clone());
            (cb.on_notice)(msg, true);
            (cb.wake_ui)();
            return;
        };
        match fetch_text(sums_url) {
            Ok(sums_body) => match parse_sha256_sums(&sums_body, &avail.asset_name) {
                Some(expected) if expected.eq_ignore_ascii_case(&actual_sha) => {}
                Some(expected) => {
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
                None => {
                    let _ = fs::remove_dir_all(&stage_dir);
                    let msg = format!(
                        "SHA256SUMS.txt has no entry for {} — aborted for safety",
                        avail.asset_name
                    );
                    log::error!("{msg}");
                    *self.state.lock() = UpdateStatus::Error(msg.clone());
                    (cb.on_notice)(msg, true);
                    (cb.wake_ui)();
                    return;
                }
            },
            Err(e) => {
                let _ = fs::remove_dir_all(&stage_dir);
                let msg = format!("Could not verify SHA256SUMS: {}", short_error(&e.to_string()));
                *self.state.lock() = UpdateStatus::Error(msg.clone());
                (cb.on_notice)(msg, true);
                (cb.wake_ui)();
                return;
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
    #[serde(default)]
    updated_at: Option<String>,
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
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(64);
    for b in hasher.finalize() {
        write!(&mut hex, "{b:02x}")?;
    }
    Ok(hex)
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
        local_build_epoch(),
    ))
}

/// Pure-Rust zero-dependency UTC RFC-3339 / ISO-8601 timestamp parser (`YYYY-MM-DDTHH:MM:SSZ`)
/// returning Unix seconds since 1970-01-01T00:00:00Z.
pub fn parse_iso8601_utc_epoch(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse algorithm (exact across Gregorian leap years).
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

fn select_release(
    releases: &[GhRelease],
    channel: UpdateChannel,
    is_portable: bool,
    local_ver: &str,
    local_channel: &str,
    local_sha: &str,
    local_epoch: i64,
) -> Option<AvailableUpdate> {
    let non_draft: Vec<&GhRelease> = releases.iter().filter(|r| !r.draft).collect();
    let latest_stable = non_draft
        .iter()
        .copied()
        .filter(|r| !r.prerelease && parse_semver(&r.tag_name).is_some())
        .max_by(|a, b| {
            parse_semver(&a.tag_name)
                .unwrap()
                .cmp(&parse_semver(&b.tag_name).unwrap())
        });

    let candidate = match channel {
        UpdateChannel::Stable => {
            let st = latest_stable?;
            let on_nightly = local_channel.eq_ignore_ascii_case("nightly");
            if on_nightly || is_semver_newer(&st.tag_name, local_ver) {
                Some(st)
            } else {
                None
            }
        }
        UpdateChannel::Nightly => {
            let stable_epoch = latest_stable
                .and_then(|r| r.published_at.as_deref())
                .and_then(parse_iso8601_utc_epoch);
            let nightly = non_draft
                .iter()
                .copied()
                .find(|r| r.tag_name.eq_ignore_ascii_case("nightly") || r.prerelease);

            // Only offer a Nightly prerelease if it is STRICTLY NEWER than BOTH:
            // 1. the currently installed build (SHA + timestamp — never downgrade a newer build!)
            // 2. the latest published Stable release (never downgrade to a stale pre-Stable nightly!)
            let eligible_nightly = nightly.filter(|n| {
                let remote_sha = extract_nightly_sha(n);
                let same_sha = remote_sha
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(local_sha));
                if same_sha {
                    return false;
                }
                // Rolling `nightly` releases edited via `gh release edit --clobber` keep their
                // original `release.published_at`, while each re-uploaded asset bumps `updated_at`.
                // Take the newest timestamp across `release.published_at` and the target asset!
                let rel_epoch = n
                    .published_at
                    .as_deref()
                    .and_then(parse_iso8601_utc_epoch);
                let asset_epoch = pick_release_assets(n, is_portable)
                    .and_then(|(a, _)| a.updated_at.as_deref())
                    .and_then(parse_iso8601_utc_epoch);
                let nightly_epoch = match (rel_epoch, asset_epoch) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                };
                if let (Some(ne), Some(se)) = (nightly_epoch, stable_epoch)
                    && ne <= se + 60
                {
                    return false;
                }
                if local_epoch > 0
                    && let Some(ne) = nightly_epoch
                    && ne <= local_epoch + 120
                {
                    return false;
                }
                true
            });

            if let Some(n) = eligible_nightly {
                Some(n)
            } else {
                // Fall back to a newer Stable release if one outpaces our current build!
                latest_stable.filter(|st| {
                    if is_semver_newer(&st.tag_name, local_ver) {
                        return true;
                    }
                    // If currently on an older nightly of the same semver, upgrade to the newer Stable.
                    local_channel.eq_ignore_ascii_case("nightly")
                        && local_epoch > 0
                        && stable_epoch.is_some_and(|se| se > local_epoch + 120)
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
        let exe_path: PathBuf = std::env::current_exe()
            .ok()
            .filter(|p| p.parent() == Some(exe_dir.as_path()))
            .unwrap_or_else(|| exe_dir.join("murmur.exe"));
        let log_path: PathBuf = paths.logs_dir.join("updater.log");
        let ps_path = stage_dir.join("apply_portable_update.ps1");

        let esc = |p: &Path| p.display().to_string().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'\n\
             $log = '{log_path}'\n\
             function Write-Log($m) {{ Add-Content -LiteralPath $log -Value ('[' + (Get-Date -Format 'HH:mm:ss') + '] ' + $m) -ErrorAction SilentlyContinue }}\n\
             $bakDir = Join-Path '{stage}' 'backup'\n\
             $copied = @()\n\
             try {{\n\
               Write-Log 'Waiting for Murmur PID {pid} to exit...'\n\
               $exited = $false\n\
               for ($i = 0; $i -lt 200; $i++) {{\n\
                 if (-not (Get-Process -Id {pid} -ErrorAction SilentlyContinue)) {{ $exited = $true; break }}\n\
                 Start-Sleep -Milliseconds 100\n\
               }}\n\
               if (-not $exited) {{ throw 'Timed out waiting for running Murmur process to exit' }}\n\
               Start-Sleep -Milliseconds 350\n\
               $extractDir = Join-Path '{stage}' 'extracted'\n\
               Expand-Archive -LiteralPath '{zip}' -DestinationPath $extractDir -Force\n\
               New-Item -ItemType Directory -Path $bakDir -Force | Out-Null\n\
               foreach ($item in Get-ChildItem -LiteralPath $extractDir -File) {{\n\
                 if ($item.Name -ieq 'portable.mode') {{ continue }}\n\
                 $dest = Join-Path '{exe_dir}' $item.Name\n\
                 if (Test-Path -LiteralPath $dest) {{\n\
                   Copy-Item -LiteralPath $dest -Destination (Join-Path $bakDir $item.Name) -Force\n\
                 }}\n\
                 for ($try = 0; $try -lt 25; $try++) {{\n\
                   try {{\n\
                     Copy-Item -LiteralPath $item.FullName -Destination $dest -Force\n\
                     $copied += $item.Name\n\
                     break\n\
                   }} catch {{\n\
                     if ($try -eq 24) {{ throw }}\n\
                     Start-Sleep -Milliseconds 200\n\
                   }}\n\
                 }}\n\
               }}\n\
               Write-Log 'Update applied — relaunching Murmur'\n\
               Start-Process -FilePath '{exe_path}' -WorkingDirectory '{exe_dir}'\n\
               Start-Sleep -Milliseconds 400\n\
               Remove-Item -LiteralPath '{stage}' -Recurse -Force -ErrorAction SilentlyContinue\n\
             }} catch {{\n\
               Write-Log ('Portable update FAILED: ' + $_.Exception.Message + ' — rolling back')\n\
               if (Test-Path -LiteralPath $bakDir) {{\n\
                 foreach ($bak in Get-ChildItem -LiteralPath $bakDir -File) {{\n\
                   Copy-Item -LiteralPath $bak.FullName -Destination (Join-Path '{exe_dir}' $bak.Name) -Force -ErrorAction SilentlyContinue\n\
                 }}\n\
               }}\n\
               Start-Process -FilePath '{exe_path}' -WorkingDirectory '{exe_dir}' -ErrorAction SilentlyContinue\n\
             }}\n",
            log_path = esc(&log_path),
            pid = pid,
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
                        updated_at: None,
                    },
                    GhAsset {
                        name: "SHA256SUMS.txt".into(),
                        browser_download_url: "https://example.invalid/SHA256SUMS.txt".into(),
                        updated_at: None,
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
                    updated_at: None,
                }],
            },
        ];

        let t_old_local = parse_iso8601_utc_epoch("2026-12-28T00:00:00Z").unwrap();
        let st = select_release(
            &releases,
            UpdateChannel::Stable,
            false,
            "0.2.0",
            "stable",
            "aaa1111",
            t_old_local,
        )
        .expect("stable should see v0.3.0");
        assert_eq!(st.tag, "v0.3.0");
        assert_eq!(st.asset_name, "Murmur-v0.3.0-windows-x64-setup.exe");

        // Nightly (2026-12-29T03:00Z) is newer than both local build AND v0.3.0 (2026-12-28T12:00Z)
        let ni = select_release(
            &releases,
            UpdateChannel::Nightly,
            true,
            "0.2.0",
            "stable",
            "aaa1111",
            t_old_local,
        )
        .expect("nightly should see newer nightly zip");
        assert_eq!(ni.tag, "nightly");
        assert_eq!(ni.display_label, "Nightly (1234abc)");

        // Same nightly commit already installed -> no duplicate prompt!
        assert!(
            select_release(
                &releases,
                UpdateChannel::Nightly,
                true,
                "0.3.0",
                "nightly",
                "1234abc",
                parse_iso8601_utc_epoch("2026-12-29T03:00:00Z").unwrap(),
            )
            .is_none()
        );
    }

    #[test]
    fn nightly_channel_never_downgrades_newer_stable_or_newer_local_build() {
        let releases = vec![
            GhRelease {
                tag_name: "nightly".into(),
                name: Some("Murmur Nightly (commit: 1d90d76)".into()),
                body: Some("commit: 1d90d76".into()),
                draft: false,
                prerelease: true,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/nightly".into(),
                published_at: Some("2026-12-29T11:59:34Z".into()),
                target_commitish: Some("main".into()),
                assets: vec![GhAsset {
                    name: "Murmur-nightly-windows-x64-portable.zip".into(),
                    browser_download_url: "https://example.invalid/nightly.zip".into(),
                    updated_at: None,
                }],
            },
            GhRelease {
                tag_name: "v0.3.1".into(),
                name: Some("Murmur v0.3.1".into()),
                body: None,
                draft: false,
                prerelease: false,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/v0.3.1".into(),
                published_at: Some("2026-12-29T18:49:59Z".into()),
                target_commitish: None,
                assets: vec![GhAsset {
                    name: "Murmur-v0.3.1-windows-x64-portable.zip".into(),
                    browser_download_url: "https://example.invalid/v0.3.1.zip".into(),
                    updated_at: None,
                }],
            },
        ];

        // Running v0.3.1 stable and switching to Nightly when last nightly was BEFORE v0.3.1 ->
        // MUST report UpToDate (None), NEVER offer to downgrade to the stale 11:59Z nightly!
        let v031_epoch = parse_iso8601_utc_epoch("2026-12-29T18:49:59Z").unwrap();
        assert!(
            select_release(
                &releases,
                UpdateChannel::Nightly,
                true,
                "0.3.1",
                "stable",
                "4543bdc",
                v031_epoch,
            )
            .is_none(),
            "Nightly channel must NOT downgrade v0.3.1 to an older nightly!"
        );

        // Running v0.3.0 when v0.3.1 is newer than the stale nightly -> offers v0.3.1 Stable!
        let v030_epoch = parse_iso8601_utc_epoch("2026-12-29T10:00:00Z").unwrap();
        let up = select_release(
            &releases,
            UpdateChannel::Nightly,
            true,
            "0.3.0",
            "stable",
            "ad36834",
            v030_epoch,
        )
        .expect("Nightly channel should fall back to newer Stable v0.3.1 when nightly is stale");
        assert_eq!(up.tag, "v0.3.1");

        // Running a newer local build (e.g. 20:00Z) than both releases -> UpToDate (None)!
        let local_newer = parse_iso8601_utc_epoch("2026-12-29T20:00:00Z").unwrap();
        assert!(
            select_release(
                &releases,
                UpdateChannel::Nightly,
                true,
                "0.3.1",
                "stable",
                "fffffff",
                local_newer,
            )
            .is_none()
        );
    }

    #[test]
    fn rolling_nightly_uses_asset_updated_at_when_release_published_at_is_frozen() {
        // Simulates `gh release edit nightly` + `gh release upload --clobber`:
        // release.published_at stays frozen at initial creation (Dec 29 11:59Z), while
        // the newly uploaded ZIP asset has updated_at = Dec 30 03:00Z (newer than v0.3.2!).
        let releases = vec![
            GhRelease {
                tag_name: "nightly".into(),
                name: Some("Murmur Nightly (commit: 9999aaa)".into()),
                body: Some("commit: 9999aaa".into()),
                draft: false,
                prerelease: true,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/nightly".into(),
                published_at: Some("2026-12-29T11:59:34Z".into()),
                target_commitish: Some("main".into()),
                assets: vec![GhAsset {
                    name: "Murmur-nightly-windows-x64-portable.zip".into(),
                    browser_download_url: "https://example.invalid/nightly.zip".into(),
                    updated_at: Some("2026-12-30T03:00:00Z".into()),
                }],
            },
            GhRelease {
                tag_name: "v0.3.2".into(),
                name: Some("Murmur v0.3.2".into()),
                body: None,
                draft: false,
                prerelease: false,
                html_url: "https://github.com/anonyplus/Murmur/releases/tag/v0.3.2".into(),
                published_at: Some("2026-12-29T22:00:00Z".into()),
                target_commitish: None,
                assets: vec![GhAsset {
                    name: "Murmur-v0.3.2-windows-x64-portable.zip".into(),
                    browser_download_url: "https://example.invalid/v0.3.2.zip".into(),
                    updated_at: Some("2026-12-29T22:00:00Z".into()),
                }],
            },
        ];

        let v032_epoch = parse_iso8601_utc_epoch("2026-12-29T22:00:00Z").unwrap();
        let picked = select_release(
            &releases,
            UpdateChannel::Nightly,
            true,
            "0.3.2",
            "stable",
            "afae690",
            v032_epoch,
        )
        .expect("Rolling nightly with newer asset.updated_at MUST be offered after Stable!");
        assert_eq!(picked.tag, "nightly");
        assert_eq!(picked.display_label, "Nightly (9999aaa)");
    }
}
