# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/platform-Windows%20x64-0078D4.svg)](#)

一个面向 **Windows x86_64** 的开源安卓模拟器：后端基于 QEMU + WHPX 加速，
渲染后端使用 ANGLE，系统使用 LineageOS，前端使用 Rust + Tauri。

> **项目状态：早期骨架。** 仓库目前包含应用外壳、插件运行时、崩溃报告分析器、
> 补丁流水线和 CI；QEMU / ANGLE / LineageOS 的集成在逐步推进中，见
> [docs/roadmap.md](docs/roadmap.md)。

[English](README.md) · [架构](docs/architecture.md) · [构建](docs/building.md) · [插件](docs/plugins.md) · [路线图](docs/roadmap.md)

## 组成

| 层 | 选型 |
| --- | --- |
| 虚拟化 | QEMU（`qemu-system-x86_64`），WHPX 加速 |
| 渲染 | ANGLE（OpenGL ES over Direct3D 11），以 EGL/GLES 提供给 QEMU |
| 客机系统 | 为自定义 x86_64 模拟器目标构建的 LineageOS |
| 前端 | Rust + Tauri 2，原生 TypeScript UI |
| ARM 兼容 | libhoudini 或 libndk 转译层，单独安装，不随仓库分发 |
| 错误报告 | Python 分析器（`easydroid-reports`），脱敏 + 分类 |
| CI/CD | GitHub Actions（检查/测试、Windows 安装包、独立 QEMU/LineageOS 流水线） |

```text
+----------------------------- Tauri 应用（Rust） -----------------------------+
|  UI（TypeScript）        插件运行时          模拟器控制器                     |
|  控制台 / 插件           清单、令牌、          QEMU 参数、进程、日志           |
|  报告 / 设置             权限授予                                             |
+----------------+------------------+-----------------------------+-------------+
                 |                  |                             |
        Python sidecar       插件包（MIT，用户安装）        qemu-system-x86_64
   （解析、脱敏、分类）                               + WHPX + ANGLE（EGL/GLES）
                                                             |
                                                    LineageOS 系统镜像
```

## 仓库结构

```text
Cargo.toml               Cargo Workspace 根清单（[workspace]，不含 [package]）
apps/desktop/src/        TypeScript 前端（Vite）
apps/desktop/src-tauri/  Tauri 2 Rust 壳（包名 easydroid-desktop）
crates/easydroid-core/   配置、路径、QEMU 启动参数、进程控制、报告调用
crates/easydroid-plugin/ 插件清单、校验、发现、安装
python/                  崩溃/日志报告分析器（仅标准库，MIT）
patches/                 MIT 兼容性补丁与 schema（不含二进制）
installer/windows/       Inno Setup 打包 + 转译层按需下载
qemu/                    QEMU 补丁系列与 Windows/WHPX 构建脚本
angle/                   ANGLE 构建说明与脚本（外部源码）
system/                  LineageOS 本地 manifest、设备 overlay、构建流水线
docs/                    架构、许可证、插件 API、错误报告等文档
schemas/                 插件清单、补丁、报告的 JSON Schema
```

根清单只负责 Workspace：声明成员与共享依赖。Tauri 壳位于
`apps/desktop/src-tauri`；在根目录执行 `cargo build` 会构建三个成员。桌面端
布局详见 [`apps/desktop/README.md`](apps/desktop/README.md)。

## 快速开始（开发）

前置条件：Windows 10/11 x64、带“使用 C++ 的桌面开发”工作负载和 Windows SDK
的 Visual Studio Build Tools、Rust 1.82+、Node.js 20+ 与 pnpm、Python 3.9+、
WebView2。WHPX 需要开启 Windows 功能“Windows 虚拟机监控程序平台”，并在固件中
开启虚拟化。

```powershell
git clone https://github.com/Windy-Xiaofei/easydroid.git
cd easydroid
pnpm --dir apps/desktop install
cargo test --workspace
python -m unittest discover -s python/tests -v

# 运行桌面应用（前端 dev server + Tauri）
pnpm --dir apps/desktop tauri dev
```

`cargo build` 不会构建 QEMU 和 LineageOS 镜像，见
[docs/building.md](docs/building.md)。没有它们时 UI 仍可运行，环境面板会明确
列出缺失项。

## 插件

前端内置插件运行时：

- 插件 = 一个含 `plugin.json` 和 JavaScript 入口的文件夹；
- 声明式权限（`emulator.control`、`emulator.logs`、`reports.create`、
  `storage.read`、`network.access`）；
- Rust 端为每个插件签发独立令牌，并在每次调用时校验权限；插件拿不到其他插件
  的令牌；
- 支持从本地文件夹安装、启用/禁用，状态持久化。

详见 [docs/plugins.md](docs/plugins.md) 与
[schemas/plugin.schema.json](schemas/plugin.schema.json)。

## 兼容补丁

`patches/` 存放 MIT 协议补丁，用于修复在转译层下无法运行的软件（属性、包装器、
shim 等）。每个补丁带有应用、转译层和来源的元数据。仓库绝不包含 libhoudini、
libndk 或任何提取出的专有二进制。见 [patches/README.md](patches/README.md)。

ARM 支持在安装程序中配置：用户明确同意、看到第三方许可证后，安装程序从官方
来源下载、校验固定的 SHA-256，并写入清单记录。见
[installer/README.md](installer/README.md)。

## 许可证与品牌

- EasyDroid 自有源码：**MIT**（标准 MIT 文本见 [`LICENSE`](LICENSE)）。
- **EasyDroid 名称与 Logo 不作为商标授权**，分支必须重命名。见
  [TRADEMARK.md](TRADEMARK.md)。
- QEMU 为 GPL-2.0-or-later，分发模拟器二进制必须遵守 GPL（含源码可得性）。
  ANGLE、LineageOS、Tauri 各自遵循原许可证。见 [NOTICE](NOTICE) 与
  [docs/licensing.md](docs/licensing.md)。
- libhoudini/libndk 为专有软件，本项目从不重新分发。

## 贡献

请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。安全问题见 [SECURITY.md](SECURITY.md)。
提交代码即表示同意以 MIT 协议授权（基于 GPL 组件的补丁按
docs/licensing.md 中的兼容条款发布）。