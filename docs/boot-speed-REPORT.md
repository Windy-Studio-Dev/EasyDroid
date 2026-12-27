# EasyDroid 启动速度分析 + 启动脚本补丁（2026-12-27）

范围：只做日志分析 + 写补丁文件。**没有** 运行 crosvm/VM，**没有** 写任何 `vendor.img`/`system.img`，**没有** 改 `images-mini160`、`images-houdini-1280` 原件，**没有** git commit。
产出目录：`D:\crosvm-exp\boot-speed\`。

## 1. 结论（TL;DR）

- 稳态启动 ≈ **148–151 s**（`easydroid-smoke` 的 `bootSecs` = 从 crosvm 启动到串口出现 `EASYDROID dnsok=` 的墙钟时间）。
- 时间大头在 **kernel/init 静默段**（0→~70 s 才到 zygote，其中 ~31 s + ~32 s 两段 logcat 完全无输出）和 **system_server → boot_completed**（~70→130 s，~60 s，其中含 ~20 s 完全静默）。这两块是 guest 内部真正的工作，**本次补丁不动**，需另做（见 §5）。
- **可立即、确定性拿到的收益在 `easydroid-reinput.sh` 的固定 sleep 上**：稳态路径固定 sleep 合计 **15 s**（8+1+2+1+1+2），占 bootSecs 的 ~10 %。补丁把其中 3 处固定 sleep 改成有界轮询（超时上限 = 原 sleep 或略长），2 处缩短，2 个 1 s 轮询改成 0.25 s。**典型节省 ≈ 9–10 s（148–151 s → ~138–141 s），最坏不慢于现在**（每个轮询都有上限）。
- 另外发现 151 s 那次多出的 ~6 s 来自 **Lawnchair 自己崩溃两次**（`TouchInteractionService.onConfigurationChanged` NPE，见 §4），不是脚本 sleep，属不稳定源，本次不改。
- 281 s 那次是**冷镜像首启**（zygote 在 149.7 s 才出现，且 zygote 在逐类做 verification，system_server 又等 zygote 30 s）；148/151 s 是热模板稳态，不代表常态波动。

## 2. 时钟口径（重要）

guest logcat 的墙钟在启动后段比宿主快约 **18 s**（三次运行一致：dnsok 的 guest 时间 − (宿主 start + bootSecs) = 17.9 / 17.9 / 18.0 s）。起点只快 ~1.6–2.6 s，中间被 Android 校时跳了 ~16 s（151 s 日志 09:47:32.8 `SyncManager: Clock is valid now.`）。
因此：**下表一律换算为“宿主相对启动秒数”**（跳时前 −1.8 s，跳时后 −17.9 s；148 s 那次用 −1.6/−18.0）。只有相对差有意义，不要直接拿 guest 时间戳减宿主 start。

`bootSecs` 取自 `D:\EasyDroidData\reports\smoke-*.json`；`easydroid-smoke` 每 500 ms 读一次串口 tail（`crates/easydroid-smoke/src/main.rs:404-440`），到 `EASYDROID dnsok=` 即判 booted。

## 3. 里程碑时间线（宿主相对秒）

| 里程碑（日志锚点） | 148 s 稳态 | 151 s（ndk） | 281 s（冷首启） |
|---|---:|---:|---:|
| 宿主启动 crosvm（`startedAtMs`） | 0.0 | 0.0 | 0.0 |
| 首条 guest logcat（`beginning of kernel`） | 1.6 | 1.9 | 2.6 |
| 首条 `init    :`（属性加载） | 32.4 | 32.2 | 42.2 |
| `apexd` 输出（ratelimited） | 32.9 | 34.3 | 45.2 |
| `zygote64` | 69.8 | 68.7 | 152.4 |
| `system_server` | 72.2 | 70.3 | 182.5 |
| `cmd: Can't find service settings` 首次 | 71.2 | 69.1 | 87.6 |
| `EASYDROID early hidden_api_policy=0`（98/89/439 tries） | 95.2 | 92.0 | 211.2 |
| `WindowManager: ***** BOOT TIMEOUT` + `finishUserBoot took too long`（≈ `sys.boot_completed`） | 130.1 | 126.1 | 279.7* |
| `EASYDROID hidden_api_policy=0`（reinput 脚本首条日志） | 138.6 | 134.5 | 270.7* |
| `EASYDROID launcher drawn (waited Ns)` | 139.7 (0s) | 141.9 (6s) | 292.8 (0s) |
| `EASYDROID lawnchair primary OK` | 143.8 | 146.9 | 294.2 |
| `EASYDROID adbprop=… adbd=running` | 145.8 | 149.0 | 296.3 |
| `EASYDROID dnsok=1` | 146.0 | 149.2 | 299.1 |
| **`bootSecs`（宿主检测到 dnsok）** | **147.6** | **151.1** | **281.2** |

