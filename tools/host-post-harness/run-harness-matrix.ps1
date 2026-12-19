# EasyDroid host-only gfxstream post harness.
# Runs a small matrix of post sub-steps and ANGLE platforms and reports exit
# codes. A crash is 0xC0000005 (-1073741819 on Windows PowerShell).
param(
    [string]$Exe = 'D:\gfxstream-upstream\build\easydroid_post_harness.exe',
    [string]$OutDir = 'D:\crosvm-exp\harness-matrix',
    [int]$Frames = 3,
    [string[]]$Modes = @('skip', 'swap_only', 'clear_swap', 'probe_triangle', 'draw_no_swap', 'full'),
    [string[]]$Platforms = @('d3d11', 'd3d9', 'swiftshader')
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Exe)) { throw "harness not found: $Exe (build gfxstream first)" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$angleDir = 'D:\Android\Sdk\emulator\lib64'
$env:PATH = "D:\gfxstream-upstream\out;$angleDir;$angleDir\gles_angle;$angleDir\gles_swiftshader;$angleDir\vulkan;$env:PATH"
$env:VK_ICD_FILENAMES = ''
Remove-Item Env:EASYDROID_SKIP_POST,Env:EASYDROID_POST_TEST_TEXTURE,Env:EASYDROID_SKIP_RESIZE -ErrorAction SilentlyContinue
Remove-Item Env:EASYDROID_HARNESS_DRAW -ErrorAction SilentlyContinue

$rows = @()
foreach ($platform in $Platforms) {
    if ($platform -eq 'default') { Remove-Item Env:ANGLE_DEFAULT_PLATFORM -ErrorAction SilentlyContinue }
    else { $env:ANGLE_DEFAULT_PLATFORM = $platform }
    foreach ($mode in $Modes) {
        $env:EASYDROID_POST_MODE = $mode
        $safePlatform = $platform -replace '[^A-Za-z0-9_.-]', '_'
        $safeMode = $mode -replace '[^A-Za-z0-9_.-]', '_'
        $log = Join-Path $OutDir ("{0}__{1}.log" -f $safePlatform, $safeMode)
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        & $Exe $Frames *> $log
        $code = $LASTEXITCODE
        $sw.Stop()
        $result = if ($code -eq 0) { 'ok' } elseif ($code -eq -1073741819) { 'CRASH(0xC0000005)' } else { "exit=$code" }
        $rows += [pscustomobject]@{
            Platform = $platform
            Mode = $mode
            Result = $result
            Exit = $code
            Sec = [math]::Round($sw.Elapsed.TotalSeconds, 1)
            Log = $log
        }
    }
}
Remove-Item Env:ANGLE_DEFAULT_PLATFORM,Env:EASYDROID_POST_MODE -ErrorAction SilentlyContinue

Write-Output '=== EasyDroid post harness matrix ==='
$rows | Format-Table Platform, Mode, Result, Sec -AutoSize
Write-Output ''
Write-Output 'Expected pattern seen on 2026-12-19:'
Write-Output '  skip/swap_only/clear_swap -> ok on all platforms'
Write-Output '  probe_triangle/draw_no_swap/full -> CRASH on d3d11 & d3d9, ok on swiftshader'
Write-Output "Logs: $OutDir"
