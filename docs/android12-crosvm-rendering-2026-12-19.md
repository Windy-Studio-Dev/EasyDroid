# Android 12 / crosvm / gfxstream 渲染调试续篇（2026-12-19 晚）

> 接 [state snapshot](android12-crosvm-state-2026-12-19.md) 的“客户端仍全黑，下一步查 `DisplayGl::post`”。
> 本文记录这一轮实际验证过的修复、证据和仍未解决的阻塞。

## 1. 结论先行

这轮把渲染链路从“所有 shader 调用 `0x501`、RenderEngine 拿不到合法 caps、guest 连接互相踩”推进到：

- 宿主 `TextureDraw` 的 shader program 能正常编译链接；
- Android 12 可在 `EASYDROID_SKIP_POST=1` 下稳定跑到 `BOOT_COMPLETED`，`presentDisplay`、HWC、Skia RenderEngine 都在运行；
- Skia 侧 `GL_MAX_TEXTURE_SIZE=16384`、`GL_MAX_RENDERBUFFER_SIZE=16384`，`GrDirectContext::MakeGL()` 成功；
- 宿主的 0x501/0x502 错误在正常启动早期大幅消失（剩余错误见 §4）。

**还没完成**：正常窗口 post 路径仍在真实帧呈现时导致 `crosvm.exe` 在 ANGLE `libGLESv2.dll` 内访问冲突；开启 `EASYDROID_SKIP_POST=1` 才能稳定启动。因此“默认启动即可在窗口看到可用 Android 桌面”仍未达成。

## 2. 本轮修掉的根因

### 2.1 上一轮的 shader 名称空间“修复”本身是错的

`glCreateShader` / `glCreateProgram` 原先调用：

```cpp
shareGroup->genName(NamedObjectType::SHADER_OR_PROGRAM, 0, true);
```

但 `NamedObjectType::SHADER_OR_PROGRAM` 构造的 `GenNameInfo` 没有填写 `m_shaderProgramType`，默认值恰好是 `ShaderProgramType::PROGRAM`。结果**所有 shader 都在底层创建成了 program**。`TextureDraw` 初始化失败（`Could not create/link program:`）以及 guest 侧成片的 `glShaderSource 0x501` 都由此而来。

修复（`host/gl/glestranslator/gles_v2/gles_v2_imp.cpp`）：

```cpp
ctx->shareGroup()->genName(ShaderProgramType::PROGRAM, 0, true);       // glCreateProgram
ctx->shareGroup()->genName(shaderProgramType, 0, true);                 // glCreateShader
```

同时给 `glCreateShader` 的底层创建失败加了有限的诊断日志。

### 2.2 GL caps 兜底表“填错值 + 被后写覆盖”

旧代码在 `s_glStateQueryTv` 之前就给 0 值做替换，但后面的真实查询又把结果覆盖回 0；并且常量注释错位：
- `0x84E8` 其实是 `GL_MAX_RENDERBUFFER_SIZE`，却被当成纹理单元数，兜底成 32；
- `0xCF5` 其实是 `GL_UNPACK_ALIGNMENT`，也被兜底成非法的 32。

这直接导致 Skia 的 `maxRenderTargetSize` 只有 32（或 0），128×128 的 backend texture 无法建 SkSurface，SurfaceFlinger 以
`Unable to generate SkSurface. isTextureValid:1 dataspace:513` 或 `isTextureValid:0` 退出。

修复：把兜底移到 `s_glStateQueryTv` **之后**，只对仍 `<= 0` 的 cap 使用 GLES 规范最小值，并按正确常量表处理（`GL_MAX_RENDERBUFFER_SIZE=16384`、`GL_MAX_COMBINED_TEXTURE_IMAGE_UNITS=32`、`GL_MAX_VERTEX_ATTRIB_BINDINGS=16`、`GL_MAX_SHADER_STORAGE_BUFFER_BINDINGS=4` 等）。

### 2.3 宿主 GL 上下文跨线程丢失

