#!/usr/bin/env pwsh
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Prepare Windows for the AOSP 12 build: put the WSL2 distro where there is
# actually space, size the VM's RAM for a 16 GB host, and check that the pieces
# AOSP needs are reachable.
#
# Run from an elevated PowerShell (UAC prompt). Does not install the distro -
# `wsl --install` does that - but it moves an existing one and writes .wslconfig.
#
#   .\scripts\wsl-setup.ps1 -TargetDrive D -Distro Ubuntu-22.04
#   .\scripts\wsl-setup.ps1 -ApplyOnly          # only write .wslconfig
#
# Why this exists: WSL2 defaults to 50% of host RAM (8 GB on a 16 GB machine,
# half of what AOSP needs) and puts the distro's virtual disk in
# %LOCALAPPDATA% on C: - usually the fullest drive, and it grows to ~150 GB.

[CmdletBinding(SupportsShouldProcess)]
param(
    [string]$Distro = 'Ubuntu-22.04',
    [ValidateNotNullOrEmpty()]
    [string]$TargetDrive = 'D',
    [string]$VhdRoot,
    [int]$MemoryGB = 12,
    [int]$Processors = 6,
    [switch]$ApplyOnly,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

function Write-Step($Message) { Write-Host "[easydroid] $Message" -ForegroundColor Cyan }
function Write-Warn($Message) { Write-Host "[easydroid] $Message" -ForegroundColor Yellow }
function Write-Fail($Message) { Write-Host "[easydroid] $Message" -ForegroundColor Red }

# --- 0. sanity -------------------------------------------------------------

$isAdmin = ([Security.Principal.WindowsPrincipal] `
    [Security.Principal.WindowsIdentity]::GetCurrent()
).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    Write-Fail "This script needs an elevated PowerShell."
    Write-Fail "Right-click PowerShell -> 'Run as administrator', then re-run."
    Write-Fail ""
    Write-Fail "You do NOT need this script to install WSL: 'wsl --install -d $Distro'"
    Write-Fail "works from a normal shell (it will still raise one UAC prompt)."
    exit 1
}

Write-Step "host: $([System.Environment]::OSVersion.VersionString)"

if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
    Write-Fail "wsl.exe not found. Install WSL first:  wsl --install -d $Distro"
    exit 1
}

# --- 1. where is there space? ----------------------------------------------

$volumes = Get-Volume | Where-Object {
    $_.DriveLetter -and $_.FileSystem -in @('NTFS', 'ReFS')
} | ForEach-Object {
    [pscustomobject]@{
        Letter = $_.DriveLetter
        FreeGB = [math]::Round($_.SizeRemaining / 1GB, 1)
        TotalGB = [math]::Round($_.Size / 1GB, 1)
    }
} | Sort-Object FreeGB -Descending

Write-Step "volumes that could hold a distro:"
$volumes | ForEach-Object {
    Write-Host ("           {0}: {1,7:N1} GB free of {2,7:N1} GB" -f $_.Letter, $_.FreeGB, $_.TotalGB)
}

$target = $volumes | Where-Object { $_.Letter -eq $TargetDrive }
if (-not $target) {
    Write-Fail "Drive ${TargetDrive}: is not an NTFS volume with a drive letter."
    exit 1
}
if ($target.FreeGB -lt 130) {
    Write-Warn "Drive ${TargetDrive}: has $($target.FreeGB) GB free; the build needs ~140 GB."
    Write-Warn "Free space first, or pass -TargetDrive with a larger volume."
}

if (-not $VhdRoot) { $VhdRoot = "${TargetDrive}:\wsl" }
Write-Step "distro disk root: $VhdRoot"

# --- 2. .wslconfig ---------------------------------------------------------

$wslConfigPath = Join-Path $env:USERPROFILE '.wslconfig'
$hostRamGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)
$cores = (Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfLogicalProcessors -Sum).Sum

if ($MemoryGB -ge $hostRamGB) {
    $MemoryGB = [math]::Max(4, $hostRamGB - 4)
    Write-Warn "memory clamped to ${MemoryGB}GB so Windows keeps $($hostRamGB - $MemoryGB)GB."
}
if ($Processors -gt $cores) { $Processors = $cores }

$config = @"
# Written by scripts/wsl-setup.ps1 for the EasyDroid AOSP 12 build.
# Host: $hostRamGB GB RAM, $cores logical processors.
# Re-apply after changing memory or core count; run `wsl --shutdown` to activate.

[wsl2]
memory=${MemoryGB}GB
processors=$Processors
swap=8GB

[automount]
enabled=true
options="metadata,umask=22,fmask=11"

[interop]
enabled=true

[network]
generateResolvConf=true
"@

if (Test-Path $wslConfigPath) {
    $backup = "$wslConfigPath.bak-$(Get-Date -Format yyyyMMdd-HHmmss)"
    if ($PSCmdlet.ShouldProcess($wslConfigPath, "back up to $backup")) {
        Copy-Item $wslConfigPath $backup
        Write-Step "existing .wslconfig backed up to $(Split-Path -Leaf $backup)"
    }
}

if ($DryRun) {
    Write-Step "--- .wslconfig that would be written to $wslConfigPath ---"
    Write-Host $config
} elseif ($PSCmdlet.ShouldProcess($wslConfigPath, 'write .wslconfig')) {
    Set-Content -Path $wslConfigPath -Value $config -Encoding utf8
    Write-Step "wrote $wslConfigPath  (memory=${MemoryGB}GB, processors=$Processors)"
}

if ($ApplyOnly) {
    Write-Step "done. Run 'wsl --shutdown' and start the distro again."
    exit 0
}

# --- 3. move the distro off C: ---------------------------------------------

Write-Step "installed distros:"
# `wsl --list` writes UTF-16 and, when no WSL distro is registered, writes an
# advisory to stderr and exits non-zero. With $ErrorActionPreference = 'Stop'
# that turns into a terminating NativeCommandError, so capture both streams and
# treat "no distros" as a normal, recoverable state.
$distroList = @()
$prevEap = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $rawList = & wsl.exe --list --quiet 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0) {
        $distroList = $rawList -split "`r?`n" |
            ForEach-Object { ($_ -replace "`0", '').Trim() } |
            Where-Object { $_ -and $_ -notmatch '^\s*$' }
    }
} catch {
    $distroList = @()
} finally {
    $ErrorActionPreference = $prevEap
}

