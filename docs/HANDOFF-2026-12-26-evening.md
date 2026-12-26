# EasyDroid 后端交接（2026-12-26 傍晚 17:30）

> 上午见 `docs/HANDOFF-2026-12-26.md`，下午 13:10 见 `docs/HANDOFF-2026-12-26-pm.md`。
> 本节记录 15:40–17:30 的进展。所有 VM 证据在 `D:\crosvm-exp\lead\runs\`。

## 0. 一句话状态

- **host 崩溃**：已由 `EASYDROID_POST_MODE=blit`（commit 225afa6）+ Y-flip DLL 解决（下午 F 组 host 0/6）。
- **guest RenderThread SEGV（“莫名其妙的系统崩溃”）根因已找到并修**：不是 ASG ring，是 guest
  `libGLESv2_enc.so` 的 `glTexSubImage2D_enc` 源像素**读越界**（UNPACK_ROW_LENGTH 下的 glyph atlas
  子矩形）。已重编该 .so 并打进 `images-mini160\vendor.img`。**asgfix-1280 run：S11=0**（600s，含用户点开
  Settings/彩蛋页）。证据：`D:\crosvm-exp\asgring\REPORT-20261226-pm.md`。
- **SystemUI 的 Java 崩溃（第二个崩溃）已修 + 首次上机验证通过**（18:36）：
  `AssistManager.<init>` 在 `AsyncTask` 线程 new Handler → `Looper.prepare()` 异常，栈经
  `StatusBar.lambda$startActivityDismissingKeyguard$20`。根因是 AOSP 12 r34 缺上游 12L 修复
  c1858ca（`@Main Handler` 注入，Bug 206105669）；另在 lambda 里把 `hideAssist()` post 回主线程。
  新 `SystemUI.apk`（`65F513AA…`）已打进 `images-mini160\system_ext.img`（`A92AA6CB…`）。
  `sysui-1280` run：5 次 `SysUIJavaFix` 记录的 `startActivityDismissingKeyguard`（QS 的
  Internet 面板等用户点击）→ **FATAL EXCEPTION 0、S11 0**；日志停在 focus 后约 6 分钟
- **缩放**：根因是 `WM_SIZE` 后没有把新的 client size 喂给 projection（整棵树没人发
  `WM_USER_HOST_VIEWPORT_CHANGE_INTERNAL`）→ 已修 + 重建，**已上机验证 letterbox 正确**。
  新 exe 已装进 artifacts（`EED1410D…`）。
- **多分辨率**：clamp 统一、dpi 进 `androidboot.easydisplaydpi`（guest 还没消费）；
  guest 刷新率固定 160Hz；1024×576 的 HWC 配置对但没在空载下到过桌面。
- **低内存**：没有任何 OOM 证据说明 2048 是“内存不够”；之前的不稳是旧 Vulkan 路线的 SEGV。
  新增 opt-in `EASYDROID_CROSVM_INIT_MEM_MB` → crosvm `--init-mem`（**未上机**）。
- **goldfish→cuttlefish 迁移**：阶段 1 已提交到 `windydroid` 的 `feat/cuttlefish-rebase`
  （worktree `D:\windydroid-cf`，commit c18eaa1），dry lunch 通过，**未整编、未上机**；未做 flounder 切割。

## 1. 已提交

| 仓库 | commit | 内容 |
| --- | --- | --- |
| `D:\easydroid` | `ff0addd` | `Resolution::clamped()` 同界（320..3840 / 320..2160 / dpi 120..640）；三处消费者统一；cmdline 加 `androidboot.easydisplaydpi=`；旧 multires 文档标 superseded |
| `D:\easydroid` | `64fc5ad` | 低内存：`EASYDROID_CROSVM_INIT_MEM_MB` → `--init-mem`（仅 env，默认不传）；2048 证据写进 config 注释；测试 54 passed（core）/138 passed（workspace） |
| `D:\crosvm-src` | `1075a73` | letterbox projection + pointer transform；**WM_SIZE→update_host_viewport_size**；client-fit；Windows slirp/vhost-net 修复 |
| `D:\gfxstream-upstream` | `e1e4cef` | host gfxstream：render thread、blit present、ring_stream 加固等（E19A512A DLL 来源） |
| `D:\windydroid` 的 `feat/cuttlefish-rebase` | `c18eaa1` | 设备树阶段 1：产品 inherit→`aosp_cf.mk`、BoardConfig→`vsoc_x86_64/BoardConfig.mk`，保留 goldenfish-opengl 改写。worktree `D:\windydroid-cf`。**main 未合并** |

## 2. 产物 / 哈希（都已备份，旧件可回滚）

| 文件 | 现 sha256 | 备份 |
| --- | --- | --- |
| `artifacts\android12-crosvm-2026-12-19\crosvm.exe` | `EED1410D…F20E7C`（viewport 修复版，= `scalebr\crosvm-viewport.exe`） | `crosvm.exe.bak-before-viewport-0126` = `D8B8FD29…` |
| `images-mini160\vendor.img` | `31E098AA…55A6CD0`（新 lib + 新 reinput） | `vendor.img.bak-before-asgfix-0126` = `13FD098B…` |
| `images-mini160\system_ext.img` | `A92AA6CB…F0447417`（SystemUI.apk 修好） | `system_ext.img.bak-before-sysui-0126` = `98B00191…` |
| `/priv-app/SystemUI/SystemUI.apk`（system_ext.img 内） | `65F513AA…6F3F42B0`（新编译，17,562,173B） | 旧 `d52439bf…` |
| `/vendor/lib64/libGLESv2_enc.so` | `c6afc955…351b1d63`（567,696B，build-id 0175d581…） | 旧 `ede495db…`（build-id 7f48b1ea…） |
| `/vendor/bin/easydroid-reinput.sh` | `ae6c4f71…`（等 focus 再 Back；已聚焦跳过 restart） | 旧 `3caebaa0…` |
| `gfxstream_backend.dll`（未变） | `E19A512A…` | — |

回滚 vendor：`Copy-Item images-mini160\vendor.img.bak-before-asgfix-0126 images-mini160\vendor.img -Force`
（先确认 `Get-Process | Where-Object ProcessName -like 'crosvm*'` 为空）。
回滚 crosvm：把 `crosvm.exe.bak-before-viewport-0126` 拷回。

## 3. 本轮 VM 验证（`crosvm-exp\lead\vm-runner-20261226.md` 有逐轮表）

| run | 配置 | 结果 |
| --- | --- | --- |
| `…-160713-mr-1600x900` | D8B8, blit | focus +217.6s；SystemUI RenderThread SEGV 16:13:58（旧 native bug）→ 重启后 Java FATAL 16:14:03 |
| `…-155944-mr-1024x576` / `…-162632-…-b`、`…-161707-mr-1280x720`、`…-163823-…-b` | D8B8, blit | **420/540s 没到桌面**（HWC 1024×576/1280×720 配置正确、alive）。期间有 cargo/rustc 构建在跑 → 负载污染，不能当失败结论，也不是崩溃 |
| `…-165030-vp-1280x720` | **viewport exe**, blit, 空载 | focus +322.5s；**setupSubWindow 6 行**（初始 2 行 + resize 3 次 + 1）；截图 letterbox 正确（1600×1000 上下 35px 黑边、1000×800 上 103/下 104、不拉伸）；**S11=0**；但 16:58:31 SystemUI Java FATAL（AsyncTask #4，无前置 SEGV） |
| `…-171402-asgfix-1280` | viewport exe + **新 vendor**, blit | focus 17:19:10；新 reinput 日志正常（`already focused, skip restart`、`focus_after_start … waited 0s`、`lawnchair primary OK`）；**S11=0、S6=0**；17:20:56 SystemUI Java FATAL（AsyncTask #4）；ANR=1（com.android.bluetooth 执行 AdapterService） |

注意：本轮不少 run 与本地 crosvm release 构建 / cargo test 重叠，启动被拖到 420–600s 才到桌面或没到。
**以后 VM 跑的时候不要起构建**（本轮踩过）。

### 3.1 新 reinput 脚本行为（已生效，见 asgfix-1280）

- 已聚焦 → `EASYDROID lawnchair already focused, skip restart`，`focus_after_start=＜Lawnchair＞ (waited 0s)`，再发两次 Back（关 API-32 提示）。
- 未聚焦 → 轮询 `mCurrentFocus` 最多 30s 再发 Back；Lawnchair ANR（sleep 7 盲发 Back）的根因见 asgring 报告 §5。
- 副作用：`displayed_lawnchair=0` 但 focus 在 Lawnchair（summary 的 boot_state 判断因此写
  `not_booted_at_600s`）；这是标记口径问题，不是没起来（focus_line 已是 Lawnchair）。

## 4. SystemUI Java 崩溃 —— 已修，首次上机验证通过

```
FATAL EXCEPTION: AsyncTask #4（早一次 #2）
Process: com.android.systemui
java.lang.RuntimeException: Can't create handler inside thread Thread[AsyncTask #4,5,main]
    that has not called Looper.prepare()
  at android.os.Handler.<init>(Handler.java:227 / :129)
  at com.android.systemui.assist.AssistManager.<init>(AssistManager.java:160)
  at com.android.systemui.statusbar.phone.StatusBar.lambda$startActivityDismissingKeyguard$20(StatusBar.java:2897)
  at android.os.AsyncTask$SerialExecutor$1.run(AsyncTask.java:305)