`rcMakeCurrent` 与它后续的 GL 命令可能落在**不同的宿主 RenderThread**；`RenderThreadInfoGl::currContext` 有值并不等于该线程的 EGL/GLES 上下文已经 current，因此 `glGetIntegerv()` 读回 0、`glCreateProgram()` 返回 0。

本轮在 `EmulationGl` 增加：
- 进程内共享的“guest 选择的当前 EGL 上下文 + draw/read surface”状态；
- 每个宿主线程在 `rcMakeCurrent` 时记录自己的 `tlPreferredContext`；
- RenderThread 每个 GL 命令批次在 `hostGlCommandMutex()` 保护下调用 `activateGlContext()`，批次结束 `releaseGlContext()`；
- 去掉启动时无锁的 `adoptContextIfUnbound()` 绑定（会触发 `EGL_BAD_ACCESS 0x3002`）。

证据：运行日志中 `bindContext`、`activateSelectedContext` 的 `EmulationGl*` 与 `ctx` 一致；`GL_MAX_RENDERBUFFER_SIZE` 由驱动真实返回 16384；Skia 打印
`EASYDROID GrGLCaps: maxTex=16384 maxRenderBuffer=16384`。

### 2.4 guest 连接恢复为每线程一个 HostConnection

上一轮把 `goldfish-opengl` 的 `HostConnection` 改成进程内共享一个，导致多个 guest 线程并发复用同一 GL 编码流/回包缓冲，出现 shader id 错配、`unknown shader`、cap 读回 0。本轮恢复上游的每线程连接：

- `.../OpenglSystemCommon/ThreadInfo.h`：`std::unique_ptr<HostConnection> hostConn`；
- `.../OpenglSystemCommon/HostConnection.cpp`：`getWithThreadInfo()` 恢复 TLS 连接，`exit()/exitUnclean()` 恢复 `reset()`。

跨上下文 GL 对象共享改由宿主 `share_group.cpp` 的统一 share group 负责。

**注意：这些库在 `vendor.img`，不在 `system.img`**。只更新 `system.img` 时设备仍运行旧的共享连接代码，必须同时更新 `vendor.img`。

## 3. 本轮验证方式

- host 机：`D:\crosvm-src`（crosvm 未改，仍是 `0a1825f`）、`D:\gfxstream-upstream`（新改动已产出到 `out\gfxstream_backend.dll`）。
- 镜像：

| 镜像 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `system.img` | 731136000 | `33eab54dbd2ed8b004ea15d0868a66967dd24212d189d0a71f408cbd97f9f7a0` |
| `vendor.img` | 108761088 | `8e10891b91af6dc2b4e38a99acbd59990a115da28ad335bdad32cfd86ddff2fd` |

- 本轮试验的 gfxstream 导出（均在 `artifacts/android12-crosvm-2026-12-19/`）：
  `gfxstream_backend.dll`（6,410,240 字节，2026-12-19 21:21）、`gfxstream_backend.lib`、
  `easydroid-gfxstream.diff`、`easydroid-guest-hostconnection.diff`、`easydroid-crosvm.diff`。
- 正常启动复现命令仍是 `D:\crosvm-exp\run_mini_init164.ps1`（PATH 指向 `D:\gfxstream-upstream\out`）。

### 稳定诊断启动（绕过窗口 post）

在启动 `run_mini_init164.ps1` 的进程里设置：

```powershell
$env:EASYDROID_SKIP_POST = '1'
Start-Process powershell -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','D:\crosvm-exp\run_mini_init164.ps1'
```

该模式下已验证：
- crosvm 存活超过 2 分钟，Android 走到 `BOOT_COMPLETED`；
- 日志出现 `RenderEngine` / `SFBS` / 持续 `presentDisplay called`；
- 启动 `console-daemon.ps1` 后，在 guest 内可 `screencap -p /data/local/tmp/screen.png`（本次得到 1280×720 PNG，但整张是白色；`dumpsys window` 当时焦点是 `Application Not Responding: com.android.settings` 的 ANR 弹窗，故**不能**把该截图当作“正常 UI 已渲染”的证据）。

### 镜像走 GitHub 中转

