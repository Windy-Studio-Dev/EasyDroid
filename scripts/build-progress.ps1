# EasyDroid AOSP 12 编译进度
#
# 在 Windows 里直接运行，不用先手动进 WSL：
#
#     .\scripts\build-progress.ps1
#     .\scripts\build-progress.ps1 -Watch              # 每 15 秒刷新
#     .\scripts\build-progress.ps1 -Watch -Interval 30
#     .\scripts\build-progress.ps1 -Json               # 给脚本用
#
# 实际的读取逻辑在 scripts/build-progress.py（在 WSL 里跑，因为 ninja 日志、
# /proc、ps 都在 Linux 那边）。这个包装只负责把参数翻译过去。
#
# 只读脚本：不碰 out/，不碰 .ninja_fifo（读它会把 [NN%] 事件从构建自己的
# frontend 里偷走），随时可以跑，跑多少次都不影响编译。
#
# 如果提示"禁止运行脚本"，用 .cmd 入口，或者：
#     powershell -ExecutionPolicy Bypass -File .\scripts\build-progress.ps1

[CmdletBinding()]
param(
    [switch]$Watch,
    [int]$Interval = 15,
    [switch]$Json,
    [string]$Distro = "Ubuntu"
)

$ErrorActionPreference = "Stop"

# 把 Windows 路径翻成 WSL 路径：D:\easydroid\x -> /mnt/d/easydroid/x
function ConvertTo-WslPath {
    param([Parameter(Mandatory)][string]$WindowsPath)

    $full = [System.IO.Path]::GetFullPath($WindowsPath)
    if ($full.Length -lt 3 -or $full[1] -ne ':') {
        throw "不是本地盘符路径: $WindowsPath"
    }
    $drive = $full.Substring(0, 1).ToLowerInvariant()
    # Substring(2) 从 ":" 之后开始，形如 "\easydroid\x"；反斜杠统一成斜杠。
    $rest = $full.Substring(2).Replace('\', '/')
    if (-not $rest.StartsWith('/')) { $rest = '/' + $rest }
    return "/mnt/$drive$rest"
}

$scriptPath = Join-Path $PSScriptRoot "build-progress.py"
if (-not (Test-Path -LiteralPath $scriptPath)) {
    Write-Error "找不到 $scriptPath"
    exit 1
}

$wslScript = ConvertTo-WslPath $scriptPath
# 构建日志在仓库根的 .tools/ 下，不在 scripts/ 里。
$wslLogDir = ConvertTo-WslPath (Split-Path -Parent $PSScriptRoot)
$wslLogDir += "/.tools"

$pyArgs = @()
if ($Json) { $pyArgs += "--json" }
if ($Watch) { $pyArgs += @("--watch", $Interval) }

# 单引号包住路径，避免 bash 把空格或 $ 当成语法。
$inner = "EASYDROID_LOG_DIR='$wslLogDir' PYTHONIOENCODING=utf-8 LC_ALL=C.UTF-8 " +
         "python3 '$wslScript'"
if ($pyArgs.Count) { $inner += " " + ($pyArgs -join " ") }

# PowerShell 5.1 按控制台代码页解码子进程输出，UTF-8 的中文会被拆成乱码。
# 先切到 UTF-8 代码页，再改 OutputEncoding；两者都可能因为宿主环境失败，
# 所以单独兜住，不让编码问题挡住进度显示。
$prevEnc = $null
try {
    $prevEnc = [Console]::OutputEncoding
    & chcp.com 65001 > $null 2>&1
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
}
catch {
    # 非交互宿主（比如被别的程序调用）不允许改控制台编码，忽略即可：
    # 进度条和数字都是 ASCII，只有中文路径会受影响。
}

try {
    & wsl -d $Distro -e bash -lc $inner
    exit $LASTEXITCODE
}
finally {
    if ($null -ne $prevEnc) {
        try { [Console]::OutputEncoding = $prevEnc } catch { }
    }
}
