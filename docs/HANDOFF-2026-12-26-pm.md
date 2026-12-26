# EasyDroid 后端交接（2026-12-26 下午 13:10）

> 上午状态见 `docs/HANDOFF-2026-12-26.md`。本文件覆盖 10:00–13:10 的进展与教训。
> 镜像：`D:\crosvm-exp\images-mini160`；crosvm 源码 `D:\crosvm-src`；artifact `D:\easydroid\artifacts\android12-crosvm-2026-12-19`。
> 任何改镜像前必须确认 `crosvm*` 进程数 = 0。

## 1. 已提交代码

- `8dbdf50` renderer：`androidboot.easydisplay=0,{w},{h},{dpi},{dpi}` 改由 `config.resolution.dpi.clamp(120,640)` 传入（不再硬编码 160）。
- `55aa661`（更早）：默认 guest GLES + host ANGLE Vulkan，`RendererKind::Vulkan` 才走 guest Vulkan。
- `cargo test -p easydroid-core --offline` → 51 passed。

## 2. 已安装的 crosvm（重要）

- `D:\easydroid\artifacts\android12-crosvm-2026-12-19\crosvm.exe` 已换成 **release** 构建：
  - sha256 `D8B8FD29411B97C245C3DC4E100B70B4E74BA47B0661B327692159E707CBD743`（8,367,616 B，11:04 构建）
  - 旧件备份 `crosvm.exe.bak-before-scalebr`（B42219，debug build，26.4 MB）
  - 含 `EASYDROID_SCALE_LETTERBOX` / `EASYDROID_SCALE_CLIENT_FIT` / `slirp: forwarding` / goldfish battery
  - 构建命令：`cd D:\crosvm-src; cargo build --release -p crosvm --features "gfxstream,whpx,gfxstream_display,device_virtio_net,vhost"`（默认 feature **不含** WHPX/gfxstream）
  - 报告 `D:\crosvm-exp\scalebr\REPORT.md`

## 3. 多分辨率（guest HWC 已真换，host 稳定性未解）

- HWC 切换靠 cmdline `androidboot.easydisplay=0,w,h,dpi,dpi` → vendor `/vendor/etc/init/zz-easydroid-reinput.rc` `on early-init setprop hwservicemanager.external.displays ${ro.boot.easydisplay}`。
- cold 模板三轮（新 crosvm）：1280×720 ✓、1600×900 ✓、1024×576 ✓ 的 `GC:createDisplay id=0 WxH` + `field=1/2` 全部符合。
- **未解**：host 主进程崩溃（下节）。三个分辨率都还会遇到。

## 4. host 崩溃（当前第一 blocker）——见 `D:\crosvm-exp\hostcrash\REPORT.md`（整理中）

- 崩溃签名：broker 退出码 `0xE080001D`/`0xE0800005`/`0xE0800374` → ProcessType Main(2) + NTSTATUS
  `0xC000001D`(ILLEGAL_INSTRUCTION) / `0xC0000005`(ACCESS_VIOLATION) / `0xC0000374`(HEAP_CORRUPTION)。
- WER 曾指 `libGLESv2.dll` 2.1.27045.0 offset 0xB2753（反汇编：ANGLE hardened-STL 越界检查的 `ud2`，不是 ISA）。
- 与分辨率无关、与 letterbox 无关（H4 关闭缩放也崩）、与 named-pipe 噪声无关（console daemon 只是把 createDisplay 从 180s 提前到 12s）。
- EventDevice drops（3 行）是 teardown 噪声，永远在 Main 日志停止后 8.4–8.6s 才出现。

已跑实验（crosvm = scalebr D8B8FD29，hot 模板 `ud-template-hot.img` D699AAD4…）：

| 组 | 配置 | 结果 |
|---|---|---|
| H1 | guest GLES + host ANGLE Vulkan, 1280 | alive 420s；boot_completed 319.8s；focus 353.9s；F11=0 |
| H2 | 同上 1600×900 | **229s 崩** 0xC000001D |
| H3 | 同上 1024×576 | **142.6s 崩** 0xC0000005 |
| H4 | 同上 1280 + console daemon | **68.1s 崩** 0xC000001D |
| W1 | guest Vulkan + wsi=vk, 1280 | alive 420s，focus 322s，F11=1（settings RenderThread SEGV） |
| W2 | wsi=vk, 1600×900 | alive 420s，focus 159s，F11=0 ✅ |
| W3 | wsi=vk, 1280（新 product.img） | alive 420s，focus 197s，F11=0 ✅ |
| D1 | ANGLE d3d11（vulkan=false），1280 | 233s 崩 0xC0000005 |
| D2 | d3d11 + arrays DLL，1280 | 87.2s 崩 0xC0000005 |
| D3 | d3d11 + arrays + wsi=vk，1280 | alive 300s，focus 284.7s，F11=0 |
| D4 | 同 D3，1600×900 | host alive 420s，guest 卡死（boot_completed 后日志停止）| 
| F1 | baseline（guest GLES + ANGLE Vulkan）+ `EASYDROID_POST_MODE=blit`，1280 | 进行中 |

