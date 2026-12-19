# 18 小时，从黑屏到“有窗口”：Android 12 跑在 crosvm + WHPX + gfxstream 上的调试手记

> 这不是一篇“教程”，而是一份**真实的排障流水账**：一个只能在 Windows 上跑的
> Android 12（x86_64）虚拟机，用 crosvm + WHPX 起，GPU 走 gfxstream，窗口却一直是黑的。
> 从“完全没画面”到“窗口有了、post 调了 120 次”，中间是十几层互相叠加的 bug。
> 大部分时间不是在写代码，而是在**反复被同一个现象骗**。

## 0. 背景

- 目标：在 Windows（WHPX）上用 **crosvm** 启动 Android 12 x86_64，并让画面显示到
  crosvm 的窗口里；GPU 后端是 **gfxstream**（不是 virgl、不是 SwiftShader 软件回退）。
- 组成：
  - crosvm（Rust，`D:\crosvm-src`，debug 构建）
  - gfxstream host（`D:\gfxstream-upstream`，MSVC 构建的 `gfxstream_backend.dll`）
  - AOSP guest（`/root/easydroid-aosp`，x86_64，自定义 `easydroid_x86_64` 产品）
  - 镜像：`system.img` / `vendor.img` / `userdata.img` / `product.img` / `system_ext.img`
- 启动参数（简化）：`--gpu "backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan=false,displays=[[mode=windowed[1280,720],hidden=false,refresh-rate=60]]"`

现象很简单：**窗口是黑的**。但“黑”背后是十几层问题。

## 1. 第一层：会不会压根没在画？

先确认 guest 到底有没有在合成。

- `SurfaceFlinger is starting` 有；
- `presentDisplay called` 有（最多 70+ 次），但很多次是 `empty composition`；
- `Display device changed state: ON` 偶而才有；
- `glDrawArrays`、`glEGLImageTargetTexture2DOES`、`glBufferSubData` 这些 GL 调用在 host 侧
  能看到（说明命令流是通的）；
- host 的 `gpu cmd: ResourceFlush` 有 24 次 ——**guest 确实把帧 flush 到 host 了**。

所以不是“完全没画”。那就得往下钻。

## 2. 那些“静默失败”：GL 命令被一点点吃掉

### 2.1 `initGl` 在 FrameBuffer 初始化之前调用

gfxstream 的 `render_thread.cpp` 在 `FrameBuffer` 异步初始化完成之前就调 `initGl`，
结果 `m_glInfo` 从来没被创建 → **所有 GL 命令被静默丢弃**。
把 `initGl` 挪到 `waitUntilInitialized()` 之后，GL 管线才通。

### 2.2 flags 探针把流“撕碎”

gfxstream 的 host 用一个探针来同步 guest 的 clientFlags（4 字节）。原来的实现只认得
renderControl 的 opcode；GL 命令（opcode 2048 起）全被当成垃圾逐字节丢掉 →
整条流被撕碎，后来出现 `opcode=1112014848`（= 50.0f）这种浮点垃圾包头。
修法：只认 `firstWord==0 && secondWord 是合法 opcode`，否则不动。

### 2.3 包头合法性 + 别要求 4 字节对齐

加了 header 校验：opcode 必须在 2048..4000 或 10000..10050，长度 8..1MB。
但**一度顺手加了 `packetLen % 4 == 0`**，结果 `glEGLImageTargetTexture2DOES` 的
长度可以是 3985、1179（不是 4 的倍数）→ 被当成垃圾丢掉 4 字节 → 流全错位。
GLES 包并不保证 4 字节对齐，这个检查后来又去掉了。

### 2.4 `type1Read` 的“放不下”

`ring_stream.cpp` 里，`type1Read` 遇到「这个 xfer 放不进调用方剩余的 buffer」时直接
`return` 不消费；而 `readRaw` 的 `while (count < wanted)` 会**无限重试**。
观测：host 日志每秒几万行 `type1Read hdr i=0/1 off=786432 size=653`，main_stderr
一度涨到 6GB。

