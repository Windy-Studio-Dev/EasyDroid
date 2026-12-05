# 在 Ubuntu 26.04 上编译 AOSP 12 的兼容性修复

本文记录在**比 AOSP 12 新 5 年**的发行版上编译时遇到的全部问题及修复方式。
每个问题都对应一次真实的构建失败，不是推测。

AOSP 12 的官方宿主是 Ubuntu 20.04/22.04。Ubuntu 26.04 (`resolute`) 引入了
Python 2 移除、ncurses 5 移除、包名变更等一系列破坏性变化。以下修复让构建跑通。

## 概览

| # | 问题 | 现象 | 修复 |
| --- | --- | --- | --- |
| 1 | 包名变更 | `libxml2` 无安装候选 | 改用 `libxml2-16` / `libxml2-dev` |
| 2 | Python 2 移除 | `/usr/bin/env: 'python2': No such file` | 移植 `fs_config_generator.py` 到 Python 3 |
| 3 | config.fs 缺字段 | `Invalid section "..."` | 每个 section 补 `caps: 0` |
| 4 | ncurses 5 移除 | `libncurses.so.5: cannot open shared object file` | 系统级兼容符号链接 |
| 5 | `env -i` 清空环境 | 设了 `LD_LIBRARY_PATH` 无效 | 必须装到默认库搜索路径 |
| 6 | 预编译 ELF 检查 | `found ELF prebuilt in PRODUCT_COPY_FILES` | `BUILD_BROKEN_ELF_PREBUILT_PRODUCT_COPY_FILES` |
| 7 | 构建目标名 | `unknown target 'vendor_bootimage'` | 正确名是 `vendorbootimage` |
| 8 | soong 路径限制 | `Path is outside directory: ../prebuilts/...` | APK 必须与 Android.bp 同目录 |

## 1. 包名变更

AOSP 12 文档里的包名有几项在 26.04 已不存在：

```bash
# 错误做法（整批 apt 会中断）
apt-get install libxml2 liblz4-tool

# 正确
apt-get install libxml2-16 libxml2-dev lz4
```

`libxml2` 现在只有带 SONAME 版本的两个包；`liblz4-tool` 已并入 `lz4`。
`apt-get install` 遇到不存在的包会**整体失败**，所以一个坏包名会掩盖所有好包。

另外 26.04 不打包 `android-tools-adb`，但编译不需要 adb，只在之后连模拟器时用。

## 2. Python 2 → Python 3

`build/make/tools/fs_config/fs_config_generator.py` 是 Python 2 脚本：

```python
#!/usr/bin/env python2
import ConfigParser
print AIDArrayGen._GENERATED
path_binary = ctypes.create_string_buffer(path, ...)   # py3 需要 bytes
```

Ubuntu 26.04 **完全没有 python2 包**。修复脚本 `scripts/patch_py2_buildtools.py`
做四件事：

1. shebang 改为 `python3`
2. `print X` → `print(X)`（15 处）
3. `import ConfigParser` → `import configparser as ConfigParser`
4. 两处真正的语义差异：
   - `Utils.in_any_range(aid, ranges)`：`_aid_value_to_name` 的键是 str，
     py2 隐式与 int 比较，py3 抛 `TypeError`。改为 `int(aid, 10)`。
   - `ctypes.create_string_buffer(path, ...)`：py3 需要 bytes。
     改为先 `path.encode()`，并重算对齐长度。

脚本幂等，且每处修改都锚定原始文本——AOSP 版本变了会明确失败而不是错改。

**注意**：`2to3` 工具在 Python 3.13+ 已被移除，不能依赖它。

## 3. config.fs 必须四字段齐全

`fs_config_generator.py` 用 `ConfigParser` 解析，且：

```python
_SECTIONS = [('_handle_aid', ('value',)),
             ('_handle_path', ('mode', 'user', 'group', 'caps'))]
if all([config.has_option(section, item) for item in options]):
```

**四个键全部存在**才被识别为路径 section，否则报 `Invalid section`。

`caps` 可以为 `0`（表示无 capabilities），但键必须存在且非空：

```ini
[system/bin/arm64/linker64]
mode: 0755
user: root
group: root
caps: 0          # ← 缺这行会失败
```

`scripts/fix_config_fs_caps.py` 自动补齐。

## 4 & 5. libncurses.so.5（最棘手的一个）

AOSP 12 的 RenderScript 固定使用老 clang，这个固定**写死在源码里**：

```go
// build/soong/cc/config/global.go:268
pctx.SourcePathVariable("RSClangVersion", "clang-3289846")
```

该 clang 链接 `libncurses.so.5` 和 `libtinfo.so.5`，而现代发行版只有 `.so.6`：

