#!/usr/bin/env pwsh
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Generate components.json from release artifacts.
#
# The manifest is what the app trusts: it carries each archive's URL and its
# SHA-256, computed here from the actual files. Nothing is downloaded or
# guessed, so the hash always matches what users receive.
#
# Usage:
#   ./scripts/make-manifest.ps1 -InputDir ./artifacts -BaseUrl https://.../download -Output components.json

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$InputDir,

    # Where the files will be served from (no trailing slash).
    [Parameter(Mandatory = $true)]
    [string]$BaseUrl,

    [string]$Output = 'components.json',

    # Optional version label recorded in the manifest for support.
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $InputDir -PathType Container)) {
    throw "input directory not found: $InputDir"
}

if (-not $BaseUrl.StartsWith('https://')) {
    throw "BaseUrl must be an absolute https:// URL"
}

$BaseUrl = $BaseUrl.TrimEnd('/')

# component id -> archive file name inside InputDir.
$Components = [ordered]@{
    'system_images' = 'system-images.zip'
    'houdini'       = 'houdini.zip'
    'libndk'        = 'libndk.zip'
}

$entries = @()

foreach ($component in $Components.Keys) {
    $fileName = $Components[$component]
    $path = Join-Path $InputDir $fileName

    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        Write-Host "skip $component (no $fileName)"
        continue
    }

    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    $size = (Get-Item -LiteralPath $path).Length

    Write-Host ("{0,-14} {1,10:N0} bytes  {2}" -f $component, $size, $hash)

    $entries += [ordered]@{
        component = $component
        url       = "$BaseUrl/$fileName"
        sha256    = $hash
        note      = if ($Version) { "v$Version" } else { '' }
    }
}

if ($entries.Count -eq 0) {
    throw "no component archives found in $InputDir (expected one of $($Components.Values -join ', '))"
}

$manifest = [ordered]@{
    schema_version = 1
    generated_at   = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    components     = $entries
}

if ($Version) {
    $manifest['version'] = $Version
}

$json = $manifest | ConvertTo-Json -Depth 6

# Resolve the output path and create its directory. Avoid PS7-only operators so
# this runs on Windows PowerShell 5.1 (what GitHub's windows-latest still uses
# for windows-2022 images).
$outputPath = if ([IO.Path]::IsPathRooted($Output)) {
    $Output
} else {
    Join-Path (Get-Location).Path $Output
}
$outputDir = Split-Path -Parent $outputPath
if ($outputDir -and -not (Test-Path -LiteralPath $outputDir)) {
    New-Item -ItemType Directory -Force -Path $outputDir | Out-Null
}

# Write without BOM so the Rust reader sees plain UTF-8.
[IO.File]::WriteAllText($outputPath, $json, (New-Object Text.UTF8Encoding($false)))

Write-Host "wrote $Output with $($entries.Count) component(s)"
