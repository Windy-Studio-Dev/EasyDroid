<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

开源的 Android 模拟器，虚拟化后端是 **crosvm**（Windows 上走 WHPX），ANGLE
负责 OpenGL ES 渲染，AOSP 12 作为当前系统，按键映射参照 MuMu 的交互。下一代
设备树 **Flounder**（AOSP 17 + Cuttlefish）与开源 ARM 转译层 **Digitalis**
（Berberis）正在迁移中。

EasyDroid 的虚拟化后端是 crosvm；仓库里的 `qemu/` 目录只保留历史补丁，不再参与构建。

[English](README.en.md) · [文档](docs/README.md) · [路线图](docs/roadmap.md) · [参与贡献](CONTRIBUTING.md)

> **状态（2026-12-27）：crosvm + WHPX 能启动到 AOSP 12 桌面，窗口中显示真实画面。**
> 12 月 26 日修掉了 guest `RenderThread` 的 SEGV（glyph atlas 越界）与 SystemUI 的
> `AssistManager` 崩溃（缺 12L 补丁）。随后把开机卡顿压下去（停 rild、关 KFENCE 采样、
> hwcomposer 日志降级，4 核 389% idle），补上 virtio-snd 内核模块（能出声，延迟仍大），
> userdata 默认 6 GiB 且设置调大后下次启动自动扩容（保留数据），内存 1–16 GiB 可调，
> 键位映射改走 adb 注入并带默认 Esc→返回。
> **仍未解决**：Cromite 会把 crosvm 打崩（0xC0000409）、部分游戏白屏、竖屏不跟随、音频延迟；
> 设置页的 Material 3 重做与安装器下载器还没做完。详见
> [路线图](docs/roadmap.md) 与 [安装器设计](docs/installer-design-20261227.md)。