if (-not $distroList -or $distroList.Count -eq 0) {
    Write-Warn "No WSL distro is registered yet."
    Write-Warn ""
    Write-Warn "That is the normal starting point. Install one:"
    Write-Warn "    wsl --install -d $Distro"
    Write-Warn ""
    Write-Warn ".wslconfig is in place, so the new distro gets ${MemoryGB}GB of RAM"
    Write-Warn "and does not repeat the 8GB default that fails an AOSP build."
    Write-Warn ""
    Write-Warn "After it finishes installing and you have set a UNIX user, run"
    Write-Warn "this script again with -DryRun to confirm where its disk lives."
    exit 0
}
$distroList | ForEach-Object { Write-Host "           $_" }

$exists = $distroList -contains $Distro
if (-not $exists) {
    Write-Warn "Distro '$Distro' is not installed (installed: $($distroList -join ', '))."
    Write-Warn "Nothing to move. .wslconfig is written; install with:"
    Write-Warn "    wsl --install -d $Distro"
    exit 0
}

# Where is it now?
$registered = Get-ChildItem 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss' -ErrorAction SilentlyContinue |
    ForEach-Object { Get-ItemProperty $_.PSPath } |
    Where-Object { $_.DistributionName -eq $Distro }

if ($registered) {
    $currentPath = $registered.BasePath
    Write-Step "current disk: $currentPath"
    if ($currentPath -like "${TargetDrive}:*") {
        Write-Step "already on ${TargetDrive}: - not moving."
        Write-Step "done. Run 'wsl --shutdown', then use the distro."
        exit 0
    }
}

if ($DryRun) {
    Write-Step "would export $Distro to $VhdRoot, unregister, and re-import"
    exit 0
}

Write-Warn "This MOVES the distro '$Distro' to $VhdRoot."
Write-Warn "Everything inside it is preserved; the operation takes minutes and"
Write-Warn "needs free space for a temporary tar (roughly the distro's size)."

if (-not $PSCmdlet.ShouldProcess($Distro, "move to $VhdRoot")) {
    Write-Step "not confirmed; stopping after .wslconfig."
    exit 0
}

New-Item -ItemType Directory -Force -Path $VhdRoot | Out-Null
$tarball = Join-Path $VhdRoot "$Distro-$(Get-Date -Format yyyyMMdd-HHmmss).tar"
$installDir = Join-Path $VhdRoot $Distro

Write-Step "exporting to $tarball (this is the slow part)"
& wsl.exe --export $Distro $tarball
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $tarball)) {
    Write-Fail "export failed; the distro is untouched."
    exit 1
}
Write-Step "exported: $([math]::Round((Get-Item $tarball).Length / 1GB, 2)) GB"

Write-Step "unregistering the old location"
& wsl.exe --unregister $Distro
if ($LASTEXITCODE -ne 0) {
    Write-Fail "unregister failed. The tarball at $tarball still holds everything:"
    Write-Fail "    wsl --import $Distro $installDir `"$tarball`""
    exit 1
}

Write-Step "importing to $installDir"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
& wsl.exe --import $Distro $installDir $tarball
if ($LASTEXITCODE -ne 0) {
    Write-Fail "import failed. Recover with:"
    Write-Fail "    wsl --import $Distro $installDir `"$tarball`""
    exit 1
}

Write-Step "verifying"
& wsl.exe -d $Distro -- uname -a
if ($LASTEXITCODE -eq 0) {
    Remove-Item $tarball -Force -ErrorAction SilentlyContinue
    Write-Step "moved. Temporary tarball removed."
} else {
    Write-Warn "distro imported but did not start. The tarball is kept at $tarball."
}

Write-Step ""
Write-Step "Next:  wsl -d $Distro"
Write-Step "       then inside Linux:  cd ~ && git clone <repo> && ./scripts/aosp12-build.sh"
