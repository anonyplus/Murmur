<#
.SYNOPSIS
    Build a self-contained portable Windows release of Murmur (preserving any existing Data/).

.DESCRIPTION
    Auto-discovers Visual Studio Build Tools / Community / Enterprise via vswhere.exe (or uses
    an already-initialized MSVC developer environment such as GitHub Actions), builds the
    optimized AVX2 release binary, bundles runtime DLLs, and optionally produces a clean
    distributable ZIP archive for GitHub Releases / WinGet portable installs.

.PARAMETER OutDir
    Destination directory for the portable bundle. Defaults to .\dist\Murmur-Portable.

.PARAMETER ZipPath
    Optional path to create a clean portable .zip archive (excludes any personal Data/ folder).

.PARAMETER SkipBuild
    Skip `cargo build --release` and package the existing target\release\murmur.exe.

.PARAMETER Fast
    Use Thin-LTO + parallel codegen units for fast local iteration builds (~90s instead of full Fat-LTO).
#>

param(
    [string]$OutDir = "",
    [string]$ZipPath = "",
    [switch]$SkipBuild,
    [switch]$Fast
)

$ErrorActionPreference = "Stop"
$ProjRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $ProjRoot "dist\Murmur-Portable"
}

function Find-VsInstallPath {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $found = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($found -and (Test-Path $found)) {
            return $found.Trim()
        }
    }
    foreach ($candidate in @(
        "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools",
        "C:\Program Files\Microsoft Visual Studio\2022\Community",
        "C:\Program Files\Microsoft Visual Studio\2022\BuildTools",
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools"
    )) {
        if (Test-Path (Join-Path $candidate "VC\Auxiliary\Build\vcvars64.bat")) {
            return $candidate
        }
    }
    return $null
}

