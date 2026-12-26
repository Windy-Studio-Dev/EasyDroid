# EasyDroid 安装器设计（2026-12-27）

目标：像 MuMu 一样——用户只下载一个 `EasyDroid_*_x64-setup.exe`，双击、下一步、装完直接能开机。
安装器自带 crosvm 运行时；AOSP 镜像由安装器在安装阶段自动从 **windyaosp** 拉取、校验、落盘。
用户不需要找镜像、不需要打开任何「安装向导」页面。

## 1. 用户看到的流程

```
双击 EasyDroid-Setup.exe
  └─ NSIS 欢迎页 → 选安装位置 → 安装
        ├─ 复制 EasyDroid.exe / WebView2 / crosvm 运行时      （约 60 MB，随安装包）
        ├─ 检测：VT-x / WHPX / 磁盘 / 正在运行的 EasyDroid / 已有镜像
        ├─ 拉取 manifest.json → 缺什么下什么（已完整的文件跳过）
        │    进度条 + “正在下载 AOSP 12 镜像 3.2 / 8.2 GB”
        ├─ 每个文件 SHA-256 校验，通过后原子改名
        └─ 全部就绪 → 写 installed.json → 完成页 [立即启动 EasyDroid]
```

失败时停在那一步并给具体原因（哪个文件 / 磁盘不够 / 网络超时），提供「重试」。
不成功不假装成功；已下好的文件保留，下次只补缺的。

## 2. 安装包里有什么（随 NSIS 打包）

`tauri.conf.json` → `bundle.resources`：

| 资源 | 目标 | 说明 |
|---|---|---|
| `bin/crosvm/**/*` | `crosvm/` | 本轮新增。已暂存于 `bin/crosvm/`（34 MB，不入库） |
| `bin/qemu/**/*` | `qemu/` | QEMU 回退（85 MB），**待定**：crosvm 稳定后可删，安装包能小 85 MB |

`bin/crosvm/` 内容（安装后位于 `$INSTDIR\crosvm\`，正是 `crosvm_binary()` 的
`<exe目录>\crosvm\crosvm.exe` 候选）：

- `crosvm.exe` — viewport + win_audio 48 kHz（PERIOD_COUNT=2）构建，
  sha256 `ea64c0a38c80d9a51b313fa72de724f57a1206759e948340bb774b7a3783950b`
- `gfxstream_backend.dll`、`libslirp-0.dll`、`r8Brain.dll`、`ucrtbased.dll`、`vcruntime140d.dll`
- `angle27045_vk/{libEGL.dll,libGLESv2.dll,vulkan-1.dll,d3dcompiler_47.dll}`

## 3. 从 windyaosp 自动装的镜像（不随安装包）

当前已验证可用的镜像集（`D:\crosvm-exp\images-mini160`，共 **8.17 GB**）：

| 文件 | 大小 | 安装位置 |
|---|---:|---|
| `kernel-ranchu` | 19,029,472 | `<数据目录>\images\kernel-ranchu` |
| `system.img` | 999,571,456 | `<数据目录>\images\system.img` |
| `system_ext.img` | 182,272,000 | `<数据目录>\images\system_ext.img` |
| `product.img` | 1,018,339,328 | `<数据目录>\images\product.img` |
| `vendor.img` | 108,761,088 | `<数据目录>\images\vendor.img` |
| `userdata.img` | 6,442,450,944 | `<数据目录>\images\userdata.img`（6 GiB 模板） |
| `ramdisk.img` | 1,691,792 | `<数据目录>\images\ramdisk.img` |
| `vbmeta.img` | 4,096 | `<数据目录>\images\vbmeta.img` |
| `vendor_boot.img` | 1,918,976 | `<数据目录>\images\vendor_boot.img` |
| `mini-init-ramfs.img` | 3,588,000 | `<数据目录>\mini-init-ramfs.img`（不是 images\ 里！） |

`mini-init-ramfs.img` 必须放在数据根目录：`crosvm_ramfs()` 的候选是
`<images 目录的父目录>\mini-init-ramfs.img`。

### windyaosp 发布格式

一个目录 + 一份 manifest：

```
https://windyaosp/…/aosp12-crosvm/
    manifest.json
    kernel-ranchu  system.img  system_ext.img  product.img  vendor.img
    userdata.img   ramdisk.img  vbmeta.img  vendor_boot.img  mini-init-ramfs.img

    （可选整包：aosp12-crosvm.zip，供手动/备用）
