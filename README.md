<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Platform: cross-platform](https://img.shields.io/badge/platform-cross--platform-4B5563.svg)](#)

EasyDroid 是一个开源的 Android 模拟器：QEMU 提供虚拟化，ANGLE 提供 OpenGL ES
渲染，LineageOS 提供系统，Rust + Tauri 提供桌面界面。项目以 **Windows
x86_64** 为首个目标平台，但主机层、渲染后端和界面保持可替换，不局限于单一平台。

[English](README.en.md) · [文档](docs/README.md) · [路线图](docs/roadmap.md) · [参与贡献](CONTRIBUTING.md)

> 当前状态：早期骨架。桌面端、插件系统、错误报告和安装器已经可用；QEMU /
> ANGLE / LineageOS 的启动链路仍在开发中，见 [路线图](docs/roadmap.md)。

## 架构

```mermaid
flowchart LR
  subgraph Desktop["桌面端 · Rust + Tauri"]
    UI["TypeScript 界面"]
    HOST["Rust 主机层<br/>配置 · 插件授权 · 进程控制"]
  end

  subgraph Runtime["虚拟化与渲染"]
    QEMU["QEMU<br/>WHPX（当前）/ 可替换加速后端"]
    ANGLE["ANGLE<br/>OpenGL ES → Direct3D 11"]
  end

  subgraph Guest["Android 客机"]
    IMAGES["LineageOS 镜像<br/>system · vendor · userdata"]
    APPS["Android 应用<br/>x86_64 · ARM 需转译层"]
  end

  REPORT["Rust 错误分析器<br/>解析 · 脱敏 · 分类"]
  PLUGINS["插件<br/>MIT · 声明式权限"]
  LAYER["libhoudini / libndk<br/>专有 · 用户按需安装"]

  UI -->|Tauri IPC| HOST
  HOST -->|启动 · 停止 · 日志| QEMU
  HOST -->|调用| REPORT
  HOST -.->|加载| PLUGINS
  QEMU --> ANGLE
  QEMU --> IMAGES
  IMAGES --> APPS
  HOST -.->|安装 / 检测| LAYER
```

## 组成

| 层 | 当前实现 | 说明 |
| --- | --- | --- |
| 虚拟化 | QEMU + WHPX | 主机加速层可替换，Windows 为首个目标 |
| 渲染 | ANGLE（D3D11） | 以 EGL/GLES 提供给 QEMU |
| 系统 | LineageOS x86_64 | 镜像独立构建，不随仓库分发 |
| 桌面端 | Rust + Tauri 2，TypeScript | 控制台、插件、报告、设置 |
| ARM 兼容 | libhoudini / libndk | 专有组件，安装器按需下载，仓库不包含 |
| 错误报告 | Rust，内置 | 日志/墓碑解析、脱敏、分类 |

## 快速开始

前置条件：Windows 10/11 x64、Visual Studio Build Tools（C++ 桌面工作负载与
Windows SDK）、Rust 1.82+、Node.js 20+ 与 pnpm、WebView2；WHPX 需要开启
“Windows 虚拟机监控程序平台”并在固件中启用虚拟化。

```powershell
git clone https://github.com/Windy-Xiaofei/easydroid.git
cd easydroid
pnpm --dir apps/desktop install
cargo check --workspace
cargo test --workspace

# 启动桌面端（前端 dev server + Tauri）
pnpm --dir apps/desktop tauri dev
```

QEMU、ANGLE 与 LineageOS 镜像不在 `cargo build` 中构建，详见
[构建文档](docs/building.md)。没有这些组件时界面仍可运行，环境面板会列出缺失项。

## 项目结构

```text
Cargo.toml               Cargo Workspace 根清单（[workspace]，无 [package]）
apps/desktop/src/        TypeScript 界面
apps/desktop/src-tauri/  Tauri 2 Rust 壳（包名 easydroid-desktop）
crates/                  主机核心、插件运行时、Rust 报告分析与翻译层安装
patches/                 MIT 兼容性补丁（不含二进制）
qemu/ angle/ system/     QEMU、ANGLE、LineageOS 构建脚手架
docs/                    架构、构建、插件、许可证等文档
```

## 插件与补丁

插件是带有 `plugin.json` 和 JavaScript 入口的本地目录，使用声明式权限；Rust
端为每个插件签发独立令牌，并在每次调用时校验权限。示例见
[`examples/plugins/hello-world`](examples/plugins/hello-world)。

`patches/` 存放修复应用兼容性的 MIT 补丁；libhoudini / libndk 等专有二进制
永远不进入仓库，由应用内的 Rust 安装器在用户确认后从官方来源下载并校验
SHA-256。

## 许可证

- EasyDroid 自有源码：**MIT**，见 [`LICENSE`](LICENSE)。
- **EasyDroid 名称与 Logo 不作为商标授权**，分支需重命名，见
  [`TRADEMARK.md`](TRADEMARK.md)。
- QEMU 为 **GPL-2.0-or-later**；ANGLE、LineageOS、Tauri 遵循各自许可证。详见
  [`LICENSES/THIRD-PARTY-NOTICES.md`](LICENSES/THIRD-PARTY-NOTICES.md) 与
  [`docs/licensing.md`](docs/licensing.md)。
- libhoudini / libndk 为专有软件，本项目不重新分发。

### 分发含 QEMU 的构建

`qemu-system-x86_64.exe` 是 GPL 作品。**如果你把包含它的压缩包转发给别人，
你就成为 GPL 意义上的分发者**，必须同时提供对应源码。本仓库已准备好材料：

| 文件 | 作用 |
| --- | --- |
| [`LICENSES/GPL-2.0.txt`](LICENSES/GPL-2.0.txt) | GPL 全文 |
| [`LICENSES/LGPL-2.1.txt`](LICENSES/LGPL-2.1.txt) | LGPL 全文（QEMU 内含 LGPL 组件） |
| [`LICENSES/SOURCE-OFFER.txt`](LICENSES/SOURCE-OFFER.txt) | 源码获取方式与书面承诺 |
| [`LICENSES/THIRD-PARTY-NOTICES.md`](LICENSES/THIRD-PARTY-NOTICES.md) | 全部第三方组件清单 |

生成对应源码归档（上传到 Release 后填入 `SOURCE-OFFER.txt`）：

```powershell
./scripts/make-qemu-source.ps1 -QemuSource ./qemu/work/qemu-9.1.3 -Version 9.1.3
```

EasyDroid 应用本体是 MIT，通过独立进程调用 QEMU，不构成 QEMU 的衍生作品。