\* 281 s 那次 `hidden_api_policy=0` 反而早于 `BOOT TIMEOUT`，顺序与稳态两次不同；只影响那一行，不影响结论。

### 3.1 稳态 148 s 的耗时拆分（宿主秒）

| 阶段 | 区间 | 耗时 | 说明 |
|---|---|---:|---|
| kernel + init 第一/二阶段 | 0 → 32.4 | 32.4 s | 09:45:23→09:45:57 之间 logcat 只有 module 警告，**~31 s 静默** |
| init → zygote（apexd 激活、vold/keystore 等） | 32.4 → 69.8 | 37.4 s | apexd 输出后 **~32 s 静默**（`09:45:57.4 → 09:46:29.7`），之后 4 s 内起 zygote |
| zygote → system_server | 69.8 → 72.2 | 2.4 s | 正常 |
| system_server 启动 → early hidden_api 成功 | 72.2 → 95.2 | 23.0 s | 期间 `easydroid-early.sh` 每 ~0.28 s 调一次 `settings put`（98 次），共 27.6 s |
| early hidden → boot_completed | 95.2 → 130.1 | 34.9 s | 含 **~20 s 静默**（09:47:12→09:47:32）、`OverviewProxyService` 退避重试（4/8/16/32 s）、`contacts (user not unlocked)` 每 4 s 重试、`BOOT TIMEOUT` 强制开屏 |
| boot_completed → `hidden_api_policy=0` | 130.1 → 138.6 | 8.5 s | **`sleep 8`** + `ctl.stop vendor.ril-daemon` + `settings put`（~0.4 s） |
| → `launcher drawn` | 138.6 → 139.7 | 1.1 s | `sleep 1` + `cmd package set-home-activity` + `dumpsys window` |
| → `primary OK`（Back 序列） | 139.7 → 143.8 | 4.1 s | `sleep 2` + Back + `sleep 1` + Back + `sleep 1` + dumpsys |
| → `adbprop` | 143.8 → 145.8 | 2.0 s | `setprop ctl.restart adbd` + **`sleep 2`** + `getprop`/`netstat` |
| → `dnsok=1` | 145.8 → 146.0 | 0.2 s | `ip addr`/`ip route`/`dnsprop`/`ping -c 1` 一次成功（`dnscheck[0] rc=0`） |
| 检测延迟 | 146.0 → 147.6 | 1.6 s | 串口缓冲 + 500 ms 轮询 |

### 3.2 151 s 那次与 148 s 的差别