if (-not $SkipBuild) {
    $VsRoot = Find-VsInstallPath
    $RedistDirs = @()

    if ($VsRoot) {
        $RedistBase = Join-Path $VsRoot "VC\Redist\MSVC"
        if (Test-Path $RedistBase) {
            $RedistVer = Get-ChildItem $RedistBase -Directory |
                Where-Object { $_.Name -match '^\d' } |
                Sort-Object Name -Descending |
                Select-Object -First 1
            if ($RedistVer) {
                $RedistDirs = @(
                    (Join-Path $RedistVer.FullName "x64\Microsoft.VC145.CRT"),
                    (Join-Path $RedistVer.FullName "x64\Microsoft.VC145.OpenMP"),
                    (Join-Path $RedistVer.FullName "x64\Microsoft.VC143.CRT"),
                    (Join-Path $RedistVer.FullName "x64\Microsoft.VC143.OpenMP")
                ) | Where-Object { Test-Path $_ }
            }
        }
    }

    if ($Fast) {
        Write-Host "Building Murmur (MSVC Release - Fast Thin-LTO local build)..." -ForegroundColor Cyan
    } else {
        Write-Host "Building Murmur (MSVC Release - Fat-LTO size-optimized AVX2 build)..." -ForegroundColor Cyan
    }

    if ((Get-Command cl.exe -ErrorAction SilentlyContinue) -and (Get-Command cmake.exe -ErrorAction SilentlyContinue)) {
        if ($RedistDirs.Count -gt 0) {
            $env:MURMUR_VC_REDIST_DIRS = ($RedistDirs -join ';')
        }
        if ($Fast) {
            $env:CARGO_PROFILE_RELEASE_LTO = "thin"
            $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
        }
        Push-Location $ProjRoot
        try {
            cargo build --release
            if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
        } finally {
            Pop-Location
        }
    } else {
        if (-not $VsRoot) {
            throw "Visual Studio C++ Build Tools not found. Install Visual Studio Build Tools with 'Desktop development with C++' or run from a Developer Command Prompt."
        }
        $VcVars = Join-Path $VsRoot "VC\Auxiliary\Build\vcvars64.bat"
        $CmakeBin = Join-Path $VsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin"
        $NinjaBin = Join-Path $VsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja"
        $FastLines = if ($Fast) {
            "set `"CARGO_PROFILE_RELEASE_LTO=thin`"`r`nset `"CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`""
        } else {
            ""
        }

        $TmpBat = Join-Path $env:TEMP ("murmur_build_release_{0}.cmd" -f $PID)
        @"
@echo off
call "$VcVars" >nul
if errorlevel 1 exit /b 1
set "PATH=$CmakeBin;$NinjaBin;%PATH%"
set "CMAKE_GENERATOR=Ninja"
set "MURMUR_VC_REDIST_DIRS=$($RedistDirs -join ';')"
$FastLines
cd /d "$ProjRoot"
cargo build --release
"@ | Set-Content -Path $TmpBat -Encoding ASCII

        & cmd.exe /c "`"$TmpBat`""
        $BuildExit = $LASTEXITCODE
        Remove-Item $TmpBat -ErrorAction SilentlyContinue
        if ($BuildExit -ne 0) {
            throw "cargo build --release failed with exit code $BuildExit"
        }
    }
}

Write-Host "Assembling portable bundle at $OutDir ..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "Data") | Out-Null

Copy-Item (Join-Path $ProjRoot "target\release\murmur.exe") (Join-Path $OutDir "murmur.exe") -Force
if (Test-Path (Join-Path $ProjRoot "LICENSE")) {
    Copy-Item (Join-Path $ProjRoot "LICENSE") (Join-Path $OutDir "LICENSE") -Force
}

# Portable marker ensures Data/ always lives beside murmur.exe even if moved anywhere.
if (-not (Test-Path (Join-Path $OutDir "portable.mode"))) {
    Set-Content -Path (Join-Path $OutDir "portable.mode") -Value "Portable mode enabled: Murmur stores settings, history, and downloaded models in .\Data\" -Encoding UTF8
}

$LibsDir = Join-Path $ProjRoot "transcribe-libs"
if (Test-Path $LibsDir) {
    $KeepDlls = @{}
    Get-ChildItem $LibsDir -Filter "*.dll" | ForEach-Object {
        $KeepDlls[$_.Name.ToLowerInvariant()] = $true
        Copy-Item $_.FullName (Join-Path $OutDir $_.Name) -Force
    }
    # Prune stale runtime DLLs removed in newer optimized builds (never touches Data/).
    Get-ChildItem $OutDir -Filter "*.dll" | ForEach-Object {
        if (-not $KeepDlls.ContainsKey($_.Name.ToLowerInvariant())) {
            Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue
        }
    }
}

if (-not [string]::IsNullOrWhiteSpace($ZipPath)) {
    Write-Host "Creating clean portable ZIP at $ZipPath ..." -ForegroundColor Cyan
    $ZipParent = Split-Path -Parent $ZipPath
    if ($ZipParent) { New-Item -ItemType Directory -Force -Path $ZipParent | Out-Null }
    if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }

    # Stage clean copy WITHOUT any user Data/ contents for public distribution!
    $StageDir = Join-Path $env:TEMP ("murmur_zip_stage_{0}" -f $PID)
    if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    Copy-Item (Join-Path $OutDir "murmur.exe") $StageDir -Force
    Copy-Item (Join-Path $OutDir "portable.mode") $StageDir -Force
    if (Test-Path (Join-Path $OutDir "LICENSE")) {
        Copy-Item (Join-Path $OutDir "LICENSE") $StageDir -Force
    }
    Get-ChildItem $OutDir -Filter "*.dll" | ForEach-Object {
        Copy-Item $_.FullName $StageDir -Force
    }

    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal
    Remove-Item $StageDir -Recurse -Force

    $Hash = (Get-FileHash $ZipPath -Algorithm SHA256).Hash
    $ZipMB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
    Write-Host "ZIP ready: $ZipPath ($ZipMB MB, SHA256=$Hash)" -ForegroundColor Green
}

$SizeMB = [math]::Round((Get-Item (Join-Path $OutDir "murmur.exe")).Length / 1MB, 2)
$DllCount = (Get-ChildItem $OutDir -Filter "*.dll").Count
Write-Host "DONE! Portable Murmur ready: $OutDir\murmur.exe ($SizeMB MB + $DllCount runtime DLLs)" -ForegroundColor Green
