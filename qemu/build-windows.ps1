# SPDX-License-Identifier: MIT
<#
.SYNOPSIS
    Build QEMU for Windows with WHPX and ANGLE-compatible SDL/GLES support.

.DESCRIPTION
    Experimental orchestrator. Downloads the pinned QEMU source (unless a local
    tarball/source directory is supplied), applies qemu/patches/*.patch, and
    runs configure/make inside MSYS2's mingw64 environment.

    This script does NOT build ANGLE. Build ANGLE first and pass -AngleRoot so
    configure can find EGL/GLES headers and libraries.

    No proprietary file is downloaded. QEMU is GPL-2.0-or-later; the resulting
    binary is a GPL work and must be distributed with corresponding source.

.PARAMETER QemuVersion
    QEMU release to build, for example 9.1.0.

.PARAMETER AngleRoot
    Root of a built ANGLE tree containing include/ and lib/ (or lib64/).

.PARAMETER SourceArchive
    Optional local qemu-<version>.tar.xz; skips the download.

.PARAMETER OutputDir
    Destination for qemu-system-x86_64.exe and the report. Default: qemu/build.

.PARAMETER Jobs
    Parallel make jobs. Default: number of processors.

.PARAMETER MsysRoot
    MSYS2 installation, default C:\msys64.

.NOTES
    SPDX-License-Identifier: MIT
    The QEMU build is GPL-2.0-or-later. Not run in normal CI.
#>

[CmdletBinding()]
param(
    [string]$QemuVersion = '9.1.0',
    [string]$AngleRoot = '',
    [string]$SourceArchive = '',
    [string]$OutputDir = '',
    [int]$Jobs = 0,
    [string]$MsysRoot = 'C:\msys64',
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
$qemuDir = Join-Path $repo 'qemu'
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $qemuDir 'build'
}
$work = Join-Path $qemuDir 'work'
if ($Jobs -le 0) { $Jobs = [Environment]::ProcessorCount }
$bash = Join-Path $MsysRoot 'usr\bin\bash.exe'

function Fail([string]$Message) { throw $Message }

Write-Host 'QEMU / WHPX / ANGLE build (experimental)' -ForegroundColor Cyan

if (-not (Test-Path -LiteralPath $bash -PathType Leaf)) {
    Fail "MSYS2 bash not found at $bash. Install MSYS2 from https://www.msys2.org/ and the mingw-w64 toolchain."
}
if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    Fail 'git is required to apply the patch series.'
}

if (-not [string]::IsNullOrWhiteSpace($AngleRoot)) {
    $AngleRoot = (Resolve-Path -LiteralPath $AngleRoot).ProviderPath
} elseif (-not $CheckOnly) {
    Fail 'Pass -AngleRoot pointing at a built ANGLE tree (include/ + lib*/libEGL, libGLESv2).'
}

$patches = @(Get-ChildItem -LiteralPath (Join-Path $qemuDir 'patches') -Filter '*.patch' -File | Sort-Object Name)
if ($CheckOnly) {
    Write-Host "QEMU version: $QemuVersion"
    Write-Host "MSYS2: $MsysRoot"
    Write-Host "ANGLE root: $(if ($AngleRoot) { $AngleRoot } else { '(not provided)' })"
    Write-Host "Patch count: $($patches.Count)"
    Write-Host 'Plan: download source, apply patches, configure with WHPX/SDL/GLES, make, copy qemu-system-x86_64.exe.'
    Write-Host 'Check-only mode: prerequisites and patch series inspected; no build was started.' -ForegroundColor Green
    return
}

New-Item -ItemType Directory -Path $work -Force | Out-Null
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

$sourceDir = Join-Path $work "qemu-$QemuVersion"
if (-not (Test-Path -LiteralPath (Join-Path $sourceDir 'configure') -PathType Leaf)) {
    $archive = $SourceArchive
    if ([string]::IsNullOrWhiteSpace($archive)) {
        $archive = Join-Path $work "qemu-$QemuVersion.tar.xz"
        $url = "https://download.qemu.org/qemu-$QemuVersion.tar.xz"
        Write-Host "Downloading $url"
        Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing -TimeoutSec 900
    }
    if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) {
        Fail "QEMU archive not found: $archive"
    }
    Write-Host "Extracting $archive"
    & tar.exe -xf $archive -C $work
    if ($LASTEXITCODE -ne 0) { Fail 'tar extraction failed.' }
}

Push-Location $sourceDir
try {
    if (-not (Test-Path -LiteralPath '.git')) {
        git init | Out-Null
        git add -A | Out-Null
        git -c user.email=build@easydroid.invalid -c user.name=build commit -m 'vendor qemu' | Out-Null
    }
    foreach ($patch in $patches) {
        Write-Host "Applying $($patch.Name)"
        git apply --check $patch.FullName
        if ($LASTEXITCODE -ne 0) { Fail "Patch does not apply: $($patch.Name)" }
        git apply $patch.FullName
        if ($LASTEXITCODE -ne 0) { Fail "Patch failed: $($patch.Name)" }
    }
} finally {
    Pop-Location
}

$buildDir = Join-Path $sourceDir 'build-easydroid'
New-Item -ItemType Directory -Path $buildDir -Force | Out-Null

# Convert Windows paths to MSYS2 form for the bash command.
function ToMsys([string]$PathValue) {
    $full = [IO.Path]::GetFullPath($PathValue)
    if ($full -match '^([A-Za-z]):\\(.*)$') {
        $drive = $matches[1].ToLowerInvariant()
        $rest = $matches[2].Replace('\', '/')
        return "/$drive/$rest"
    }
    return ($full -replace '\\', '/')
}

$src = ToMsys $sourceDir
$out = ToMsys $OutputDir
$angle = ToMsys $AngleRoot
$configureArgs = @(
    '--target-list=x86_64-softmmu',
    '--enable-whpx',
    '--enable-sdl',
    '--enable-opengl',
    '--with-gles=es',
    '--disable-werror',
    '--disable-docs',
    "--extra-cflags=-I$angle/include",
    "--extra-ldflags=-L$angle/lib -L$angle/lib64"
) -join ' '

$command = @"
set -e
export PATH=/mingw64/bin:/usr/bin:`$PATH
cd '$src/build-easydroid'
../configure $configureArgs
make -j$Jobs
cp -f qemu-system-x86_64.exe '$out/'
"@

Write-Host 'Configuring and building QEMU (this can take a long time)...'
& $bash -lc $command
if ($LASTEXITCODE -ne 0) { Fail "QEMU build failed with exit code $LASTEXITCODE." }

$binary = Join-Path $OutputDir 'qemu-system-x86_64.exe'
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
    Fail "Build finished but $binary is missing."
}

$report = @"
QEMU version: $QemuVersion
ANGLE root: $AngleRoot
Built at: $((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'))
Binary: $binary
Configure: $configureArgs
License: GPL-2.0-or-later (QEMU). Keep the corresponding source available.
"@
Set-Content -LiteralPath (Join-Path $OutputDir 'BUILD-INFO.txt') -Value $report -Encoding ASCII
Write-Host "Built $binary" -ForegroundColor Green
Write-Host 'Reminder: distributing this binary requires GPL source availability.'