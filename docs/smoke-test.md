# 冒烟测试（easydroid-smoke）

`crates/easydroid-smoke` 是一个自动化冒烟测试：用**和桌面 App 完全相同的**
`build_crosvm_launch_spec` 启动 crosvm，等开机，然后通过 adb 做一轮 UI / 输入 / 崩溃 /
内核健康检查，最后写一份 JSON 报告。它不依赖 Tauri 窗口，可以在命令行里反复跑。

## 用法

```powershell
# 在仓库根目录
.\scripts\smoke-test.ps1                  # 默认 420 秒开机超时，不 soak
.\scripts\smoke-test.ps1 -SoakSec 120     # 开机后继续采样 120 秒（内核 / 稳定性）
.\scripts\smoke-test.ps1 -Apk D:\x.apk    # 额外 adb install 并启动一个 APK
.\scripts\smoke-test.ps1 -DryRun          # 只打印启动命令（不启动）
.\scripts\smoke-test.ps1 -NoBuild         # 不重新 cargo build

# 也可以直接跑二进制
target\release\easydroid-smoke.exe --timeout 420 --soak 60
target\release\easydroid-smoke.exe --help
```

退出码：`0` 全部通过；`1` 有失败项；`2` 环境问题（没找到 crosvm / 镜像目录 / adb，或者
已有 crosvm 在跑——用 `--force` 忽略）。报告默认写到
`<data>\reports\smoke-<startedAtMs>.json`，也可以用 `--report <path>` 指定。

## 检查项（跑到哪一项就按当时状态判）

| 名字 | 判据 |
|---|---|
| `boot_markers` | 串口 logcat 里出现 `EASYDROID dnsok=`（boot 脚本的最后一个里程碑），并记录耗时 |
| `boot_completed` | `getprop sys.boot_completed` == `1` |
| `adb_devices` | `adb devices` 里该 serial 的状态是 `device` |
| `launcher_focus` | `dumpsys window` 的 `mCurrentFocus` 含 `lawnchair` |
| `package_manager` | `pm list packages` ≥ 20 个包 |
| `screen_awake` | `dumpsys power` 含 `mWakefulness=Awake` |
| `settings_roundtrip` | `am start -W -a android.settings.SETTINGS` → 焦点在 `com.android.settings` → `input keyevent KEYCODE_BACK` → 回到 lawnchair |
| `home_key` | `input keyevent KEYCODE_HOME` → 焦点 lawnchair |
| `crash_buffer_clean` | `logcat -b crash -d` 里 0 条 `FATAL EXCEPTION` / `Fatal signal` |
| `tombstones_zero` | `su 0 ls /data/tombstones` 里 0 个 tombstone |
| `kernel_dmesg_clean` | `su 0 dmesg` 里 0 条 Kernel panic / Oops / BUG / soft lockup / RCU stall |
| `crosvm_alive` | 此时 crosvm 进程还活着 |
| `host_device_lost` | crosvm stderr 里 0 条 `device lost` |
| `apk_install` / `apk_launch` / `apk_no_crash` | 只有传了 `--apk` 才跑 |
| `soak_alive` / `soak_no_new_crashes` / `soak_kernel_clean` | 只有 `--soak N` 才跑：每 10 秒重采样 tombstone/crash/dmesg |

## 它怎么启动

与 App 相同的路径：

1. `AppPaths::discover()`（或 `--data-dir`）找数据根，读 `config.json`；
2. 按 App 的规则 clamp `ramMb`（`crosvm_memory_mb_for_host(host_physical_memory_mb())`）；
3. `crosvm_binary()` 找 crosvm（`--crosvm` 可覆盖）；
4. `crosvm_images_dir()` 找镜像目录（`EASYDROID_CROSVM_IMAGES` → `D:\crosvm-exp\images-mini160` → 配置目录）；
5. `build_crosvm_launch_spec(config, paths, program, "smoke-<ts>")` → `EmulatorProcess::start(spec)`。

所以它测的是 App 真实的参数、真实的镜像，而不是另一套脚本。`--dry-run` 会把这条
命令行打印出来，方便比对。

## 已知的坑（测试本身）

- 会写 `<data>\instances\smoke-<ts>\`（crosvm 日志）和 `<data>\reports\smoke-*.json`。
- 结束时默认 `taskkill /T /F` 整个 crosvm 进程树（与 App 的 `EmulatorProcess::stop` 一样），
  `--keep` 可以留着进程。
- 用 `su 0` 读 `/data/tombstones` 和 `dmesg`；没 root 时这几项会报错并被记成失败。
- `soak` 只是采样 adb-visible 的计数器，不会主动制造负载（要压测请另外跑 app 操作）。
- 不能和 App 同时在跑：单 VM 槽位，先关 App 或 `--force`。

## 和 cargo test 的关系

`cargo test --workspace --offline` 仍是纯单元测试（不启动 VM）。
本工具才是「启动真 VM」的一层，需要 Windows + WHPX + 镜像。

SPDX-License-Identifier: GPL-3.0-or-later
