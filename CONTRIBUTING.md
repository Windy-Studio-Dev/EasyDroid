# 为 EasyDroid 贡献

感谢参与。EasyDroid 是一个开源的 Android 模拟器项目：QEMU 提供虚拟化，
ANGLE 提供渲染，LineageOS 提供系统，Rust + Tauri 提供桌面端。首个目标平台是
Windows x86_64，但主机层、渲染后端和界面保持可替换。

## 基本规则

- 保持尊重，默认对方出于善意；不接受骚扰行为。
- **绝不提交专有二进制**，也不要提交从 libhoudini、libndk、Google 应用或
  LineageOS 镜像中提取的文件。CI 会拦截明显的情况，但你仍对自己推送的内容负责。
- 你编写的源码以 **GPL-3.0-or-later** 协议贡献（见 [`LICENSE`](LICENSE)）。基于 GPL 组件
  （如 QEMU 的补丁）仍以 GPL-2.0-or-later 发布，并在补丁元数据中注明。第一方
  LOGO/图标美术资源按 CC BY-SA 4.0 贡献，见 [BRAND-ASSETS.md](BRAND-ASSETS.md)。
- 分支使用 EasyDroid 名称或 Logo 时须遵守 [TRADEMARK.md](TRADEMARK.md)，不得暗示
  官方背书或把修改版当作官方构建发布；CC BY-SA 4.0 的署名/相同方式共享义务仍然适用。

## 开发环境

前置条件：Windows 10/11 x64、Visual Studio Build Tools（“使用 C++ 的桌面开发”
工作负载与 Windows SDK）、Rust 1.82+、Node.js 20+ 与 pnpm、WebView2。做模拟器
相关开发时还需要：开启 WHPX、MSYS2（构建 QEMU）以及 LineageOS 源码。

```powershell
pnpm --dir apps/desktop install
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir apps/desktop build
```

运行应用：

```powershell
pnpm --dir apps/desktop tauri dev
```

QEMU、ANGLE、LineageOS 产物对纯界面开发是可选的；环境面板会列出缺失项。

## 提交 Pull Request

1. 保持改动聚焦，说明用户能感知到的效果。
2. 为新逻辑补测试（Rust 单元测试、契约检查、schema 夹具）。
3. 运行上面的检查，或交给自动化流程执行。
4. 修改契约时同步更新文档：插件清单、补丁元数据、报告 JSON、翻译层安装器、
   QEMU 参数。
5. 补丁放在 `patches/<id>/`，包含 `patch.json`、`.patch` 和简短 README，
   并注明上游来源与许可证。

## 提交信息

建议使用常见前缀：`feat:`、`fix:`、`docs:`、`build:`、`ci:`、`refactor:`、
`test:`、`chore:`。例如：

```text
feat(plugins): reject manifest entries escaping the plugin directory
```

## 报告问题

请使用 Issue 模板。模拟器问题请附上：Windows 版本、CPU、是否开启
虚拟化/WHPX、QEMU/ANGLE 版本、系统镜像构建、翻译层及版本、**报告 → 分析**
生成的脱敏报告，以及 QEMU 日志尾部。

安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告，不要开公开 Issue。
