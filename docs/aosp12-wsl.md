# 在 WSL2 上构建 AOSP 12 镜像

这份文档只讲一件事：在**你这台机器**上把 EasyDroid 的 AOSP 12 镜像编出来。不含
云 CI，不需要银行卡，不需要实名，不需要管理员以外的任何账号。

先看清你的机器实际是什么水平，因为它比你以为的更有余量，但有两个坑会直接让
构建失败。

## 你的机器：能跑

| | 实测 | AOSP 12 要求 | 结论 |
| --- | --- | --- | --- |
| CPU | 6 核 12 线程 Xeon E5-1650 v2 @3.5GHz | 8 核推荐 | 够用，约 3–5 小时 |
| 内存 | 16 GB | 16 GB 最低 | **刚好卡线**，见下面的坑 1 |
| D: 空闲 | 135 GB（清理后 147 GB） | ~140 GB | **刚好卡线**，见下面的坑 2 |
| C: 空闲 | **13.7 GB** | — | 不能放，但 WSL 默认就放这里 |
| 虚拟化 | 已启用（HypervisorPresent=True） | 必须 | ✅ |
| 管理员 | 你的账号**在** Administrators 组（现进程未提权） | — | ✅ 能装 WSL |

两个坑都不是"硬件不够"，都是**默认值不对**：

### 坑 1：WSL2 默认只给你 8 GB 内存

WSL2 的内存上限是**物理内存的 50%**。你是 16 GB，所以 Linux 只拿到 8 GB——
正好是 AOSP 需要的一半。症状是编译到一半 `clang` 被内核 OOM 杀掉，报
`signal: killed`，看起来像随机的玄学失败。

修法：写 `%UserProfile%\.wslconfig`，给 Linux 12 GB。

### 坑 2：WSL2 的磁盘默认落在 C:

从商店装的发行版，它的虚拟磁盘在
`%LOCALAPPDATA%\Packages\...\LocalState\ext4.vhdx`，会一路长到检出 + `out/` 的
大小（~150 GB）。你 C: 只剩 13.7 GB，所以它会在装到一半或者编译到一半时
`ENOSPC`。

修法：把发行版导到 D:，或者一开始就用 `wsl --import` 装到 D:。

## 步骤

### 1. 装 WSL（你自己来）

```powershell
wsl --install -d Ubuntu-22.04
```

这会弹一次 UAC。它从 Microsoft 的 CDN 下载，**不需要 Microsoft 账号、不需要
银行卡、不需要实名**。装完重启，设好 UNIX 用户名和密码。

你的 Windows 是 11 IoT LTSC（26100），没有应用商店，但 `wsl --install` 走的是
Windows Update / MSIX 分发，LTSC 也能用。

### 2. 修掉两个默认坑

用**管理员** PowerShell 跑：

```powershell
cd D:\easydroid
.\scripts\wsl-setup.ps1 -TargetDrive D
```

它会：

1. 检查各盘剩余空间，挑出够大的那个；
2. 按你的实际内存写 `%UserProfile%\.wslconfig`（12 GB 内存 / 6 个 CPU，
   给 Windows 留 4 GB）。已有的 `.wslconfig` 会先备份成 `.bak-<时间戳>`；
3. 把 `Ubuntu-22.04` 导出、注销、重新导入到 `D:\wsl\Ubuntu-22.04`，
   临时 tar 在确认能启动后才删。

不想动发行版、只想改内存：

```powershell
.\scripts\wsl-setup.ps1 -ApplyOnly
```

先看看它会做什么，不实际执行：

```powershell
.\scripts\wsl-setup.ps1 -DryRun
```

也可以完全不用这个脚本，手动做等价的事：

```powershell
# .wslconfig
@"
[wsl2]
memory=12GB
processors=6
swap=8GB
"@ | Set-Content $env:USERPROFILE\.wslconfig

wsl --shutdown

# 把发行版搬到 D:
wsl --export Ubuntu-22.04 D:\wsl\ubuntu.tar
wsl --unregister Ubuntu-22.04
wsl --import Ubuntu-22.04 D:\wsl\Ubuntu-22.04 D:\wsl\ubuntu.tar
```

改完 `.wslconfig` 必须 `wsl --shutdown` 才生效。

### 3. 确认 Linux 拿到的资源

```powershell
wsl -d Ubuntu-22.04 -- free -g
wsl -d Ubuntu-22.04 -- nproc
```

内存一栏应该在 11–12 GB，不是 8 GB。不对就是 `.wslconfig` 没生效——
检查文件名是否真的是 `.wslconfig`（不是 `.wslconfig.txt`）。

