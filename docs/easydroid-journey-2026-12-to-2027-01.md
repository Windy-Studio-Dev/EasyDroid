# EasyDroid × crosvm：从 `no suitable EGLConfig` 到 A17 真机 bring-up

> **2026-12-12 ～ 2027-01-02 · 完整技术档案**
>
> 本文把 WindyBlog 三篇 EasyDroid 排障手记按一条时间与技术主线融合重写，
> 保留全部日志、寄存器、反汇编、哈希、提交号与结论，并续记 2026-12-28 ～ 2027-01-02
> 的 A17（Android 17 / Baklava + Cuttlefish）bring-up。三篇原文见：
> [12-25 长文](https://windybbs.dpdns.org/blog/easydroid-crosvm-android12-journey/)、
> [12-26 后端大修](https://windybbs.dpdns.org/blog/easydroid-backend-stabilization-2026-12-26/)、
> [12-27 白屏与鼠标钩子](https://windybbs.dpdns.org/blog/easydroid-2026-12-27-white-screen-mouse-hook-keyboard/)。
>
> 这是一份排障流水账，不是教程。结论都来自真实日志和可复现的改动；
> 被后续证据推翻的推测照实保留并标注，没做成的也照实写。
>
> **项目分工**：[EasyDroid](https://github.com/Windy-Studio-Dev/EasyDroid) 是宿主侧
> Windows 桌面模拟器（Tauri 2 + Rust + crosvm/WHPX）；
> [WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) 是系统侧 AOSP 12 设备树与镜像；
> [Flounder](https://github.com/Windy-Studio-Dev/Flounder) 是下一代 AOSP 17 + Cuttlefish
> `vsoc_x86_64` 设备树。几者通过 GitHub Releases 交换镜像——不用 Tailscale 传大文件
> （实测 24 KB/s），改用 GitHub 中转 + 8 路 Range 并行下载（约 8 MB/s）。
>
> **宿主环境**：Windows + WHPX，Intel Xeon E5-1650 v2（Ivy Bridge-EP，**无 MOVBE**），
> NVIDIA GTX 1060，47 GB 内存 / 48 逻辑核；crosvm 自编
> （`whpx,gfxstream,gfxstream_display,guest-to-host-net-loopback`）+ 自编
> `gfxstream_backend.dll` + ANGLE 2.1.27045 Vulkan。

---

## 一、路线选择：为什么放弃 QEMU，以及那条缺勤的 pipe

EasyDroid 原本以 QEMU 为主力。QEMU 能跑这套 AOSP 镜像，是因为完整实现了 **goldfish 设备**：
`/dev/goldfish_pipe`、`goldfish_address_space`、以及配套的 `qemu-props`。
但 QEMU 在 Windows 上维护成本高，而 crosvm 更轻、更安全，也是 Cuttlefish
（Google 官方云端 Android）的默认 VMM。

于是问题来了：**crosvm 没有 goldfish pipe**。

第一次用 crosvm 启动，SurfaceFlinger 直接崩：

```
F RenderEngine: no suitable EGLConfig found, giving up
```

这个错误跟了几十轮。它表面上是「EGL 找不到合适的配置」，实际含义是
**EGL 初始化整个失败了**：AOSP 的 `libEGL_emulation` 是给 QEMU 用的，
要通过 `pipe:opengles` 这条 goldfish 通道和宿主通信；crosvm 没实现这条通道，
握手失败 → EGL 失败 → SurfaceFlinger 起不来。

曾试过 `virtio-gpu-pipe`（goldfish 为 virtio-gpu 准备的变体）。它确实能「通」一部分，
但握手经常返回垃圾数据：

```
W HostConnection: Unrecognized GLES max version string in extensions: pipe:opengles
```

host 返回的「扩展字符串」竟然是 guest 自己刚写进去的 `pipe:opengles`——读写时序竞态。
根因很快定位到内核：

```
E surfaceflinger: VirtioGpuPipeStream: DRM_IOCTL_VIRTGPU_WAIT failed with 16 (Device or resource busy)
```

crosvm 从不让 command buffer 进入 idle 状态，于是每次 `VIRTGPU_WAIT` 都要死等内核 15 秒超时。
而且不止一处：① `transferToHost` 的回绕处；② `transferFromHost` 的**每次读响应**（即每帧）；
③ minigbm 的 flush 路径。三处都是 15 秒，表现就是系统每 15 秒卡一次，
Watchdog 反复杀 SystemServer。把三处全改成有界轮询
（`VIRTGPU_WAIT_NOWAIT` + 1ms sleep 循环，带超时）后，EBUSY 从 35 次降到 0，
`StartServices` 从 47 秒降到 3.4 秒。**但 EGL 还是失败——这治的是卡顿，不是「协议不存在」。**

## 二、换栈 ANGLE + Vulkan，与 HWC2 的连环塌方

既然 goldfish 那条路走不通，就换 Cuttlefish 的官方栈：

```
OpenGL ES → libEGL_angle → ANGLE → Vulkan → gfxstream → virtio-gpu
```

需要三样东西同时到位：`ro.hardware.egl=angle`、
`ro.hardware.vulkan=pastel`（提供 `VK_KHR_android_surface`）、
`hwcomposer.ranchu`（GPU 合成 + DRM 输出）。

第一次尝试，`vulkan.pastel` 直接把 ANGLE 拉起来了：

```
RenderEngine: renderer : ANGLE (Google, Vulkan 1.2.0 (SwiftShader Device (LLVM 10.0.0)), SwiftShader driver-5.0.0)
```

`no suitable EGLConfig` 终于消失。虽然 `vulkan.pastel` 是 SwiftShader 软件 Vulkan，
但整条链路至少通了。

EGL 通了，SurfaceFlinger 还是被 Watchdog 杀，这次问题在 HWC2：
`hwcomposer.drm_minigbm` 报 `getDisplayConnectionType failed: Unsupported (8)` /
`display is disconnected`——drm_hwcomposer 需要 DRM atomic modeset，而 virtio-gpu 的 DRM 不支持。
换 goldfish 的 `hwcomposer.ranchu`（`GuestComposer` + `DrmPresenter`）又踩两个坑：

1. `cuttlefish::GetDeviceConfig()` 在没有 cuttlefish 设备配置时**空指针崩溃**；
2. 修完后，`GuestComposer` 用 `ro.hardware.vulkan == "pastel"` 判断是否 cuttlefish——
   而我们正好把 vulkan 设成 pastel，又走进崩溃路径。

最后用自定义设备树属性做判别（绕开那条判断）才彻底修好。同期还补齐一串「看起来无关、
实际卡住启动」的依赖：

- **`ro.sf.lcd_density` 没设置**：原本由 `qemu-props` 从 AVD 配置注入，crosvm 永远注入不了，
  报 `E SurfaceFlinger: ro.sf.lcd_density must be defined as a build property`；
  内置 `ro.sf.lcd_density=320` 解决。
- **sensors HAL 直接 abort**：`MultihalSensors` 构造函数要打开 `/dev/goldfish_pipe`，
  失败就 `abort()`，SystemServer 卡在 `SystemSensorManager.nativeCreate` 被 Watchdog 杀；
  把 `/vendor/etc/sensors/hals.conf` 置空、以零传感器启动后正常注册。
- **minigbm allocator 的 SELinux 标签**：AOSP 规则只匹配 `@4.0-service`，不匹配 `.minigbm` 后缀，
  补一条 `file_contexts` 映射到 `hal_graphics_allocator_default_exec`。

当以上全部到位，日志终于出现：

```
I ActivityManager: Posting BOOT_COMPLETED user #0
I ActivityManager: Finished processing BOOT_COMPLETED for u0
I ImsResolver: Received BOOT_COMPLETED
D CellBroadcastReceiver: onReceive: BOOT_COMPLETED
```

**Android 在 crosvm 上跑起来了**（12 月 12 日状态：BOOT_COMPLETED ✅、HWC2 GPU 合成 ✅、
ANGLE + GLES 3.1 ✅、Vulkan = SwiftShader、画面 ❌ 黑）。

## 三、自编 gfxstream 与硬件 Vulkan 的三条路

要硬件加速，就得让 guest 的 `vulkan.ranchu` 连上宿主 GPU。
障碍是 crosvm 的 `libgfxstream_backend.dll` 与自编 crosvm 的 rutabaga 版本 API 对不上，
于是决定**自己编一个**：

- 用 **clang-cl**（而非 MSVC 的 cl）：一次性消掉 VLA、语句表达式、`__typeof__`、
  `__atomic_*` 等 GNU 扩展问题；
- 把 perfetto 换成 **no-op 桩**（老版本 perfetto 只支持 GCC/Clang）；
- 写了 **33 个 `stream_renderer_*` 旧 API 兼容层**，映射到新的
  `gfxstream_backend_*` / `pipe_virgl_renderer_*`。

最后一个 bug 特别隐蔽：新旧 API 的 renderer flags **bit5 极性相反**。

```cpp
// 旧 (rutabaga 0.1.90): bit5 = USE_VK   （启用 Vulkan）
// 新 (gfxstream):       bit5 = NO_VK    （禁用 Vulkan）
```

crosvm 传 `0x131`（bit5=1 请求 Vulkan），新 DLL 理解成禁用。翻转后：

```
gfxstream_backend_init:350 Vulkan enabled? 1
```

硬件 Vulkan 落地过程先撞了两堵墙（12 月 20 日）：

- **ANGLE D3D11**：初始化成功、能到第一次 present，随后崩在 ANGLE `libGLESv2` 的
  `glDrawElements`（每份 dump 栈顶都是 `GL_DrawElements`）。试过 16-bit 索引、
  索引偏移修正、`glDrawArrays` 展开顶点——绕过这个崩溃后，紧接着崩在 NVIDIA D3D11
  用户态驱动 `nvwgwgf2umx.dll` 的窗口 present 路径。
- **blit 直呈现**：`PostMode=blit` 用 `glBlitFramebuffer` 完全绕开 `TextureDraw`，
  0 崩溃，但画面全黑、guest 卡在 Keyguard。

12 月 25 日走通第三条路：**ANGLE Vulkan + gfxstream `wsi=vk`**。
关键前置发现：ANGLE 2.1.27045 的 `ANGLE_USE_CUSTOM_LIBVULKAN` 会在 **libEGL 同目录**
找 `vulkan-1.dll`，找不到就报 `Internal Vulkan error -3 / found 0 configs`——
把 `vulkan-1.dll` 放进 ANGLE 目录、系统 Vulkan loader 留给 gfxstream 后才通。最终配置：

```
PATH = gfxstream(C15781) + angle27045_vk + System32
ANGLE_DEFAULT_PLATFORM=vulkan
VK_ICD_FILENAMES / VK_DRIVER_FILES = nv-vk64.json
--gpu "...vulkan=true,wsi=vk,displays=windowed[1280,720]"
```

`wsi=vk` 才是真正的开关（VulkanNativeSwapchain → CompositorVk + DisplayVk），
`vulkan=true` 单独没用。这一版启动到**中文 Lawnchair 桌面**，`presentDisplay` 约 2000 次。

## 四、黑屏七十二小时：链路通了，但没人开水龙头

BOOT_COMPLETED 之后窗口仍是黑的。第一反应是「GPU 链路还有问题」，
花了大量时间在 ASG 共享内存、fence、capset 上。这些确实有真问题，也都修好了：

```
slirp: forwarding 127.0.0.1:5555 -> 10.0.2.4:5555
[gfxstream] createContext id=2 name=android.hardwar
[gfxstream] ASG cmd opcode=0x1001 ctx=2
[gfxstream] ASG cmd opcode=0x1003 ctx=2
[gfxstream] PING_WITH_RESPONSE resourceId=2
R3D: id=2 target=2 format=67 bind=0x50140008 w=1280 h=720 d=1
submit3d: flags=0x1 fence=2
```

ASG ping 返回 `12288 1048576`（ring 存储 12 KiB + 写缓冲 1 MiB），
fence 从 1 到 52 全部立即 `OkNoData`，宿主 GPU 识别为
`NVIDIA GeForce GTX 1060 3GB, Vulkan 1.4.312`，`externalMemoryMode: OpaqueWin32`。
**链路是通的，窗口依然全黑。**

教训是：**「链路通」和「有人往链路里送帧」是两件事**。
于是放弃「读代码推测」，给 HWC2 的 18 个方法入口全部插桩
（外加 `Device::getFunction` 记录 SurfaceFlinger 请求的每个函数指针），
一次启动就给出答案：

```
GC:init
GC:createDisplays
D:init
D:getConfigs -> 1 configs
D:getDisplayAttribute field=1..7
D:getActiveConfig
D:getType -> 0            ← Physical，正确
D:setPowerMode mode=2
D:setVsyncEnabled enable=1
D:setVsyncEnabled enable=2
──────────────────────────────────────────
createLayer      = 0
validateDisplay  = 0
presentDisplay   = 0
```

**SurfaceFlinger 从头到尾没创建过任何 layer**。没有 layer 就没有内容，
没有内容就不需要合成，`presentDisplay` 永远不会被调用。这一张日志抵得上几天瞎猜。

### 4.1 四个独立的 HWC2 bug

**① VSYNC 根本没实现**：`grep -rn "vsync\|VSYNC" GuestComposer.cpp GuestComposer.h
DrmPresenter.cpp DrmPresenter.h` 返回空。SurfaceFlinger 的合成节拍完全由 VSYNC 驱动，
没有 VSYNC 就一直等。补 60Hz 生成器（`std::this_thread::sleep_until`，每帧 16667 微秒，
经 `HWC2_PFN_VSYNC` 回调投递）。

**② 参数顺序传反，60 次/秒的错误**：加上生成器后日志刷
`E HWComposer: onVsync failed for HWC display 1797137514162442000: Invalid HWC display`——
那串数是纳秒时间戳被当成了 display id。`HWC2_PFN_VSYNC` 签名是
`void (*)(hwc2_callback_data_t, hwc2_display_t display, int64_t timestamp)`，我把后两个写反：

```cpp
// 错的
vsync(it->second.data, ts, mDisplays.begin()->first);
// 对的
vsync(it->second.data, mDisplays.begin()->first, ts);
```

改完 `Invalid HWC display` 从 12+ 次归零。
> C++ 函数指针强转（`reinterpret_cast<HWC2_PFN_VSYNC>`）不做参数类型检查，
> 两个参数都是整数，编译器毫无怨言：**能编译、不崩溃、日志还在刷——只是语义全错。**

**③ `setPowerMode` 用 `Unsupported` 卡死状态机**：日志显示
`SurfaceFlinger: Setting power mode 2 on display 4619827259835644672`（`2` = `DozeSuspend`），
而实现返回 `HWC2::Error::Unsupported`。这个「诚实」的返回值让 SurfaceFlinger 请求进入 doze
被拒后**再也没走到 `On`**。改成接受所有模式、只记录不拒绝：

```cpp
// EasyDroid: accept every power mode, including Doze and DozeSuspend.
//
// SurfaceFlinger drives its power state machine through this call. Rejecting
// the doze modes left the display stuck so the transition to On never
// happened, VSYNC was disabled, and nothing was ever composited.
mPowerMode = mode;
return HWC2::Error::None;
```

> HWC 是**状态机的一部分**，不是纯查询接口。`Unsupported` 意味着「我无法进入这个状态」，
> 调用方会停在那里，而不是回退。

**④ `getDisplayConnectionType` 是 HWC2.4 API**：设备报告 `common.version =
HWC_DEVICE_API_VERSION_2_0`，Android 12 对 2.0 设备回退到 `getDisplayType`
（我们实现了，返回 `Physical`），所以 `F SurfaceFlinger: Missing internal display
after registering composer callback` 后来归零。但更早为绕开它加的
`hwservicemanager.external.displays=0,1280,720,160,160` 用**外部屏**救活了启动流程，
也埋下「SF 不建 layer」的伏笔——**外部屏不是主屏，主屏缺失时图层创建路径会静默失败**。

**HWC 实现选错也是一条暗线**：

| 实现 | 呈现方式 | 观测 |
| --- | --- | --- |
| `hwcomposer.drm_minigbm` | 直接 DRM | `getDisplayAttribute ... BadConfig` |
| `GuestComposer`（`hwcomposer.ranchu`） | `DrmPresenter` → `drmModeSetCrtc` | `BadConfig` 消失、窗口出来，但 `SET_SCANOUT` / `RESOURCE_FLUSH` 在 crosvm 日志里从未出现 |
| `HostComposer` | gfxstream `HostConnection` over ASG | `HostConnection` 建立、`ResourceCreate3d` 1→3，但 `presentDisplay` 仍为 0（走 ASG 内部协议，不经 HWC present） |

三条路各修好一部分，没有一条单独走通——这是整件事最消耗时间的地方。

### 4.2 内核 panic 三连与窗口三个小 bug

调试期间 guest 反复 panic，每次不同原因、每次都要重编内核/镜像：

**① zram 与 `do_swap_page`**：`Kernel panic - not syncing: Fatal exception in interrupt /
RIP: do_swap_page`。crosvm 下内存压力触发 zram 换页走到不支持的路径 →
关掉 zram（`swapon_all` 注释、`fstab.ranchu` 去 swap 行）。

**② goldfish 模块破坏内核 VMA 记账**：`BUG: non-zero pgtables_bytes on freeing mm /
RIP: __rb_insert_augmented / copy_page_range / __put_anon_vma`。
`goldfish_pipe` / `goldfish_sync` / `goldfish_battery` 在 crosvm 下无对应设备，
加载后注册错误回调 → 从 vendor ramdisk 模块列表排除。
**但这里犯过代价极大的错误**：顺手把 `goldfish_address_space.ko` 也排除了。
它是 **ASG 的设备驱动**（`/dev/goldfish_address_space`），排除后 ASG ping 全卡 `EBUSY`，
图形栈直接报废。

**③ `intel_pstate` 读未实现的 MSR**：`unchecked MSR access error: RDMSR from 0x1ad
at rIP: ... (core_get_turbo_pstate+0xa/0x80)` → `Kernel panic`。
WHPX 不模拟 `0x1ad`，未检查访问直接致命 → 排除 `intel_pstate.ko`。
它是**间歇性**的（取决于模块加载时机），极易误判成随机崩溃。

窗口侧三个独立小 bug：**① 16 个黑色窗口**（crosvm 给每个 scanout 建窗且带 `WS_VISIBLE`）；
**② 去掉 `WS_VISIBLE` 后 0 个窗口**（`WS_POPUP` 不带 `WS_VISIBLE` 就是隐藏的，
crosvm 自己从不调 `ShowWindow`）→ 在 `Surface::new` 里当 `!display_params.hidden`
时显式 `window.show()`；**③ 窗口 1×1**（Windows 版 `NoopWindowManager` 不做尺寸计算）
→ 换真实实现按显示器工作区等比缩放，窗口变成 `1280x720 @ (160,70)`。

### 4.3 网络链：为了 `dumpsys SurfaceFlinger` 自己补 slirp hostfwd

画面卡住时需要 `dumpsys SurfaceFlinger`，要 adb 就得先有网络。三层障碍：

- Windows 版 `--net` 编译期排除：`#[cfg(all(unix, feature = "net"))]`；只有 `--vhost-user-net`
- `let disable_access_to_host = !cfg!(feature = "guest-to-host-net-loopback");`
  默认 `true` —— **guest 连宿主都访问不到**，`adb connect 10.0.2.15` 直接超时
- vsock 只支持 guest 主动发起，adbd 监听 vsock:5555 但宿主无法主动连入

做法：启用 `guest-to-host-net-loopback` feature；在 vendored `libslirp-rs` 自己声明并封装
`slirp_add_hostfwd`（上游 `libslirp-sys` 只导出 `slirp_init`/`slirp_cleanup`）：

```rust
extern "C" {
    fn slirp_add_hostfwd(
        slirp: *mut Slirp, is_udp: c_int,
        host_addr: in_addr, host_port: c_int,
        guest_addr: in_addr, guest_port: c_int,
    ) -> c_int;
}

impl<H> Context<H> {
    pub fn add_host_forward(&mut self, host_addr: Ipv4Addr, host_port: u16,
                            guest_addr: Ipv4Addr, guest_port: u16) -> std::io::Result<()> {
        let ret = unsafe {
            slirp_add_hostfwd(self.slirp, 0, host_addr.into(), host_port as c_int,
                              guest_addr.into(), guest_port as c_int)
        };
        if ret < 0 { return Err(...); }
        Ok(())
    }
}
```

在 handler 里接线：

```rust
let adb_port: u16 = std::env::var("EASYDROID_ADB_PORT")
    .ok().and_then(|v| v.parse().ok()).unwrap_or(5555);
context.add_host_forward(Ipv4Addr::LOCALHOST, adb_port, dhcp_start_addr, adb_port)?;
```

日志实证：`slirp: forwarding 127.0.0.1:5555 -> 10.0.2.4:5555` /
`net_syslog.log: vhost-user net device ready, starting run loop...`。
`adb connect` 从 failed 变 `offline`（端口通了），补 `service.adb.tcp.port=5555` 后
guest 出现 `adbd listening on tcp:5555`。

**但最后一步卡住**：guest 内核里只有 `virtio_blk`/`input`/`gpu`，**没有 virtio_net**；
crosvm net backend 进程在跑、`create_vhost_user_net_device` 也在，PCI 设备却没枚举出来。
「要 dumpsys 必须 adb、要 adb 必须补 virtio-net」三个问题串成一条链。

## 五、18 小时：把静默失败一个个变成会说话的错误

到 12 月 19 日，网络通了、HWC「看起来对了」，窗口还是一张黑图。
先确认到底在不在画：`SurfaceFlinger is starting` 有；`presentDisplay called` 最多 70+ 次
但很多是 `empty composition`；host 能看到 `glDrawArrays`、`glEGLImageTargetTexture2DOES`、
`glBufferSubData`；`gpu cmd: ResourceFlush` 24 次——**guest 确实把帧 flush 到 host 了**。
于是往下钻，逐个揪出静默失败：

**`initGl` 在 FrameBuffer 初始化之前调用**：`render_thread.cpp` 在 `FrameBuffer`
异步初始化完成前就调 `initGl`，`m_glInfo` 从未创建 → **所有 GL 命令被静默丢弃**。
挪到 `waitUntilInitialized()` 之后，GL 管线才通。

**flags 探针把流「撕碎」**：host 用 4 字节探针同步 guest clientFlags，
原实现只认 renderControl opcode，GL 命令（opcode ≥ 2048）全被当垃圾逐字节丢 →
流撕碎，出现 `opcode=1112014848`（=50.0f）浮点垃圾包头。
修法：只认 `firstWord==0 && secondWord 是合法 opcode`，否则不动。

**包头合法性 + 别要求 4 字节对齐**：一度顺手加 `packetLen % 4 == 0`，
结果 `glEGLImageTargetTexture2DOES` 长度 3985/1179 被误弃 → 流全错位。
GLES 包不保证 4 字节对齐，检查去掉。

**`type1Read` 的「放不下」**：`ring_stream.cpp` 中 `type1Read` 遇到放不进剩余 buffer
就 `return` 不消费，而 `readRaw` 的 `while (count < wanted)` 无限重试 →
host 日志每秒几万行 `type1Read hdr i=0/1 off=786432 size=653`，`main_stderr` 涨到 6GB。
修法：部分拷贝 + 余量 stash（`mReadBuffer`），消费掉 ring entry，下次从 stash 续上；
又加 `stuckOnSameHeader` 判断，比较循环前后 buffer 头，一样就丢 4 字节重同步。

**`system.img` 从来没更新过（花了最久）**：改了一堆 `frameworks/native`
（AutoBackendTexture）、`external/skia`、`frameworks/base`（SystemUI）的代码，
一直以为「改了生效了但没用」——直到发现**一直只上传/部署 `vendor.img`**，
`system.img` 还是 12 月 13 日的旧镜像，所有 system 侧改动和诊断日志都没在 VM 里跑过。
补救：`system.img` 731MB，GitHub 代理 150KB/s 直下太慢 → 远端按 8MB 分块算 md5，
本地比对后只对坏块发 HTTP Range 请求补下来写回对应偏移；第一次 88 块坏了 60 块
（断点续传拼错过），同样逐块修到 MD5 完全一致。

**`glBufferSubData` 把 payload 送去了另一个 ring**：guest 的 `gl2_enc.cpp` 只
`alloc(8 + 4 + 4 + 4)`（20 字节包头），而 `totalSize` 已含 payload，
随后 `stream->flush()`、再用 `writeFully` 把长度和 payload 送到 **type3 ring**；
host 从 type1 读到包头却去读数据 → 两 ring 交织，顶点浮点被当包头
（`opcode=1115684864`=64.0f、`opcode=1112014848`=50.0f）。
修法：整包一次 `alloc(totalSize)`、payload 用 memcpy 内联；
`glBufferData`、`glTexImage2D`、`glTexSubImage2D` 同病一并改。

**shader / program 名字空间错配**：`glCreateShader` 用 `ShaderProgramType` genName，
后续所有查找（glShaderSource/glCompileShader/glAttachShader/glLinkProgram/glGetShaderiv…）
却用 `NamedObjectType::SHADER_OR_PROGRAM` → 全部 `GL_INVALID_VALUE 0x501`，
Skia 拿不到链接好的 program，SurfaceFlinger 卡在 `readFully`。
`glCreateProgram` 同理，统一枚举解决。

**`getGLString` 返回 NULL → SurfaceFlinger 段错误**：`GLExtensions::initWithGLStrings`
把 `glGetString(...)` 直接交给 `String8::setTo()` → `strlen(NULL)` → SIGSEGV。
修法：host 四个标准 GL 字符串永远非空；guest 所有 NULL 出口换合法兜底；加非空保护。

**最后一击：`gfxstream_display` feature 没开**：`gpu_display/src/gpu_display_win/surface.rs`
里 `#[cfg(feature = "gfxstream_display")] extern "C" { fn gfxstream_backend_setup_window(...); }`，
而构建命令是 `--features gfxstream,whpx,guest-to-host-net-loopback` →
那行被 `#[cfg]` 直接编译掉 → gfxstream 永远拿不到窗口。后果在 `frame_buffer.cpp` 的
`postImpl`：`if (m_subWin) {...} else { /* don't display anything */ }`，
`m_subWin` 为空，每次 post 静默丢弃（实测 `postImpl` 33 次、`DisplayGl::post` 0 次）。
补开后链接报 `LNK2019: __imp_gfxstream_backend_setup_window` → 换新的
`gfxstream_backend.lib` → 动态导入新 DLL 报 `0xC0000135` → 补 DLL。
结果：`DisplayGl::post` **0 → 120 次**，`layers=1`、`cb≠null`、`overlay=1`、`surface≠null`。

窗口也随之从 1×1 `WS_POPUP` 变成有标题栏与任务栏按钮
（实现 `WindowManager::set_initial_window_pos`，`dw_style` 改
`WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN`）。到 12 月 19 日深夜：能启动、能合成、
`DisplayGl::post` 120 次，但客户端区仍是一张黑图。

**12 月 20 日黑帧最后一刀**：根因不在链路，而在合成方式——gfxstream 下
`GuestComposer` 的 Device 合成路径产出黑帧。强制 `GuestComposer::validateDisplay()`
全部走 Client 合成后，**桌面终于可见**。

### 5.1 同期补上的基础设施

- **键鼠**：host 事件到达 crosvm 并 dispatch 到 `Touchscreen`，guest 却收不到。
  根因是 `devices/src/virtio/input/mod.rs` 把 Windows 命名管道空闲读的 `WouldBlock`
  （`ERROR_NO_DATA`, os error 232）当成设备断开，三个输入 worker 启动约 5 秒后全退出。
  改为 `WouldBlock` 就 sleep 1ms 继续轮询 → EventDevice drop 3→0，触摸键盘都通。
- **电池**：把 `GoldfishBattery`（MMIO + AML + IRQ）移植到 Windows 设备注册处，
  加 `--battery type=goldfish`，`healthd: battery l=50 v=0 t=0.0 h=1 st=1
  c=900000 fc=300000 cc=10 chg=a`。
- **去掉终端黑框**：① 主程序改 `#![cfg_attr(windows, windows_subsystem = "windows")]`
  （PE subsystem=2）；② broker `spawn_unsandboxed_child` 给子进程加 `CREATE_NO_WINDOW`；
  ③ app 侧由 Rust 直接 spawn crosvm，修掉 `curl.exe`/`wmic.exe` 探测的控制台窗口。

### 5.2 12 月 25 日当时的现状与教训

| 项 | 状态 |
| --- | --- |
| BOOT_COMPLETED / 中文 Lawnchair 桌面 | ✅ SwiftShader 与硬件 Vulkan 都能到桌面 |
| 键鼠 / 电池 / 中文时区 | ✅ |
| 硬件 Vulkan | ⚠️ 能到桌面，但 guest `RenderThread` 随机 `SEGV_ACCERR`（8 次，settings/systemui/lawnchair；`#00 memmove` 在 `/dev/dri/renderD128` 映射，故障地址在页边界、`len 0x3000`＝ASG ring 存储 12288 字节）；SwiftShader 参考 run 为 0 |
| D3D11 + wsi=vk | ⚠️ 0 崩溃但 present 只爆一小段就停（22 次 vs 2000+）→ `ANR in com.android.systemui` → `BOOT TIMEOUT`；host 停在 `FrameBuffer::postImpl`；`-c 8`、关开机动画都不能绕过 |
| 网络 | ⚠️ initramfs 缺 `virtio_net.ko`；补齐后暴露 crosvm vhost-user-net 的 `WorkerNotFound` bug（`Option<&Option<_>>` 恒为 `Some`），已修，eth0/ping 尚无证据 |
| 声音 / 低内存 / 开机动画 / 多分辨率 / 窗口缩放 | ❌/⚠️ 见下文各节 |

当时写下的八条教训：
**① 能编译 ≠ 会执行**（VSYNC 缺失、参数顺序、power mode、feature 未开、image 未更新）；
**② 日志要打在返回处不是入口**（入口打印的是未初始化输出参数，白追一轮）；
**③ 一个变量一次改动**；**④ `Unsupported` 是有语义的**；
**⑤ 别顺手扩大排除范围**（多排 `goldfish_address_space.ko` 直接打死 ASG）；
**⑥ 「链路通」≠「有人在送帧」**；**⑦ 把静默失败变成会说话的错误**；
**⑧ 截图要置顶**（`CopyFromScreen` 前 `SetForegroundWindow` / `SetWindowPos(HWND_TOPMOST)`）。

---

## 六、桌面可见之后：两具尸体，别急着并案（12 月 26 日）

上午把 host 侧崩溃按住（呈现路径改走 `EASYDROID_POST_MODE=blit`，配合 Y-flip DLL；
F 组 host 崩 0/6），桌面总算能看见了。可日志里同时躺着两种死法：

- **native**：`Fatal signal 11`、`SEGV_ACCERR`、`#00 memmove`，`#01` 落在
  `/dev/dri/renderD128` 映射里，进程是 `settings` 或 `systemui` 的 `RenderThread`；
- **Java**：`FATAL EXCEPTION: AsyncTask #4`、`Can't create handler inside thread ...
  that has not called Looper.prepare()`，栈顶 `AssistManager.<init>`。

它们看着都像「图形栈还没稳」，实为两个互不相干的 bug。最容易并案的是 16:14 那次：
先有 SystemUI native SEGV，重启 3.5 秒后又爆 Java FATAL。
但下午 `vp-1280x720` 与 `asgfix-1280` 两轮里**没有前置 SEGV**，SystemUI 照样 FATAL。
第一条纪律：tombstone 和 Java 栈分开归档、分开治。

### 6.1 `/dev/dri/renderD128` 上的「代码」，其实是个指针

四份 tombstone 签名像是同一个人写的：

| 进程（tid=RenderThread） | `rdx` | 高度 = `rdx`/512 | 越界字节 | `#01 pc` |
| --- | --- | --- | --- | --- |
| settings | 0x3000 | 24 | 52 | 0x4306b |
| settings | 0x3400 | 26 | 320 | 0xc3067 |
| settings | 0x3a00 | 29 | 140 | 0x83067 |
| systemui | 0x3c00 | 30 | 360 | 0xc3067 |

前一天据此怀疑 ASG ring 页边界（`0x3000` 是 ASG ring 存储），
但 `rdx` 在 0x3000～0x3c00 间变化，不对。
破绽在 `#01` 的来历：`memmove` 入口第一条是 `push rbx`，崩溃时 `[rsp]` 压着保存的 `rbx`，
恰好等于**目的指针**（ASG 写缓冲里那个包）；debuggerd 把栈上这个值当成返回地址再减 1，
于是「返回地址」落进 ASG 映射，例如 `dst − ASG base − 1 = 0x4306b`。
**那不是代码，是一个数据指针。**

真正的返回地址在 `[rsp+8]`。F4 那份是 `0x70338968682c`，
减 `libGLESv2_enc.so` 加载基址正好是 ELF 偏移 `0x6a82c`——
`0x6a827 call memcpy@plt` 的下一条指令。函数在 `0x6a77a` 写 `opcode 0x86e`
（2158、`OP_glTexSubImage2D`），栈上参数依次为 `width=28`、`height=24`、
`format=0x1903`（`GL_RED`）、`type=0x1401`（`GL_UNSIGNED_BYTE`）、`pixels=…`。
**调用点是 `glTexSubImage2D_enc`，不是 ASG。**

**512 个字节一行，只保证最后一行有 28 个字节**：hwui/Skia 用
`glPixelStorei(GL_UNPACK_ROW_LENGTH, 512)` 上传 glyph atlas 子矩形（宽 28），
GL 只保证从 `pixels` 起能读 `(height−1)×rowLength + width×bpp` 字节，
最后一行只需 28 字节；但 encoder 的 `pixelDataSize()` 按整行 pitch 算 `512×height`
（`height=24 → 12288 = 0x3000`，与 `rdx` 分毫不差；其余三例 0x3400/0x3a00/0x3c00 全中）。
此前把 `glTexSubImage2D_enc` 改成「整包一条 type1」后，当子矩形贴着 512×256 atlas 底边
（`yoffset + height = 256`），一把 `memcpy` 会多读 `xoffset` 字节——四例分别
52/320/140/360，全小于 512；`fault` 页正好是 0x20000 字节 scudo secondary 分配后的
`PROT_NONE` guard page，于是 `SEGV_ACCERR`。
`base = fault − 0x20000`、`src − base = yoffset×512 + xoffset` 四例全中。

这也解释了为什么 13:33 给 `ring_stream` 加完校验（`gfxstream` e1e4cef，
DLL `E19A512A…`）后 13:40 的 F4 轮照崩：崩溃时数据还没进 ring，host 根本还没被调用。
加固本身保留，但不是这个 bug 的解。

**修法**：用 `getUnpackingOffsets2D` 拿到 `bpp`/`startOffset`/`pixelRowSize`/
`totalRowSize`/`skipRows`，逐行只 `memcpy(width×bpp)`、行尾 padding 填 0；
紧凑布局仍走整段拷贝；校验和 `addBuffer` 改读新写的目的缓冲。
只重编 `libGLESv2_enc.so`：566,960 → 567,696 字节，
build-id `7f48b1ea…` → `0175d581…`，sha256 `ede495db…` → `c6afc955…`。
打进 `vendor.img`（`31E098AA…`）后 `asgfix-1280` 空载跑满 600 秒
（期间点开 Settings 和 Android 12 彩蛋页）：**Fatal signal 11 = 0、SEGV_ACCERR = 0、memmove = 0**。
同文件 `glTexImage2D_enc` 还留着同款整段 `memcpy`，暂无发病证据，是明确的一刀 follow-up。

### 6.2 Handler 的「一分钟后」：不是定时器，是导航栏没开

`StatusBar.startActivityDismissingKeyguard()` 构造 Runnable，
`executeRunnableDismissingKeyguard()` 用 `AsyncTask.execute()` 丢到没有 Looper 的线程；
Runnable 第一行 `mAssistManagerLazy.get().hideAssist()` 是进程里**首次**构造 `AssistManager`，
其构造函数 `new AssistDisclosure(context, new Handler())` 要求当前线程有 Looper →
`RuntimeException`，SystemUI 被 kill。

根子在 AOSP 版本：`android-12.0.0_r34` 缺 12L 的 `c1858ca`
（《Change AssistManger to use dagger’s @Main Handler》，Bug 206105669）。
照上游改为注入 `@Main Handler uiHandler` 传给 `AssistDisclosure`，
并在 lambda 加保险：不在主线程时
`mHandler.post(() -> mAssistManagerLazy.get().hideAssist())`，确保首次构造在主线程
（12.0 还留着 12L 已删的 `mOrbController`）。验证版 APK 额外加
`Log.w("SysUIJavaFix", … new Throwable("caller"))` 抓触发者。

「到桌面 1–2 分钟后必现」是个误读：本镜像 framework-res 里
`config_showNavigationBar=false`，没有导航栏，`NavigationBarController.createNavigationBar()`
直接返回，AOSP 12 开机唯一会在主线程预热 `AssistManager` 的
`NavigationBar.addNavigationBar()` 不执行，`AssistManager` 一直是未实例化的 Dagger Lazy。
直到**第一次由 SystemUI 代发 Activity 的用户操作**（长按 QS 磁贴、通知栏空态「管理通知」、
音量面板齿轮）才走到这个 lambda。

实锤：18:30:29 起的一轮出现 **5 次** `SysUIJavaFix: startActivityDismissingKeyguard`，
调用栈 `StatusBar.lambda$postStartActivityDismissingKeyguard$29(StatusBar.java:3378)`
← `Handler.handleCallback`（主线程），第一个 Intent 是
`android.settings.panel.action.INTERNET_CONNECTIVITY`——Quick Settings 的 Internet 面板被点开。
**不是定时器，是人的手指。**

新 `SystemUI.apk`（`65F513AA…`，17,562,173 B）进 `system_ext.img`（`A92AA6CB…`），
`sysui-1280` 空载轮 5 次真实触发：**FATAL EXCEPTION 0、Fatal signal 11 0**，
SystemUI pid 2374 一直活到 18:34:36（约 6 分钟）。
该轮 harness 18:33 传输中断未写 summary，结论从 `serial-hvc1.log` 手工核出，
属「首次上机通过」，仍欠 1–2 轮 1280/1600 复验。补丁收进 windydroid `patches/`（`027ac7a`）。

### 6.3 12 月 27 日的反转：`0xC0000374` 不是 F1，是 host GL 并发

12 月 27 日键盘 LL 钩子调试期间，13:01:01.480 串口打出 `EASYDROID dnsok=1`，
2 秒后 `main_syslog.log` 连续两条
`ERROR gpu_display::gpu_display_win::keyboard_input_manager] Unhandled scancode while handling key event.`，
13:01:06.917 起 broker `Forcibly closing child`，13:01:10.412 报
`exit code: -528481420 = 0xe0800374`（ProcessType Main + NTSTATUS `0xC0000374` =
`HEAP_CORRUPTION` 堆损坏），从 `dnsok` 到退出只隔 9 秒。
当时给「F1 → scancode → VM 退出」标了「时间相关性强、非铁证」：
09:59/10:31/11:26/12:13 四次早退（111/122/140/184 秒）都没有 scancode，
而 12:34 有 4 条 scancode 却没退出。

**14:10 minidump 符号化推翻了这个推测**：crosvm Main 进程是原生堆损坏崩溃，
崩溃线程是 gfxstream RenderThread，栈在
`releaseGlContext → eglMakeCurrent(NULL) → flush() → ANGLE`；
之前几份 dump 分别落在 `glBlitFramebuffer` 之后、`TransferRead → glReadPixels`
（**没有持有** `hostGlCommandMutex`）等不同位置。
F1 的两条 `Unhandled scancode` 只是另一个线程在崩溃之后打的，与崩溃无关。

给 `virtio_gpu_frontend.cpp` 的 `transferReadIov` / `transferWriteIov` 入口加
`hostGlCommandMutex`（递归锁，11 行），增量编译 49 秒出新
`gfxstream_backend.dll`（sha256 `AF326910…`）。之后
`easydroid-smoke --timeout 420 --soak 60` **18/18 PASS**（含 settings_roundtrip、
home_key、soak_alive）；带 `gsz1_913230.apk` 的那轮 18/21，crosvm 与 soak 全活，
3 个 FAIL 是 guest 侧 Lawnchair `Application Error` 弹窗，不是 host 崩。
基线崩率约 6/21，两轮干净只能算中等偏强信号，不是统计证明。

**一天半里三条「看似同源」的崩溃，没有一条真的是同一回事**：
glyph atlas 越界读、缺 12L 的 Handler 补丁、gfxstream host GL 并发——
而且第一条的「ASG ring 页边界」和第二条的「一分钟后定时器」、
第三条的「F1 按键」全是被相关性误导的假线索。

## 七、让「看起来能用」变成「真的能用」（12 月 26 日晚 ～ 27 日）

### 7.1 窗口缩放：一根从来没人发的消息

letterbox projection 与 pointer transform 只在 `Surface::new` 算过一次：
Surface 刚建时窗口 1×1、client 0×0，投影框 0×0；gfxstream fallback 用 framebuffer
的 1280×720 顶上，随后窗口管理器把 client 调到 1280×720——**恰好一致**，
所以初始画面看着对。一旦拖边、最大化、Snap 或还原，`WS_CHILD` 子窗口几何就不再跟着动。

grep 一下根因很清楚：`WM_USER_HOST_VIEWPORT_CHANGE_INTERNAL` 全源码树只有定义、
解码和分支，**没有任何 `post_message` 发送者**；`on_host_viewport_change` 是死代码，
`update_host_viewport_size` 只在 `Surface::new` 被调过一次。补上闭环（crosvm `1075a73`）：

```text
WM_SIZE（非最小化）
  → get_client_rect
  → update_host_viewport_size
      → update_host_guest_transforms
      → gfxstream_backend_setup_window
          → moveSubWindow → PostCmd::Viewport → 重贴最后一帧
      → 更新鼠标 host→guest transform
```

外加 3 个单测（`gpu_display` 20 passed）。上机截图（`vp-1280x720`，新 exe `EED1410D…`）：
1600×1000 外框 → client 1584×961 → `wx=0 wy=35 ww=1584 wh=891`，上下各 35px 黑边；
1000×800 → client 984×761 → `wy=103`、高 554，黑边 103/104；
最小化跳过，还原 1280×720 时 `wx=26`、`ww=1211` 左右 pillarbox。
`setupSubWindow enter` 从旧 exe 1 行变 2 行，resize 各多一行，整轮共 6 行。
**1600×1000 与 1000×800 都是居中黑边、16:9 不拉伸。**
未做：真·全屏（`BorderlessFullScreen` 仍被 `window_manager` 忽略）、
高 DPI 清晰度（进程 DPI-unaware，>100% 时整窗位图拉伸会糊）。

### 7.2 多分辨率与低内存：数值对上了，语义还没对上

多分辨率由 `ff0addd` 收掉一部分：`Resolution::validate` 与 `Resolution::clamped`
共用常量（320..3840 × 320..2160、dpi 120..640），`--gpu`、`multi-touch`、cmdline
三处消费者用同一个 clamp 结果（此前 validate 最小高 320、clamp 240、无上限）。
host 开始多发 `androidboot.easydisplaydpi=<dpi>`，但 **dpi 仍不改 UI 密度**：
HWC 只写 `xdpi/ydpi` 到模式元数据，SurfaceFlinger 逻辑密度看 `qemu.sf.lcd_density`，
无则回退 `ro.sf.lcd_density=320`，vendor early-init 还没有
`setprop qemu.sf.lcd_density ${ro.boot.easydisplaydpi}`。
guest HWC 刷新率硬编码 **160Hz**（`hwservicemanager.external.displays` 第 5 个整数被忽略），
让合成白跑 2.67 倍。实测 1600×900 到过 Lawnchair focus，
1024×576 的 `GC:createDisplay id=0 1024x576 dpi=160/160 rate=160` 也对，
但后者未空载到桌面，且已有 cmdline 全被 harness 写死 160 dpi，`dpi≠160` 从未上机。

**2048 MiB「不稳」没有 OOM 证据**：12-25 唯一完整到 Launcher 的 2048 样本
（硬件 Vulkan 路线）home 时 balloon stats 是
`available 1262 MiB / total 1968 MiB`、`disk_caches 433 MiB`、`swap_in=swap_out=0`；
整份日志 `Out of memory`/`oom-kill`/`lowmemorykiller: Kill`/`page allocation failure` 全为 0。
同轮 9 次 `Fatal signal 11` 与 4096 参考跑 11 次同签名——旧「不稳」其实是 Vulkan SEGV 账。
但也不能宣布 2048 稳定（默认 host ANGLE + blit 下还没有样本，默认仍 3072）。
`64fc5ad` 加了 opt-in `EASYDROID_CROSVM_INIT_MEM_MB`：设了多传 `--init-mem`，
让 balloon 开机预充气（上限 − init-mem），WHPX balloon 真能还内存
（`WHvUnmapGpaRange` + `OfferVirtualMemory`）；此前 `balloon_actual` 一直是 0。
这条路径**未上机、默认不传**。zram 别开（5.10 guest 一开 swap 就 `do_swap_page` panic）。

### 7.3 卡顿、声音、存储、内存：三噪声与四个落地项

`top` 里 400% CPU 有 200% idle，系统却卡得没法用。三个叠加噪声：
① cuttlefish `libgoldfish-rild` 在没有 qemu modem 端口时 `mainLoop` 空转、不停 `RLOGD`；
② KFENCE 的 preemptible BUG 栈反复刷串口；
③ hwcomposer 每帧 12 条 `EASYDROID` ALOGW 经 `androidboot.logcat=*:i` 全走串口。
boot 脚本 `ctl.stop vendor.ril-daemon`、参数加 `kfence.sample_interval=0`、
hwcomposer 日志降 `ALOGV` → **4 核 388–389% idle、0% sys、0% iow，logd 从 top 消失**。

**声音**：5.10 内核无 virtio-snd，本轮把 `CONFIG_SND_VIRTIO` 编进 `kernel-ranchu`、
vendor 补 Audio HAL（448 帧），媒体流能出声（`Sample rate 48000 Hz, HAL frame count 480`）。
但延迟仍大：旧 HAL 下 AudioFlinger track 报 `Latency 494ms`，
AudioTrack buffer `FrmCnt=22448 = 23×976`（→ afLatency ≈ 509 ms）来源未查清。
crosvm `win_audio` 把中间重采样缓冲 `PERIOD_COUNT` 从 4 降到 2 试验，
44.1k/48k 两版轮流试——能出声，离「不难受」还差得远。
12-27 又把 vendor policy primary output `samplingRates` 从 44100 改 48000 写回镜像，
冒烟 `audio_output_48000` PASS，但这只证明输出线程采样率，人耳与延迟测量仍欠。

**存储与内存**：内存 1024–16384 MiB 可调（默认 4096，stepper + 预设）；
userdata 默认 6 GiB，设置调大后下次启动前自动 `e2fsck -f -y` + `resize2fs`
原地扩容、**数据保留**（静默用 WSL e2fsprogs 1.47.2 兜底、失败回滚、只增不减），
设置页直接写「当前 8 GB → 下次启动自动扩容到 16 GB」。

**输入**：26 日晚试过把按键注入改成写 guest console named pipe，实测不生效
（写 `input keyevent KEYCODE_APP_SWITCH` 焦点不动）。改回 adb：
`adb connect 127.0.0.1:<adbPort>` 后 `adb shell input keyevent / tap / swipe`，
开机每 0.8 s 重连、连上后每 10 s 续连。旧配置的 `default` 方案是 0 个绑定，
现默认自带 **Esc→返回、F1→主页、F2→最近任务**，工具条也有三个按钮。

### 7.4 独立模拟器窗口：它从出生起就是 about:blank

`emulator.html` 打开后一直白屏：没有工具栏、没有「按键映射」按钮。
几轮都在查「crosvm 子窗口怎么嵌进 Tauri」「pid 是否筛错」「z-order 是否盖住」——方向全错。
用 WebView2 CDP 远程调试端口 9222 看到真相：目标列表里该窗口标题与 URL 都是
`about:blank`，`Page.navigate` 也超时——**页面从来没加载过**。
差别只在创建时机：overlay/panel 在 `lib.rs` setup 阶段预建（隐藏），
emulator 却在 `open_emulator_window` 里现调 `WebviewWindowBuilder::build()`，
在这个 Tauri 2.12 + WebView2 构建下拿到的 webview 就停在 `about:blank`。

修法（`cb99bf1`）：setup 里预建并 `visible(false)` 加载 `emulator.html`；
`open_emulator_window` 发现已存在就 `show()` + `set_focus()` +
`emit_to("emulator", "emulator-show", ())`；页面监听 `emulator-show` 重置
`booting`/`percent`、重绘、`embedEmulator()`、`pollBoot()`，
且 `pollBoot` 见 `progress.running && !embedded` 再 `await embedEmulator()`
（页面在 app 启动时加载，那时 crosvm 窗口还不存在，第一次 embed 必然失败）。

12:34 真机验证：CDP 出现 `EasyDroid 模拟器 | http://tauri.localhost/emulator.html`；
窗口先显示启动进度页与工具栏，`dnsok`（boot 约 135 秒）后变成 Android 桌面；
点「按键映射」显示「当前方案有 3 个按键」；点「返回」后 `dumpsys` 焦点从
`com.android.settings` 回到 `app.lawnchair`。尾巴：面板「adb 未连接」是启动时的旧快照文案 bug。

**鼠标「像失灵了一样」**：`CompiledScheme::from_config(&config.key_map, true, surface)`
第二参数 `capture_mouse` 写死 `true`，方案带瞄准/开火绑定时，全局 `WH_MOUSE_LL`
钩子会吞掉**全系统**鼠标事件。修法（`8bc16c6`）一行：`true → false`。
全局输入钩子默认值永远应是关，由看得见的开关打开——一行 true 能让整台电脑鼠标像坏掉。

**键盘 LL 钩子**：临时文件日志 `D:\EasyDroidData\logs\hook-debug.log` 实证钩子活着：

```
install keyboard=36607ff mouse=4a50eed err=0
hook vk=27 name=Escape bound=true capturing=false
inject ok=true
hook vk=112 name=F1 bound=true capturing=false
inject ok=false
```

`SetWindowsHookEx` 返回非零句柄、`err=0`，按键进 `keyboard_proc`，F1 `bound=true`；
`inject ok=false` 是开机完成前 adb 未上线的必然结果。**钩子与注入路径分离验证清楚**，
而之后的 VM 退出已由 6.3 节证伪为 host GL 并发崩溃，与 F1 无关。

### 7.5 冒烟工具、ARM 转译、Lawnchair 与前端重做

- **`easydroid-smoke`**（`8aba84d`）：与桌面 App 共用 `build_crosvm_launch_spec`，
  等串口 `EASYDROID dnsok=` 后用 adb 跑检查并写 JSON 报告：开机、adb、native bridge、
  launcher 焦点、包数量、Settings 往返、HOME、crash buffer、tombstone、dmesg、
  crosvm 存活、`device lost`、`AudioOut` 采样率，加可选 APK 安装/启动/不崩与 soak；
  不传 APK 基线 15 项。09:56 14/14、11:04 16/16、11:32 15/15（boot 144s）；
  11:56 13/15 卡 `launcher_focus`（开机焦点查询时序抖动），加重试（`594b777`）
  后 12:00 回 15/15，11:53–12:00 三轮 boot 134–135 秒。
- **ARM 转译**：`images-houdini-1280`（默认）与 `images-mini160`（libndk）两套，
  `armTranslation` 可选。ndk 补 23+23 个 `libndk_translation_proxy_*` / `exec_region`
  后仍崩 `AppProcessPostInit → pthread_exit → __cxa_thread_finalize`；
  houdini 确认 Java 加载器真调进 `libhoudini.so`，随后游戏在 Houdini 致命处理里
  故意写 `0xdead0000` 触发 trap，以 `Fatal ID 0x1901d1`、`SIGABRT` 收场。
  tombstone 0 字节导致 first fault 缺失。
- **Lawnchair QuickStep 弹窗**：根因不是 AOSP 警告，是 Lawnchair 12.1 α4 只支持
  API 32 而 guest 是 API 31，`compatible=false` 弹「Incompatible System Integration」
  并让 `TouchInteractionService.onBind()` 返回 null。三次 smali 补丁全真机失败并回滚：
  强 `recentsEnabled=true` → `InflateException`；改名+弹窗 no-op → `NoSuchFieldError`；
  精简 NPE 守卫+no-op → `IncompatibleClassChangeError`。需 API 32 的 Lawnchair 或 AOSP 源码重建。
- **开机提速**：`easydroid-reinput.sh` 固定 `sleep` 改有界轮询，稳态 148–151s → 134–144s
  （冷首启 281s 是 zygote 首次校验，未动）。
- **前端与窗口**：Material 3 重做（windybbs 色板、Roboto Variable、64px top app bar），
  修 `savePrefs` 只写 localStorage 导致选中态回弹；模拟器窗口重做 MuMu 风格深色顶栏，
  按键映射与启动日志收进窗口内；「弹出到桌面」改 `SetParent(NULL)` + 恢复 `WS_CAPTION`
  + `SWP_FRAMECHANGED`（EnumWindows 验证 `parent=0`、`style=0x96CF0000`）；
  分辨率加 1366×768 / 1440×900 / 2560×1440 预设与 320–3840 × 320–2160 自定义；
  `EasyDroid_0.2.0-alpha_x64-setup.exe`（321 MiB）已打包。
- **安装器（设计未实现）**：自带约 34 MB crosvm 运行时，8.17 GB AOSP 镜像不随包，
  按 `windyaosp` `manifest.json` 的 size + sha256 缺啥下啥、续传/重试，最后写
  `installed.json`；`userdata.img` 存在不覆盖。设计在 `docs/installer-design-20261227.md`，
  下载器与 NSIS 钩子仍欠着。

## 八、Cuttlefish 迁移与 A17 / Flounder bring-up（12 月 26 日 ～ 2027-01-02）

### 8.1 阶段 1：dry lunch（12 月 26 日）

`windydroid` 的 `feat/cuttlefish-rebase`（worktree `D:\windydroid-cf`，`c18eaa1`）
把产品继承从 `sdk_phone64_x86_64.mk` 换成 `aosp_cf.mk`、BoardConfig 换成
`vsoc_x86_64/BoardConfig.mk`；删 goldfish 的 allocator/mapper/ro.hardware 拼装，
但**保留** goldfish-opengl 改写（cuttlefish 的 `device.mk` 也把它加进
`PRODUCT_SOONG_NAMESPACES`，`hwcomposer.ranchu` 还得靠它）。
换基后是另一套世界：u-boot 当 BIOS、boot header v4、vendor_boot、AVB=true、
userdata 550 MiB → 6 GiB、super 4 GiB → 7 GiB，再加 composite 盘、vsock、bootconfig。

临时产品 `easydroid_cfstage1_x86_64` 做了一次 dry lunch（`LUNCH=0`）：
x86_64 + x86、boot header 4、`BOARD_AVB_ENABLE=true`、super `7516192768`、
userdata `6442450944`、u-boot.rom 生效，`PRODUCT_PACKAGES` 883 个 =
aosp_cf 881 + Lawnchair + 权限 xml。**没有整编、没有镜像、没有上机、main 未合并。**

顺带戳破旧泡泡：`PRODUCT_PACKAGES := $(filter-out …)` 对继承来的包**完全无效**——
AOSP 12 `inherit-product` 只塞 `@inherit:` 占位符，展开要等所有产品 makefile 读完，
`filter-out` 当时只看得见本文件字面量。所以 `Browser2`、`Calendar`、
`Launcher3QuickStep` 其实一直在，旧产品的「精简」从未真正发生。
阶段 2 的硬骨头在 Windows 启动器：还是 goldfish 布局（`-b` 裸分区、`-p` cmdline、
`kernel-ranchu`），要适配 u-boot、composite 盘、AVB/vbmeta、vsock、bootconfig。

### 8.2 A17 全量构建与提前组件预验证（2027-01-01）

[Flounder](https://github.com/Windy-Studio-Dev/Flounder) 继承 AOSP 17（Baklava，
`CP2A.260605.016`）+ Cuttlefish `vsoc_x86_64`，不含闭源 blob，转译层转开源
Digitalis（Berberis）。2027-01-01 21:34–21:53，远端 `root@100.102.154.42`
完成全量构建，产出 28 个 img：`super.img`（1,730,126,776 B，
sha256 `5b20dcd9…`）、`boot.img`、`init_boot.img`、`vendor_boot.img`、
`vbmeta×4`、`userdata.img`（sparse 8GB）、`ramdisk.img`、`vendor_ramdisk.img`（LZ4）、
`vendor-bootconfig.img`（`androidboot.hardware=cutf_cvm`）等。
fstab 为 `fstab.cf.ext4.hctr2`，系统分区 EROFS。

A17 尚未就绪时，用本地 `kernel-6.12`（6.12.74-android16-6-g3ec022196c4e GKI，
sha256 前缀 `b28decce…`，**与 A17 编出的 kernel 完全一致**）在 Linux/A12/A34 guest
上把组件逐个打通：

| 项目 | 结果 | 证据 |
| --- | --- | --- |
| Android audio HAL（HIDL 6.0 + FMQ） | ✅ | 72000 字节写入 rc=0，指向 Realtek 扬声器 |
| hwbinder（hwservicemanager + HAL 双进程） | ✅ | 注册/发现成功 |
| virtio-gpu → DRM scanout | ✅ | 屏幕目视确认彩条+文字 |
| GLES → libEGL_emulation → gfxstream → ANGLE(NVIDIA) | ✅ | 回读 R=64/G=127/B=191 |
| Vulkan → vulkan.ranchu → VkEmulation → GTX 1060 | ✅ | 同一回读值 |
| GLES 压力 600 帧（旋转三角形） | ✅ | 0 错误 0 失配，217 μs/帧 |
| Vulkan 压力 50 帧（节流） | ✅ | 0 失配，2.6 ms/帧 |
| Vulkan 压力 300 帧 | ❌ | 宿主 ring 失步（`implausible header`、EXECBUFFER 空转），已排除节流/map 循环/传输方式 |
| 网络 slirp | ✅ | DHCP 10.0.2.4 → ping 10.0.2.2 零丢包（先 insmod failover/net_failover 再 virtio_net） |
| 输入 virtio_input | ✅ | 键盘/鼠标/多点触控 5 个 event 枚举 |
| 电池 goldfish_battery + `--battery type=goldfish` | ✅ | AC + 50% |
| A32/A34 服务链 | ✅ | hwservicemanager / servicemanager(AIDL) / minigbm allocator / surfaceflinger 存活，`dumpsys -l` AIDL 往返通 |
| composer@2.3-service（A12） | ❌ | rc=1，GET_CAPS(0x49) ENOSYS 已 shim 模拟仍死；A12 libdrm 对 6.12 ioctl 表错位，A17 用 cuttlefish 原生 composer，大概率不受影响 |

**顺带修掉两处 gfxstream 真 bug**（`D:\gfxstream-upstream`，约 40 行，待提交）：
① `host/vulkan/vk_decoder_global_state.cpp` 的
`on_vkGetMemoryHostAddressInfoGOOGLE` 只回填 `pHostmemId`、不填 `pSize/pAddress`
→ guest blob size=0 → ENOSPC，已补全；
② `host/common/external_object_manager.cpp` 的 `removeMapping` / `removeBlobDescriptorInfo`
按 `(ctxId, blobId)` 查找，但 blob 注册在 ASG ctx=1、CREATE_BLOB 在 ctx=4 → 查不到，
已加全局唯一 blob_id 兜底查找。

### 8.3 复合磁盘：从 `losetup` 失败到字节级哈希验证

最初 `mkdisk-a17b.sh` 用 `sudo losetup -f --show` + `${LOOP}p1…p8` 失败（分区节点未扫描），
脚本 CRLF 又导致 `a17-disk.img\r`，`set -e` 被管道吞掉，数据实际没写进去。
改为**不依赖分区节点、按扇区直接写**。随后发现两个决定性事实：

1. `BOARD_SUPER_PARTITION_SIZE = 8589934592`（8 GiB），GPT 里 super 必须是 8 GiB 而非 1.6 GiB；
2. `super.img` / `userdata.img` 是 **Android sparse 格式**（magic `0xED26FF3A`，
   chunk 头 `{u16 type; u16 rsvd; u32 chunk_sz; u32 total_sz}` = 12 B，
   展开 8 GiB 但实际数据仅 1.617 GiB），直接 `dd` 进分区必然无效。

写了 `sparse2disk.py` 跳过 `DONT_CARE` 空洞直写目标偏移（不产生 16 GiB 中间文件），
用远端 `simg2img` 展开的 `/tmp/super.raw` 逐 1 GiB 窗口交叉校验：

```text
本地 super 区 win0 3578316f694c4d191aed631416afd94189c6795ec2babb3f65c59976672dcf5f == 远端
本地 super 区 win1 37b7b3b36212351f07648e990c5914ade78a12a9673afbc39b878156ca7d8af2 == 远端
win2..7 == 49bc20df…（全零块）== 远端
```

GPT 分区名对齐官方 `android_composite_disk_config()`：
`boot_a / init_boot_a / vendor_boot_a / vbmeta_a / vbmeta_system_a /
vbmeta_system_dlkm_a / vbmeta_vendor_dlkm_a / misc / super / metadata / userdata`。
补 `boot_a`、`init_boot_a`、`vendor_boot_a` 的依据是 `avbtool info_image`：
`vbmeta.img` 里有 chain 描述符（boot/init_boot）与 `vendor_boot` 的 Hash 描述符。
各分区魔数逐一验证：`ANDROID!` / `VNDRBOOT` / `AVB0` / super `@+4096 = gDla` /
ext4 `ef53`。`initrd-a17.gz`（19,180,314 B）解析确认是两段 cpio 拼接
（init_boot generic ramdisk 37 项 + vendor_ramdisk 521 项），含 `system/bin/init`、
`first_stage_ramdisk/system/etc/fstab.cf.ext4.hctr2`、`default.prop`、`ueventd.rc`。

### 8.4 首次启动：MOVBE —— 一个 CPU 代差

带 `--serial type=file,path=...,console,earlycon` 的首次启动拿到决定性日志：

```text
[    1.755843] Run /init as init process
[    1.765776] traps: init[1] trap invalid opcode ip:... in libcrypto.so[f9bae,...]
[    1.774162] Kernel panic - not syncing: Attempted to kill init! exitcode=0x00000004
Code: ... <0f> 38 f1 4b 60 0f 38 f1 43 64 ...     ← movbe
```

`0f 38 f1` = **MOVBE**。反汇编 `libcrypto.so` 的 `0xf9bae`：
`movbe %ecx,0x60(%rbx)` 前无任何特性检测分支；`init` 有 **307 处 movbe**，
`libcrypto.so` **294 处**。且 `init` 里 `movbe=307`、`ymm=0`，
排除 `-march=haswell`，正是「MOVBE 有、AVX2 无」的 Silvermont 特征。

用最小静态 init 直接向 COM1 端口打印 CPUID 并试执行 MOVBE（不依赖 stdio / /dev 节点）实测：

```text
leaf1  eax=000306e4 ebx=00020800 ecx=ff9a2203 edx=1f8bfbff
       MOVBE(22)=0  AES(25)=1  SSE42(20)=1  POPCNT(23)=1
leaf7  ebx=00000283 (AVX2 b5=0 BMI1 b3=0 BMI2 b8=0)
MOVBE reg: *** SIGILL ***
MOVBE mem: *** SIGILL ***
```

**guest CPUID 是正确的（MOVBE=0），不是 crosvm 报告错了。**
曾在 `x86_64/src/cpuid.rs` 的 `adjust_cpuid` 加掩码，实测确认是空操作并已回退。
本机编译器对照实验给出最终答案：

```text
-march=x86-64    : movbe=disabled → mov + bswap
-march=ivybridge : movbe=disabled → mov + bswap     ← 宿主 Xeon E5-1650 v2
-march=slm       : movbe=ENABLED  → movbe 0f 38 f0  ← cuttlefish vsoc_x86_64 基线
-march=haswell   : movbe=ENABLED  → movbe
```

`device/google/cuttlefish/vsoc_x86_64/BoardConfig.mk` 写的是
`TARGET_ARCH_VARIANT := silvermont` → Soong 映射 `-march=slm` → 全局发射 MOVBE。
Silvermont（Atom）支持 MOVBE，**宿主 Ivy Bridge-EP 物理上没有 MOVBE**
（Haswell 才引入），WHPX 也不模拟 → #UD → init 死。

### 8.5 全量重编与 `-j48` 拖垮 WSL 的插曲（2027-01-02）

clang 不支持 `-mno-movbe`（`error: unknown argument`），于是把
`build/soong/cc/config/x86_64_device.go` 中 `silvermont` variant 的 cflags 改为
**`-march=core-avx-i`**（Ivy Bridge：AVX + AES-NI + SSE4.2 + POPCNT，无 MOVBE）——
比退回 `-march=x86-64`（仅 SSE2，丢 AES/AVX）性能更优，且只改一处映射，
variant 名保持 `silvermont` 不动。

07:58 启动 `lunch flounder_x86_64 trunk_staging userdebug && m -j48`：
08:58 完成 soong 分析，进入 ninja 编译，总 edge 约 23 万。

| 时间 | 进度 | 错误 |
| --- | --- | --- |
| 08:59 | 4%（10,693 / 232,024） | 0 |
| 10:18 | 27%（61,783 / 225,434） | 0 |
| 11:26 | 42%（94,196 / 221,826） | 0（3 处 `error:` 均为 Rust crate `thiserror` 名） |

11:26 后远端 WSL2（**Debian**，构建所在发行版）因 `-j48` 把 48 核 / 47G 内存 / swap 打满，
WSL 服务 RPC 超时（`Wsl/Service/WSAETIMEDOUT`、`0x80370102`），
跑在 WSL 内的 tailscaled 心跳也超时 → 远端节点 `offline`、SSH 中断。
但构建由 `setsid nohup` 在 Debian 内部启动，不依赖 Tailscale/SSH，仍在继续。
两个发行版（Debian = 构建、Ubuntu = 他人使用）均不可 terminate/shutdown；
可用 `\\wsl$\Debian\mnt\sdd\a17-rebuild.log` 的 9P 共享绕开 WSL 会话读进度。
**下次重编改 `-j32`。**

**ccache 真相**：查实 Soong 构建并未经过 ccache（`CCACHE_EXEC` / `USE_CCACHE` 均为空，
实际命令 `clang++ -c ...` 无 ccache 前缀，缓存统计构建前后完全不变）。
把 `max_size` 从 50G 调到 150G 对 Soong 无实际加速作用；
真正加速是**不动全局编译参数**（改一次 `-march` 就全量重编）与日常增量 `m <target>`。

### 8.6 待命链条与发布规划

`D:\crosvm-exp\flounder-a17\standby\` 已备好完整链条：`check-movbe.sh`（第一道闸门，
断言 `init`/`libcrypto` movbe 计数为 0）、`chunkdl.ps1`（参数化 8 路 Range 下载）、
`pack-a17.ps1`（拉产物、校 sha256）、`mkdisk-final.sh`（吃 AOSP 原名 img 生成 8 分区 GPT 盘）、
`run-a17-final.ps1`（crosvm/WHPX + gfxstream/vulkan，3 GiB / 4 vCPU）、
`assert-boot.ps1`（串口断言）、`upload-a17.ps1`（创建 release + 上传 +
**重新下载验证**，防 9 字节坏资产）。

规划发到 WindyDroid `a17-alpha-0.2.0`（承接 AOSP 12 的 `v0.1.0-alpha`），
精简资产 8 个：`super.img` + `boot`/`init_boot`/`vendor_boot` + 4×`vbmeta` +
`SHA256SUMS.txt`（约 1.8 GB）；16 GB 复合盘由用户本地合成。
构建完成后的顺序：movbe 闸门 → 合盘 → 首次启动 → first-stage EROFS mount →
second stage → services → SurfaceFlinger 出画面 → 在 A17 树重编 `tri_client`
跑旋转三角形 → 复验 Vulkan（再决定是否修 300 帧 ring 失步）→ 提交 gfxstream 两处修复
→ 决定是否把新 `crosvm.exe` / `gfxstream_backend.dll` 部署进 EasyDroid 运行时。

## 九、统一现状（截至 2027-01-02）

| 项 | AOSP 12（稳定） | A17 / Flounder（bring-up） |
| --- | --- | --- |
| 启动到桌面、真实画面 | ✅ Lawnchair 中文桌面，blit 路径 | 🔄 全量重编中（42%，0 错误） |
| 图形 / Vulkan | ✅ gfxstream + ANGLE `wsi=vk`；host GL 并发已修 18/18 PASS | ✅ 组件预验证全通；⚠️ Vulkan 300 帧 ring 失步待查 |
| 键鼠 / 音频 / 电池 | ✅（音频延迟偏大） | ✅ 组件预验证通过 |
| 窗口 / 多分辨率 / 内存存储 | ✅ resize 闭环、userdata 自动扩容、1–16 GiB 可调 | 待整机验证 |
| 稳定性 | ⚠️ Cromite `0xC0000409`、ARM 应用 Houdini `0x1901d1`、Lawnchair α4 QuickStep、竖屏不跟随 | 待整机验证 |
| 安装器 | 📐 设计完，下载器/NSIS 钩子未实现 | 同左，待 A17 镜像发布 |

## 十、贯穿全程的证据纪律

1. **把假设写成一句能被 grep、反汇编或一行日志推翻的话**——这是排障与多智能体协作真正的接口。
   「都是 ASG ring」「Java 崩溃是 SEGV 的余震」「F1 导致堆损坏」「MOVBE 是 CPUID 报告错了」
   全是被相关性误导的共享假设，逐个被寄存器、`[rsp+8]`、minidump 符号化、COM1 CPUID 实测推翻。
2. **现象分开归档**：native tombstone 与 Java 栈、WSL 会话超时与 Tailscale offline、
   CPUID 报告与指令是否真能执行——看起来同源的失败，往往互不相干。
3. **「已提交」「能编译」「state=uploaded」都不是「能用」**：要有真机画面、
   反汇编计数、下载复核，才算证据闭环。
4. **能编译 ≠ 会执行 / ≠ 被部署**：feature 被 `#[cfg]` 编译掉、`system.img` 从没更新、
   HWC 入口插桩证明从未建 layer、`WM_USER_HOST_VIEWPORT_CHANGE_INTERNAL` 从没人发。
5. **日志要打在返回处不是入口**；**一个变量一次改动**；**别顺手扩大排除范围**。
6. **硬件代差是硬约束**：Silvermont 的 `-march=slm` 在 Ivy Bridge 上不是性能损失而是 `#UD`。
7. **资源上限要留余量**：47G 内存配 `-j48` 会把宿主连 WSL 服务一起拖垮，
   连累同机其它服务；`-j32` 更稳。
