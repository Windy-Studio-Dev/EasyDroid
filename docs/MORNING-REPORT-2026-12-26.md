# EasyDroid 通宵后端进展报告（2026-12-26 早 8 点前）

> 这一晚（12-26 01:00 → 03:45）在用户睡觉期间继续后端工作。没有发 release / tag / 安装包（用户明确说先别发 alpha 0.2.0）。

## 今晚的新成果（有证据）

### 1. 低内存 3072 + 硬件 Vulkan：能到桌面，连续 3 次 0 SEGV
- 之前 4096 的硬件 Vulkan 有 8 次 guest `RenderThread` `SEGV_ACCERR`（settings×6/systemui/lawnchair）。
- 3072 跑了 3 次：
  - run `20261226-014106`（start 01:41）→ 01:44:02 `Displayed app.lawnchair`，01:44:16 `EASYDROID focus=...app.lawnchair`、`lawnchair primary OK`；跑到 02:54（73 分钟）仍活，**0 次 Fatal signal 11**。
  - 第 2 次（start 02:55）→ 02:57:54 Launcher、02:58:03 focus；**0 Fatal signal 11**。
  - 第 3 次（run `20261226-033200`，net 测试）→ **0 Fatal signal 11**、ping 8.8.8.8 成功。
- 三次的 FATAL EXCEPTION=1~2、Fatal signal 6=3~6（traceur/nfc/packageinstaller 的基线 SIGABRT）仍在，但不是 RenderThread SEGV。
- 依据：`D:\crosvm-exp\memtest-lowmem\3072vk\logs\hvc1.log`、`run1-...` 归档；`memtest-lowmem\REPORT-lowmem.md`（旧 2048 数据）。
- **代码改动**：`crates/easydroid-core/src/config.rs` 的 `AppConfig::default().ram_mb` 4096 → **3072**（commit `d8ee8e2`，cargo test 50 passed）；本机 `D:\EasyDroidData\config.json` 的 ramMb 也改为 3072。
- 备注：4096 下 SEGV 的根因（ASG ring 边界 memmove，`len 0x3000`）未真正修复，只是 3072 的内存布局下不复现（3 次样本）。如果以后还看到 SEGV，要回到这条线索。

### 2. 网络：guest eth0 + IP + 默认路由 + 策略路由 + ping 8.8.8.8 成功
- 根因链（之前）：initramfs 缺 virtio_net.ko → 补模块后触发 crosvm vhost-user-net bug（`workers.get(idx).is_some()` 恒真 → WorkerNotFound）→ netfix 修成 `is_some_and(|w| w.is_some())`。
- 今晚最终组合（**net-vulkan-3072**）：
  - crosvm = `D:\crosvm-exp\net-work\bin\crosvm.exe`（netfix v2，SHA256 B42219…，已复制为 artifact crosvm.exe）
  - ramfs = `D:\crosvm-exp\net-work\mini-init-ramfs.img`（3,588,000，含 `virtio_net.ko`/`net_failover.ko`/`failover.ko`，已复制为 `D:\crosvm-exp\mini-init-ramfs.img`）
  - 共享 images-mini160/vendor.img 的 `/bin/easydroid-reinput.sh` 已加：
    - `ip link set eth0 up`、`ip addr add 10.0.2.15/24 dev eth0`
    - `ip route replace default via 10.0.2.2 dev eth0 onlink`
    - **`ip rule add pref 100 from all lookup main`** ← 关键！Android policy routing 默认不走 main 表
    - ping 10.0.2.2 / 8.8.8.8 的日志
    - adb tcp 端口：`service.adb.tcp.port 5555` / `persist.adb.tcp.port 5555` + `setprop ctl.restart adbd`
  - 证据（run `20261226-031440` hvc1）：
    - `EASYDROID netdevs=... eth0 ...`
    - `EASYDROID net addr=... inet 10.0.2.15/24 ... UP`
    - `EASYDROID route2: default via 10.0.2.2 dev eth0 onlink`
    - `EASYDROID pinggw2: 1 packets transmitted, 1 received, 0% packet loss, 3.142 ms`
    - `EASYDROID ping88882: 64 bytes from 8.8.8.8: icmp_seq=1 ttl=255 time=59.6 ms`
  - 之后第 3 次（run `20261226-033200`）复现 ping 8.8.8.8 成功，且 0 Fatal signal 11。
- **DNS 未通**：`getprop net.dns1=10.0.2.3`，但 `ping www.baidu.com` → `unknown host`；`ndc resolver setnetdns` 返回 `500 0 Command not recognized`（Android 12 移除了 ndc resolver 命令）。需要走 ConnectivityService / DnsResolver 的 Binder（复杂），或接受 IP 层可用、DNS 待解决。
- **adb 仍 offline**：hostfwd 在监听（netstat `127.0.0.1:5555 LISTENING`），guest 里 `adbprop=5555 persist=5555` 已设，但 `adb connect` 仍 `offline`（adbd 没有在 TCP 监听或权限问题），未解决。
- **app 集成**：artifact crosvm.exe 现在是 netfix v2（B42219…，备份 `crosvm.exe.bak-before-netfix-0126`）；共享 ramfs 换成带 virtio_net 的（备份 `mini-init-ramfs.img.bak-before-net-0126`）。app 默认配置（3072 内存、硬件 Vulkan、artifact crosvm、共享 images）即这套组合。