```

`manifest.json`（安装器据此判断缺什么、下完校验）：

```json
{
  "schema": 1,
  "id": "aosp12-crosvm-20261227",
  "version": 20261227,
  "totalBytes": 8770564128,
  "baseUrl": "https://windyaosp/…/aosp12-crosvm/",
  "mirrors": ["https://github.com/…/releases/download/…"],
  "files": [
    { "name": "kernel-ranchu",       "dest": "images", "size": 19029472,   "sha256": "…" },
    { "name": "system.img",          "dest": "images", "size": 999571456,  "sha256": "…" },
    { "name": "userdata.img",        "dest": "images", "size": 6442450944, "sha256": "…" },
    { "name": "mini-init-ramfs.img", "dest": "root",   "size": 3588000,    "sha256": "…" }
  ]
}
```

- `dest: "images"` → `<root>\images\<name>`；`dest: "root"` → `<root>\<name>`。
- 所有文件一次性发布（同 `version`），不做增量差别包；以后若做增量，`id` 变化时按文件
  校验，已匹配的文件不会重下。
- 不压缩（system.img 等本身稀疏，压缩收益低且拖慢安装）。总 8.17 GB。
- 需要用户把上面的文件传到 windyaosp 后，把 **baseUrl** 和每个文件的 **sha256** 填进
  `manifest.json`（sha256 可以在本机用 `Get-FileHash` 生成）。

## 4. 检测（“不能像之前的半吊子”）

### 4.1 安装前（NSIS PREINSTALL，已有部分保留并补齐）

| 检测 | 做法 | 不满足时 |
|---|---|---|
| 正在运行的 EasyDroid | `FindWindow`/`tasklist` 找 `EasyDroid.exe` | 让用户先关掉（或安装器 `/S` 时直接结束） |
| 虚拟化固件 | `(Win32_Processor).VirtualizationFirmwareEnabled` | 明确提示进 BIOS 开 VT-x/AMD-V（现已有） |
| HypervisorPlatform / Hyper-V | `Get-WindowsOptionalFeature`（管理员时） | 自动 DISM 启用 + 提示重启（现已有） |
| hypervisorlaunchtype | `bcdedit /enum` | `bcdedit /set hypervisorlaunchtype auto` |
| 磁盘空间 | 目标盘剩余 ≥ 缺失镜像字节 × 1.15 + 1 GB | 阻止继续，显示“还差 X GB” |
| 已有数据目录 | 读 `%LOCALAPPDATA%\EasyDroid\location.txt`（没有则默认 `%LOCALAPPDATA%\EasyDroid`） | 用默认，不覆盖用户的迁移设置 |

### 4.2 镜像完整性（安装器与 App 用同一套规则）

`<root>` 的判定：

1. `%LOCALAPPDATA%\EasyDroid\location.txt` 存在且非空 → 其中路径（trim 后）为数据根；
2. 否则 `%LOCALAPPDATA%\EasyDroid`。

对 manifest 的每个文件：

- **存在 + 字节数一致** → 认为已装（快检，安装阶段用）。
- 安装器还会对**本次下载/复用的每个文件做 SHA-256**：不一致 → 删除重下（最多 1 次）。
- 完整校验完成后写 `<root>\images\installed.json`：
  `{ "id": "...", "installedAt": "...", "files": [{name,size,sha256}] }`。
- App 启动时（`probe_environment`）用 `installed.json` 的清单做“存在 + 大小”快检；
  不一致/缺文件 → 报错“镜像不完整（缺 xxx），请重新运行安装器”，不再弹旧的安装向导。
- `installed.json` 的 `id` 与线上 manifest 不一致 **不** 自动重下（安装器才能更新镜像）；
  用户重跑安装器即可只补缺的/变了的文件。

### 4.3 下载器状态（每个文件）

```
probe(manifest) → plan(缺失/大小不符清单)
   → 磁盘检查
   → download 到 <name>.part（支持 Range 续传，ETag 不匹配则从头）
   → sha256(.part) 校验
        ├─ 失败：删 .part，重试（最多 3 次）；仍失败 → 报具体文件
        └─ 成功：rename → 最终文件名
   → 全部完成 → 写 installed.json
