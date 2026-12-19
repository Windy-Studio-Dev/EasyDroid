# Android 12 on crosvm/WHPX + gfxstream — 状态快照（2026-12-19）

> **同日晚更新**：本轮继续调试的修复、验证结果与剩余阻塞见
> [android12-crosvm-rendering-2026-12-19.md](android12-crosvm-rendering-2026-12-19.md)。
> 摘要：修正了错误的 shader 名称空间改动、GL caps 兜底表、宿主 GL 上下文跨线程绑定，
> 并把 guest 连接恢复为每线程一个；`EASYDROID_SKIP_POST=1` 可稳定启动到
> `BOOT_COMPLETED`、RenderEngine 拿到正确的 16384 caps，但**正常窗口 post 仍会让
> 宿主 ANGLE 崩溃**，默认桌面呈现尚未完成。

> 目的：把这 18 小时的成果固定下来，方便随时接着干或交接。
> 相关：crosvm 提交 `0a1825f`、gfxstream 提交 `b96c6c5`、diff 在 `D:\crosvm-exp\easydroid-{crosvm,gfxstream}.diff`、
> 工作日志 `D:\crosvm-exp\NOTES-2026-12-18.md`。

## 1. 当前状态（诚实版）

- Android 12 x86_64 能在 crosvm + WHPX 上启动，SurfaceFlinger / system_server 能跑到
  `StartServices took ~10s`；`Display device changed state: ON` 出现过；
  `presentDisplay` 最多 70+ 次、其中非空 70 次；`DisplayGl::post` 被调用 120 次（layers=1）。
- **crosvm 窗口已经可见、有标题栏、1280×720**（`WS_OVERLAPPEDWINDOW`）；
  `gfxstream_backend_setup_window` 已接线（`gfxstream_display` feature），
  host 的 post 路径真的在跑。
- **但客户端区域目前仍是一张黑图**（截图验证：非黑像素只来自标题栏）。
  下一步应查 `DisplayGl::post` 里 `cbGl->postViewportScaledWithOverlay(...)` → `eglSwapBuffers`。
- crosvm 本身还有偶发崩溃（heap corruption / ANGLE `libGLESv2.dll` access violation，
  Event Log 可查；早上 04:15/04:19/04:34 就有，不是新问题），会打断验证。

## 2. 关键配置（本次“通了”的组合）

- **crosvm 构建 features 必须包含 `gfxstream_display`**（此前一直漏了它）：
  ```
  cd D:\crosvm-src
  cargo build --features gfxstream,whpx,guest-to-host-net-loopback,gfxstream_display
  ```
  任务管理器里的 `crosvm.exe` 就是 `D:\crosvm-src\target\debug\crosvm.exe`。
- **import lib**：`D:\crosvm-exp\gfxstream-lib\gfxstream_backend.lib` 必须来自当前 DLL：
  从 `D:\gfxstream-upstream\build\host\gfxstream_backend.lib` 复制（旧的缺
  `gfxstream_backend_setup_window` 符号 → LNK2019）。
