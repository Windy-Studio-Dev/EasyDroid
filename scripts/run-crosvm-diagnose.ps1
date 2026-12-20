# EasyDroid: one-click crosvm/gfxstream diagnostic run.
#
# Creates a fresh log directory per run (never appends to older logs), launches
# the existing crosvm run script with optional diagnostic environment switches,
# waits for BOOT_COMPLETED / process exit, then prints a compact summary and
# writes summary.json + summary.txt. Optionally captures the crosvm window.
#
# Examples:
#   .\scripts\run-crosvm-diagnose.ps1
#   .\scripts\run-crosvm-diagnose.ps1 -AnglePlatform swiftshader -Screenshot
#   .\scripts\run-crosvm-diagnose.ps1 -PostMode skip -BootTimeoutSec 120
param(
    [string]$RunScript = 'D:\crosvm-exp\run_mini_init164.ps1',
    [string]$OutRoot = 'D:\crosvm-exp\runs',
    [string]$AnglePlatform = '',       # '', d3d11, d3d9, swiftshader
    [string]$PostMode = 'full',        # full, skip, swap_only, clear_swap, draw_no_swap, probe_triangle
    [switch]$SkipPost,
    [int]$BootTimeoutSec = 180,
    [int]$WaitAfterBootSec = 8,
    [switch]$Screenshot,
    [switch]$KeepExisting
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $RunScript)) { throw "run script not found: $RunScript" }
if (-not $KeepExisting) {
    Get-Process crosvm -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
}
Get-CimInstance Win32_Process | Where-Object {
    $_.Name -eq 'powershell.exe' -and $_.CommandLine -match 'console-daemon'
} | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }

$runId = Get-Date -Format 'yyyyMMdd-HHmmss'
$runDir = Join-Path $OutRoot $runId
$logDir = Join-Path $runDir 'logs'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

# Copy the crosvm run script into this run and rewrite its log paths to the
# fresh directory, so crosvm's append-oriented logs can never mix runs.
$text = Get-Content -Raw -LiteralPath $RunScript
$text = $text.Replace('D:\crosvm-exp\logs-mini164', $logDir)
$text = $text.Replace('logs-mini164', $logDir)
$text = $text.Replace('mini164', $runId)
$tempScript = Join-Path $runDir 'run.ps1'
Set-Content -LiteralPath $tempScript -Value $text -Encoding UTF8

# Set diagnostic environment for the child crosvm launch process.
Remove-Item Env:EASYDROID_SKIP_POST,Env:EASYDROID_POST_MODE,Env:ANGLE_DEFAULT_PLATFORM -ErrorAction SilentlyContinue
if ($AnglePlatform) { $env:ANGLE_DEFAULT_PLATFORM = $AnglePlatform }
if ($SkipPost) { $env:EASYDROID_SKIP_POST = '1' }
elseif ($PostMode) { $env:EASYDROID_POST_MODE = $PostMode }