远程构建机（`root@100.102.154.42`）直连 GitHub 上传约 7.4 MB/s；本机直连 release CDN 单连接只有几十 KB/s。做法：
1. 远程构建完成后上传到 Draft Release `Windy-Studio-Dev/WindyDroid` (`build-cache`, release id `478025281`) 的临时资产；
2. 本地 `D:\crosvm-exp\fetch-gh-chunks.ps1` 用 GitHub 资产 API 拿签名 URL，按 1 MiB Range 并发（最多 48 连接）只下载变化的 4 MiB 分块；
3. 组装到 `*.img.new` 后校验整文件 SHA-256。

本轮临时资产（仍在 draft release 中，可清理）：
- `system-diag-20261219.img`（asset 905855977）
- `system-connfix-20261219.img`（asset 905933310）
- `vendor-connfix-20261219.img`（asset 905991379）

## 4. 仍未解决

1. **窗口 post 崩溃（主要阻塞）**：正常路径在真实帧 `DisplayGl::post` 呈现时 `crosvm.exe` 在 `libGLESv2.dll` 内部访问冲突。已加入的保护：
   - `TextureResize::update()` 在 viewport 为 0 时跳过 resize；
   - `DisplayGl::post` 在 `mViewportWidth/Height <= 0` 时跳过本次 post；
   - `PostWorkerGl::postImpl/clearImpl/composeImpl` 与 RenderThread GL 批次共用 `hostGlCommandMutex()` 串行化。
   崩溃偏移随保护变化（`0x538fc1` → `0x4d6d3d` → `0x93a3d1`），但**未消除**；需要进一步拿到原生调用栈或按 post 子步骤（TextureDraw draw / FBO / eglSwapBuffers）定位。
2. **部分 guest 线程仍有 GL 对象/流错误**：稳定诊断模式下仍能看到 `glGetProgramiv/glBindAttribLocation/... 0x501` 以及少量
   `desync: opcode=...`、`invalid packetLen`，涉及某些 app 的 shader 路径；需要逐个定位是哪个 guest context/线程、是否与上下文/共享 group 或多个 EGL context 切换有关。
3. 截图仍是纯白且出现 Settings ANR；即使宿主持久化成功，也还需证明 SurfaceFlinger 合成内容正确并排除 app 侧卡死。

## 5. 建议下一步

- 打开 Windows LocalDumps（`HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\crosvm.exe`）抓 `crosvm.exe` 崩溃 dump，用 WinDbg/cdb 看 `libGLESv2` 的调用栈和 `gfxstream_backend` 的符号帧；
- 或在 `DisplayGl::post` 内按步骤加最小化日志/二分开关（先只 clear+swap、再加 drawWithOverlay、最后 ColorBuffer resize），找出触发 ANGLE 崩溃的具体 GL 调用；
- 检查 `PostWorkerGl::setupContext()` 的 `mContextBound` 状态与 `DisplaySurfaceGl` 的上下文在 resize/window 变更后是否仍有效，以及 `TextureResize` 在 post 上下文里的 FBO/程序归属；
- 针对剩余 `0x501`：记录出错 shader/program 的 guest id、当前 host `EmulationGl`/share group/线程，确认是否仍有 guest 线程共用同一 `HostConnection` 或 `GL2Encoder`。

## 6. 后续：host-only harness、SwiftShader 与 viewport 补全（2026-12-19 晚续）

### 6.1 host-only 复现器（秒级）

新增 [`tools/host-post-harness/`](../tools/host-post-harness/README.md)：
- `easydroid_post_harness.cpp`：直接创建 OS 窗口，初始化 `FrameBuffer` +
  `PostWorkerGl` + `DisplayGl`，创建 ColorBuffer 并连续 `post()`，不启动 Android、
  不需要 virtio-gpu/guest 库。
- `run-harness-matrix.ps1`：自动跑 `mode × ANGLE platform` 矩阵并输出退出码。
- `install-harness.ps1`：幂等地把 harness 源码和 CMake target 装入 gfxstream checkout。

`DisplayGl::post` 新增诊断模式（环境变量 `EASYDROID_POST_MODE`）：
`skip` / `swap_only` / `clear_swap` / `draw_no_swap` / `probe_triangle` / `full`。
另有 `EASYDROID_POST_TEST_TEXTURE=1` 与 `EASYDROID_SKIP_RESIZE=1` 两个局部开关。