### 4. 在 Linux 里检出并构建

```powershell
wsl -d Ubuntu
```

```bash
# 仓库放在 Linux 文件系统里，不要放到 /mnt/d
cd ~
git clone https://github.com/Windy-Xiaofei/EasyDroid.git
cd EasyDroid
./scripts/aosp12-build.sh
```

#### 下载源：默认走清华镜像，不消耗代理流量

`scripts/aosp12-env.sh` 默认已经指向清华 TUNA 镜像，而不是 Google 官方源。
原因是我在这台机器上实测的结果：

| 源 | 实测速度 | 代理流量 |
|---|---|---|
| Google 官方 + clash（8 流聚合） | 5.7 MB/s | **消耗** |
| **清华 TUNA 镜像（直连单流）** | **6.0 MB/s** | **零** |

镜像既快又不计流量，所以是默认值。已验证：

- 镜像包含 `android-12.0.0_r34` 这个 tag
- 镜像上的 `default.xml` 与官方**字节级一致**（同 SHA-256，同为 1048 个项目）
- `platform/build`、`platform/frameworks/base`、`device/generic/goldfish`、
  `kernel/prebuilts/5.10/x86-64` 等关键仓库都存在

**为什么改一个 URL 就够了**：AOSP 的 manifest 里写的是

```xml
<remote name="aosp" fetch=".." />
```

`fetch=".."` 是**相对路径**，相对 manifest 仓库的父目录。所以 manifest 指向镜像
后，1048 个项目会自动全部从镜像下载，不需要逐个替换 remote。

**镜像流量自动绕过代理**：脚本会把镜像主机加入 `NO_PROXY`。这是关键——如果
镜像流量也走代理，不但更慢，而且照样扣流量，用镜像就失去意义了。实测确认：

```
NO_PROXY : localhost,127.0.0.1,::1,mirrors.tuna.tsinghua.edu.cn
https_proxy : http://127.0.0.1:7897   ← 其他流量仍走代理
```

想换镜像或回到官方源：

```bash
# 中科大（实测可用，但响应 6.8s vs 清华 0.7s）
export EASYDROID_AOSP_MANIFEST=https://mirrors.ustc.edu.cn/aosp/platform/manifest

# 回到官方（会走代理）
export EASYDROID_AOSP_MANIFEST=https://android.googlesource.com/platform/manifest
```

阿里云和腾讯的 AOSP 镜像实测**不可用**（仓库 404）：
`mirrors.aliyun.com/aosp/...`、`mirrors.cloud.tencent.com/aosp/...`。

#### ⚠ 不要在 Windows 上跑 repo init

我试过，会在符号链接这一步失败：

```
PermissionError: [Errno 1] 客户端没有所需的特权。: '.repo\manifests\.git'
```

`repo` 需要创建目录符号链接，Windows 默认要求管理员或开发者模式才能做到。
Linux 上没有这个限制。这也是必须用 WSL 而不是 Git Bash 的原因之一。

#### 代理：只给"非镜像"的流量用

源码默认从清华镜像直连，**不经过代理**。但代理仍然需要配好，因为有几样东西
镜像不提供，必须走代理。这是**有意的分流**，不是权宜之计：

| 下载内容 | 大小 | 走哪条路 |
|---|---|---|
| **AOSP 源码**（1048 个项目） | **tens of GB** | 清华镜像，**直连**，零流量 |
| `repo` 启动器 | ~50 KB | 代理（首个运行） |
| `repo` 自己的源码 | ~10 MB | 代理（`gerrit.googlesource.com`） |
| Lawnchair APK | 12 MB | 代理（GitHub） |
| 官方 AOSP（仅回退时） | tens of GB | 代理 |

关键点：**`repo` 跑起来后仍会从 gerrit 拉它自己的代码**，即使 manifest 指向
镜像。所以代理不能省。

实测验证（7 项全过）：

```
=== AOSP source: mirror, direct ===
  OK    manifest repo              direct   200
  OK    frameworks/base            direct   200
  OK    goldfish                   direct   200

=== Build tools: proxy ===
  OK    repo launcher              proxy    200
  OK    repo own source            proxy    200
  OK    lawnchair apk              proxy    206

=== negative control ===
  OK    mirror works without proxy (proves direct routing)
```

最后那条"反向验证"很重要：它证明镜像**确实不需要代理**，而不是碰巧通了。

机制是 `NO_PROXY`——这是 git、curl、python（`repo` 就是 python 写的）三者都
遵守的唯一开关，所以 `repo sync` 自动继承，不需要额外改任何东西。

