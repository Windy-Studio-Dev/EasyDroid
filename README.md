<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

开源的 Android 模拟器，虚拟化后端是 **crosvm**（Windows 上走 WHPX），ANGLE
负责 OpenGL ES 渲染，AOSP 12 作为系统，按键映射参照 MuMu 的交互。

> crosvm 正在替代 QEMU 成为唯一后端：宿主程序、设备树、镜像与图形栈都已围绕
> crosvm 重建。仓库里的 `qemu/` 目录只保留历史补丁，不再参与构建。

[English](README.en.md) · [文档](docs/README.md) · [路线图](docs/roadmap.md) · [参与贡献](CONTRIBUTING.md)

> **状态：AOSP 12 镜像已发布，crosvm 后端已启动到 `BOOT_COMPLETED`。**
> 桌面端、插件、错误报告、按键映射与安装器均已可用；AOSP 12 系统镜像
> （libndk 与 libhoudini 两套转译层）已发布。crosvm + WHPX 的 GPU 栈
> （gfxstream + ASG 共享内存、fence、capset、60Hz VSYNC）已验证可用，
> Skia RenderEngine 也已能成功创建 `GrDirectContext` 并提交 `presentDisplay`；
> **窗口现已显示真实 Android UI（SwiftShader/GuestComposer）**：修复了 GLSL blit
> 版本、重复 ASG ring 消费者、GuestComposer 混合合成丢 client target、ColorBuffer
> handle 与 res_handle 不一致、crosvm setup_window 传 0×0 尺寸等问题；验证截图见
> `artifacts/android12-crosvm-2026-12-19/android-window-working.png`。
> D3D11/D3D9 的窗口 `glDraw*` 崩溃与 Vulkan 硬件加速仍未处理；详见
> [渲染调试续篇](docs/android12-crosvm-rendering-2026-12-19.md)。
> 见 [镜像获取](#获取镜像) 与 [路线图](docs/roadmap.md)。

## 快速开始

```powershell
git clone https://github.com/Windy-Xiaofei/EasyDroid.git
cd easydroid
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
```

首次启动时应用会自动下载 Android Emulator、系统镜像与 ARM 兼容层，无需手动
配置。需要 Windows 10/11 x64、WebView2，以及开启「Windows 虚拟机监控程序平台」
（WHPX）并在固件中启用虚拟化。

只想构建、不运行：

```powershell
cargo test --workspace
pnpm --dir apps/desktop build
```

## 获取镜像

AOSP 12 客制镜像（含 ARM 转译层）构建自 WindyDroid 设备树，发布在：

> **WindyDroid 镜像仓库**：<https://github.com/Windy-Studio-Dev/WindyDroid/releases>

> **AMD 用户下载 `libndk` 版；Intel 用户下载 `houdini` 版。**
> 两个版本除 ARM 转译层外完全相同（都带 KernelSU、GApps 安装器与 crosvm 图形栈）。

- `EasyDroid-aosp12-libndk.tar.xz` — libndk（Google）转译层镜像，**AMD CPU**；
- `EasyDroid-aosp12-houdini.tar.xz` — libhoudini（Intel）转译层镜像，**Intel CPU**；
- `SHA256SUMS` — 与上述 tar.xz 一同校验的哈希清单。

镜像由 [WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid)（独立的 AOSP
设备树仓库）构建打包；EasyDroid 仓库本体不携带任何系统镜像二进制。
转译层（libndk / libhoudini）为专有组件，构建时需要你自备归档，见
[`docs/translation-layer.md`](docs/translation-layer.md)。

## 功能

| 模块 | 实现 |
| --- | --- |
| 虚拟化 | crosvm + WHPX（`BOOT_COMPLETED` 已验证） |
| 渲染 | gfxstream + ANGLE（OpenGL ES → Direct3D 11），Vulkan 走宿主 GPU |
| 显示 | crosvm GPU 窗口（可移动、可缩放）；窗口呈现路径仍在修复 |
| 按键映射 | 全局钩子捕获；adb 开启时经 `adb shell input` 注入，关闭时经 QMP 监视器注入；置顶浮层只做显示 |
| 插件 | 本地目录 + 声明式权限，每次调用校验令牌 |
| 错误报告 | 日志/墓碑解析、脱敏、分类 |
| 界面 | Rust + Tauri 2，TypeScript，支持深/浅色与中/英文 |

### 按键映射

键位不在主窗口里编辑，而是挂在模拟器窗口的浮窗上，与 MuMu 一致：

- 在画面浮层上右键呼出按键面板，选择类型后放置，拖动摆位；
- 支持点击、连击、滑动、方向键、准星、视角移动、开火、右键行走、技能施法、
  滚动、缩放、观察、左/右摇杆、系统按键；
- 支持多套「方案」，可新建、复制、重命名、删除，可调提示透明度与灵敏度；
- 运行时由全局低级钩子捕获按键并注入，浮层完全点击穿透，不会挡住操作。

## 项目结构

```text
apps/desktop/src/        TypeScript 界面（i18n、主题、按键映射编辑器）
apps/desktop/src-tauri/  Tauri 2 Rust 壳
crates/                  主机核心、插件运行时、错误分析、组件安装
crates/ apps/ angle/ system/   crosvm 前端、ANGLE、系统构建脚手架
docs/                    架构、构建、插件、许可证等文档
```

AOSP 设备树与镜像构建产物在独立的
[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) 仓库维护。
crosvm 后端已在实验分支跑通到 `BOOT_COMPLETED`（见 [路线图](docs/roadmap.md)）。

## 数据目录

默认位于 `%LOCALAPPDATA%\EasyDroid`。镜像体积较大，可在
**设置 → 存储位置 → 迁移数据目录** 移到其他磁盘；C 盘只保留一个指针文件。
也可用 `EASYDROID_DATA_DIR` 指定。

## 许可证

- EasyDroid 第一方源码（应用、界面、Rust crate、脚本与文档）：**GPL-3.0-or-later**，见
  [`LICENSE`](LICENSE) 与 [`LICENSES/GPL-3.0-or-later.txt`](LICENSES/GPL-3.0-or-later.txt)。
  此前以 MIT 发布的版本仍可按其原有条款使用。
- **`qemu/` 及其补丁保留 GPL-2.0-or-later**：QEMU 补丁是 QEMU 的派生作品，
  必须随 QEMU 保持 GPL；本项目分发含 QEMU 的构建时继续履行源码提供义务
  （[`LICENSES/SOURCE-OFFER.txt`](LICENSES/SOURCE-OFFER.txt)）。
- **第一方 LOGO 与图标美术资源**（`easydroid.svg/.png` 及由其导出的应用图标等）：
  **CC BY-SA 4.0**，见 [`BRAND-ASSETS.md`](BRAND-ASSETS.md) 与
  [`LICENSES/CC-BY-SA-4.0.txt`](LICENSES/CC-BY-SA-4.0.txt)。CC 许可不授予商标权；
  “EasyDroid” 名称/LOGO 作为商标的使用仍见 [`TRADEMARK.md`](TRADEMARK.md)。
- 第三方组件（QEMU、crosvm、ANGLE、AOSP、Tauri 等）保留各自许可证，见
  [`LICENSES/THIRD-PARTY-NOTICES.md`](LICENSES/THIRD-PARTY-NOTICES.md) 与
  [`docs/licensing.md`](docs/licensing.md)。
- libhoudini / libndk 为专有软件，本项目不重新分发。

## 鸣谢

EasyDroid 站在许多开源项目的肩上，感谢它们的作者与维护者：

- **[crosvm](https://crosvm.dev/)** — 当前虚拟化后端（BSD-3-Clause），Windows 上通过 WHPX 运行。

- **[Google Android Emulator](https://developer.android.com/studio/run/emulator)** — 其 QEMU
  分支是当前唯一能在 WHPX 下启动这些镜像的实现。
- **[QEMU QMP](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html)** — adb 关闭时，
  按键与触摸经由 QEMU 监视器的 `input-send-event` 注入虚拟键盘/平板。
- **[ANGLE](https://github.com/google/angle)** — 把 OpenGL ES 翻译到 Direct3D。
- **[AOSP](https://source.android.com/)** — 系统基底。系统镜像由本项目自己的
  **[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid)** 设备树构建维护。
- **[Tauri](https://tauri.app/)** — 让 Rust 桌面应用不必背一个浏览器。
- **[Tailwind CSS](https://tailwindcss.com/)** 与 **[Lucide](https://lucide.dev/)** — 界面样式与图标。
- **[waydroid_script](https://github.com/casualsnek/waydroid_script)** — ARM 兼容层打包方式的参考。

以及所有提交 issue、反馈崩溃日志和使用体验的人。

> 说明：按键映射的操作布局参考了 **MuMu 模拟器**的交互设计，但 MuMu 是闭源商业
> 软件，本项目未使用其任何代码或资源，也不属于上文所列的开源依赖。


本项目的开发过程借助了 **DeepSeek V4.1 Flash** 辅助编码与调试。

SPDX-License-Identifier: GPL-3.0-or-later