### 6.2 二分结果：崩溃在硬件 D3D 后端的 `glDraw*`

`run-harness-matrix.ps1` 本机结果（每个组合 3 帧，约 1 秒一组）：

| platform | skip | swap_only | clear_swap | probe_triangle | draw_no_swap | full |
| --- | --- | --- | --- | --- | --- | --- |
| d3d11 | ok | ok | ok | CRASH `0xC0000005` | CRASH | CRASH |
| d3d9 | ok | ok | ok | CRASH | CRASH | CRASH |
| swiftshader | ok | ok | ok | ok | ok | ok |

- `swap_only` / `clear_swap` 在 d3d11/d3d9 都正常，说明 EGL window surface 和
  `eglSwapBuffers` 本身没事；
- `probe_triangle` 完全在 post 上下文里现场编译一个极简 `gl_Position` 三角形并
  `glDrawArrays`，仍然崩；`glIsProgram=1 / glIsVbo=1 / glIsIbo=1`，排除了共享对象
  归属问题；
- 用 `EASYDROID_POST_TEST_TEXTURE=1` 换成当前上下文新建的纯色纹理也崩；
- 最终定位到 **d3d11/d3d9 的 ANGLE 在这套 gfxstream GLES translator 调用下执行
  `glDrawElements/glDrawArrays` 时访问冲突**；切 `ANGLE_DEFAULT_PLATFORM=swiftshader`
  后完整 `TextureDraw` post 成功。

### 6.3 viewport 缺失修复

真实 crosvm 的 `gfxstream_display` 路径不会先发 `PostCmd::Viewport`。之前
`DisplayGl::mViewportWidth/mViewportHeight` 一直是 0，既导致 post 被跳过，也让
`postWithOverlay` 的缩放计算可能除以 0。

在 `PostWorkerGl::postImpl()` 开头补了 fallback：viewport 未设置时取
`GlobalState::windowWidth()/Height()`，再退回 `cb->getWidth()/height()` 并调用
`viewportImpl()`。日志出现 `[gfxstream] PostWorkerGl: viewport was unset; using 1280x720 ...`。

### 6.4 切换 SwiftShader 后的真实 VM 结果

使用 `ANGLE_DEFAULT_PLATFORM=swiftshader` 启动真实 VM（不设 `EASYDROID_SKIP_POST`）：
- crosvm 稳定存活 >150 秒，无 Application Error；
- `DisplayGl::post` 持续执行，`skipped=0`，`drawImpl step drawElements` 出现，
  `viewportFallback=1`；
- SurfaceFlinger / HWC / RenderEngine 正常工作（`presentDisplay` 持续调用）；
- 但 `screencap` 仍是 1280×720 纯白 PNG（3682 字节），窗口截图客户区仍为黑色。

### 6.5 当前真正的下一层根因（日志已锁定）

SwiftShader 下 host 仍有大量 `0x501/0x502`（每个常见错误约 110 次）：
- `glShaderSource 0x502`（object data type 不是 SHADER_DATA）
- `glCompileShader / glGetShaderiv / glAttachShader / glBindAttribLocation 0x502`
- `glDeleteProgram 0x501`、`glDeleteShader 0x502`、`glUniform1i 0x502`

对应日志显示：
- `bindContext ctx=1 ... tid=22128` 在 EGL/控制连接线程；
- 大量 GL 命令在 **另一个 host 线程 `tid=24544`** 上执行，且
  `activateSelectedContext ... ctx=1 pref=0 ... tid=24544`——它没有自己的
  `tlPreferredContext`，只能使用全局“最后一次 rcMakeCurrent”的上下文；
- 多 guest 上下文并发时（ctx=10/11/19/25/50 等先后 bind）全局最后值会串台，
  于是 GL 对象落到了错误的 `GLESContext`/share group，Skia shader program 失败，
  SurfaceFlinger 合成输出空白（截图全白），窗口 post 画出来也是黑/空。

