# SPDX-License-Identifier: MIT
<#
.SYNOPSIS
    Download and install the optional EasyDroid ARM translation layer.

.DESCRIPTION
    Installs libhoudini (Intel) or libndk (Google) into an EasyDroid
    installation directory from a source entry whose SHA-256 is pinned.

    These binaries are proprietary and are NOT part of EasyDroid and NOT in
    this repository. This script is run by the installer only after the user
    selects the optional component, sees the license notice, and accepts it.
    It requires -AcceptLicense before any network access.

    Security behavior:
      * only absolute HTTPS source URLs are accepted;
      * the archive SHA-256 must be pinned and must match;
      * only known translation-layer file names are extracted (no full-zip
        extraction, no archive path traversal);
      * the installed tree is staged and swapped into place;
      * a manifest records source, license, hashes, and artifacts.

.PARAMETER AppDir
    Existing EasyDroid installation directory. Required.

.PARAMETER SourcesFile
    Verified source catalog. Defaults to translation-sources.json next to this
    script. Copy translation-sources.example.json and fill in official URLs,
    SHA-256 values, and license metadata.

.PARAMETER SourceId
    One or more source IDs to install. Defaults to all eligible sources. At
    most one source per kind may be selected.

.PARAMETER AcceptLicense
    Required switch recording explicit acceptance of the third-party license.

.PARAMETER LocalZip
    Optional already-downloaded official archive. Its SHA-256 is still
    verified; no network access is performed.

.PARAMETER LogPath
    Transcript path. Defaults to a timestamped file under %TEMP%.

.NOTES
    SPDX-License-Identifier: MIT
    PowerShell 5.1 compatible. Exit code 0 on success, 1 on failure.
#>

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$AppDir,

    [string]$SourcesFile = (Join-Path -Path $PSScriptRoot -ChildPath 'translation-sources.json'),

    [string[]]$SourceId = @(),

    [switch]$AcceptLicense,

    [string]$LocalZip,

    [string]$LogPath
)

$ErrorActionPreference = 'Stop'

$script:LogFile = if ([string]::IsNullOrWhiteSpace($LogPath)) {
    Join-Path -Path $env:TEMP -ChildPath ('EasyDroid-translation-' + (Get-Date).ToString('yyyyMMdd-HHmmss') + '.log')
} else {
    $LogPath
}
$script:TempRoot = $null
$script:Transcript = $false

function Write-Log {
    param(
        [Parameter(Mandatory = $true)][string]$Message,
        [ValidateSet('INFO', 'WARN', 'ERROR', 'STEP')][string]$Level = 'INFO'
    )
    $line = '[{0}] {1}: {2}' -f (Get-Date).ToString('yyyy-MM-dd HH:mm:ss'), $Level, $Message
    Write-Host $line
}

function Get-TempRoot {
    if ([string]::IsNullOrWhiteSpace($script:TempRoot)) {
        $script:TempRoot = Join-Path -Path $env:TEMP -ChildPath ('EasyDroid-translation-' + [Guid]::NewGuid().ToString('N'))
    }
    if (-not (Test-Path -LiteralPath $script:TempRoot -PathType Container)) {
        New-Item -ItemType Directory -Path $script:TempRoot -Force | Out-Null
    }
    return $script:TempRoot
}

function Test-Sha256Pin {
    param([AllowEmptyString()][string]$Value)
    return ($Value -match '^[0-9A-Fa-f]{64}$')
}

function Test-HttpsUrl {
    param([AllowEmptyString()][string]$Url)
    if ([string]::IsNullOrWhiteSpace($Url)) { return $false }
    $uri = $null
    if (-not [Uri]::TryCreate($Url.Trim(), [UriKind]::Absolute, [ref]$uri)) { return $false }
    return ($uri.Scheme -eq 'https')
}