```
clang.real: error while loading shared libraries: libncurses.so.5
```

**为什么 `LD_LIBRARY_PATH` 不管用**：AOSP 每条编译命令都通过 `env -i` 执行，
环境变量被清空。这是最容易被误判的一点——手工测试能通过，构建里仍然失败。

正确做法是装到默认库搜索路径：

```bash
sudo ln -sfn /usr/lib/x86_64-linux-gnu/libncurses.so.6 \
             /usr/lib/x86_64-linux-gnu/libncurses.so.5
sudo ln -sfn /usr/lib/x86_64-linux-gnu/libtinfo.so.6 \
             /usr/lib/x86_64-linux-gnu/libtinfo.so.5
sudo ldconfig
```

**为什么符号链接是安全的**：该 clang 只需要四个符号
（`setupterm`、`set_curterm`、`del_curterm`、`tigetnum`），ncurses 6 全部导出且
签名未变。已验证能生成合法 LLVM bitcode（魔数 `BC\xc0\xde`）。

`scripts/install_ncurses5_compat.sh` 自动完成，`scripts/check_ncurses5.sh`
用 `env -i` 验证——这个验证方式很关键，普通验证会漏掉问题。

其余三套 clang（`clang-r383902`、`clang-r416183b`、`clang-r416183b1`）都干净，
但主工具链和 RenderScript 是分开配置的，不能替换。

## 6. PRODUCT_COPY_FILES 禁止 ELF

```
found ELF prebuilt in PRODUCT_COPY_FILES,
use cc_prebuilt_binary / cc_prebuilt_library_shared instead
```

AOSP 12 对 `bin/`、`lib/`、`lib64/` 下的拷贝文件跑 `llvm-readobj`，发现是 ELF 就报错。

转译层有约 500 个预编译 ELF（翻译器本体、program runner、linker、整套 ARM 库），
全部是第三方二进制、无源码。逐个声明成 `cc_prebuilt_library_shared` 不可行：
它们不是针对这棵树编译的，符号无法解析，且必须原样落到 native-bridge 搜索路径。

**正确的变量名是 `BUILD_BROKEN_ELF_PREBUILT_PRODUCT_COPY_FILES`**：

```make
# BoardConfig.mk
BUILD_BROKEN_ELF_PREBUILT_PRODUCT_COPY_FILES := true
```

注意**不是** `BUILD_BROKEN_PREBUILT_ELF_FILES`——那个只放松
`check_elf_file.mk` 的符号检查，对 `PRODUCT_COPY_FILES` 无效。用错名字看起来
像是"开关被忽略了"，实际是名字不对。

## 7. 构建目标名

```
ninja: unknown target 'vendor_bootimage', did you mean 'vendorbootimage'?
```

AOSP 的 make 目标名字不统一，容易猜错：

| 目标 | 定义位置 |
| --- | --- |
| `systemimage`、`vendorimage`、`productimage` | `build/make/core/Makefile` |
| `userdataimage`、`bootimage`、`vendorbootimage` | `build/make/core/main.mk` |

`vendorbootimage` **没有下划线**。目标名写错会导致整个 soong 重新初始化，
代价是几分钟。

## 8. soong 拒绝 `../` 路径

```
device/easydroid/.../lawnchair/Android.bp:36:
module "Lawnchair": Path is outside directory: ../prebuilts/Lawnchair.apk
```

soong 规定模块只能读**自己目录内**的文件。修复是把 APK 放到
`lawnchair/Lawnchair.apk`（与 `Android.bp` 同级），而不是 `../prebuilts/`。

## 附属发现：设备树不能裁

一开始为省磁盘裁掉了 57 个 `device/` 项目，导致两次 soong 失败：

```
external/crosvm/rutabaga_gfx: "librutabaga_gfx" depends on undefined module "libgfxstream_backend"
packages/modules/Virtualization: "mk_payload" depends on undefined module "libcdisk_spec"
```

原因：soong 会解析**整棵树**的 `Android.bp` 并跨树解析模块依赖。某个项目即使
产品完全不继承，也可能是别的项目唯一依赖的模块提供者。

而实测收益极小：`device/` 全部只有 463 MB，而 `prebuilts/` 是 42 GB。
**结论：不裁设备树**，只裁内核预编译和上游 CI 工具（安全，无模块依赖）。

## 检查清单

`scripts/preflight_aosp12.sh` 把上述检查全部自动化（68 项），在开始编译前
几秒内跑完，能在编译一小时后才暴露问题之前就拦下来。

```bash
bash scripts/preflight_aosp12.sh
```

SPDX-License-Identifier: GPL-2.0-or-later