修法：部分拷贝 + 余量 stash（`mReadBuffer`），消费掉 ring entry，下次 `readRaw` 从
stash 续上。修完之后还有“每轮消费一点又回到同一个 header”的变体，于是又加了
`stuckOnSameHeader` 判断：比较循环前后 buffer 头的 header，一样就丢 4 字节重同步。

## 3. 最阴的几个坑

### 3.1 `system.img` 从来没更新过（花了最久）

改了一堆 `frameworks/native`（AutoBackendTexture）、`external/skia`、
`frameworks/base`（SystemUI）的代码，一直以为“改了生效了但没用”——
直到发现：**我们一直只上传/部署 `vendor.img`**，`system.img` 还是 12 月 13 日的旧镜像。

所有 system 侧的改动、包括我加的诊断日志，全都没在 VM 里跑过。
（那些“加日志没看到”的诡异现象，全都是这个原因。）

补救：`system.img` 有 731MB，直接下载太慢（GitHub 代理 150KB/s）。做法是：
远端按 8MB 分块算 md5 → 和本地比对 → 只对变化的块发 HTTP Range 请求补下来 →
写回本地镜像对应偏移。第一次对比 88 块里坏了 60 块（断点续传拼错过），
又用同样的分块 md5 逐块修复到 MD5 完全一致。

### 3.2 `glBufferSubData` 把 payload 送去了另一个 ring

guest 端（`gl2_enc.cpp`）生成的 `glBufferSubData_enc`：

```c
buf = stream->alloc(8 + 4 + 4 + 4);   // 只分配 20 字节包头
memcpy(ptr, &totalSize, 4);           // 但 totalSize 已包含 payload 长度
stream->flush();
stream->writeFully(&__size_data, 4);  // 这 4 字节走 type3 ring
stream->writeFully(data, __size_data);// payload 也走 type3 ring
```

host 从 type1 ring 读到包头（`totalSize` 已含数据），去读数据时数据却去了另一个 ring →
两个 ring 交织 → **顶点数据里的浮点数被当成包头**：
`opcode=1115684864`（=64.0f）、`opcode=1112014848`（=50.0f）。
修法：**整包一次 `alloc(totalSize)`，payload 用 memcpy 内联**。
同样的毛病还有 `glBufferData`、`glTexImage2D`、`glTexSubImage2D`，一并改了。

### 3.3 shader / program 的“名字空间”错配

`glCreateShader` 里：

```cpp
genName(shaderProgramType, 0, true);                 // ShaderProgramType 枚举
setObjectData(NamedObjectType::SHADER_OR_PROGRAM, ...); // 另一个枚举
```

`genName` 用的是 `ShaderProgramType`（VERTEX_SHADER 等），而后面所有查找
（glShaderSource/glCompileShader/glAttachShader/glLinkProgram/glGetShaderiv…）
都用 `NamedObjectType::SHADER_OR_PROGRAM` → 查不到 → **全部 GL_INVALID_VALUE 0x501**。
Skia 拿不到链接好的 program，SurfaceFlinger 卡在 `readFully`。
`glCreateProgram` 同理。修法：统一用 `NamedObjectType::SHADER_OR_PROGRAM`。

### 3.4 `getGLString` 返回 NULL → SurfaceFlinger 段错误

`GLExtensions::initWithGLStrings` 把 `glGetString(...)` 的返回值直接丢给
`String8::setTo()` → `strlen(NULL)` → SIGSEGV。
guest 的 `getGLString` 有多处 `return NULL`（context 为空、strPtr 为空、extensions 空、
hostStr 为 NULL）；host 的 `getGlString` 也可能回空串。
修法：host 侧四个标准 GL 字符串永远非空；guest 侧所有 NULL 出口换成合法兜底；
`glGetString` 四个名字加非空保护。

### 3.5 最后一击：`gfxstream_display` feature 没开

`gpu_display/src/gpu_display_win/surface.rs` 里：

```rust
#[cfg(feature = "gfxstream_display")]
extern "C" { fn gfxstream_backend_setup_window(...); }
```