#### 自动预检与回退

脚本在 `repo init` 之前会做一次预检（每个检查只是 HEAD 请求，几 KB）：

- 镜像直连是否可达
- 代理是否对工具下载有效

镜像挂了会自动回退到官方源（走代理），并提示这会消耗流量：

```
[easydroid] source mirror mirrors.tuna.tsinghua.edu.cn: reachable (direct, no proxy)
[easydroid] proxy http://127.0.0.1:7897: works for tool downloads
```

想禁用回退（宁可失败也不烧流量）：

```bash
export EASYDROID_MIRROR_DIRECT=false   # 镜像也走代理
```

**但这个默认值在 WSL2 里能不能用，取决于网络模式**：

| 网络模式 | WSL 里 `127.0.0.1` 指向 | 能否连到 Windows 上的 clash |
| --- | --- | --- |
| 默认 NAT | WSL 自己 | ❌ 需要写宿主机 IP |
| mirrored | 宿主机的 localhost | ✅ 直接可用 |

微软文档明确写了：只有 mirrored 模式才支持
*"Connect to Windows servers from within Linux using the localhost address
127.0.0.1"*（`::1` 不支持）。而且 clash 必须打开 **Allow LAN**，否则它只监听
Windows 的 `127.0.0.1`，NAT 模式下 WSL 过来的连接根本进不来。

三种办法，按推荐度：

**A. 打开 mirrored 模式**（一次性，最省事）

在 `%UserProfile%\.wslconfig` 里加：

```ini
[wsl2]
networkingMode=mirrored
```

然后 `wsl --shutdown`。再在 clash 里打开 **Allow LAN**，`127.0.0.1:7897`
就能直接用了。

**B. 用默认 NAT，指到宿主机 IP**

```bash
# NAT 模式下 Windows 宿主机在 WSL 里的地址
export EASYDROID_PROXY="http://$(ip route show default | awk '{print $3}'):7897"
./scripts/aosp12-build.sh
```

同样需要 clash 打开 **Allow LAN**，否则它不监听那个网卡。

**C. 走 Windows 主机名**

```bash
export EASYDROID_PROXY="http://$(hostname).local:7897"
```

验证代理到底通不通，**先跑这一步再开始编译**：

```bash
curl -x "$EASYDROID_PROXY" -sS -o /dev/null -w '%{http_code}\n' \
  https://android.googlesource.com/
```

`200` / `301` 才算通；`000` 是连不上（代理地址错，或 clash 没开 Allow LAN）。
这一步花 5 秒，能省掉后面一小时的 debug。

### 5. 省磁盘的几个开关

你的 135 GB 很紧。这套组合能压到 ~140 GB 以内：

```bash
# 浅克隆 + partial clone：.repo/objects 只存目录树，不存文件内容
export EASYDROID_SYNC_DEPTH=1        # 默认已是 1
export EASYDROID_PARTIAL_CLONE=true  # 默认已是 true

# 精简 manifest：排除 78 个无关项目（默认已开启）
export EASYDROID_TRIM_MANIFEST=true

# sync 并发数（默认 16）。这是网络阶段，可以和编译并行度分开设
export EASYDROID_SYNC_JOBS=16

# 或者直接删掉 Rust 的编译产物（可重建，10.5 GB）
rm -rf ~/EasyDroid/target

# 构建并行度：6 核但 16 GB 内存，脚本会自动算成 6
export EASYDROID_JOBS=6
```

脚本自己会算并行度：它读取 `/proc/meminfo`，按每个 `clang` 约 1.5 GB 反推，
不会给你 12 个并行任务把内存撑爆。

磁盘不够时脚本会**在开始前就失败**并告诉你怎么腾地方，而不是在编译三小时后
报 `ENOSPC`。确实想硬闯：

```bash
export EASYDROID_ALLOW_TIGHT_DISK=true
```

### 精简 manifest 排除了什么

`system/aosp12/local_manifests/easydroid-trim.xml` 把上游的 1048 个项目减到
970 个（移除 78 个）：

| 类别 | 数量 | 内容 |
|---|---|---|
| 其他厂商/参考板设备树 | 57 | Pixel、Nexus、HiKey、Beagle、Dragonboard、cuttlefish 等 |
| 无用内核预编译 | 5 | 4.19 / 5.4 / 5.10-arm64 / mainline 的内核二进制 |
| 无用 vendor 内核模块 | 7 | 与上面内核对应的 `.ko` 集合 |
| 上游 CI 工具 | 8 | tools/adt、tools/idea、motodev 等 |
| 其他 | 1 | kernel/tests |