**下一步**：为每个 GL 命令流（host RenderThread / ASG context / HostConnection）维护独立的
EGL current ctx 映射，而不是全局 `mSelectedContext` 回退；并在 `glShaderSource` 实际入口
记录 shader id、数据类型、share group、线程与 context handle 验证。之后重测 SwiftShader
下的真实 UI。

### 6.6 一键诊断脚本

[`scripts/run-crosvm-diagnose.ps1`](../scripts/run-crosvm-diagnose.ps1)：
- 每次运行创建全新目录 `D:\crosvm-exp\runs\<timestamp>\logs`，复制 run 脚本并把日志路径
  改写为该目录，彻底避免历史日志追加/混淆；
- 支持 `-AnglePlatform d3d11|d3d9|swiftshader`、`-PostMode ...`、`-SkipPost`、
  `-BootTimeoutSec`、`-Screenshot`；
- 自动等待 `BOOT_COMPLETED` / 进程退出，输出并写入 `summary.json`/`summary.txt`：
  `DisplayGl::post / skipped / drawElements / viewportFallback` 计数、host 错误 top 列表、
  crosvm 最新崩溃模块（libGLESv2 偏移）、可选窗口截图 `window.png`。

本机验证：
- `-AnglePlatform d3d11 -BootTimeoutSec 100`：63.7 秒检测 `exitedEarly=True`，
  `latestCrash` 显示 `libGLESv2.dll` 偏移 `0x4d6d3d`；
- `-AnglePlatform swiftshader -BootTimeoutSec 150 -Screenshot`：crosvm 存活，
  `DisplayGl::post=52 skipped=0 drawElements=5 viewportFallback=1`，截图写出。
  SwiftShader 启动较慢，需要给 `-BootTimeoutSec 300` 左右才能等到 `BOOT_COMPLETED`。

## 7. 续：按 ASG `contextId` 绑定 GL 上下文，以及 Vulkan/硬件加速现状

### 7.1 找到“同一 guest 连接对应多个宿主线程”的规律

在 `RenderThread` 初始化日志中补了 `tid`、`contextId`、`name`。日志显示每个 guest
HostConnection/ASG context 会起 **两个（或多个）同 `contextId` 的宿主 RenderThread**，例如：

```text
RenderThread ... tid=22508 ... contextId=5 name=surfaceflinger
RenderThread ... tid=22572 ... contextId=5 name=surfaceflinger
RenderThread ... tid=13532 ... contextId=7 name=surfaceflinger
RenderThread ... tid=13864 ... contextId=7 name=surfaceflinger
RenderThread ... tid=2440  ... contextId=7 name=surfaceflinger
RenderThread ... tid=13632 ... contextId=7 name=surfaceflinger
```

其中 `tid=22508` 处理 `bindContext ctx=1`（`pref=1`），而 `tid=22572` 只跑 GL
（`pref=0`）。原实现按 OS 线程保存 `tlPreferredContext`、再用进程全局的
`mSelectedContext` 兜底；多 guest context 并发时，全局值会被其他 context 覆盖，
导致某条 GL 命令流先后落到不同 context/share group，出现 `glShaderSource 0x502`、
`glAttachShader 0x501` 等。

### 7.2 修复：`mSelectedContexts` 改为 `contextId -> {ctx, draw, read}`

- `RenderThreadInfoGl` 新增 `uint32_t contextId`，在 `RenderThread` 初始化
  `initGl()` 后写入 `mContextId`；
- `EmulationGl` 用 `std::unordered_map<uint32_t, SelectedContextState>` 保存
  `rcMakeCurrent` 的选择；
- `bindContext` 写入当前线程的 `contextId` 槽，`activateSelectedContext` 对
  `pref=0` 的线程按同一个 `contextId` 查找，**不再跨 contextId 兜底**。

### 7.3 验证结果（SwiftShader，正常窗口 post）

使用 `run-crosvm-diagnose.ps1 -AnglePlatform swiftshader -BootTimeoutSec 360`：

```text
bootCompleted=True  crosvmAlive=True  exitedEarly=False
elapsed=137.3s  DisplayGl::post=60  skipped=0  drawElements=5  viewportFallback=1
hostErrors=19（修复前为 668）  presentDisplay=104  guestShaderCompileErrors=10
```

