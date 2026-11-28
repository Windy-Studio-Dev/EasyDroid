#!/usr/bin/env pwsh
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Assemble the "corresponding source" archive required by GPL-2.0 section 3 when
# distributing a QEMU binary.
#
# The archive contains the exact upstream tree, every patch this project applied,
# and the build recipe, so a recipient can reproduce the binary byte-for-byte
# (modulo toolchain versions, which are recorded).
#
# Usage:
#   ./scripts/make-qemu-source.ps1 -QemuSource ./qemu/work/qemu-9.1.3 -Version 9.1.3 -Output qemu-9.1.3-easydroid-src.zip

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$QemuSource,

    [Parameter(Mandatory = $true)]
    [string]$Version,

    [string]$Output = "qemu-$Version-easydroid-src.zip",

    [string]$Patches = ''
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $QemuSource -PathType Container)) {
    throw "QEMU source directory not found: $QemuSource"
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Patches)) {
    $Patches = Join-Path $RepoRoot 'qemu/patches'
}

$stage = Join-Path ([IO.Path]::GetTempPath()) ("easydroid-src-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $stage | Out-Null

try {
    $sourceDir = Join-Path $stage "qemu-$Version"
    Write-Host "copying QEMU $Version source..."
    # Copy the tree without .git: the archive only needs the sources plus a
    # record of what was applied.
    $exclude = @('.git', 'build-easydroid', 'pyvenv')
    robocopy $QemuSource $sourceDir /E /NFL /NDL /NJH /NJS /NP `
        /XD ($exclude | ForEach-Object { Join-Path $QemuSource $_ }) | Out-Null
    if ($LASTEXITCODE -ge 8) {
        throw "robocopy failed with exit code $LASTEXITCODE"
    }

    # Patch series.
    $patchDest = Join-Path $stage 'patches'
    New-Item -ItemType Directory -Force $patchDest | Out-Null
    $patchFiles = @()
    if (Test-Path -LiteralPath $Patches -PathType Container) {
        $patchFiles = Get-ChildItem -LiteralPath $Patches -Filter '*.patch' -File
        foreach ($patch in $patchFiles) {
            Copy-Item -LiteralPath $patch.FullName -Destination $patchDest
        }
    }

    # Build recipe and license texts.
    $buildInfo = Join-Path $RepoRoot 'qemu/build/BUILD-INFO.txt'
    if (Test-Path -LiteralPath $buildInfo) {
        Copy-Item -LiteralPath $buildInfo -Destination $stage
    }
    $licenseDir = Join-Path $RepoRoot 'LICENSES'
    if (Test-Path -LiteralPath $licenseDir) {
        Copy-Item -LiteralPath $licenseDir -Destination $stage -Recurse
    }

    # Reproducibility notes.
    $notes = @(
        "EasyDroid QEMU corresponding source",
        "===================================",
        "",
        "QEMU version : $Version",
        "Generated    : $((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'))",
        "Patches      : $(if ($patchFiles.Count -eq 0) { 'none' } else { ($patchFiles.Name -join ', ') })",
        "",
        "Contents",
        "--------",
        "qemu-$Version/   pristine upstream source tree",
        "patches/         patch series applied before configure",
        "LICENSES/        GPL-2.0, LGPL-2.1 and third-party notices",
        "BUILD-INFO.txt   exact configure flags and toolchain",
        "",
        "Build",
        "-----",
        "  cargo run -p easydroid-qemu-build -- --qemu-version $Version --angle-root <angle-dist>",
        "",
        "The build applies patches/*.patch in filename order, then runs the",
        "configure line recorded in BUILD-INFO.txt, then 'ninja",
        "qemu-system-x86_64.exe'.",
        ""
    ) -join "`n"
    [IO.File]::WriteAllText((Join-Path $stage 'README-SOURCE.txt'), $notes, (New-Object Text.UTF8Encoding($false)))

    if (Test-Path -LiteralPath $Output) {
        Remove-Item -LiteralPath $Output -Force
    }
    Write-Host "packing $Output ..."
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $Output -CompressionLevel Optimal

    $sizeMb = [math]::Round((Get-Item -LiteralPath $Output).Length / 1MB, 1)
    Write-Host "wrote $Output ($sizeMb MB)"
    Write-Host ""
    Write-Host "Upload this archive next to the QEMU binary and reference it in"
    Write-Host "LICENSES/SOURCE-OFFER.txt so recipients can obtain the source."
}
finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
