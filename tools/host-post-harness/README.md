# EasyDroid host-only gfxstream post harness

一个不启动 Android / crosvm 的最小复现器：直接创建 Win32 窗口、初始化 gfxstream
`FrameBuffer` + `PostWorkerGl` + `DisplayGl`，创建 ColorBuffer 并反复 `post()`。
用来秒级复现和二分“窗口客户端区黑屏 / ANGLE 崩溃 / post 不绘制”。

## 文件

- `easydroid_post_harness.cpp` — harness 源码（与 `D:\gfxstream-upstream\host\easydroid_post_harness.cpp` 同步）。
- `install-harness.ps1` — 把源码和 CMake target 幂等地装进 gfxstream checkout。
- `run-harness-matrix.ps1` — 自动跑 `mode × ANGLE platform` 矩阵，输出退出码（崩溃为 `0xC0000005`）。

## 构建

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\host-post-harness\install-harness.ps1
cmd /c D:\gfxstream-upstream\build.cmd
# -> D:\gfxstream-upstream\build\easydroid_post_harness.exe
```

## 运行

```powershell
# 单次
$env:PATH = "D:\gfxstream-upstream\out;D:\Android\Sdk\emulator\lib64;D:\Android\Sdk\emulator\lib64\gles_angle;D:\Android\Sdk\emulator\lib64\gles_swiftshader;D:\Android\Sdk\emulator\lib64\vulkan;$env:PATH"
D:\gfxstream-upstream\build\easydroid_post_harness.exe 3

# 全矩阵
powershell -File .\tools\host-post-harness\run-harness-matrix.ps1
```

环境变量：

| 变量 | 作用 |
| --- | --- |
| `EASYDROID_POST_MODE` | `skip` / `swap_only` / `clear_swap` / `draw_no_swap` / `probe_triangle` / `full`（默认） |
| `ANGLE_DEFAULT_PLATFORM` | `d3d11` / `d3d9` / `swiftshader` |
| `EASYDROID_HARNESS_FRAMES` | post 次数（也可用第一个命令行参数） |
| `EASYDROID_HARNESS_DRAW=1` | 额外创建模拟 EGL context/surface 并清成蓝色 |
| `EASYDROID_SKIP_RESIZE=1` | 跳过 `TextureResize` |
| `EASYDROID_POST_TEST_TEXTURE=1` | `postViewportScaledWithOverlay` 改用 post 上下文现建的纯色纹理 |
| `ANGLE_DEFAULT_PLATFORM=swiftshader` | 使用软件 ANGLE 后端 |

## 本机验证结论（2026-12-19 晚）

`run-harness-matrix.ps1` 的结果（每个组合 3 帧，约 1 秒一组）：

| platform | skip | swap_only | clear_swap | probe_triangle | draw_no_swap | full |
| --- | --- | --- | --- | --- | --- | --- |
| d3d11 | ok | ok | ok | CRASH | CRASH | CRASH |
| d3d9 | ok | ok | ok | CRASH | CRASH | CRASH |
| swiftshader | ok | ok | ok | ok | ok | ok |

结论：崩溃发生在窗口上下文执行 `glDraw*` 时，不是 EGL swap、不是 TextureDraw 独有；
`probe_triangle` 在 post 上下文现场编译的极简三角形也崩，且对象归属检查
`glIsProgram/glIsBuffer` 均为 1。切 `ANGLE_DEFAULT_PLATFORM=swiftshader` 后完整
TextureDraw post 成功。该 harness 还能在真实 VM 之外快速复现/验证 viewport 0、
post 未绘制、`EASYDROID_POST_MODE` 二分等场景。

真实 crosvm 运行的一键诊断见 [`scripts/run-crosvm-diagnose.ps1`](../../scripts/run-crosvm-diagnose.ps1)：

```powershell
# 默认 D3D11：约 1 分钟观察到 crosvm 在 libGLESv2 崩溃
powershell -File .\scripts\run-crosvm-diagnose.ps1 -AnglePlatform d3d11 -BootTimeoutSec 100 -Screenshot

# SwiftShader + 正常 post：VM 稳定存活，post 在绘制，但当前 guest 截图仍白/窗口黑
powershell -File .\scripts\run-crosvm-diagnose.ps1 -AnglePlatform swiftshader -BootTimeoutSec 300 -WaitAfterBootSec 15 -Screenshot
```
