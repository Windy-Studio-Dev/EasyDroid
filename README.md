<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-2.0-or-later](https://img.shields.io/badge/license-GPL--2.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

开源的 Android 模拟器：QEMU 负责虚拟化，ANGLE 负责 OpenGL ES 渲染，AOSP 12
作为系统，设备画面由 QEMU 自带窗口直接呈现，按键映射参照 MuMu 的交互。
adb 通道可开可关：关闭时输入经由 QEMU 自己的 QMP 监视器注入。

[English](README.en.md) · [文档](docs/README.md) · [路线图](docs/roadmap.md) · [参与贡献](CONTRIBUTING.md)

> **状态：早期开发中。** 桌面端、插件、错误报告、按键映射与安装器已可用；
> 系统镜像的启动链路仍在打通，见 [路线图](docs/roadmap.md)。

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

## 功能

| 模块 | 实现 |
| --- | --- |
| 虚拟化 | QEMU + WHPX |
| 渲染 | ANGLE（OpenGL ES → Direct3D 11） |
| 显示 | QEMU 自带 SDL 窗口，可移动、可缩放 |
| 按键映射 | 全局钩子捕获；adb 开启时经 `adb shell input` 注入，关闭时经 QEMU QMP 监视器注入；置顶浮层只做显示 |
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
qemu/ angle/ system/     QEMU、ANGLE、LineageOS 构建脚手架
docs/                    架构、构建、插件、许可证等文档
```

## 数据目录

默认位于 `%LOCALAPPDATA%\EasyDroid`。镜像体积较大，可在
**设置 → 存储位置 → 迁移数据目录** 移到其他磁盘；C 盘只保留一个指针文件。
也可用 `EASYDROID_DATA_DIR` 指定。

## 许可证

- EasyDroid 源码：**GPL-2.0-or-later**，见 [`LICENSE`](LICENSE)。
- **名称与 Logo 不作为商标授权**，分支需重命名，见 [`TRADEMARK.md`](TRADEMARK.md)。
- 第三方组件（QEMU、ANGLE、AOSP、Tauri 等）保留各自许可证，见
  [`LICENSES/THIRD-PARTY-NOTICES.md`](LICENSES/THIRD-PARTY-NOTICES.md) 与
  [`docs/licensing.md`](docs/licensing.md)。
- libhoudini / libndk 为专有软件，本项目不重新分发。

转发含 QEMU 的构建时，你即成为 GPL 意义上的分发者，需同时提供对应源码：
材料见 [`LICENSES/SOURCE-OFFER.txt`](LICENSES/SOURCE-OFFER.txt)，可用
`./scripts/make-qemu-source.ps1` 生成源码归档。

## 鸣谢

EasyDroid 站在许多开源项目的肩上，感谢它们的作者与维护者：

- **[QEMU](https://www.qemu.org/)** — 虚拟化的基础，本项目的大量工作都建立在它之上。
- **[Google Android Emulator](https://developer.android.com/studio/run/emulator)** — 其 QEMU
  分支是当前唯一能在 WHPX 下启动这些镜像的实现。
- **[QEMU QMP](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html)** — adb 关闭时，
  按键与触摸经由 QEMU 监视器的 `input-send-event` 注入虚拟键盘/平板。
- **[ANGLE](https://github.com/google/angle)** — 把 OpenGL ES 翻译到 Direct3D。
- **[LineageOS](https://lineageos.org/)** 与 **[AOSP](https://source.android.com/)** — 系统来源。
- **[Tauri](https://tauri.app/)** — 让 Rust 桌面应用不必背一个浏览器。
- **[Tailwind CSS](https://tailwindcss.com/)** 与 **[Lucide](https://lucide.dev/)** — 界面样式与图标。
- **[waydroid_script](https://github.com/casualsnek/waydroid_script)** — ARM 兼容层打包方式的参考。
- **[MuMu 模拟器](https://mumu.163.com/)** — 按键映射的交互设计参考。

以及所有提交 issue、反馈崩溃日志和使用体验的人。

本项目的开发过程借助了 **DeepSeek V4.1 Flash** 辅助编码与调试。

SPDX-License-Identifier: GPL-2.0-or-later