$stdout = Join-Path $runDir 'supervisor.stdout.log'
$stderr = Join-Path $runDir 'supervisor.stderr.log'
$startedAt = Get-Date
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$launcher = Start-Process powershell -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $tempScript `
    -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
Remove-Item Env:EASYDROID_SKIP_POST,Env:EASYDROID_POST_MODE,Env:ANGLE_DEFAULT_PLATFORM -ErrorAction SilentlyContinue

$hostStderr = Join-Path $logDir 'main_stderr.log'
$guestLog = $null
$bootCompleted = $false
$bootDoneAt = $null
$exitedEarly = $false
$deadline = (Get-Date).AddSeconds($BootTimeoutSec)

while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 1500
    if (-not $guestLog) {
        $candidate = Get-ChildItem $logDir -Filter 'serial-hvc1-*.log' -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($candidate) { $guestLog = $candidate.FullName }
    }
    if ($guestLog -and -not $bootCompleted) {
        try {
            $tail = Get-Content -LiteralPath $guestLog -Tail 6000 -ErrorAction Stop
            if ($tail | Select-String -SimpleMatch 'BOOT_COMPLETED' -Quiet) {
                $bootCompleted = $true
                $bootDoneAt = Get-Date
            }
        } catch { }
    }
    $crosvmAlive = @(Get-Process crosvm -ErrorAction SilentlyContinue).Count -gt 0
    if (-not $crosvmAlive) {
        $exitedEarly = $true
        break
    }
    if ($bootCompleted -and ((Get-Date) - $bootDoneAt).TotalSeconds -ge $WaitAfterBootSec) { break }
}
$sw.Stop()

function Count-InFile([string]$Path, [string]$Pattern) {
    if (-not (Test-Path -LiteralPath $Path)) { return 0 }
    return @(Select-String -LiteralPath $Path -SimpleMatch $Pattern -ErrorAction SilentlyContinue).Count
}

$crosvmAlive = @(Get-Process crosvm -ErrorAction SilentlyContinue).Count -gt 0
$hostPost = Count-InFile $hostStderr 'DisplayGl::post surface'
$hostSkipped = Count-InFile $hostStderr 'DisplayGl::post skipped'
$hostDraw = Count-InFile $hostStderr 'drawImpl step drawElements'
$hostViewportFallback = Count-InFile $hostStderr 'viewport was unset'
$hostErrors = Count-InFile $hostStderr 'error 0x'
$hostDesync = Count-InFile $hostStderr 'desync'
$presentCalls = 0
$shaderErrors = 0
if ($guestLog -and (Test-Path -LiteralPath $guestLog)) {
    $guestTail = Get-Content -LiteralPath $guestLog -Tail 20000 -ErrorAction SilentlyContinue
    $presentCalls = @($guestTail | Select-String -SimpleMatch 'presentDisplay called').Count
    $shaderErrors = @($guestTail | Select-String -SimpleMatch 'Shader compilation error').Count
}

$screenshotPath = $null
if ($Screenshot) {
    try {
        if (-not ('EasyDroidDiagWinShot' -as [type])) {
            Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class EasyDroidDiagWinShot {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
}
'@
        }
        Add-Type -AssemblyName System.Drawing
        $proc = Get-Process crosvm -ErrorAction SilentlyContinue |
            Where-Object { $_.MainWindowHandle -ne 0 } | Sort-Object WorkingSet64 -Descending | Select-Object -First 1
        if ($proc) {
            $hwnd = $proc.MainWindowHandle
            [EasyDroidDiagWinShot]::ShowWindow($hwnd, 9) | Out-Null
            [EasyDroidDiagWinShot]::SetWindowPos($hwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
            [EasyDroidDiagWinShot]::SetForegroundWindow($hwnd) | Out-Null
            Start-Sleep -Milliseconds 500
            $rect = New-Object EasyDroidDiagWinShot+RECT
            [EasyDroidDiagWinShot]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
            $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
            if ($w -gt 0 -and $h -gt 0) {
                $bmp = New-Object System.Drawing.Bitmap $w, $h
                $g = [System.Drawing.Graphics]::FromImage($bmp)
                $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)))
                $screenshotPath = Join-Path $runDir 'window.png'
                $bmp.Save($screenshotPath, [System.Drawing.Imaging.ImageFormat]::Png)
                $g.Dispose(); $bmp.Dispose()
            }
        }
    } catch {
        $screenshotPath = $null
        Write-Output "screenshot failed: $($_.Exception.Message)"
    }
}

$crashEvent = $null
try {
    $crashEvent = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $startedAt.AddSeconds(-5) } -ErrorAction Stop |
        Where-Object { $_.ProviderName -eq 'Application Error' -and $_.Message -match 'crosvm\.exe' } |
        Select-Object -First 1
} catch { }

$errorTop = @()
if (Test-Path -LiteralPath $hostStderr) {
    $errorTop = Select-String -LiteralPath $hostStderr -Pattern 'error 0x|desync' -ErrorAction SilentlyContinue |
        ForEach-Object { $_.Line.Trim() } | Group-Object | Sort-Object Count -Descending |
        Select-Object -First 6 | ForEach-Object { "{0} x {1}" -f $_.Count, $_.Name }
}

$summary = [ordered]@{
    runId = $runId
    runDir = $runDir
    logDir = $logDir
    anglePlatform = if ($AnglePlatform) { $AnglePlatform } else { 'default(d3d11)' }
    postMode = if ($SkipPost) { 'skip(EASYDROID_SKIP_POST)' } else { $PostMode }
    bootCompleted = $bootCompleted
    crosvmAlive = $crosvmAlive
    exitedEarly = $exitedEarly
    elapsedSec = [math]::Round($sw.Elapsed.TotalSeconds, 1)
    hostDisplayGlPost = $hostPost
    hostDisplayGlSkipped = $hostSkipped
    hostDrawElements = $hostDraw
    hostViewportFallback = $hostViewportFallback
    hostErrors = $hostErrors
    hostDesync = $hostDesync
    guestPresentDisplayCalls = $presentCalls
    guestShaderCompileErrors = $shaderErrors
    latestCrosvmCrash = if ($crashEvent) { ($crashEvent.Message -split "`r?`n" | Select-Object -First 4) -join ' | ' } else { $null }
    topHostErrors = $errorTop
    windowScreenshot = $screenshotPath
    hostStderr = $hostStderr
    guestLogcat = $guestLog
}

$json = $summary | ConvertTo-Json -Depth 4
Set-Content -LiteralPath (Join-Path $runDir 'summary.json') -Value $json -Encoding UTF8
$textOut = @(
    "EasyDroid crosvm diagnose run $runId",
    "  angle=$($summary.anglePlatform) post=$($summary.postMode) elapsed=$($summary.elapsedSec)s",
    "  bootCompleted=$($summary.bootCompleted) crosvmAlive=$($summary.crosvmAlive) exitedEarly=$($summary.exitedEarly)",
    "  DisplayGl::post=$hostPost skipped=$hostSkipped drawElements=$hostDraw viewportFallback=$hostViewportFallback",
    "  hostErrors=$hostErrors desync=$hostDesync presentDisplay=$presentCalls guestShaderCompileErrors=$shaderErrors",
    "  runDir=$runDir",
    "  windowScreenshot=$screenshotPath",
    "  latestCrash=$($summary.latestCrosvmCrash)"
) -join "`n"
Set-Content -LiteralPath (Join-Path $runDir 'summary.txt') -Value $textOut -Encoding UTF8

Write-Output $textOut
if ($errorTop.Count -gt 0) {
    Write-Output '  top host errors:'
    $errorTop | ForEach-Object { Write-Output "    $_" }
}