**保留的 7 个关键项目**（缺一个都编不过）：

```
device/generic/goldfish            板级 + 产品定义
device/generic/goldfish-opengl     GLES 主机侧仿真
device/generic/common              通用板级辅助
device/sample                      apns-conf.xml
kernel/configs                     GKI 内核配置
kernel/prebuilts/5.10/x86-64       EMULATOR_KERNEL_FILE
kernel/prebuilts/common-modules/virtual-device/5.10/x86-64
                                   BOARD_VENDOR_RAMDISK_KERNEL_MODULES
```

注意内核**保持 5.10**：AOSP 12 的 GKI 只有 5.4 和 5.10 两个分支，5.15 属于
Android 13。换内核会导致 vendor 模块的 KMI 不匹配，系统起不来。

实测收益（走代理 2.3 MB/s 的环境）：

| 项目 | 节省 |
|---|---|
| 内核预编译（单个实测 266 MB） | ~1.3 GB / ~16 分钟 |
| 设备树 + 工具 | ~2–4 GB / ~15–30 分钟 |
| 编译期 `find -L device` 开销 | 少量 |

合并 partial clone 后，整个 sync 阶段比不裁剪**快约 20–25%**。

**校验方式**（`repo` 会静默忽略拼错的 `remove-project`，所以必须验证）：

```bash
python3 scripts/check_trim_manifest.py \
  --manifest .repo/manifests/default.xml \
  --trim system/aosp12/local_manifests/easydroid-trim.xml
```

构建脚本会在 sync 前自动跑这个校验；不通过就不启用裁剪，而不是带病继续。

### 6. 拿产物

```bash
ls -lh ~/EasyDroid/artifacts/
```

会得到 `super.img`、`system.img`、`vendor.img`、`product.img`、
`userdata.img`、`boot.img` 等，外加 `SHA256SUMS` 和 `BUILD-INFO.txt`。

在 EasyDroid 里用 **设置 → 预置系统镜像** 安装，填上 `SHA256SUMS` 里的哈希。

产物在 WSL 里，要拿到 Windows 侧：

```bash
cp -r ~/EasyDroid/artifacts /mnt/d/easydroid-images
```

## 大概要多久

冷启动，6 核 12 线程：

| 阶段 | 时间 |
| --- | --- |
| `repo init` + `repo sync`（partial clone，走代理） | 1–3 小时，看带宽 |
| 装设备树 + 生成资源（转译层、Lawnchair、开机动画） | 2–3 分钟 |
| 编译 | 2.5–4 小时 |
| 打镜像 + 收集 | 5–10 分钟 |

总计 **4–7 小时**，主要取决于下载速度。可以中间中断：`repo sync` 支持续传，
`out/` 也是增量的，重跑 `./scripts/aosp12-build.sh --skip-sync` 会接着编。

建议开 `tmux` 或 `screen`，免得 SSH/终端断掉把进程带走：

```bash
sudo apt install -y tmux
tmux new -s aosp
# 在里面跑构建，Ctrl-B D 脱离
```

## 常见失败

| 症状 | 原因 | 处理 |
| --- | --- | --- |
| `signal: killed` | 内存不够（WSL 还是 8 GB） | 改 `.wslconfig`，`wsl --shutdown`，减 `EASYDROID_JOBS` |
| `ENOSPC` | 磁盘不够 | 确认在 D:，`rm -rf target/`，见第 5 节 |
| `repo sync` 卡住/超时 | 代理没设对 | 用 `ip route` 那个 IP，不要用 `127.0.0.1` |
| `case-sensitive` 相关错误 | 检出放在 `/mnt/*` | 移到 `$HOME` |
| `copy_files_*.mk is missing` | 跳过 prepare | 别加 `--skip-prepare` |
| 编译极慢（10 小时+） | 检出在 `/mnt/d` | 同上，9p 文件系统慢 5–20 倍 |

Windows Defender 实时扫描会让编译慢 20–30%。可以把构建目录加进排除项
（需要管理员，可选）：

```powershell
Add-MpPreference -ExclusionPath D:\wsl
```

## 一句话总结

你的机器跑得动，但要先把 **WSL2 的内存从 8 GB 拉到 12 GB**、把**发行版从 C:
搬到 D:**，然后在 WSL 里跑 `./scripts/aosp12-build.sh`，并且**代理要用宿主机的
IP 而不是 127.0.0.1**。这三件事是本机构建和云端构建唯一真正的区别。

SPDX-License-Identifier: GPL-2.0-or-later
