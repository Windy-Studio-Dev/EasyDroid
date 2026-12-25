param(
    [ValidateSet(1280,1600,1024,1920)][int]$Width = 1600,
    [ValidateSet(720,900,576,1080)][int]$Height = 900
)
$ErrorActionPreference = 'Stop'
$base = "D:\crosvm-exp\private-multires-${Width}x${Height}"
$hvc1 = Join-Path $base 'logs\hvc1.log'
$crosvmLog = Join-Path $base 'logs\crosvm.log'
if (-not (Test-Path $hvc1)) { throw "Missing logcat: $hvc1" }

$patterns = @(
    'EASYDROID GC:createDisplays got',
    "EASYDROID GC:createDisplay id=0 ${Width}x${Height}",
    'EASYDROID getDisplayAttribute field=1 cfg=0 err=0 value=',
    'EASYDROID getDisplayAttribute field=2 cfg=0 err=0 value=',
    'EASYDROID getDisplayAttribute field=3 cfg=0 err=0 value=',
    'EASYDROID D:getActiveConfig',
    'EASYDROID GC:presentDisplay called'
)
foreach ($p in $patterns) {
    $hit = Select-String -LiteralPath $hvc1 -SimpleMatch -Pattern $p | Select-Object -First 2
    if ($hit) { $hit | ForEach-Object { $_.Line } } else { "MISSING: $p" }
}

$bad = Select-String -LiteralPath $hvc1 -Pattern 'Fatal signal 11|heap corruption|BOOT TIMEOUT' | Select-Object -First 5
if ($bad) { 'NEGATIVE MARKERS:'; $bad | ForEach-Object { $_.Line } } else { 'No Fatal signal 11 / BOOT TIMEOUT lines (first 5 checked)' }

"crosvm processes: $(@(Get-Process crosvm* -ErrorAction SilentlyContinue).Count)"
"hvc1: $((Get-Item $hvc1).Length) bytes, modified $((Get-Item $hvc1).LastWriteTime)"
if (Test-Path $crosvmLog) { "crosvm.log: $((Get-Item $crosvmLog).Length) bytes" }
