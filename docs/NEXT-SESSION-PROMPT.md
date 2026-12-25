# EasyDroid 新会话启动 Prompt

> 把下面整段复制给新会话即可。

---

继续开发 EasyDroid。

工作目录：`D:\easydroid`（Windows）。

**先读这两份文档（必须）**：
- `docs/HANDOFF-2026-12-25.md` —— 最新状态、各阻塞根因、关键脚本路径、下一步
- `docs/devlog-2026-12-25.md` —— 当天完整实验流水

当前快照：`main` HEAD `e3dc4bd`，`origin/main` 为 `5f4f485`（本地 ahead 3，均为 docs 提交）。无 release。

**硬约束**：
1. 最终运行必须 **Windows 原生：crosvm.exe + WHPX**。WSL/Linux 只用于改镜像、构建、测试。
2. **不要一次开很多子智能体，也不要并发跑多个 VM**。今天子智能体多次 SERVER 故障；多 VM 还会互相杀。一次一个槽位。
3. **不要启动 adb server**（它探测 127.0.0.1:5555 会打死 slirp）。检查 crosvm 进程要 `Get-Process | Where-Object ProcessName -like 'crosvm*'`（有改名的 crosvm-audio / crosvm-test 坑）。
4. 不要发 release、不要改版本号（0.2.0-alpha 只是源码标签）。
5. 关键备份：`D:\crosvm-exp\images-mini160.bak-20261225`、`D:\easydroid\artifacts\android12-crosvm-2026-12-19.bak-20261225`。

**当前最优先（细节见 HANDOFF）**：
- **硬件 Vulkan**：能到 Lawnchair 桌面（run 20261225-184548-vk-hw），但 guest RenderThread 8 次 SEGV_ACCERR（#00 memmove 在 `/dev/dri/renderD128`，fault 在页边界，`len 0x3000` = ASG ring 12288 B）。已排除 gfxstream arrays 差异。
- **D3D11 + wsi=vk**：0 SEGV，但 present 22 次后停 → `ANR in com.android.systemui` → `BOOT TIMEOUT`；watchdog 栈 `HardwareRenderer.nSetStopped ← ViewRootImpl.draw ← Choreographer.doFrame`；host 停在 `FrameBuffer::postImpl cb=2`；-c8 与 no-bootanim 都无效。
- 其后：多分辨率 1600×900 确认；net v2（`D:\crosvm-exp\net-work\bin\crosvm.exe`）验证；声音（5.10 无 virtio-snd）；低内存（2048 不稳）；开机动画（loop zip 已修，仍无画面）。
- app 默认渲染当前 = 硬件 Vulkan（commit 0bed25a），会导致系统软件随机崩；要稳定可改回软件渲染（SwiftShader）。

**关键入口**：
- `D:\crosvm-exp\run_mini_vulkan_hw.ps1`（硬件 Vulkan 成功配置）
- `D:\crosvm-exp\run_mini_d3d11_wsi_vk.ps1`、`..._c8.ps1`、`run_mini_vulkan_logcat_i.ps1`
- 诊断：`D:\easydroid\scripts\run-crosvm-diagnose.ps1 -RunScript <run.ps1> -BootTimeoutSec 300 -WaitAfterBootSec 10`
- 证据：`D:\crosvm-exp\runs\...`
- 其它 docs：`webview-plan.md`、`modernize-plan.md`、`flounder-plan.md`（Flounder 延后到 alpha 0.2 之后，别现在动）

请先读完 HANDOFF，再说明你打算先做哪一条，然后从最高优先级开始。

---

（备注：`docs/HANDOFF-2026-12-25.md` 里提到的旧 `devlog-2026-12-25.md` 在本仓库；网页项目 WindyWebsite 的文章合并和 GPL 修复已完成，不属于本会话工作。）