剩余错误只剩 3 组左右（每组 3 条 `0x501/0x502`）。窗口截图（见
`artifacts/.../window-current-blackscreen.png`）仍为黑；guest `screencap` 仍是
3682 字节纯白 PNG；`dumpsys window` 焦点为
`Application Error: app.lawnchair`，同时还有 Settings ANR。也就是说：
- 宿主 GL 上下文串台问题基本解决（错误 668→19，完整 `BOOT_COMPLETED` 与
  `presentDisplay=104`）；
- 但 Launcher/SystemUI 的 renderer 仍有少量 shader 失败（3 组）并崩溃，UI 仍是空白。

### 7.4 关于“Vulkan 不是硬件加速”

这是事实，原因有两层：
1. 启动脚本的 `--gpu` 明确带 **`vulkan=false`**，并且设置了
   `$env:VK_ICD_FILENAMES = ''`；gfxstream 的 guest Vulkan 路径被关掉。
2. 当前能稳定窗口 post 的 `ANGLE_DEFAULT_PLATFORM=swiftshader` 会让 ANGLE 走
   **SwiftShader 的软件 Vulkan**（`ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device
   (Subzero)), SwiftShader driver-5.0.0)`）。`ANGLE_DEFAULT_PLATFORM=d3d11` 才是
   硬件 Direct3D11（日志中的 `ANGLE (NVIDIA ... Direct3D11)`），但它在窗口
   `glDraw*` 上崩溃；`ANGLE_DEFAULT_PLATFORM=vulkan` 在本机 harness 中
   `FrameBuffer::initialize` 直接失败。

所以 SwiftShader 只是“让 VM 不崩、能继续调 guest”的临时诊断路径，不是硬件加速修复。
要恢复硬件加速，需要继续查 **D3D11 ANGLE 的 `glDraw*` 崩溃**（`probe_triangle` 在
harness 中已能秒级复现），或让 gfxstream/ANGLE 的 Vulkan 后端能正常初始化硬件设备。

### 7.5 SwiftShader 下的新问题：启动速度与稳定性

SwiftShader 非常慢，而且不稳定：同一镜像/脚本有的轮次约 2 分钟到
`BOOT_COMPLETED`（`20261219-222020`），有的轮次 3–5 分钟仍卡在启动，
SystemServer Watchdog 会杀掉 system_server 或 SurfaceFlinger 重启。
`run-crosvm-diagnose.ps1` 的 `-BootTimeoutSec 300` 默认对 SwiftShader 可能不够，
建议 360；排障 D3D11/上下文时仍应优先使用 host harness。

## 8. 黑窗的直接根因：fast blit shader 用错 GLSL 版本（已修并实证）

### 8.1 用 harness 把“黑”定位到 ColorBuffer 没内容

- 直接调 `fb->updateColorBuffer()` 往 ColorBuffer 写蓝色字节 `1a59ccff`：
  - `readColorBuffer` 读回 `1a59ccff`；
  - `TextureDraw::drawImpl` 的 `glReadPixels` 中心像素 `1a59ccff`；
  - harness 窗口截图整块蓝色。**证明 host 的 TextureDraw/DisplayGl/swap 没问题。**
- 改用“模拟 guest 流程”：在模拟 EGL window surface 上 `glClear` 蓝色后
  - 清屏后立刻 `glReadPixels`（读 EGL surface）得到 `1959ceff`（蓝色）；
  - `flushEmulatedEglWindowSurfaceColorBuffer()` 后读 ColorBuffer 得到黑色；
  - `DisplayGl::post` 画出的中心像素为 `00000000`。
  → **guest 风格的 EGL surface → ColorBuffer 拷贝（blit）没有生效。**
  `EASYDROID_HARNESS_SLOW_BLIT`（真正在创建 ColorBuffer 前禁用 fast blit）也一样失败。

### 8.2 找到 shader 编译错误

`setupImageBlitState()` 日志：

