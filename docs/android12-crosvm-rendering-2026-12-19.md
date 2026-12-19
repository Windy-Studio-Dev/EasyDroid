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
