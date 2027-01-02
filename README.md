<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

**开源的 Android 模拟器，虚拟化后端是 [crosvm](https://crosvm.dev/)（Windows 上走 WHPX），
GPU 走 gfxstream + ANGLE，按键映射参照 MuMu 的交互。**

当前稳定系统为 **AOSP 12**（[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) 构建，
已发布 `v0.1.0-alpha`）；下一代 **A17 / Android 17（Baklava）+ Cuttlefish**
设备树 [Flounder](https://github.com/Windy-Studio-Dev/Flounder) 已完成全量构建，
正在做首次真机 bring-up。ARM 转译层从闭源 libndk/houdini 转向开源
**Digitalis（Berberis）**。

EasyDroid 的虚拟化后端是 crosvm；仓库里的 `qemu/` 目录只保留历史补丁，不再参与构建。

[English](README.en.md) · [文档](docs/README.md) · [路线图](docs/roadmap.md) ·
[完整排障史（2026-12 ～ 2027-01）](docs/easydroid-journey-2026-12-to-2027-01.md) ·
[参与贡献](CONTRIBUTING.md)

---

## 状态总览（2027-01-02）

| 阶段 | 状态 |
| --- | --- |
| AOSP 12 + crosvm/WHPX 启动到桌面、窗口显示真实画面 | ✅ 稳定 |
| 键鼠 / 音频 / 电池 / 内存 1–16 GiB 可调 / userdata 自动扩容 | ✅ |
| 开机时间 | ✅ 134–144 秒（冷首启约 281 秒） |
| 冒烟测试 `easydroid-smoke --soak 60` | ✅ 18/18 PASS（host 并发崩溃修复后） |
| AOSP 12 遗留 | ⚠️ Cromite 打崩 crosvm、ARM 应用崩（Houdini `0x1901d1`）、Lawnchair α4 QuickStep 弹窗、竖屏不跟随、音频延迟 |
| **A17（Flounder / `vsoc_x86_64`）全量构建** | ✅ 28 个 img 已产出（Baklava `CP2A.260605.016`） |
| A17 组件预验证（同款 6.12.74 GKI 内核） | ✅ audio HAL / hwbinder / DRM scanout / GLES / Vulkan / slirp / 输入 / 电池 / 服务链全通 |
| A17 首次启动 | 🔄 正在修复 `-march=slm` 发射 MOVBE 导致的 `#UD`，全量重编中（`-march=core-avx-i`） |
| 安装器 | 📐 设计完成（`docs/installer-design-20261227.md`），下载器/NSIS 钩子未实现 |

> 一句背景：**A17 的阻塞不是 crosvm bug，而是 CPU 代差**——Cuttlefish `vsoc_x86_64` 的
> `TARGET_ARCH_VARIANT := silvermont` 会让编译器发射 MOVBE，而开发宿主的
> Xeon E5-1650 v2（Ivy Bridge-EP）没有该指令。详见
> [完整排障史](docs/easydroid-journey-2026-12-to-2027-01.md) §3.4。

---

## 快速开始

```powershell
git clone https://github.com/Windy-Studio-Dev/EasyDroid.git
cd easydroid
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
```

需要 Windows 10/11 x64、WebView2，并在固件中启用虚拟化、
打开「Windows 虚拟机监控程序平台」（WHPX）。

### 运行时与镜像

开发时 crosvm 运行时不入库：放到 `bin/crosvm/`（内容见该目录 README），
安装后位于 `$INSTDIR\crosvm\`。运行时包含 `crosvm.exe`、`gfxstream_backend.dll`、
`libslirp-0.dll`、`r8Brain.dll`、debug CRT，以及 `angle27045_vk`。

AOSP 12 镜像放到数据目录的 `images/`（`system.img`、`vendor.img`、`userdata.img`、
`kernel-ranchu`、`product.img`、`system_ext.img`…），`mini-init-ramfs.img` 放在数据根目录；
也可用 `EASYDROID_CROSVM_IMAGES` 指定镜像目录。

只想构建、不运行：

```powershell
cargo test --workspace
pnpm --dir apps/desktop build
```

### 数据目录

默认 `%LOCALAPPDATA%\EasyDroid`，可在 **设置 → 存储 → 迁移数据目录** 迁到其他磁盘
（C 盘只留指针文件），或用 `EASYDROID_DATA_DIR` 指定。
`userdata` 默认 6 GiB，在设置里调大后下次启动前自动 `e2fsck -f -y` + `resize2fs` 原地扩容，
**数据保留**（只增不减）。

---

## 架构

```text
┌──────────────────────────────────────────────────────────────────┐
│  apps/desktop (Tauri 2 + TypeScript / Material 3)                 │
│   主窗口：设置 / 插件 / 镜像 / 错误报告                            │
│   模拟器窗口：工具栏(返回/主页/多任务/按键映射/弹出) + 开机进度条   │
│   WebView2 CDP 嵌入 crosvm GPU 子窗口，按键方案经 adb 注入         │
└───────────────────────────┬──────────────────────────────────────┘
                            │ IPC / build_crosvm_launch_spec
┌───────────────────────────▼──────────────────────────────────────┐
│  crates/ (Rust)                                                  │
│   主机核心、crosvm 启动器、插件运行时与权限令牌、                  │
│   错误分析（日志/墓碑解析、脱敏、分类）、镜像补丁、组件安装         │
└───────────────────────────┬──────────────────────────────────────┘
                            │ spawn
┌───────────────────────────▼──────────────────────────────────────┐
│  crosvm (自编, WHPX)  +  gfxstream_backend.dll  +  ANGLE Vulkan   │
│   virtio-gpu / virtio-snd / virtio-net(slirp+hostfwd) /           │
│   virtio-input / GoldfishBattery(Windows 移植) / 串口              │
└───────────────────────────┬──────────────────────────────────────┘
                            │ WHPX
┌───────────────────────────▼──────────────────────────────────────┐
│  Guest: AOSP 12 (WindyDroid)  →  AOSP 17 (Flounder / Cuttlefish) │
│   A12: goldfish-opengl + hwcomposer.ranchu + libEGL_angle         │
│   A17: 6.12 GKI + virtio-gpu + cuttlefish 原生 composer           │
└──────────────────────────────────────────────────────────────────┘
```

### 图形栈

- **AOSP 12 路线**：`OpenGL ES → libEGL_angle → ANGLE Vulkan → gfxstream → virtio-gpu → 宿主 ANGLE(NVIDIA)`，
  `wsi=vk` 是硬件 Vulkan 的真正开关（VulkanNativeSwapchain → CompositorVk + DisplayVk），
  单独 `vulkan=true` 无效；`ANGLE_DEFAULT_PLATFORM=vulkan` 且 `vulkan-1.dll` 需放 ANGLE 同目录。
  呈现路径为 `EASYDROID_POST_MODE=blit`（配合 Y-flip DLL），GuestComposer `validateDisplay()` 强制 Client 合成。
- **gfxstream 自编**：用 clang-cl 构建，perfetto 换 no-op 桩，33 个 `stream_renderer_*` 兼容层；
  关键坑是新旧 API 的 renderer flags bit5 极性相反（旧 `USE_VK` / 新 `NO_VK`）。
  已修复 host GL 并发崩溃（给 `transferReadIov` / `transferWriteIov` 加 `hostGlCommandMutex`）。
- **A17 路线**：`virtio-gpu → DRM scanout` + cuttlefish 原生 composer，gfxstream 两处上游真 bug
  已修（`on_vkGetMemoryHostAddressInfoGOOGLE` 回填 `pSize/pAddress`；
  `external_object_manager` 按全局 blob_id 兜底查找）。

### 输入与网络

- **按键映射**：默认方案自带 **Esc→返回、F1→主页、F2→最近任务**，模拟器窗口工具条也有三个按钮。
  全局低级钩子捕获按键，开 adb 时经 `adb shell input` 注入（`adb connect 127.0.0.1:<adbPort>`，
  开机轮询每 0.8s 重连、每 10s 续连）。全局鼠标捕获默认关闭（`capture_mouse=false`）。
  键位编辑器在模拟器窗口浮层内，支持点击/连击/滑动/方向键/摇杆/技能等多类型与多套方案。
- **网络**：crosvm 启用 `guest-to-host-net-loopback` feature，在 vendored `libslirp-rs`
  封装 `slirp_add_hostfwd`，用 `EASYDROID_ADB_PORT` 把宿主回环转发到 guest `10.0.2.4`。
  A17 的 slirp 需先 `insmod failover/net_failover` 再 `insmod virtio_net`。

---

## 功能清单

| 模块 | 实现 |
| --- | --- |
| 虚拟化 | crosvm + WHPX；crosvm GPU 子进程窗口可内嵌进 Tauri 模拟器窗口（含标题栏与任务栏按钮） |
| 渲染 | gfxstream + ANGLE Vulkan（`wsi=vk`）；blit 呈现路径已验证；1600×1000 / 1000×800 居中黑边不拉伸 |
| 显示 | 分辨率可配（1366×768 / 1440×900 / 2560×1440 预设 + 320–3840 × 320–2160 自定义）；独立模拟器窗口 + 开机进度条 |
| 按键映射 | 浮层放置、多方案、灵敏度/透明度；全局钩子 + adb 注入；默认 Esc/F1/F2 |
| 内存 / 存储 | 内存 1024–16384 MiB 可调；userdata 默认 6 GiB，调大后下次启动自动扩容（保留数据） |
| 声音 | virtio-snd + Audio HAL（48 kHz / 44.1 kHz 两版），可出声，延迟仍偏大 |
| 电池 | GoldfishBattery 移植到 Windows + `--battery type=goldfish`（AC + 50%） |
| 插件 | 本地目录 + 声明式权限，每次调用校验令牌 |
| 错误报告 | 日志/墓碑解析、脱敏、分类 |
| 冒烟测试 | `easydroid-smoke`：与 App 共用 `build_crosvm_launch_spec`，15 项基线 + APK/soak 可选 |
| 界面 | Rust + Tauri 2，TypeScript，Material 3，深/浅色与中/英文 |

---

## 项目结构与仓库分工

```text
apps/desktop/src/         TypeScript 界面（i18n、主题、按键映射编辑器）
apps/desktop/src-tauri/   Tauri 2 Rust 壳（含 emulator.html 独立窗口）
crates/                   主机核心、插件运行时、错误分析、组件安装、镜像补丁
angle/ system/ patches/   ANGLE 与系统构建脚手架、补丁
docs/                     架构、构建、排障史、报告与设计文档
qemu/                     仅保留历史补丁，不参与构建
```

| 仓库 | 职责 |
| --- | --- |
| [EasyDroid](https://github.com/Windy-Studio-Dev/EasyDroid) | 宿主侧桌面模拟器 |
| [WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid) | AOSP 12 设备树与镜像，发布 `v0.1.0-alpha`；A17 精简镜像规划发布 `a17-alpha-0.2.0` |
| [Flounder](https://github.com/Windy-Studio-Dev/Flounder) | AOSP 17 + Cuttlefish `vsoc_x86_64` 设备树、内核与 runtime release |
| [WindyBlog](https://windybbs.dpdns.org/blog/) | 排障手记与项目文章 |

### 获取镜像

- **AOSP 12 稳定镜像**：从
  [WindyDroid releases](https://github.com/Windy-Studio-Dev/WindyDroid/releases) 获取
  （约 8.17 GB、10 个文件）。安装器按 `manifest.json` 的 size + sha256 自动校验下载，
  已存在文件不重下，`userdata.img` 已存在不覆盖。
- **A17 镜像（bring-up 中）**：精简资产（`super.img` + `boot`/`init_boot`/`vendor_boot`
  + 4×`vbmeta`）规划发布于 WindyDroid `a17-alpha-0.2.0`；GPT 复合磁盘在本地合成。
  分发大文件走 GitHub Releases + 8 路 Range 并行下载，不用 Tailscale（实测 24 KB/s）。

EasyDroid 仓库本体不携带任何系统镜像二进制。

---

## 文档索引

**主线**
- [完整排障史：从 AOSP 12 到 A17（2026-12 ～ 2027-01）](docs/easydroid-journey-2026-12-to-2027-01.md) — 整合三篇 WindyBlog 手记并补记 A17 bring-up
- [架构](docs/architecture.md) · [构建](docs/building.md) · [路线图](docs/roadmap.md) · [文档总览](docs/README.md)
- [AOSP 12 构建](docs/aosp12-build.md) · [WSL 构建笔记](docs/aosp12-wsl.md) · [多分辨率与 HWC 配置](docs/multires-hwc-config.md)

**图形与稳定性**
- [gfxstream 渲染排障（12-19）](docs/android12-crosvm-rendering-2026-12-19.md) · [状态（12-19）](docs/android12-crosvm-state-2026-12-19.md)
- [稳定性修复（12-27）](docs/stability-20261227.md) · [崩溃根因与 host GL 并发](docs/easydroid-journey-2026-12-to-2027-01.md)
- [音频报告](docs/audio-REPORT-20261227.md) · [开机提速报告](docs/boot-speed-REPORT.md) · [按键映射报告](docs/keymap-REPORT.md) · [QuickStep 报告](docs/quickstep-REPORT.md)

**A17 / Flounder**
- [Flounder 计划（47 KB，含 bring-up 数据与参数）](docs/flounder-plan.md)
- [后端进展（12-31）](docs/backend-20261231.md)

**工程与交接**
- [冒烟测试](docs/smoke-test.md) · [安装器设计](docs/installer-design-20261227.md) · [打包](docs/packaging.md)
- [插件](docs/plugins.md) · [错误报告](docs/error-reporting.md) · [许可证](docs/licensing.md) · [补丁](docs/patches.md)
- 各日交接文档：`docs/HANDOFF-*.md`、`docs/STATUS-*.md`、`docs/devlog-*.md`

---

## 开发要点与已知坑

1. **编译参数就是缓存键**：改 `-march` / `-D` / 工具链版本会让对应 variant 全量重编。
   日常开发只增量编单模块（`m <target>`），不要轻易动全局基线。
2. **47G 内存的 WSL 构建机用 `-j32` 而非 `-j48`**：`-j48` 会把宿主连 WSL 服务一起拖垮
   （`Wsl/Service/WSAETIMEDOUT`），连累同机其它服务；即使要进 WSL 查看，
   也可直接读 `\\wsl$\<Distro>\...` 绕开会话超时，**不要 shutdown/terminate 正在构建的发行版**。
3. **A17 宿主 CPU 基线**：`TARGET_ARCH_VARIANT := silvermont` 在 Ivy Bridge-EP 上会因 MOVBE `#UD`；
   当前修复为 `-march=core-avx-i`（AVX + AES + SSE4.2 + POPCNT，无 MOVBE），
   要求宿主至少 Ivy Bridge。
4. **crosvm 必带 feature**：`whpx,gfxstream,gfxstream_display,guest-to-host-net-loopback`；
   缺 `gfxstream_display` 会编译掉 `gfxstream_backend_setup_window`，导致 post 全部静默丢弃。
5. **GPU 异步模式**：`renderer-features=VulkanQueueSubmitWithCommands:disabled;VulkanBatchedDescriptorSetUpdate:disabled`
   必须带，否则宿主 ring 失步。
6. **上传 release 后必须重新下载验证**：`state=uploaded` 不代表资产可用，曾出现 9 字节 "Not Found" 坏资产。

---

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
- **[ANGLE](https://github.com/google/angle)** — OpenGL ES → Vulkan/Direct3D 翻译层。
- **[AOSP](https://source.android.com/)** — 系统基底；系统镜像由本项目自己的
  **[WindyDroid](https://github.com/Windy-Studio-Dev/WindyDroid)** 与
  **[Flounder](https://github.com/Windy-Studio-Dev/Flounder)** 设备树构建维护。
- **[DigitalisX64](https://github.com/DigitalisX64)** — 开源 ARM64→x86_64 转译层
  （Berberis 后端，Apache-2.0），Flounder 的转译方案。
- **[Teto](https://github.com/denialwm/teto)** — Digitalis 的补丁参考。
- **[Tauri](https://tauri.app/)** — 让 Rust 桌面应用不必背一个浏览器。
- **[Tailwind CSS](https://tailwindcss.com/)** 与 **[Lucide](https://lucide.dev/)** — 界面样式与图标。
- **[waydroid_script](https://github.com/casualsnek/waydroid_script)** — ARM 兼容层打包方式参考。

以及所有提交 issue、反馈崩溃日志和使用体验的人。

> 说明：按键映射的操作布局参考了 **MuMu 模拟器**的交互设计，但 MuMu 是闭源商业
> 软件，本项目未使用其任何代码或资源，也不属于上文所列的开源依赖。

本项目的开发过程借助了 **DeepSeek V4.1 Flash** 辅助编码与调试。

SPDX-License-Identifier: GPL-3.0-or-later