```text
gles_context.cpp(2800)] fail to compile. infolog ERROR: 0:1: 'core' : invalid version directive
gles_context.cpp(2823)] fail to link program. infolog: Vertex shader is not compiled.
```

`GLEScontext::setupImageBlitState()` / `initTexImageEmulation()` 用
`isCoreProfile() ? "#version 330 core" : "#version 300 es"` 选择 GLSL 版本。
在 Windows/ANGLE 的 **OpenGL ES** 上下文里 `isCoreProfile()` 仍被置位，结果
给 ES 上下文发送了桌面 `#version 330 core`，ANGLE 拒绝编译；`m_blitState.program`
是无效 program，blit 的 `glDrawArrays` 不产生像素，ColorBuffer 永远保持初始零值，
`DisplayGl::post` 只能得到黑/透明黑。

### 8.3 修复

`host/gl/glestranslator/common/gles_context.cpp` 两处版本选择改为：

```cpp
const bool useDesktopCoreGlsl = isCoreProfile() && !isGles2Gles();
... useDesktopCoreGlsl ? "#version 330 core\n" : "#version 300 es\n";
```

### 8.4 修复后的 harness 证据

```text
[harness] after clear: viewport=0,0,1280,720 pixel=1959ceff err=0x0
[gfxstream] setupImageBlit readFbo=1 m_defaultFBO=1 sample=1959ceff err=0x0 samples=0
[harness] drawColor readback center = 1959ceff
[gfxstream] drawImpl centerPixel=1959ceff call=0 viewport=0,0,1280,720 err=0x0
```

并且 harness 窗口截图显示**整块蓝色**。这是黑窗的直接根因，已修复。

### 8.5 真实 VM 仍黑的剩余因素（与上一节不同的问题）

把修复后的 DLL 用于真实 SwiftShader VM（`20261219-225350`，`bootCompleted=True`，
`presentDisplay=127`）后，窗口仍未出现 UI，截图仍黑，`drawImpl centerPixel`
多次为 `00000000`。已排除/确认：

- Launcher 崩溃是 **Java 层、与 GL 无关**的错误：
  `java.lang.NoSuchMethodError: No virtual method getUserId()I in
  Lcom/android/quickstep/TouchInteractionService;`（Lawnchair APK 与系统 API 不匹配）；
- guest 侧日志出现
  `emuglGLESv2_enc ... s_glUseProgram ... GL error 0x501 condition [program &&
  !shared->isShaderOrProgramObject(program)]`；
- host 侧依然有少量 `0x501/0x502` 与 guest 侧 object-name 校验失败，说明还有
  guest 线程的 `GL2Encoder` / `GLSharedGroup` 与程序名前缀不一致的问题。
- 已尝试“同一 contextId 下按创建顺序每两个 RenderThread 一组”的 connectionGroup
  启发式；实测 70 秒内错误反而升到 407 条（contextId 版本完整 boot 为 19 条），
  已回退，不保留该改动。

也就是说：**黑窗直接根因（ColorBuffer blit 永远失败）已修并在 harness 验证**；
真实 VM 里 UI 仍未出现的原因是另一层 guest 渲染失败（程序名/GLSharedGroup 串台），
需要继续处理；这与 Launcher 的 Java 崩溃是独立问题。

## 9. 最终修复：窗口已显示真实 Android UI（2026-12-20 02:34）

### 9.1 找到并修复的其余根因

1. **同一个 ASG ring 被两个 RenderThread 并发消费**
   - `ASG RT ctor` 日志显示同一 `ringStorage` 被两个 RenderThread 包装（如 contextId 5 的两个
     RT 都指向 `0x20E20000`，contextId 12 的 4 个 RT 只有 2 个 ring、每个 ring 2 个 RT）。
   - 两个消费者并发读取同一 ring，导致命令/回复重排；guest 侧日志看到
     `glCreateProgram ret=16777216`（0x01000000）反复出现、`glCreateShader ret=0`，
     host 侧随即大量 `0x501/0x502`、SurfaceFlinger 反复 `Unable to generate SkSurface` 崩溃。
   - 修复：`RenderThread` 维护 active ringStorage 集合，同一个 ring 只允许第一个 RenderThread
     消费，第二个 duplicate 直接 idle（不读 ring）。之后 `glCreateProgram` 一直返回正常 small id，
     hostErrors 从数千降到 1（仅一个残留 glActiveTexture 0x500），SF 不再重启。

