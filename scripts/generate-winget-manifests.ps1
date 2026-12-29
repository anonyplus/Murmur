<#
.SYNOPSIS
    Generate Microsoft WinGet 1.9.0 package manifests for a Murmur GitHub Release.

.DESCRIPTION
    Supports both the Portable ZIP (nested `murmur` command) and the Inno Setup installer.
    Run this after building a release (or automatically inside `.github/workflows/release.yml`),
    then test locally via `winget install --manifest packaging/winget` or submit a PR to
    `microsoft/winget-pkgs` under `manifests/a/anonyplus/Murmur/<Version>/`.
#>

param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [string]$Repo = "anonyplus/Murmur",

    [string]$PortableZipSha256 = "",
    [string]$InstallerExeSha256 = "",
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjRoot = Split-Path -Parent $ScriptDir
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $ProjRoot "packaging\winget"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$PkgId = "anonyplus.Murmur"
$Tag = "v$Version"
$BaseUrl = "https://github.com/$Repo/releases/download/$Tag"
$ReleaseDate = (Get-Date -Format "yyyy-MM-dd")

$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

# 1. Version manifest
$VersionYaml = @"
# Created with Murmur release automation
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.1.9.0.schema.json

PackageIdentifier: $PkgId
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.9.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutDir "$PkgId.yaml"), ($VersionYaml + "`n"), $Utf8NoBom)

# 2. Installer manifest:
#    - When Setup EXE hash is supplied (default GitHub Release), publish the Inno Setup
#      installer for both user and machine scopes (stores data in %LOCALAPPDATA%\Murmur\Data
#      so `winget upgrade` never touches user models or history!).
#    - When only Portable ZIP hash is supplied, emit a portable ZIP nested manifest.
$InstallersBlock = @()
if (-not [string]::IsNullOrWhiteSpace($InstallerExeSha256)) {
    $InstallersBlock += @"
  - Architecture: x64
    InstallerType: inno
    Scope: user
    InstallerUrl: $BaseUrl/Murmur-$Tag-windows-x64-setup.exe
    InstallerSha256: $($InstallerExeSha256.ToUpperInvariant())
    UpgradeBehavior: install
  - Architecture: x64
    InstallerType: inno
    Scope: machine
    InstallerUrl: $BaseUrl/Murmur-$Tag-windows-x64-setup.exe
    InstallerSha256: $($InstallerExeSha256.ToUpperInvariant())
    UpgradeBehavior: install
"@
} elseif (-not [string]::IsNullOrWhiteSpace($PortableZipSha256)) {
    $InstallersBlock += @"
  - Architecture: x64
    InstallerType: zip
    NestedInstallerType: portable
    NestedInstallerFiles:
      - RelativeFilePath: murmur.exe
        PortableCommandAlias: murmur
    InstallerUrl: $BaseUrl/Murmur-$Tag-windows-x64-portable.zip
    InstallerSha256: $($PortableZipSha256.ToUpperInvariant())
    UpgradeBehavior: uninstallPrevious
"@
}
if ($InstallersBlock.Count -eq 0) {
    throw "Provide at least one of -PortableZipSha256 or -InstallerExeSha256."
}

$InstallerYaml = @"
# Created with Murmur release automation
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.1.9.0.schema.json

PackageIdentifier: $PkgId
PackageVersion: $Version
Platform:
  - Windows.Desktop
MinimumOSVersion: 10.0.19041.0
ReleaseDate: $ReleaseDate
Installers:
$($InstallersBlock -join "`n")
ManifestType: installer
ManifestVersion: 1.9.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutDir "$PkgId.installer.yaml"), ($InstallerYaml + "`n"), $Utf8NoBom)

# 3. Default locale manifest
$LocaleYaml = @"
# Created with Murmur release automation
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.1.9.0.schema.json

PackageIdentifier: $PkgId
PackageVersion: $Version
PackageLocale: en-US
Publisher: anonyplus
PublisherUrl: https://github.com/anonyplus
PublisherSupportUrl: https://github.com/$Repo/issues
PackageName: Murmur
PackageUrl: https://github.com/$Repo
License: AGPL-3.0-or-later
LicenseUrl: https://github.com/$Repo/blob/main/LICENSE
ShortDescription: Fast, local-first dictation studio for Windows in pure Rust with live typing, domain vocab packs, and 7 modular speech engine families.
Description: >-
  Murmur is a local-first, privacy-focused Windows dictation studio built in pure Rust with
  a native GPU interface, 4 floating dictation indicator styles, a floating Quick Note scratchpad,
  focus-safe live Unicode streaming, editable medical & engineering vocabulary packs, OpenAI-compatible
  API support, and 7 offline speech engine families (TinyASR, NVIDIA Parakeet, Cohere Transcribe,
  NVIDIA Canary, NVIDIA Nemotron, Moonshine Streaming, and OpenAI Whisper).
Moniker: murmur
Tags:
  - speech-to-text
  - dictation
  - voice-typing
  - offline-asr
  - rust
  - whisper
  - tinyasr
  - parakeet
  - studio-glass
ReleaseNotesUrl: https://github.com/$Repo/releases/tag/$Tag
ManifestType: defaultLocale
ManifestVersion: 1.9.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutDir "$PkgId.locale.en-US.yaml"), ($LocaleYaml + "`n"), $Utf8NoBom)

Write-Host "Generated WinGet 1.9.0 manifests in $OutDir" -ForegroundColor Green