### 3. 其他新发现/教训
- **`wm size 1600x900` 会触发 gfxstream/crosvm heap corruption**：先改 `--gpu displays=windowed[1600,900]` 的 run 231s 崩 ntdll 0xc0000374；随后只把 `wm size 1600x900` 加到 boot 脚本（GPU 仍 1280）也 114s 崩 ntdll 0xc0000374。→ 多分辨率不是简单 `wm size` 能做的；vendor.img 已还原（`.bak-before-wmsize-0126`）。多分辨率仍**未解决**。
- **硬件 Vulkan RenderThread SEGV 的完整 backtrace**（run 184548）：`#00 libc.so memmove+381`，`#01 /dev/dri/renderD128`；寄存器 `rdx=0x3000`（长度）、`rbp=0x3000`，fault addr `0x78a6ec2a3000` 页边界 → 12288 字节（ASG ring storage）边界 memmove。暂未修。
- **D3D11 + wsi=vk**：0 SEGV 但 present 22 次后停 → `ANR in com.android.systemui` → `BOOT TIMEOUT`；watchdog 栈 `HardwareRenderer.nSetStopped ← ViewRootImpl.draw ← Choreographer.doFrame`；host `FrameBuffer::postImpl cb=2` 后停。`-c 8`、`androidboot.debug.sf.nobootanimation=1` 都无效。未解决。
- **开机动画**：原 `bootanim-loop.zip` 的 28 张 PNG 变成 14 字节空占位（所以全黑）；已用原帧重建 `bootanim-loop2.zip`（1,857,420B，total 1,854,394，sample PNG 24,744，desc p 0 0 part0）写入 product.img（备份 product.img.bak-bootanim-brokenloop）。但用户仍说没看到动画；之后 logcat info 显示 bootanimation pid 454 在 +77s 访问 zip（permissive AVC audit），没有进一步确认。未解决。
- **声音**：5.10 内核源码无 virtio-snd；6.1 回移可编但新内核启动极慢；已回档旧内核（audio-work 归档）。未解决。

## 现在的默认状态（重要）

- **默认 RAM = 3072 MiB**（config.rs d8ee8e2 + D:\EasyDroidData\config.json）。
- **默认渲染器 = 硬件 Vulkan**（0bed25a；app 的 `renderer: "angle"` 现在等价硬件 Vulkan）。
- **crosvm = artifact 里的 netfix v2**（B42219…，2026-12-25 20:27:17，26410496B）。
- **ramfs = 带 virtio_net 的 3,588,000B 版本**。
- **images-mini160/vendor.img = 含 network route/ip rule/adb tcp 的 boot 脚本**（备份见 `vendor.img.bak-before-wmsize-0126` / 更早的 `vendor.img.bak-before-locale` 等）。
- **未发 release、未打 tag**（用户说先别发 alpha 0.2.0）。`0.2.0-alpha` 只是源码版本号（79e45e3）。
- 仓库 main HEAD：`c866cf9`（之后可能还有 docs 提交）；`origin/main` 落后若干 docs 提交（未 push）。
- 无 crosvm 在跑（crosvm*=0）。

## 仍然没解决的（按优先级）

1. **DNS**（域名解析）—— IP 层已通；`ndc resolver` 不可用；需要走 ConnectivityService/DnsResolver Binder 或其它办法。
2. **adb offline** —— hostfwd 有监听，guest adbd 未在 TCP 监听；可试其它 adbd 启动方式。
3. **多分辨率** —— wm size 触发 heap corruption；`--gpu displays=1600` 也不改 HWC 配置（getDisplayAttribute 仍 1280/720）；未解。
4. **硬件 Vulkan 稳定性根因** —— 3072 下 3 次 0 SEGV，但 ASG ring 边界 memmove 的根因未修（4096 下 8 次 SEGV）。
5. **D3D11 + wsi=vk 的 present 卡死**（未解）。
6. **声音**（内核无 virtio-snd）、**开机动画**（修 zip 后仍无画面）、**缩放/letterbox**。
7. **最终安装器** 未打；alpha 0.2.0 未发（按用户要求）。

## 关键文件 / 命令

- 报告：`docs/HANDOFF-2026-12-25.md`（22:40 状态），`docs/devlog-2026-12-25.md`（含 12-26 凌晨补充）。
- 成功网络配置脚本：`D:\crosvm-exp\net-vulkan-3072\run.ps1`（= run_mini_vulkan_hw.ps1 改 crosvm→net-work\bin、ramfs→net-work、3072、PATH 加 net-work\bin）。
- 3072 测试：`D:\crosvm-exp\memtest-lowmem\start-slot.ps1 -Tag 3072vk -RamMb 3072 -HwVulkan -Logcat '*:i'`，日志 `memtest-lowmem\3072vk\logs\hvc1.log`（每次归档为 `runN-logs`）。
- 网络日志：`D:\crosvm-exp\runs\20261226-031440\logs\serial-hvc1-*.log`（ping 成功）。
- 硬件 Vulkan 成功证据：`D:\crosvm-exp\hardware-vulkan-lawnchair.png`（run 184548）。
- 备份：`images-mini160.bak-20261225`、`artifacts\android12-crosvm-2026-12-19.bak-20261225`、`vendor.img.bak-before-wmsize-0126`、`crosvm.exe.bak-before-netfix-0126`、`mini-init-ramfs.img.bak-before-net-0126`。
- 注意：检查 crosvm 进程用 `Get-Process | Where-Object ProcessName -like 'crosvm*'`；不要开 adb server（之前它会打死 slirp；现在网络通了仍未知）。
- 常用：`pwsh -File D:\easydroid\scripts\run-crosvm-diagnose.ps1 -RunScript <run.ps1> -BootTimeoutSec 300 -WaitAfterBootSec 10 -Screenshot`