```

- **根因（已证实）**：`StatusBar.startActivityDismissingKeyguard` 的 lambda 被
  `executeRunnableDismissingKeyguard → AsyncTask.execute` 丢到无 Looper 线程，首行
  `mAssistManagerLazy.get().hideAssist()` 首次 Dagger 构造 `AssistManager` → `new AssistDisclosure(context, new Handler())` 抛异常。
- **上游修复**：AOSP `c1858ca90939388479d71078e2f6bfbe37f54614`（Bug 206105669，`@Main Handler` 注入），
  `android12L-release` 有、`android-12.0.0_r34` 没有。
- **为何“1–2 分钟后”**：不是定时器。编译后的 framework-res `config_showNavigationBar=false` →
  `NavigationBar.java:555` 的主线程预热不执行 → AssistManager 一直没被构造；之后**第一次 SystemUI 代发
  Activity 的用户点击**才触发（实测是 Quick Settings 的 Internet 面板：Intent
  `android.settings.panel.action.INTERNET_CONNECTIVITY`，栈 `postStartActivityDismissingKeyguard → StatusBar.java:3378`）。
- **补丁**（`D:\crosvm-exp\lead3\out\sysui-java.patch`，+16/−3）：① `AssistManager` 注入 `@Main Handler`；
  ② lambda 里非主线程时 `mHandler.post(() -> mAssistManagerLazy.get().hideAssist())`；
  ③ 诊断 `Log.w("SysUIJavaFix", ...)` 记 intent + 调用栈。
- **产物**：`SystemUI.apk` sha `65F513AA…F42B0`（17,562,173B，旧 `d52439bf…`）→ 已装入
  `images-mini160\system_ext.img`（现 `A92AA6CB…447417`；备份 `system_ext.img.bak-before-sysui-0126` = `98B00191…`）。
  服务器 `m SystemUI -j8` 7:36 成功（18:10）。镜像内 `/priv-app/SystemUI/SystemUI.apk`，无 oat（走 JIT）。
- **上机验证（sysui-1280，18:23:12 起 720s，空载，viewport crosvm + asgfix vendor + 新 system_ext）**：
  focus 18:28:07；用户在 QS Internet 面板点击 → `SysUIJavaFix` 记到 **5 次** `startActivityDismissingKeyguard`
  （都来自 `postStartActivityDismissingKeyguard`）→ **FATAL EXCEPTION 0、Fatal signal 11 0、SIGSEGV 0**；
  SystemUI pid 2374 一直存活（日志到 18:34:36）。
  ⚠ 这轮 vm-runner 子智能体 18:33 传输中断、harness 没写 summary（我手工清理了 10 个孤儿 crosvm 并核对计数）；
  日志在 `crosvm-exp\lead\runs\20261226-182312-sysui-1280\logs\serial-hvc1.log`。
- 之后仍建议再跑 1–2 轮（1280/1600）确认；报告 `sysui-java-REPORT-20261226.md`。

## 5. 其它仍然欠的

0. **用户 18:36 新提（尚未做）**：
   - **声音实现还不行**。此前结论：5.10.43 guest 内核无 `CONFIG_SND_VIRTIO`（`D:\crosvm-exp\private-audio-test-20261226\AUDIO3-REPORT.md`，blocked）；Windows 上**不要传 `--virtio-snd`**（直接报 snd device not supported；crosvm broker 会自动建 card）。6.1 回移可编但新内核启动极慢。下一步：内核 `CONFIG_SND_VIRTIO` 回移 / 6.1 内核启动优化 / 或换音频通路。
   - **默认存储太小**：crosvm 路径的 userdata 就是 `images-mini160\userdata.img`（576,716,800 B = 550 MiB，且是已用过的热模板），`StorageConfig.userdata_size_mb`（config.rs:199 起）只在 QEMU AVD 路径用，crosvm 启动不 resize。要做：前端+后端可设 userdata 大小，启动前 resize2fs 或新建 ext4 userdata（注意 userdata 里已有状态）。
   - **内存大小前后端可设**：前端已有 `memory_mb` stepper（1024..16384 step 512，main.ts:438→`config.ramMb`）；后端 `crosvm_memory_mb()` clamp **1024..4096**（前端上限 16384 与后端 4096 不一致 → 超 4096 不生效）；`CROSVM_MEMORY_PRESETS_MB=[2048,3072,4096]`；`-m` 用 `crosvm_memory_mb()`。需要统一上限/文案，并纳入低内存档位的验证。

1. **1024×576 空载验证**（HWC 配置已对：`GC:createDisplay id=0 1024x576`）。1600×900 空载到桌面也已证（+217.6s），但在 Java 崩溃修好前不能算“稳定”。**现在两个崩溃都修了，需要重新在空载下确认三种分辨率 + 更长时间稳定性**。
2. **dpi 不改 UI 密度**：host 已发 `androidboot.easydisplaydpi=<dpi>`；vendor 的 early-init 还没有
   `setprop qemu.sf.lcd_density ${ro.boot.easydisplaydpi}`。现行 vendor.img 未含，需下次改 vendor 时加。
   另：guest `hwservicemanager.external.displays` 第 5 个 int 被忽略、refresh 固定 160Hz（host 的 60 无效）。
3. **低内存**：2048 在当前默认（host-ANGLE+blit）下**零样本**；`EASYDROID_CROSVM_INIT_MEM_MB`（--init-mem）**未上机**。
   harness：`D:\crosvm-exp\lowmem-scratch\boot-lead-lowmem.ps1`（-RamMb/-InitMemMb）。zram 不能开（5.10 guest panic）。
   前端 memoryHint 仍写“低于 4GB 不稳定”（前端未改）。
4. **缩放剩余**：真全屏仍被 window_manager 忽略；高 DPI 仍位图缩放（不清）。详见 `scalebr\REPORT-scaling.md`。
5. **cuttlefish 迁移**：阶段 1 分支未整编（3–6h）；**EasyDroid 侧 Windows 启动器仍 goldfish 布局**（u-boot --bios、composite 盘、AVB/vbmeta、vsock、bootconfig、网络），不改起不来；服务器
   `device/easydroid/.../easydroid_x86_64.mk` 与仓库 HEAD 不一致；`PRODUCT_PACKAGES := $(filter-out …)` 对继承包无效（Launcher3 等仍在）——都是待办。
   **flounder 切割按用户要求先不动、未建目录。**
6. **glTexImage2D_enc** 有一模一样的整段 memcpy（未发病，follow-up，可套同一 helper）。
7. handoff 旧账：`crosvm_images_dir`/`crosvm_ramfs`/PATH fallback 里硬编码 `D:\crosvm-exp\...`、`D:\Android\Sdk\...`
   （开发机路径，可移植性欠账）；crosvm 路径没 `--net`、ADB 端口设置只对 QEMU 路径生效。
8. **不要相信旧脚本** `scripts/run-crosvm-{1280,1600,1024}.ps1` / `run-crosvm-multires.ps1` / `verify-crosvm-multires.ps1`（私有 vendor 拷贝 + 旧 debug crosvm，已过时；`docs/multires-hwc-config.md` 顶部已标 superseded）。

## 6. 关键路径

- 报告：`crosvm-exp\asgring\REPORT-20261226-pm.md`、`crosvm-exp\multires-audit.md`、`crosvm-exp\scalebr\REPORT-scaling.md`、
  `crosvm-exp\lowmem-REPORT-20261226.md`、`crosvm-exp\cuttlefish-migration-20261226.md`、`crosvm-exp\lead\vm-runner-20261226.md`
- 产物：`crosvm-exp\lead2\`（新 lib、补丁、vendor-asgfix.img、apply 脚本）、`crosvm-exp\scalebr\crosvm-viewport.exe`、
  `crosvm-exp\lead\vp-shots\`（letterbox 截图）
- harness：`crosvm-exp\lead\boot-lead.ps1`（D8B8）/ `boot-lead-viewport.ps1`（viewport exe；WMI 过滤已改 `LIKE 'crosvm%'`）
- 服务器：`ssh root@100.102.154.42`，`/root/easydroid-aosp`；本轮 `m libGLESv2_enc` 成功（`/root/asgring-fix/build2.log`），
  源码备份 `/root/asgring-fix/gl2_enc.cpp.orig`，补丁 `lead2\gl2_enc.cpp.easydroid-pixelcopy.patch`
- 约束：一次一个 VM；检查 `Get-Process | Where-Object ProcessName -like 'crosvm*'`（现在 exe 名可能是
  `crosvm-viewport`）；不启动 adb server；改共享镜像先备份且 crosvm=0；不发 release/tag；不改前端。