而我们的构建命令是 `--features gfxstream,whpx,guest-to-host-net-loopback`。
`gfxstream_display` 是**另一个** feature，没开 →
`gfxstream_backend_setup_window` 那行被 `#[cfg]` 直接编译掉 →
**gfxstream 永远拿不到窗口**。

后果写在 `frame_buffer.cpp` 的 postImpl 里：

```cpp
if (m_subWin) { sendPostWorkerCmd(std::move(postCmd)); }
else { /* If there is no sub-window, don't display anything */ }
```

`m_subWin` 是空的 → 每一次 post 都被静默丢弃。
实测：`FrameBuffer::postImpl` 被调 33 次、colorBuffer 也找到了，
但 `DisplayGl::post` **一次都没有**——全被这个 if 拦住了。

补的内容：
- 启用 `gfxstream_display` 后链接报 `LNK2019: __imp_gfxstream_backend_setup_window` →
  发现 `D:\crosvm-exp\gfxstream-lib\gfxstream_backend.lib` 是 12 月 6 日的旧 import lib，
  从 `build\host\gfxstream_backend.lib` 复制了新的；
- 新 crosvm 变成**动态导入** `gfxstream_backend.dll` → 启动 `0xC0000135`（DLL not found）→
  `out\` 里只有 `libgfxstream_backend.dll`，补一份 `gfxstream_backend.dll`。

结果：`DisplayGl::post` **0 → 120 次**，`layers=1`、`cb≠null`、`overlay=1`、`surface≠null`。

### 3.6 窗口：从“1×1 的 POPUP”到“有标题栏”

- crosvm 的窗口是 `WS_POPUP`，无标题栏、无任务栏按钮；上游 `window_manager.rs` 的
  `set_initial_window_pos` 是 **noop**，窗口停留在 `1×1`。
- 我们实现了 `WindowManager::set_initial_window_pos`（按显示器工作区算 1280×720、居中），
  `surface.rs` 在 surface 绑定时调用 `window.show()`；
- 按需求把 `dw_style` 改成 `WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN` → 标题栏 + 任务栏按钮出现。

## 4. 方法和工具（血泪版）

- **别相信“日志没打 = 路径没走到”**：先确认那份代码真的被编译/部署了（system vs vendor！）。
- **计时统计量**：一行一个计数（crashes / presentDisplay / empty composition /
  DisplayGl::post …），比翻日志快得多。
- **别整读 1GB 的日志**：`Get-Content` 会把终端打爆；用 FileStream 读尾部或按块 md5。
- **一个 `static int sLog = 0; if (sLog++ < N)` 的帽子**对性能有帮助（guest 的
  AddressSpaceStream 之前每个 GL 操作都 `ALOGD`）。
- 镜像更新可以走**分块 md5 + Range 请求**，省 90% 流量。
- PowerShell 的 `Start-Process -ArgumentList` 里含空格的 Header 要自带引号（否则 curl
  会把它拆成多个参数）。
- 截图：`CopyFromScreen` 前记得 `SetForegroundWindow`/`SetWindowPos(HWND_TOPMOST)`，
  否则截到的是盖在上面的窗口。

## 5. 现在的状态

- 能启动、能合成、`DisplayGl::post` 120 次、窗口有标题栏、1280×720；
- **客户端区仍然是一张黑图**（截图：非黑像素只来自标题栏）；
- crosvm 偶发崩溃（heap corruption / ANGLE `libGLESv2.dll` access violation），会打断验证。

下一步很明确：在 `DisplayGl::post` 里
`cbGl->postViewportScaledWithOverlay(...)` 前后和 `eglSwapBuffers` 之后打
`eglGetError()`，看是“画了但没 swap 上”还是“swap 了但内容不对”。

## 6. 尾巴

18 小时里，好几个小时是在同一个坑里来回：想法很好，编译，跑，黑屏，再改。
但回头看，每一层其实都是很具体的小 bug：
一个枚举用错、一次 `alloc` 少算长度、一个 `#[cfg]` feature 没开、
一份旧 import lib、一个没更新的镜像。

> 黑屏不会告诉你为什么。只能一层一层把“静默失败”变成“会说话的错误”。
