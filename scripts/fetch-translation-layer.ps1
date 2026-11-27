# SPDX-License-Identifier: MIT
<#
.SYNOPSIS
    Materialize a verified translation-layer payload for development.

.DESCRIPTION
    Developer helper. Runs the installer downloader against a temporary app
    directory, then copies the resulting translation/<kind> trees into OutDir.
    The provider's license still applies; -AcceptLicense is required.

.PARAMETER SourceId
    Optional source id from installer/windows/translation-sources.json.

.PARAMETER OutDir
    Output directory, for example D:\easydroid-dev\translation.

.PARAMETER LocalZip
    Optional already-downloaded official archive; SHA-256 is verified.

.PARAMETER AcceptLicense
    Required acknowledgement of the third-party license.

.PARAMETER Force
    Replace an existing output kind directory.

.NOTES
    SPDX-License-Identifier: MIT
    PowerShell 5.1 compatible.
#>

[CmdletBinding()]
param(
    [string]$SourceId,
    [Parameter(Mandatory = $true)][string]$OutDir,
    [string]$LocalZip,
    [switch]$AcceptLicense,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

if (-not $AcceptLicense) {
    throw 'The translation layer is proprietary third-party software. Re-run with -AcceptLicense after reviewing its license.'
}

$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
$downloader = Join-Path $repo 'installer\windows\download-translation-layer.ps1'
$sources = Join-Path $repo 'installer\windows\translation-sources.json'

if (-not (Test-Path -LiteralPath $downloader -PathType Leaf)) {
    throw "Downloader not found: $downloader"
}
if (-not (Test-Path -LiteralPath $sources -PathType Leaf)) {
    throw "Verified sources file not found: $sources. Copy installer/windows/translation-sources.example.json and fill in official URLs and SHA-256 values."
}

$out = [IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Path $out -Force | Out-Null

$tempApp = Join-Path -Path $env:TEMP -ChildPath ('EasyDroid-fetch-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempApp -Force | Out-Null

try {
    $arguments = @{
        AppDir = $tempApp
        SourcesFile = $sources
        AcceptLicense = $true
    }
    if (-not [string]::IsNullOrWhiteSpace($SourceId)) { $arguments.SourceId = $SourceId }
    if (-not [string]::IsNullOrWhiteSpace($LocalZip)) { $arguments.LocalZip = (Resolve-Path -LiteralPath $LocalZip).ProviderPath }

    & $downloader @arguments | ForEach-Object { Write-Host $_ }
    if ($LASTEXITCODE -ne 0) {
        throw "Downloader failed with exit code $LASTEXITCODE."
    }

    $translation = Join-Path $tempApp 'translation'
    if (-not (Test-Path -LiteralPath $translation -PathType Container)) {
        throw "Downloader produced no translation directory."
    }

    foreach ($kindDir in Get-ChildItem -LiteralPath $translation -Directory) {
        $destination = Join-Path $out $kindDir.Name
        if (Test-Path -LiteralPath $destination) {
            if (-not $Force) {
                throw "Output already exists: $destination. Use -Force to replace it."
            }
            Remove-Item -LiteralPath $destination -Recurse -Force
        }
        Copy-Item -LiteralPath $kindDir.FullName -Destination $destination -Recurse
        Write-Host "Installed development payload: $destination"
        Write-Host "Manifest: $(Join-Path $destination 'manifest.json')"
    }
} finally {
    if (Test-Path -LiteralPath $tempApp) {
        Remove-Item -LiteralPath $tempApp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Host 'Reminder: these binaries are proprietary and must not be committed to the EasyDroid repository.'