结论（暂定）：**wsi=vk 路线 3 轮里 guest SEGV 1 次（1280 的 2 轮里 1 次），还不能当默认**；D 组表现不一。下一组变量：`EASYDROID_POST_MODE=blit`（gfxstream DLL 自带开关，替代 TextureDraw 的 drawImpl 路径）。

## 5. userdata 热模板

- 真·热模板 `D:\crosvm-exp\harness\ud-template-hot.img`，sha256 `D699AAD4D2908EF2EF0AFB8A8D53D0EB9AF3FC7F1FACC8B7CCA6C98E0ADF9086`
  （来源 `oat-fix-v3\userdata.img` → e2fsck → 含持久化 `hidden_api_policy=0`）。
- `crashui` 另做了 `D:\crosvm-exp\crashui\userdata.template.img`（5D46C37A…，多了 adb_keys + 持久属性），已装进 `images-mini160\userdata.img`。
- **坑**：`ud-template-warm.img` / 老 `ud-template.img` 都是冷镜像（sha 1E89EFC7…），已改名 `*.cold-obsolete.*`。
- 教训：Android 12 init 读 `/property/persistent_properties`（protobuf）优先，legacy `/property/persist.*` 文件会被跳过。
- **未解**：热模板里 WebView 仍是 91.0.4472.114；全新 userdata 启动时才是 147.0.7727.56。需要一次 fresh-userdata 冷启动再 snapshot 成新热模板。

## 6. Lawnchair / SystemUI 崩溃（已定性，已缓解）

- Lawnchair：`NoSuchMethodError: getUserId()` ← `hidden_api_policy=0` 设太晚 → 热模板已持久化，H1/W2/W3 全部 0 FATAL。
- SystemUI：`TimeZone.getTimeZone` 收到 null（`id == null`）← 我们自己的 boot 脚本运行时广播 `TIMEZONE_CHANGED`。已从 vendor 脚本删掉 7 行 tz/locale 相关（备份 `vendor.img.bak-before-notzbroadcast`）。
- crash 清单（crashui，`D:\crosvm-exp\crashui\REPORT.md`）：只有这两类 FATAL；ANR 是其连锁；键盘/蓝牙死亡是自杀或正常退出。

## 7. AOSP 毛坯房替换（takeover，已打补丁，待最终验证）

- 现代 app 早就装了，但 `takeover` 从未运行 → AOSP 旧 app 仍全部启用，桌面出现两套应用。**用户反馈的"毛坯房没被替换"就是这个。**
- 已改 `product.img`：
  - `/etc/init/zz-easydroid-modernize.rc` 改成 `... easydroid-modernize.sh takeover`（每次开机自动）
  - 脚本 takeover 增加 8 个 AOSP 残留：quicksearchbox / dreams.phototable / dreams.basic / wallpaper.livepicker / wallpaperpicker / egg / htmlviewer / stk
  - 备份 `product.img.bak-before-takeover-0126`；当前 sha256 `26874bf3…`
  - **坑**：Windows Python `write_text` 写成了 CRLF → `sh` 报 `Syntax error: word unexpected (expecting "in")`，整个 modernize 钩子静默死掉（D1-D4 关键教训）。已改 LF；W3 验证 modernize=28 条、8 个 stock disabled。
  - **待补**：SMS role 已由 Fossify Messages 持有（RoleControllerServiceImpl 日志 "Package is already a role holder ... android.app.role.SMS"），但 `settings get secure sms_default_application` 是 null → 旧判断失效 → `com.android.messaging` 没被停用。已准备好补丁（在 `D:\crosvm-exp\takeover-patch\easydroid-modernize.sh.new`），等 VM 槽写入。

## 8. 其它仍欠账（用户"之前提的想法"）

- **声音**：5.10 内核无 CONFIG_SND_VIRTIO；6.1 回移可编但新内核启动极慢；音频 work 在 `D:\crosvm-exp\private-audio-test-20261226\AUDIO3-REPORT.md`（blocked）。Windows 上不要传 `--virtio-snd`（直接报 snd device not supported），broker 会自动建 card。
- **多开**：代码在（`7da1261`），双实例从未实测。
- **低内存**：默认 3072；2048 不稳。
- **性能/流畅度**：未测。W2 的 presentDisplay 共 1521 次（12:27 一分钟 1250 → 启动期约 20fps，之后静止无帧）。启动到 focus 约 160–350s。
- **开机动画**：用户决定不做，前端加载条（`parked-frontend` 有 patch，已被用户叫停，等后端完成后再做）。
- **前端**：用户要求先别动前端；`D:\crosvm-exp\parked-frontend\loading-screen.patch` 已存档。

## 9. 用户明确约束

- 最终运行：Windows 原生 crosvm.exe + WHPX。
- 一次只跑一个 VM；`Get-Process | Where-Object ProcessName -like 'crosvm*'`（通配，别漏 crosvm-audio）。
- 不发 release / tag / 安装包。
- 改共享镜像前必须 crosvm=0；先备份。
- 用户时间紧，要快；多智能体要协调（单 VM 槽）。