- 148 s：`launcher drawn (waited 0s)`，focus 检查到 Lawnchair 已是焦点（`lawnchair already focused, skip restart`）。
- 151 s：boot_completed 后 **Lawnchair 崩溃两次**（PID 1457 @09:47:53.497、PID 2355 @09:47:55.445），焦点先变成 `Application Error: app.lawnchair`，`launcher drawn` 等了 **6 s**（到 09:48:02.9 才 `isReadyForDisplay()=true`），整条 Back 序列也变成 5.0 s。这是 151 比 148 多 3.5 s 的来源。
- 崩溃栈（151 s 日志）：
  `java.lang.NullPointerException: Attempt to invoke virtual method 'boolean com.android.quickstep.RecentsAnimationDeviceState.isUserUnlocked()' on a null object reference at com.android.quickstep.TouchInteractionService.onConfigurationChanged(TouchInteractionService.java:1)`。
  是配置变更（locale/分辨率等）时 `mDeviceState` 还是 null 的 Lawnchair 12.1 alpha 已知竞态，**不是**脚本 sleep 造成；属于“需要谨慎/后续单独处理”的项。

### 3.3 281 s 冷首启的额外 ~130 s 在哪

- zygote 从稳态 69 s 变成 **152 s**：`zygote64: Verification of … took 4.4s / 2.0s …` 逐类验证（冷 dex 缓存、无 AOT 结果）；
- system_server 从 70 s 变成 **182 s**：`ZygoteProcess: Got error connecting to zygote, retrying` 等了 ~30 s（zygote 还在 preload）；
- early hidden 循环 439 次 / 123 s（稳态 89–98 次 / 25–28 s）；
- 其余阶段与稳态基本同构（early hidden → hidden_api 仍 ~59.5 s）。
- 结论：**首启/换镜像后的一次 281 s 是冷缓存，不是常态**；但说明“zygote preload/类验证”和“boot_completed 前 35 s”是最值得下一步优化的两块。

## 4. 已做的补丁（可直接套用，未写镜像）

