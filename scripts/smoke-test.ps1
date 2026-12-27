# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# EasyDroid 冒烟测试入口。
#
# 用法（在仓库根目录）：
#   .\scripts\smoke-test.ps1                 # 启动 crosvm 并跑完 20+ 项检查
#   .\scripts\smoke-test.ps1 -SoakSec 120    # 开机后继续观察 120 秒（内核稳定性）
#   .\scripts\smoke-test.ps1 -Apk D:\x.apk   # 额外安装并启动一个 APK
#   .\scripts\smoke-test.ps1 -DryRun         # 只打印启动命令，不真的启动
#
# 退出码：0 全部通过；1 有失败项；2 环境问题（找不到 crosvm/镜像/adb，或已有 crosvm 在跑）。
# 报告写到数据目录的 reports\smoke-<时间戳>.json。
param(
    [int]$TimeoutSec = 420,
    [int]$SoakSec = 0,
    [string]$Apk = '',
    [string]$Crosvm = '',
    [string]$Report = '',
    [switch]$NoBuild,
    [switch]$DryRun,
    [switch]$Keep,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

if (-not $NoBuild) {
    Push-Location $root
    try {
        cargo build --release -p easydroid-smoke --offline
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally { Pop-Location }
}

$exe = Join-Path $root 'target\release\easydroid-smoke.exe'
if (-not (Test-Path $exe)) { throw "smoke binary not found: $exe (build with: cargo build --release -p easydroid-smoke)" }

$smokeArgs = @('--timeout', "$TimeoutSec", '--soak', "$SoakSec")
if ($Apk) { $smokeArgs += @('--apk', $Apk) }
if ($Crosvm) { $smokeArgs += @('--crosvm', $Crosvm) }
if ($Report) { $smokeArgs += @('--report', $Report) }
if ($DryRun) { $smokeArgs += '--dry-run' }
if ($Keep) { $smokeArgs += '--keep' }
if ($Force) { $smokeArgs += '--force' }

& $exe @smokeArgs
exit $LASTEXITCODE