2. **GuestComposer 混合合成漏拷 client target**
   - `GuestComposer::presentDisplay()` 在 all-client 分支会 memcpy clientTarget，但在
     “有 Client + Device 混合”分支只合成 Device 层，完全忽略 client target → SF RenderEngine
     画出的 UI 被丢弃（screencap 白、HWC buffer 黑）。
   - 修复：混合分支同样先拷贝 clientTarget 到 compositionResultBuffer，再叠加 Device 层。

3. **gfxstream ColorBuffer handle 与 virtio-gpu res_handle 不一致**
   - guest minigbm mapper 通过 `rcCreateColorBuffer()` 额外创建 gfxstream ColorBuffer
     （例如 ColorBuffer 100 for res_handle 26），但 GuestComposer 的 DRM
     `flushToDisplay` 走 virtio-gpu `RESOURCE_FLUSH(res_handle=26)` → host
     `FrameBuffer::post(26)`，post 到错误/旧的 handle（一直 watch 到 `postedCB handle=2`）。
   - 修复：guest `HostConnection::getOrCreateGfxstreamColorBuffer()` 改用
     `rcCreateColorBufferWithHandle(..., res_handle)`，让 gfxstream ColorBuffer handle
     等于 virtio-gpu res_handle；之后 host post 的 handle 变为正确的资源 handle，
     postedCB 读回出现真实 UI 颜色（`f0f0f3ff` 等）。

4. **crosvm 调用 `gfxstream_backend_setup_window` 时窗口/帧缓冲宽高为 0**
   - host 日志：

     ```text
     setupSubWindow enter window=... wx=0 wy=0 ww=0 wh=0 fb=0x0 dpr=1.00 useSubWindow=1
     EmulationGl::createWindowSurface 0x0 window=...
     ```

     gfxstream 因此创建了 **0×0 的 EGL window surface**，viewport 从未被设置
     （每轮真实 VM 都出现 `viewportFallback=1`）。所有 draw 都对一个不可见 0×0 surface
     执行，DWM 窗口只能保持黑色。
   - 修复：`FrameBuffer::Impl::setupSubWindow()` 在 ww/wh/fbw/fbh 为 0 时回退到
     FrameBuffer 配置尺寸（1280×720）；修复后 `viewportFallback=0`，并创建
     1280×720 的 window surface。

### 9.2 其他保留下来的修复

- GLSL blit shader 在 ANGLE ES 上下文用 `#version 300 es`（见 §8）；
- 第一个 guest context 默认与 `mEglContext` 共享，pinned ShareGroup 让后续 context 都在同一组；
- 去掉 `packetSize > 1MB` 对 3.68MB `glTexImage2D` 的误判（阈值 64MB）；
- PostWorker 每次 post 都 `setupContext()`，避免绑定到 fake/旧 surface；
- post worker 的 ColorBuffer 采样前已有 EGLImage fence wait + glFinish（调试，可后续精简）。

### 9.3 验证结果（20261220-023238，SwiftShader + GuestComposer）

```text
bootCompleted=True  crosvmAlive=True
elapsed = 125s
DisplayGl::post=60 (first 60 logged; total posts ~700+)
skipped=0  viewportFallback=0
hostErrors=1 (残留 glActiveTexture 0x500, 无 0x501/0x502)
presentDisplay=638
```

窗口截图已显示真实 Android UI：状态栏时间 `6:34`、电池图标，以及系统的
**“Lawnchair keeps stopping”** 对话框（`App info` / `Close app`）。窗口截图位于
`artifacts/android12-crosvm-2026-12-19/android-window-working.png`。

注意：Lawnchair 的崩溃本身是 Java 层的 APK/API 不匹配：
`java.lang.NoSuchMethodError: getUserId() in TouchInteractionService`，不是渲染问题。
渲染链路现已正常，如需正常 Launcher 主屏还需要修复/替换 Lawnchair APK。