> **2026-12-31**：新设备树 [Flounder](https://github.com/Windy-Studio-Dev/Flounder)
> （AOSP 17 Cuttlefish，不含闭源 blob）已推送初始脚手架；ARM 转译层从闭源的
> libndk/houdini 转向开源的 Digitalis（叠加 Teto 补丁），`easydroid-image-patcher`
> 已新增 `--layer digitalis`（支持 Digitalis `.tar.gz` 与 Teto `.tar` 预编译包）。

## 快速开始

```powershell
git clone https://github.com/Windy-Studio-Dev/EasyDroid.git
cd easydroid
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
```

需要 Windows 10/11 x64、WebView2，以及开启「Windows 虚拟机监控程序平台」
（WHPX）并在固件中启用虚拟化。

开发时 crosvm 运行时不入库：把它放到 `bin/crosvm/`（内容见该目录 README），
安装后位于 `$INSTDIR\crosvm\`。AOSP 12 的 crosvm 镜像放到数据目录的 `images/`
（`system.img`、`vendor.img`、`userdata.img`、`kernel-ranchu`、`product.img`、
`system_ext.img` …），`mini-init-ramfs.img` 放在数据根目录；也可用
`EASYDROID_CROSVM_IMAGES` 指定镜像目录。

只想构建、不运行：

```powershell
cargo test --workspace
pnpm --dir apps/desktop build
```

## 获取镜像

当前稳定镜像仍是 AOSP 12 客制镜像（含 ARM 转译层），由
[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) 设备树构建并发布在
[WindyDroid releases](https://github.com/Windy-Studio-Dev/WindyDroid/releases)
（WindyAOSP 已更名为 WindyDroid）。下一代 AOSP 17 镜像由
[Flounder](https://github.com/Windy-Studio-Dev/Flounder)（继承 Cuttlefish x86_64 phone，
转译层使用开源 Digitalis）构建，目前处于脚手架阶段。
一套 crosvm 镜像约 8.17 GB，共 10 个文件：`kernel-ranchu`、`system.img`、
`system_ext.img`、`product.img`、`vendor.img`、`userdata.img`（6 GiB 模板）、
`ramdisk.img`、`vbmeta.img`、`vendor_boot.img`，以及放在数据根目录的
`mini-init-ramfs.img`。

安装器会从 windyaosp 的 `manifest.json`（每个文件的 size + sha256）自动下载、校验，
不需要手动找镜像；设计见
[`docs/installer-design-20261227.md`](docs/installer-design-20261227.md)。
EasyDroid 仓库本体不携带任何系统镜像二进制。

## 功能

| 模块 | 实现 |
| --- | --- |
| 虚拟化 | crosvm + WHPX；crosvm 窗口可内嵌进独立的模拟器 Tauri 窗口 |
| 渲染 | gfxstream + ANGLE；GuestComposer / blit 呈现路径已验证（硬件 Vulkan wsi=vk 仍不稳） |
| 显示 | 分辨率可配置；独立模拟器窗口 + 开机进度条 |
| 按键映射 | 全局钩子捕获；开 adb 时经 `adb shell input` 注入（自动 `adb connect`）；默认 Esc→返回、F1→主页、F2→多任务 |
| 内存 / 存储 | 内存 1024–16384 MiB 可调（默认 4096）；userdata 默认 6 GiB，调大后下次启动自动扩容（保留数据） |
| 声音 | virtio-snd + Audio HAL（48 kHz / 44.1 kHz 两版镜像），可出声，延迟仍偏大 |
| 插件 | 本地目录 + 声明式权限，每次调用校验令牌 |
| 错误报告 | 日志/墓碑解析、脱敏、分类 |
| 界面 | Rust + Tauri 2，TypeScript，支持深/浅色与中/英文 |

### 按键映射

键位不在主窗口里编辑，而是挂在模拟器窗口的浮窗上，与 MuMu 一致：

- 在画面浮层上右键呼出按键面板，选择类型后放置，拖动摆位；
- 支持点击、连击、滑动、方向键、准星、视角移动、开火、右键行走、技能施法、
  滚动、缩放、观察、左/右摇杆、系统按键；
- 支持多套「方案」，可新建、复制、重命名、删除，可调提示透明度与灵敏度；
- 运行时由全局低级钩子捕获按键并注入，浮层完全点击穿透，不会挡住操作；
- 默认方案自带 **Esc→返回、F1→主页、F2→最近任务**；模拟器窗口工具条上也有
  「返回 / 主页 / 多任务」三个按钮，不依赖键盘也能退出。

## 项目结构

```text
apps/desktop/src/        TypeScript 界面（i18n、主题、按键映射编辑器）
apps/desktop/src-tauri/  Tauri 2 Rust 壳
crates/                  主机核心、插件运行时、错误分析、组件安装
crates/ apps/ angle/ system/   crosvm 前端、ANGLE、系统构建脚手架
docs/                    架构、构建、插件、许可证等文档
```

AOSP 12 设备树与镜像构建产物在
[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) 维护；下一代 AOSP 17
Cuttlefish 设备树与构建脚本在 [Flounder](https://github.com/Windy-Studio-Dev/Flounder) 维护。
crosvm 后端已在实验分支跑通到 `BOOT_COMPLETED`（见 [路线图](docs/roadmap.md)）。

## 数据目录

默认位于 `%LOCALAPPDATA%\EasyDroid`。镜像体积较大，可在
**设置 → 存储 → 迁移数据目录** 移到其他磁盘；C 盘只保留一个指针文件。
也可用 `EASYDROID_DATA_DIR` 指定。

数据分区（userdata）默认 6 GiB；在**设置 → 存储**里调大后，下次启动前会自动
`e2fsck + resize2fs` 原地扩容，原有数据保留（调小不会缩容）。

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
- libhoudini / libndk 为专有软件，本项目不重新分发；Digitalis（Berberis）为开源
  （Apache-2.0），由 Flounder 设备树直接集成。`easydroid-image-patcher --layer digitalis`
  可把 Digitalis/Teto 预编译包注入任意 x86_64 系统镜像（二进制不随仓库分发）。

## 鸣谢

EasyDroid 站在许多开源项目的肩上，感谢它们的作者与维护者：

- **[crosvm](https://crosvm.dev/)** — 当前虚拟化后端（BSD-3-Clause），Windows 上通过 WHPX 运行。

- **[ANGLE](https://github.com/google/angle)** — 把 OpenGL ES 翻译到 Direct3D。
- **[AOSP](https://source.android.com/)** — 系统基底。系统镜像由本项目自己的
  **[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid)** 设备树构建维护。
- **[DigitalisX64](https://github.com/DigitalisX64)** — 开源的 ARM64→x86_64 转译层
  （Berberis 后端，Apache-2.0），Flounder 的转译方案。
- **[Teto](https://github.com/denialwm/teto)** — Digitalis 的补丁参考。
- **[Tauri](https://tauri.app/)** — 让 Rust 桌面应用不必背一个浏览器。
- **[Tailwind CSS](https://tailwindcss.com/)** 与 **[Lucide](https://lucide.dev/)** — 界面样式与图标。
- **[waydroid_script](https://github.com/casualsnek/waydroid_script)** — ARM 兼容层打包方式的参考。

以及所有提交 issue、反馈崩溃日志和使用体验的人。

> 说明：按键映射的操作布局参考了 **MuMu 模拟器**的交互设计，但 MuMu 是闭源商业
> 软件，本项目未使用其任何代码或资源，也不属于上文所列的开源依赖。


本项目的开发过程借助了 **DeepSeek V4.1 Flash** 辅助编码与调试。

SPDX-License-Identifier: GPL-3.0-or-later