function Get-Sha256 {
    param([Parameter(Mandatory = $true)][string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-AllowedNames {
    param([Parameter(Mandatory = $true)][string]$Kind)

    if ($Kind -eq 'houdini') {
        return @(
            'libhoudini.so',
            'libhoudini64.so',
            'houdini',
            'houdini64',
            'houdini.rc',
            'lib/libhoudini.so',
            'lib64/libhoudini.so',
            'lib/libhoudini64.so',
            'lib64/libhoudini64.so',
            'lib/arm/libhoudini.so',
            'lib64/arm64/libhoudini.so',
            'bin/houdini',
            'bin/houdini64',
            'etc/houdini.rc',
            'etc/init/houdini.rc'
        )
    }
    if ($Kind -eq 'ndk') {
        return @(
            'libndk_translation.so',
            'libndk_translation64.so',
            'libndk_translation_arm64.so',
            'ndk_translation',
            'ndk_translation64',
            'ndk_translation.rc',
            'lib/libndk_translation.so',
            'lib64/libndk_translation.so',
            'lib/libndk_translation64.so',
            'lib64/libndk_translation64.so',
            'lib/libndk_translation_arm64.so',
            'lib64/libndk_translation_arm64.so',
            'lib/arm/libndk_translation.so',
            'lib64/arm64/libndk_translation.so',
            'bin/ndk_translation',
            'bin/ndk_translation64',
            'etc/ndk_translation.rc',
            'etc/init/ndk_translation.rc'
        )
    }
    throw "Unsupported translation layer kind: $Kind"
}

function Get-SourceProblems {
    param(
        [Parameter(Mandatory = $true)]$Source,
        [Parameter(Mandatory = $true)][bool]$UseLocalZip
    )
    $problems = @()
    if (-not (Test-Sha256Pin -Value ([string]$Source.sha256))) {
        $problems += 'sha256 must be 64 hexadecimal characters'
    }
    if (-not $UseLocalZip) {
        if (-not (Test-HttpsUrl -Url ([string]$Source.source_url))) {
            $problems += 'source_url must be an absolute HTTPS URL'
        }
    }
    return @($problems)
}

function Download-HttpsFile {
    param(
        [Parameter(Mandatory = $true)][string]$Url,
        [Parameter(Mandatory = $true)][string]$Destination
    )

    $uri = $null
    if (-not [Uri]::TryCreate($Url, [UriKind]::Absolute, [ref]$uri) -or $uri.Scheme -ne 'https') {
        throw "Refusing a non-HTTPS download URL: $Url"
    }

    Write-Host ('Downloading {0}' -f $Url)
    Invoke-WebRequest -Uri $uri.AbsoluteUri -OutFile $Destination -UseBasicParsing -TimeoutSec 900 -MaximumRedirection 5
}

function Expand-AllowedPayload {
    param(
        [Parameter(Mandatory = $true)][string]$Archive,
        [Parameter(Mandatory = $true)][string]$Kind,
        [Parameter(Mandatory = $true)][string]$StageDir
    )

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem

    $allowed = @(Get-AllowedNames -Kind $Kind)
    $seen = @{}
    $artifacts = @()

    $zip = $null
    try {
        $zip = [System.IO.Compression.ZipFile]::OpenRead($Archive)
        foreach ($entry in $zip.Entries) {
            if ([string]::IsNullOrWhiteSpace($entry.FullName)) { continue }
            if ($entry.FullName.EndsWith('/') -or $entry.FullName.EndsWith('\')) { continue }

            $name = $entry.FullName.Replace('\', '/').TrimStart('/')
            foreach ($prefix in @('system_root/', 'system/', 'root/')) {
                if ($name.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
                    $name = $name.Substring($prefix.Length)
                    break
                }
            }
            if ($name.StartsWith('system/', [StringComparison]::OrdinalIgnoreCase)) {
                $name = $name.Substring(7)
            }

            if ($allowed -notcontains $name) { continue }
            if ($seen.ContainsKey($name)) { throw "Archive contains duplicate entries for $name." }
            $seen[$name] = $true

            $destination = Join-Path -Path $StageDir -ChildPath $name.Replace('/', [IO.Path]::DirectorySeparatorChar)
            $parent = Split-Path -Parent $destination
            if ($parent -and -not (Test-Path -LiteralPath $parent -PathType Container)) {
                New-Item -ItemType Directory -Path $parent -Force | Out-Null
            }

            $input = $entry.Open()
            $output = [IO.File]::Open($destination, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None)
            try {
                $input.CopyTo($output)
            } finally {
                $output.Dispose()
                $input.Dispose()
            }

            $file = Get-Item -LiteralPath $destination
            $artifacts += [pscustomobject]@{
                path = $name
                sha256 = (Get-Sha256 -Path $destination)
                size_bytes = [long]$file.Length
            }
        }
    } finally {
        if ($null -ne $zip) { $zip.Dispose() }
    }

    if ($artifacts.Count -eq 0) {
        throw "Archive contains none of the known $Kind translation-layer files."
    }

    $mainSeen = $false
    foreach ($artifact in $artifacts) {
        $leaf = [IO.Path]::GetFileName($artifact.path)
        if ($Kind -eq 'houdini' -and $leaf -eq 'libhoudini.so') { $mainSeen = $true }
        if ($Kind -eq 'ndk' -and $leaf -like 'libndk_translation*.so') { $mainSeen = $true }
    }
    if (-not $mainSeen) {
        throw "Archive does not contain the expected main $Kind library."
    }

    return @($artifacts)
}

function Test-ExistingInstall {
    param(
        [Parameter(Mandatory = $true)][string]$AppDir,
        [Parameter(Mandatory = $true)]$Source
    )
    $manifest = Join-Path -Path $AppDir -ChildPath ('translation/' + $Source.kind + '/manifest.json')
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { return $false }
    try {
        $data = Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json
    } catch {
        return $false
    }
    if ([string]$data.source_id -ne [string]$Source.id) { return $false }
    if ([string]$data.sha256 -ne ([string]$Source.sha256).ToLowerInvariant()) { return $false }
    $artifacts = @($data.artifacts)
    if ($artifacts.Count -eq 0) { return $false }
    foreach ($artifact in $artifacts) {
        $path = Join-Path -Path $AppDir -ChildPath ('translation/' + $Source.kind + '/' + ([string]$artifact.path).Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { return $false }
    }
    return $true
}

$exitCode = 1
try {
    $logDir = Split-Path -Parent $script:LogFile
    if ($logDir -and -not (Test-Path -LiteralPath $logDir -PathType Container)) {
        New-Item -ItemType Directory -Path $logDir -Force | Out-Null
    }
    try {
        Start-Transcript -Path $script:LogFile -Force | Out-Null
        $script:Transcript = $true
    } catch {
        Write-Warning "Could not start transcript: $($_.Exception.Message)"
    }

    Write-Log 'EasyDroid optional translation layer installer' 'STEP'
    Write-Log 'libhoudini/libndk are proprietary third-party components, not part of EasyDroid. Their licenses apply.' 'INFO'

    if (-not $AcceptLicense) {
        throw 'License acceptance is required (-AcceptLicense). No files were downloaded.'
    }

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $app = (Resolve-Path -LiteralPath $AppDir).ProviderPath
    if (-not (Test-Path -LiteralPath $app -PathType Container)) {
        throw "AppDir is not a directory: $app"
    }

    if (-not (Test-Path -LiteralPath $SourcesFile -PathType Leaf)) {
        throw "Verified translation source file not found: $SourcesFile"
    }
    $document = Get-Content -LiteralPath $SourcesFile -Raw -Encoding UTF8 | ConvertFrom-Json
    if ([string]$document.schema_version -ne '1') {
        throw "Unsupported sources schema_version: $($document.schema_version)"
    }

    $allSources = @($document.sources)
    if ($allSources.Count -eq 0) { throw 'No translation sources are configured.' }

    $useLocal = -not [string]::IsNullOrWhiteSpace($LocalZip)
    if ($useLocal) {
        $LocalZip = (Resolve-Path -LiteralPath $LocalZip).ProviderPath
        if (-not (Test-Path -LiteralPath $LocalZip -PathType Leaf)) {
            throw "LocalZip is not a file: $LocalZip"
        }
    }

    $selected = @()
    if ($SourceId.Count -gt 0) {
        foreach ($requested in $SourceId) {
            $match = @($allSources | Where-Object { [string]::Equals([string]$_.id, $requested, [StringComparison]::OrdinalIgnoreCase) })
            if ($match.Count -eq 0) { throw "Unknown source id: $requested" }
            $problems = @(Get-SourceProblems -Source $match[0] -UseLocalZip $useLocal)
            if ($problems.Count -gt 0) {
                throw "Source '$requested' is not ready: $($problems -join '; ')"
            }
            $selected += $match[0]
        }
    } else {
        foreach ($source in $allSources) {
            $problems = @(Get-SourceProblems -Source $source -UseLocalZip $useLocal)
            if ($problems.Count -gt 0) {
                Write-Log ("Skipping source '{0}': {1}" -f $source.id, ($problems -join '; ')) 'WARN'
                continue
            }
            $selected += $source
        }
    }

    if ($selected.Count -eq 0) {
        throw 'No eligible translation source is configured. Fill in verified official URLs and SHA-256 values in translation-sources.json.'
    }

    $kinds = @{}
    foreach ($source in $selected) {
        if ($kinds.ContainsKey([string]$source.kind)) {
            throw "Multiple selected sources target kind '$($source.kind)'. Select one with -SourceId."
        }
        $kinds[[string]$source.kind] = $source.id
    }

    $installed = 0
    foreach ($source in $selected) {
        Write-Log ("Processing source '{0}' ({1})" -f $source.id, $source.kind) 'STEP'

        if (Test-ExistingInstall -AppDir $app -Source $source) {
            Write-Log "Already installed with the same pinned SHA-256; skipping."
            $installed++
            continue
        }

        $archive = $null
        if ($useLocal) {
            $archive = $LocalZip
            Write-Log ("Using local archive: {0}" -f $archive) 'INFO'
        } else {
            $archive = Join-Path -Path (Get-TempRoot) -ChildPath ($source.id + '-' + [Guid]::NewGuid().ToString('N') + '.zip')
            Download-HttpsFile -Url ([string]$source.source_url) -Destination $archive
        }

        $actualHash = Get-Sha256 -Path $archive
        if ($actualHash -ne ([string]$source.sha256).ToLowerInvariant()) {
            throw "SHA-256 mismatch for '$($source.id)': expected $($source.sha256), got $actualHash."
        }
        $archiveSize = (Get-Item -LiteralPath $archive).Length
        if ([long]$source.size_bytes -gt 0 -and $archiveSize -ne [long]$source.size_bytes) {
            throw "Archive size mismatch for '$($source.id)'."
        }
        Write-Log ("Verified SHA-256: {0}" -f $actualHash) 'INFO'

        $translationRoot = Join-Path -Path $app -ChildPath 'translation'
        if (-not (Test-Path -LiteralPath $translationRoot -PathType Container)) {
            New-Item -ItemType Directory -Path $translationRoot -Force | Out-Null
        }

        $token = [Guid]::NewGuid().ToString('N')
        $stageParent = Join-Path -Path $translationRoot -ChildPath ('.staging-' + $token)
        $stageKind = Join-Path -Path $stageParent -ChildPath $source.kind
        $target = Join-Path -Path $translationRoot -ChildPath $source.kind
        $backup = Join-Path -Path $translationRoot -ChildPath ('.backup-' + $token)

        try {
            New-Item -ItemType Directory -Path $stageKind -Force | Out-Null
            $artifacts = Expand-AllowedPayload -Archive $archive -Kind ([string]$source.kind) -StageDir $stageKind

            $manifest = [pscustomobject]@{
                schema_version = 1
                installed_at_utc = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
                kind = [string]$source.kind
                source_id = [string]$source.id
                display_name = [string]$source.display_name
                provider = [string]$source.provider
                android_api = [int]$source.android_api
                abi = [string]$source.abi
                source_url = [string]$source.source_url
                source_page = [string]$source.source_page
                sha256 = $actualHash
                size_bytes = [long]$archiveSize
                license_name = [string]$source.license_name
                license_url = [string]$source.license_url
                local_zip = $useLocal
                notice = 'Proprietary third-party translation binaries; not part of EasyDroid. Their own licenses apply.'
                artifacts = $artifacts
            }
            $manifestPath = Join-Path -Path $stageKind -ChildPath 'manifest.json'
            $manifestJson = $manifest | ConvertTo-Json -Depth 6
            $utf8 = New-Object System.Text.UTF8Encoding($false)
            [IO.File]::WriteAllText($manifestPath, $manifestJson, $utf8)

            $hadTarget = $false
            if (Test-Path -LiteralPath $target) {
                Move-Item -LiteralPath $target -Destination $backup
                $hadTarget = $true
            }
            try {
                Move-Item -LiteralPath $stageKind -Destination $target
            } catch {
                if (Test-Path -LiteralPath $target) {
                    Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction SilentlyContinue
                }
                if ($hadTarget -and (Test-Path -LiteralPath $backup)) {
                    Move-Item -LiteralPath $backup -Destination $target -ErrorAction SilentlyContinue
                }
                throw
            }
            if (Test-Path -LiteralPath $backup) {
                Remove-Item -LiteralPath $backup -Recurse -Force -ErrorAction SilentlyContinue
            }

            Write-Log ("Installed {0} into {1}" -f $source.kind, $target) 'INFO'
            Write-Log ("Manifest: {0}" -f (Join-Path -Path $target -ChildPath 'manifest.json')) 'INFO'
            $installed++
        } finally {
            if (Test-Path -LiteralPath $stageParent) {
                Remove-Item -LiteralPath $stageParent -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    }

    Write-Log ("Translation layer setup complete ({0} source(s))." -f $installed) 'INFO'
    $exitCode = 0
} catch {
    Write-Log ("ERROR: {0}" -f $_.Exception.Message) 'ERROR'
    $exitCode = 1
} finally {
    if ($script:TempRoot -and (Test-Path -LiteralPath $script:TempRoot)) {
        Remove-Item -LiteralPath $script:TempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Log ("Log file: {0}" -f $script:LogFile) 'INFO'
    if ($script:Transcript) {
        try { Stop-Transcript | Out-Null } catch { }
    }
}

exit $exitCode