文件都在 `D:\crosvm-exp\boot-speed\`：

| 文件 | 说明 |
|---|---|
| `easydroid-reinput.sh` | **完整新版**（从 `images-mini160/vendor.img` 只读 `debugfs -R "cat /bin/easydroid-reinput.sh"` 导出后修改，8148 B；原 7170 B）。`dash -n` 通过。 |
| `easydroid-early.sh` | 可选：`sleep 0.25` → `sleep 0.5`（同一逻辑，只把 89–98 次 `settings put` 降到约 45–50 次）。`dash -n` 通过。 |
| `zz-easydroid-reinput.rc` | 原样（887 B，无需修改；`on property:sys.boot_completed=1` + `on early-init` 分辨率两段都保留）。 |
| `apply-vendor.cmds` | debugfs 写回命令（rm / write / set_inode_field mode 0100755 / uid 0 / gid 0，两个脚本）。 |
| `apply-vendor.sh` | WSL 包装：`bash apply-vendor.sh <vendor.img 副本>`；**显式拒绝**两个在用原件路径。 |
| `work/easydroid-reinput.orig.sh`、`work/easydroid-early.orig.sh` | 从镜像导出的原文（对照/回滚）。 |

### 4.1 `easydroid-reinput.sh` 改了什么

| # | 原 | 新 | 依据 / 预期节省 |
|---|---|---|---|
| 1 | 文件开头 `sleep 8` | 有界轮询：每 0.5 s 一次 `dumpsys window \| grep -m1 mCurrentFocus`，命中 `*app.lawnchair*` 立即继续；最多 16 次（= 原 8 s 预算），超时后照旧走原来的 force-stop/start 分支 | 148 s 那次 boot_completed 09:56:35.3 → FallbackHome 09:56:37.26 释放 → Lawnchair 得焦点 ~09:56:37.3（guest 09:56:44.8 日志前 7.5 s 已就绪）。**预计 −6 s（典型）**；无焦点时最坏与原来一样 8 s |
| 2 | locale 日志后的 `sleep 1` | `sleep 0.2` | 后面只是 `cmd package set-home-activity` + `dumpsys window`，服务早已就绪。**−0.8 s** |
| 3 | focus 等待循环 `30 × sleep 1` | `120 × sleep 0.25`（仍 30 s 上限） | 只在需要等待时生效（151 s 那次 waited 0 s）。最多 **−0.75 s** |
| 4 | `isReadyForDisplay` 循环 `30 × sleep 1` | `120 × sleep 0.25`（仍 30 s 上限） | 151 s 那次 waited 6 s（Lawnchair 崩溃重拉），轮询变密可提前发现。最多 **−0.75 s** |
| 5 | 两次 Back 之间的 `sleep 1`、Back 后 `sleep 1` | 各 `sleep 0.3` | 保留 `launcher drawn` 后 `sleep 2`（等 Compose 警告 sheet 出现）不动。**−1.4 s** |
| 6 | `setprop ctl.restart adbd` 后 `sleep 2` | 轮询 `getprop init.svc.adbd` == running **且** `netstat -tln \| grep ':5555 '`，每 0.25 s，最多 24 次（6 s） | adbd 一监听就继续；**预计 −1.5～1.8 s**（上限 6 s，比原 2 s 宽松，不会更早误判） |

**合计（148 s 稳态）**：8→~2（−6.0）+ 0.8 + 1.4 + ~1.5 ≈ **−9.7 s**（保守说 **9–10 s**）。151 s 那次同理，另加轮询变密最多 0.75 s。**新预期：~138–141 s**（148/151 → 138–141）。

未改动（保持原样）：`setprop ctl.stop vendor.ril-daemon`、`cmd package set-home-activity`、`dumpsys window` 的调用次数（focus 轮询会多几次 dumpsys，但每次 ~50–100 ms 且只在 1–2 s 内）、eth0 存在循环、DHCP 循环、`ping -c 1 -W 3` 的 `dnscheck`（稳态第一次就 rc=0，没有等待）。

### 4.2 可选：`easydroid-early.sh`（收益不确定，风险低）

`easydroid-early.sh` 从 `on boot` 起在 `settings` 服务就绪前每 0.25 s 调一次 `settings put global hidden_api_policy 0`：148 s 那次 **98 次 / 27.6 s**、151 s 那次 89 次 / 24.7 s、281 s 那次 439 次 / 123 s。日志显示每轮只花 ~27 ms（`cmd` 是 native 二进制，不是 Java 进程），所以**墙钟收益估计只有 0–2 s**；改成 `sleep 0.5` 可把 fork/exec 次数减半，且最多只晚 0.25 s 置位（Lawnchair 在 ~50 s 后才启动，有充足余量）。**建议先只上 reinput 补丁测一次，再决定是否叠加这条。**

### 4.3 写回 vendor.img（由 lead / 人工在**副本**上执行；我没有执行）

在 WSL 里（`debugfs` 来自 e2fsprogs）：

```bash
# 1) 先复制一份，别动原件
cp /mnt/d/crosvm-exp/images-mini160/vendor.img /mnt/d/crosvm-exp/boot-speed/vendor.test.img
# 2) 套用（脚本会拒绝 images-mini160/vendor.img 与 images-houdini-1280/vendor.img 原路径）
bash /mnt/d/crosvm-exp/boot-speed/apply-vendor.sh /mnt/d/crosvm-exp/boot-speed/vendor.test.img
# 3) 只读校验
debugfs -R "stat /bin/easydroid-reinput.sh" /mnt/d/crosvm-exp/boot-speed/vendor.test.img
debugfs -R "cat /bin/easydroid-reinput.sh"  /mnt/d/crosvm-exp/boot-speed/vendor.test.img | head -30
```

**已实测**：把 `images-mini160\vendor.img` 复制到 `D:\crosvm-exp\boot-speed\vendor.test.img`（副本），执行 `apply-vendor.sh` 后 `stat` 显示 inode 693 mode 0755 uid/gid 0 size 8148、`cat` 的 md5 与 `easydroid-reinput.sh` 一致（`17986aa3…`）；`easydroid-early.sh` inode 695 mode 0755 size 372 md5 一致（`caf192d7…`）。测试副本已删除。**原件未写。**

等价的手工命令（`apply-vendor.cmds` 的内容）：

```
rm /bin/easydroid-reinput.sh
write /mnt/d/crosvm-exp/boot-speed/easydroid-reinput.sh /bin/easydroid-reinput.sh
set_inode_field /bin/easydroid-reinput.sh mode 0100755
set_inode_field /bin/easydroid-reinput.sh uid 0
set_inode_field /bin/easydroid-reinput.sh gid 0
rm /bin/easydroid-early.sh
write /mnt/d/crosvm-exp/boot-speed/easydroid-early.sh /bin/easydroid-early.sh
set_inode_field /bin/easydroid-early.sh mode 0100755
set_inode_field /bin/easydroid-early.sh uid 0
set_inode_field /bin/easydroid-early.sh gid 0
```

即 `debugfs -w -f /mnt/d/crosvm-exp/boot-speed/apply-vendor.cmds <vendor.img 副本>`。
（`.cmds` 里的 `write` 源路径是 `/mnt/d/crosvm-exp/boot-speed/...`，所以要在 WSL 里、且文件保持在这个目录。若换目录，用 `sed -i` 替换前缀。）
原 `scripts/inject-easydroid-reinput.cmds` 里的 `sif` 就是 `set_inode_field` 的缩写，写法等价。

## 5. 需要谨慎 / 收益不确定的（没有做，供下一步）

| 项 | 观察 | 预期 | 风险 / 建议 |
|---|---|---|---|
| kernel/init 两段静默（0→32 s、34→70 s） | logcat 里完全无输出；只有 `apexd: N output lines suppressed due to ratelimiting`。可能是 init 第一阶段（fs mount/SELinux）、apexd 激活、keystore2 等 | 最大头（~68 s 到 zygote） | **需另取证据**：`dmesg`（`log_buf_len` 不够会丢）、init 的 `androidboot.…` 调试、或给 init 加 `log.tag`。别盲改 |
| boot_completed 前 ~20 s 静默（09:47:12→09:47:32） | 之后 `SyncManager: Clock is valid now.`，`OverviewProxyService` 退避到 32 s，contacts 每 4 s 报 `user not unlocked` | 35 s 段里的大头 | 疑似 `finishUserBoot` 等 user unlock / time detector。可看 `dumpsys activity`/`logcat -b events` 的 `am_user_state_changed`、`time_detector`；关掉自动校时/联网校时是**有功能代价**的选项，谨慎 |
| `BOOT TIMEOUT: forcing display enabled` | 148/151 s 都出现；没有 bootanim 日志（已关） | 若超时是固定 60 s，可提前“假装开机动画完成” | 要确认触发源（WMS `BOOT_TIMEOUT` 消息）；改 `debug.sf.nobootanimation` 之类不一定生效，风险中 |
| Lawnchair `TouchInteractionService.onConfigurationChanged` NPE（151 s 那两次） | 崩溃→Application Error 窗口→`launcher drawn` 等 6 s；是 151 比 148 慢 3.5 s 的原因 | 修好可省 0–6 s，**但不确定** | 属 Lawnchair 12.1 alpha 代码（`mDeviceState == null`），可在系统层避免在启动窗口内触发 configuration change（例如 locale 设置时机）；需单独验证，别在本次硬改 |
| `easydroid-early.sh` 循环（§4.2） | 89–98 次 `settings put`（~27 ms/次） | 0–2 s | 低风险；可选 |
| 关 `dex2oat`/`odrefresh`/`BackgroundDexOptService` | 稳态日志中 148/151 s 没有 dex2oat 运行（`odrefresh` 只在 09:46:31 一行）；281 s 那次有 zygote verification | 稳态≈0 | 不用动；`odrefresh`/首次 dexopt 只影响首启 |
| radio/rild 重试 | `Waited one second for android.hardware.radio@1.6::IRadio/slot1` 19 次、`ctl.interface_start … radio@1.6` 约 38 条（持续到 09:47:55 之后） | 不确定（~0–2 s） | 脚本已在 boot_completed 后 `ctl.stop vendor.ril-daemon`；更早停需改 init rc（`on early-init`/`on boot` 里 stop 或 `disabled`），有 modem 相关副作用风险，建议单测 |
| 宿主 `confirm_still_running` 固定等 7 s（`commands.rs:2487`，crosvm 分支） | 只影响 UI“启动中”状态的返回时间，**不影响 bootSecs**（VM 已在跑） | 0（对 bootSecs） | 可改为“进程死了立刻返回 + 存活 1–2 s 即返回”，属体感优化；本次未动 |
| 宿主 `thread::sleep(1200ms)`（`commands.rs:2165`） | 启动后固定等 1.2 s 再查进程 | 0（对 bootSecs） | 同上，可改为轮询 |
| 内存/CPU：`-m 4096 -c 4`（dry-run） | 4 vCPU；宿主有 4 核时 crosvm 的 vCPU 线程会争用 | 未知 | 需要实测；不在本次范围 |

## 6. 验证方法

1. 在**副本**上套用 §4.3（别碰 `images-mini160`/`images-houdini-1280` 原件；`images-houdini-1280` 正在被 arm-bridge 改，尤其别碰）。
2. 用该副本的配置跑：`easydroid-smoke --timeout 420`（`target\release\easydroid-smoke.exe`，`--dry-run` 可先看启动命令）。记录 JSON 的 `bootSecs`。
3. 对比 148.0 s / 151.1 s 基线；预期 **~138–141 s**。至少跑 2 次（热模板）取中位数，避开首次冷缓存（会像 281 s 那次）。
4. 在 `D:\EasyDroidData\instances\<新实例>\serial-logcat.log` 里核对这些行仍然出现且顺序正确：
   - `EASYDROID early hidden_api_policy=0 after N tries`
   - `EASYDROID hidden_api_policy=0` / `locale=…`
   - `EASYDROID lawnchair already focused, skip restart` 或 `lawnchair restart rc=…`
   - `EASYDROID focus_after_start=… (waited Ns)` → `EASYDROID launcher drawn (waited Ns)` → `EASYDROID lawnchair primary OK`
   - `EASYDROID netdevs=…` / `adbprop=… adbd=running` / `adbtcp=…:5555 …LISTEN` / `net addr=… inet 10.0.2.4` / `net route=…` / `dnsok=1`
   - 以及报告 JSON 的 `boot_completed`、`launcher_focus`、`adb_devices` 仍 pass。
5. 回滚：把 `work/easydroid-reinput.orig.sh`、`work/easydroid-early.orig.sh` 按同一套 `apply-vendor.cmds`（改源路径）写回即可。

## 7. 数据来源

- `D:\EasyDroidData\reports\smoke-1798335273496.json`（281.24 s）、`smoke-1798335921291.json`（151.11 s）、`smoke-1798336445542.json`（147.61 s）；另有两次未到 dnsok 就退出的报告（`smoke-1798336611769.json` 140.1 s、`smoke-1798338479321.json` 183.5 s）未计入。
- `D:\EasyDroidData\instances\smoke-1798335273410\serial-logcat.log`（281 s）、`smoke-1798335921201\serial-logcat.log`（151 s）、`smoke-1798336445442\serial-logcat.log`（148 s）。
- `D:\crosvm-exp\images-mini160\vendor.img` 只读导出：`/bin/easydroid-reinput.sh`（7170 B，mode 100755）、`/bin/easydroid-early.sh`（373 B，mode 100755）、`/etc/init/zz-easydroid-reinput.rc`（887 B，mode 100644）。
- 代码：`crates/easydroid-smoke/src/main.rs:404-440`（bootSecs 定义：等 `EASYDROID dnsok=`，500 ms 轮询）、`apps/desktop/src-tauri/src/commands.rs:2165, 2487`（宿主固定等待）。
- 分析脚本：`D:\crosvm-exp\boot-speed\work\anchors.ps1`、`timeline.ps1`、`analyze-log.ps1`、`verify.sh`。