```

- 每个文件 3 次尝试，退避 2s/5s/10s；镜像源顺序 `baseUrl` → `mirrors`。
- 部分成功保留（下次续传/跳过）。
- 安装器只负责“补缺”；**不**删除用户数据（userdata.img 会按 manifest 校验，
  如果大小一致则保留用户的 app 数据——注意：官方模板 userdata 与用户已用过的
  userdata 大小一样但内容不同，所以安装器绝不能盲目重下覆盖 userdata！
  规则：userdata.img 只在缺失或大小明显不对时才下；存在即保留）。
- 下载来源中的 manifest 若取不到：提示网络错误，保留已安装 app，可从“开始菜单
  → 修复镜像”重跑安装器（加 `--repair` 或再次运行 setup）。

## 5. 代码落点 / 实施顺序

1. ✅ `bin/crosvm/` 暂存 + `tauri.conf.json` 资源映射 + `.gitignore`（本次已做）。
2. ⏳ `manifest.json` schema 的 Rust 类型 + `imageset.rs`（easydroid-core）：
   `probe(root, manifest) -> Missing { files, bytes }` / `verify_file` /
   `write_installed`。安装器与 App 共用。
3. ⏳ 下载执行器：Windows 自带 `WinHTTP`/`urlmon` 或现成 crate（项目里已有下载
   `easydroid-images` 的 `ureq`/`reqwest`，复用）。入口建议做成
   `EasyDroid.exe --install-images <manifest-url|path>`（无窗口，stdout 进度行），
   NSIS 用 `nsExec::ExecToLog` 调；进度条由安装器的进度页显示（inetc 或读 stdout 的
   阶段百分比）。文件下载完成后退出码 0/非 0。
4. ⏳ NSIS `installer-hooks.nsh`：
   - PREINSTALL 增加：运行中检测、磁盘检查、数据目录判定；
   - POSTINSTALL 增加：调 `--install-images`，失败 MessageBox + 重试；
   - 可选：完成页“立即启动 EasyDroid”。
5. ⏳ `probe_environment` / `start_emulator`：用 `imageset::probe` 替换当前只看
   `system.img` 是否存在的判断；缺件错误文案指向“重新运行安装器”。
6. ⏳ App 内已废弃的 setup 向导（setup.html / open_setup_window）删除。

## 6. 验收（必须全过才算好）

1. 干净 Windows（没装过 EasyDroid、没有 `%LOCALAPPDATA%\EasyDroid`）→ 双击 setup →
   下一步 → 自动下 8.17 GB → 校验 → 完成页启动 → 模拟器能开机。
2. 同一台机器重跑 setup → 检测到镜像齐全 → **不重下**（0 字节）
   → 仍能启动，userdata 里用户数据还在。
3. 删掉 `vendor.img` 再跑 setup → 只下 vendor.img（~104 MB），其他文件跳过。
4. 把 `system.img` 截短 1 KB → 安装器发现大小不符 → 重下该文件并通过 sha256。
5. 断网安装 → 明确的网络错误，安装器不声称成功；重连后重跑 → 从 `.part` 续传。
6. 目标盘空间不足 8.17 GB → 在下载前就报“还差 X GB”，不会下一半才失败。
7. 安装路径含中文/空格；数据目录被 location.txt 指到 D: 盘 → 仍装到正确位置。
8. 反复安装/卸载 → 不覆盖用户数据；卸载不清镜像（与当前行为一致）。

## 7. 待用户提供 / 待定

- windyaosp 的镜像下载地址（baseUrl）和发布时生成的每个文件的 sha256。
- 是否把 QEMU 回退资源（85 MB）一起打进安装包，还是只带 crosvm（安装包 ~60 MB）。
- 新的镜像集到底用哪一版（当前 8.17 GB 的 images-mini160 验证过，可直接传）。
- 安装器是否要求管理员（当前 `installMode: both`：按用户安装不需要管理员，
  但 DISM 开启 Hyper-V 就需要；可按当前逻辑“非管理员则跳过并提示”）。