- **DLL 名字**：启用 `gfxstream_display` 后 crosvm 是**动态导入** `gfxstream_backend.dll`。
  需要 `D:\gfxstream-upstream\out\gfxstream_backend.dll`（与 `libgfxstream_backend.dll` 同一文件），
  否则 crosvm 以 `0xC0000135` 秒退。`out\` 在 launcher 的 PATH 里。
- 启动脚本：`D:\crosvm-exp\run_mini_init164.ps1`
  - `--gpu "backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan=false,displays=[[mode=windowed[1280,720],hidden=false,refresh-rate=60]]"`
  - `-m 6144`（内存不足时必须 ≥4GB 才起得来；3GB 可启动但 SkSurface 崩得多）
  - 提示：`hidden=true` 对验证无用（拿不到真实 surface，崩溃暴涨）。
- 镜像目录：`D:\crosvm-exp\images-mini160\`（system.img / vendor.img / …）。
  **system.img 与 vendor.img 都必须更新**（曾漏掉 system.img，所有 frameworks/skia 改动都没生效）。
- 控制台守护：`D:\crosvm-exp\console-daemon.ps1`（与 named pipe `easydroid-console`）。
- 日志：`D:\crosvm-exp\logs-mini164\`（serial-hvc1 = logcat；main_stderr = host gfxstream；
  main_syslog = crosvm）。**main_stderr 可能 1GB+，别用 Get-Content 整读**（用 FileStream 读尾部）。

## 3. 源码改动清单

### crosvm（git `0a1825f`，15 文件）
- `gpu_display/.../window_procedure_thread.rs`：`WS_POPUP | WS_CLIPCHILDREN` → `WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN`（标题栏）
- `gpu_display/.../surface.rs`：window.show()（surface 绑定时）、viewport 相关
- `gpu_display/.../window_manager.rs`：把窗口尺寸设成 1280×720 并居中（原来上游是 noop，窗口停在 1×1）
- `devices/src/virtio/gpu/parameters.rs`：capset_mask = (1<<1)|(1<<3)|(1<<8)（virgl + gfxstream-vulkan + gfxstream-gles）
- 其余：`virtio_gpu.rs`（scanout 日志）、serial/named_pipe/slirp windows 修复

### gfxstream host（git `b96c6c5`，21 文件）
- `host/render_thread.cpp`：initGl 挪到 FrameBuffer 初始化之后；flags 探针只认合法 opcode；
  包头校验（opcode 范围 + len，注意 **GLES 包不保证 4 字节对齐**——`glEGLImageTargetTexture2DOES`
  会有 3985/1179 这种长度）；no-progress 重同步（比较 header，丢 4 字节）；GL 字符串 fallback
- `host/gl/glestranslator/gles_v2/gles_v2_imp.cpp`：**shader/program 名字空间**
  `genName` 用 `NamedObjectType::SHADER_OR_PROGRAM`（原来混用 ShaderProgramType 枚举 → 所有
  glShaderSource/glCompileShader/glAttachShader/glLinkProgram 0x501）；
  glGetString 四个标准名字永不为 NULL；`GL_MAX_VIEWPORT_DIMS`、caps 0 → GLES3 最小值 兜底
- `host/gl/glestranslator/common/share_group.cpp`：attachOrCreateShareGroup 复用已有 share group
- `host/gl/glestranslator/egl/egl_imp.cpp`：getGLESContext 回退 g_lastBoundGlesContext
- `host/gl/emulation_gl.cpp`：bindContext 支持 surfaceless；getGlString 空串 fallback
- `host/ring_stream.cpp`：type1Read 放不下 → 部分拷贝 + 余量 stash（修 6GB 日志死循环）；
  type3Read、readRaw 等
- `host/read_buffer.cpp`：getData 恢复 do-while
- `host/gl/display_gl.cpp` / `frame_buffer.cpp`：加了诊断日志（DisplayGl::post layer 数、postImpl、colorBuffer 未找到）

### AOSP（guest，远端 `/root/easydroid-aosp`，已编入 vendor/system）
- `device/generic/goldfish-opengl`：
  - `system/GLESv2_enc/gl2_enc.cpp`：**glBufferSubData / glTexImage2D / glTexSubImage2D / glBufferData
    改为整包内联分配**（原来只 alloc 包头后 writeFully，走 type3 ring 与 type1 交织 → 浮点垃圾包头）
  - `system/OpenglSystemCommon/AddressSpaceStream.cpp`：5 处每操作都打的 ALOGD 加上限（提速）
  - `system/OpenglSystemCommon/HostConnection.cpp`、`ThreadInfo.h`：单连接共享（raw pointer）
  - `system/egl/egl.cpp`：getGLString 三处 NULL 兜底（hostStr 等）；eglMakeCurrent 允许 surfaceless
  - `shared/OpenglCodecCommon/GLClientState.*`：HostDriverCaps 字段=0 修复
  - `system/hwc2/{Display,GuestComposer,HostComposer,Device}.*`：各种真实修复 + 诊断日志
  - `shared/GoldfishAddressSpace/*`、`VirtioGpuPipeStream.*`、`eglDisplay.cpp`、`vulkan_enc/ResourceTracker.cpp` …
- `device/generic/goldfish/`：`init.ranchu.rc`、`fstab.ranchu`、`sepolicy`、`x86_64-kernel.mk`
- `frameworks/native/libs/renderengine/skia/AutoBackendTexture.cpp`：诊断日志、
  MakeFromBackendTexture 失败时保留旧 surface
- `external/skia/src/gpu/gl/GrGLGpu.cpp`、`src/image/SkSurface_Gpu.cpp`：诊断日志
- `frameworks/base/core/res/.../config.xml`、`SystemUI/res/.../config.xml`：配置修改

### 镜像资产
- GitHub release `Windy-Studio-Dev/WindyDroid` #478025281：asset `vendor.img`（最近：asset 905401955 =
  aosp-build77，含日志上限）、`system.img`（asset 905110135 = 带 Skia 诊断 + AutoBackendTexture 的版本；
  用 8MB 分块 md5 对比 + Range 补差方式更新到本地）。
- 本地 `system.img` 是 731136000 字节；`system.img.old` 是 12/13 的旧镜像。
- 更新镜像的 helper 脚本：`D:\crosvm-exp\apply_chunks2.ps1` / `apply_chunks3.ps1`
  （注意：Start-Process 的 ArgumentList 里含空格的 Header 要自带双引号，否则 curl 参数被拆）
- 远端构建：`nohup bash /root/aosp-build.sh > /root/aosp-buildNN.log`（约 4-5 分钟；全量 make）

## 4. 已知问题 / 下一步

1. **画面仍黑**（客户端区）。已确认 `DisplayGl::post` 被调 120 次、layers=1、cbGl 非空。
   下一刀：在 `postViewportScaledWithOverlay(...)` 前后 + `eglSwapBuffers` 后打 `eglGetError()`。
2. **crosvm 偶发崩溃**：ucrtbase `0xc0000005` / ntdll `0xc0000409`、`0xc0000374`（heap corruption）、
   ANGLE `libGLESv2.dll` 0xc0000005。Event Log 查 `Get-EventLog Application Error`。
3. `no suitable EGLConfig found` / `SkSurface isTextureValid:0`（0×0 buffer）偶发崩溃 → SF 重启循环。
4. 窗口在改 `WS_OVERLAPPEDWINDOW` 后**被系统最小化**（iconic，rect=-32000）；需要 SW_RESTORE 或查原因。
5. 验证工具：`CopyFromScreen` 截屏；`PrintWindow` 因引用问题报错（可改用 SetForegroundWindow +
   SetWindowPos(HWND_TOPMOST) 后截屏，能看到标题栏 + 黑客户区）。

## 5. 复现（最短路径）

```powershell
# 1) 启动（hidden=false）
Start-Process powershell -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','D:\crosvm-exp\run_mini_init164.ps1'
Start-Sleep 8
Start-Process powershell -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','D:\crosvm-exp\console-daemon.ps1'
# 2) 约 60-90s 后看状态
$h='D:\crosvm-exp\logs-mini164\serial-hvc1-mini164.log'
(Select-String $h -Pattern 'presentDisplay called').Count
# host: DisplayGl::post 次数（file Stream 读尾部，别整体读）
```

## 6. 历史笔记

`D:\crosvm-exp\NOTES-2026-12-18.md` 记录每一轮发现（含被推翻的假设，避免重踩）。
