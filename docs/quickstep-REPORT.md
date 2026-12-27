# QuickStep 不兼容弹窗（Lawnchair）—— 根因与修复（2026-12-27，quickstep-fix）

## 结论（TL;DR）

- 弹窗不是 AOSP AppWarnings，而是 Lawnchair 12.1.0-alpha.4 自己的 Compose 底部弹窗：`LawnchairApp` 的
  `compatible = Build.VERSION.SDK_INT in BuildConfig.QUICKSTEP_MIN_SDK..QUICKSTEP_MAX_SDK`（`build.gradle:124-125` 两个都是 `"32"`），
  guest 是 API 31 → `compatible=false` → `recentsEnabled=false` → `Launcher.onCreate()` 调
  `showQuickstepWarningIfNecessary()` 弹出 “Incompatible System Integration”；同一个门禁还让
  `TouchInteractionService.onBind()` 返回 null（`OverviewProxyService: Null binding ...`）。
- **采用方案：改 Lawnchair APK 的 smali**——把 `app.lawnchair.LawnchairApp.j()`（Kotlin 的 `recentsEnabled` getter，
  `compatible && isRecentsComponent`）改成恒返回 `true`。弹窗根本不创建，`mTISBinder` 为真，OverviewProxy 绑定正常。
- 交付 APK：`D:\crosvm-exp\qs-work\Lawnchair-qsfix-signed.apk`
  （19,776,292 B，sha256 `EA594DA13A476615F7C26D0ED4F312E92964431A028B280E494C321C9327E142`，v2+v3 签名，dex 未压缩且 4 字节对齐）。
- 已写入 `images-mini160/system.img` 与 `images-houdini-1280/system.img` 的 `/system/priv-app/Lawnchair/Lawnchair.apk`（见“改动清单”）。
  **真机行为未在本子智能体里验证（不跑 VM）**，验证步骤见下。

## 为什么不是“再发一次 Back”/vendor 脚本

- 原 vendor 脚本 `/bin/easydroid-reinput.sh` 已在 focus 后等 `isReadyForDisplay()=true` 再 `sleep 2` 发两次 Back，
  但今天 `smoke-1798336445442` 日志里 09:56:44.834 拿到 focus、09:56:48.921 才打印 `EASYDROID focus=`，
  09:56:48.921 之后 `OverviewProxyService: Null binding ... TouchInteractionService` 仍在重试（attempt 1..6），
  说明 `mTISBinder==null` 一直在，弹窗的根因没被消除；靠输入事件去“碰运气关弹窗”不稳。
- 脚本 `launcher drawn` 的判断有误报风险（`grep -A45 ... isReadyForDisplay()=true` 可能匹配到别的窗口字段），且 Compose
  bottom sheet 对 Back 的响应也不可靠。**本次未改 vendor.img / 任何脚本**；改 APK 是数据侧修复，对所有镜像目录一次性生效，
  且同时修掉 recents 绑定失败。
- 其他方向评估：改 `ro.build.version.sdk` 不现实；升 12L 工作量太大；换 API-31 的 Lawnchair 需重新下载/编译；
  用 `settings put global hide_error_dialogs 1` 无效（不是 AppWarnings）。

## 改动清单

### 1. smali 补丁（`D:\crosvm-exp\qs-work\`）

- 反编译：`baksmali 2.5.2` 拆 `classes.dex` / `classes2.dex`（Maven Central 下载 baksmali/smali/dexlib2/util/guava/jcommander/antlr-runtime 到 `qs-work\`）。
- 原始代码（`classes-smali\app\lawnchair\LawnchairApp.smali:433-455`）：

  ```
  .method public final j()Z
      .registers 2
      iget-boolean v0, p0, Lapp/lawnchair/LawnchairApp;->o:Z
      if-eqz v0, :cond_c
      invoke-virtual {p0}, Lapp/lawnchair/LawnchairApp;->n()Z
      ...
  .end method
  ```

  （`o` = `compatible`，`n()` = `isRecentsComponent` 的 lazy 值。）

- 补丁后（`LawnchairApp.smali`，已备份原文件为 `LawnchairApp.smali.orig`）：

  ```
  .method public final j()Z
      .registers 2
      # EasyDroid quickstep-fix: recentsEnabled = compatible && isRecentsComponent -> force true.
      # compatible is false on this API-31 guest (Lawnchair 12.1 is API-32 only), which pops
      # the QuickStep Incompatible bottom sheet and makes TouchInteractionService.onBind() return null.
      # Returning true both suppresses the warning and lets OverviewProxyService bind normally.
      const/4 v0, 0x1
      return v0
      ... (原 isRecentsComponent 逻辑保留为不可达代码)
  .end method
  ```

- 重新汇编：`java -cp <jars> org.jf.smali.Main a classes-smali -o classes-patched.dex`（8,463,088 B）。
- 离线验证：
  - `dexdump -d classes-patched.dex`：`LawnchairApp.j:()Z` 开头为 `0000: const/4 v0, #int 1`、`0001: return v0`；
  - baksmali 二次反编译 diff 只有该方法；
  - 用 `baksmali list classes classes2-orig.dex` 确认 `classes2.dex` 不引用 `LawnchairApp`，所以 `classes2.dex` 保持原样。
- 打包：`jar uf0`（stored，不压缩）替换 `classes.dex`/`classes2.dex` → `zipalign -p 4` → `apksigner sign`
  （新 keystore `qs-work\easydroid-qsfix.jks`，alias `easydroid`，口令 `android`，CN=EasyDroid Quickstep Fix）→
  `Lawnchair-qsfix-signed.apk`。
  - `apksigner verify --verbose --print-certs`：Verifies；v2=true、v3=true；证书 SHA-256 `6791646c…`。
  - 与原 APK 逐 entry 对比（Python zipfile）：1724 个 entry，`classes.dex`、`META-INF/MANIFEST.MF` 变化，
    `META-INF/LAWNCHAI.{RSA,SF}` 换成 `META-INF/EASYDROI.{RSA,SF}`，其余 1720 个（资源、lib、classes2.dex）字节一致。

### 2. 镜像写入

- 两个目录的 `system.img` 里 Lawnchair 都位于 `/system/priv-app/Lawnchair/Lawnchair.apk`（root:root 0644，
  原 12,094,194 B = `D:\crosvm-exp\Lawnchair.12.1.0.Alpha.4.apk`），**没有 oat 目录**（原包未预编译，deodex；ART 在 /data 生成 oat，
  换 dex 后 ART 按签名/校验和重新编译，无需清 oat）。
- 实际写回（10:52 / 10:53，WSL 内先把镜像 `cp` 到 `/tmp`，`debugfs -w` 执行
  `rm /system/priv-app/Lawnchair/Lawnchair.apk` + `write <apk> /system/priv-app/Lawnchair/Lawnchair.apk` + `sif mode 0100644/uid 0/gid 0`，
  再 `dd conv=notrunc` 写回 `/mnt/d/...`；脚本 `qs-work\apply_fast.sh <dir>`）：
  - `D:\crosvm-exp\images-mini160\system.img`：新 inode **2241**，19,776,292 B，整图 sha256 前缀 `2240a356b96fc61856eff506`；
  - `D:\crosvm-exp\images-houdini-1280\system.img`：inode **2252**，19,776,292 B，整图 sha256 前缀 `b770dd3c0c5897a5ac40017d`。
  - 两图 `debugfs dump` 回读的 APK sha256 均为 `ea594da1…`（与交付 APK 一致）；`e2fsck -fn` 均 rc=0。
  - 说明：先前 `debugfs write` 已存在文件只报 `Ext2 file already exists` 不改内容（故改用 rm+write；system.img 空间充裕）。
- **备份注意**：备份 `system.img.bak-before-quickstep` 用 `cp -p` 到 /mnt 时很慢（10:49 中途终止，文件不完整），10:53 复查时该备份已不在磁盘上
  （被外部清理）。如需回滚，用 `debugfs -w` 把 `D:\crosvm-exp\Lawnchair.12.1.0.Alpha.4.apk` 以同样 rm+write 写回同路径，或找其它保留的 system.img 副本。
- 注意：`images-houdini-1280/system.img` 在本次写入前已被别的修复流程更新（sha 前缀 `2cf5e79e…`，目录里有 `system.img.new/.next` 等），
  本次写入的是那一刻的 `system.img`；若与其他修复并行，合并时以“谁最后写入”为准，建议用
  `qs-work\inspect_patched.sh <dir>` 复核 APK sha。
- 未改：`vendor.img`（两目录均未动）、`easydroid-reinput.sh`、`product.img`、`userdata.img`、仓库源码（`git status` 仅原有未跟踪目录，无 commit）。

## 主智能体验证步骤

1. 用任一镜像目录启动一次干净开机（新实例），例如：

   ```powershell
   $env:EASYDROID_CROSVM_IMAGES = 'D:\crosvm-exp\images-houdini-1280'   # 或 images-mini160
   D:\easydroid\target\release\easydroid-smoke.exe --timeout 420 --soak 60 --report D:\crosvm-exp\qs-work\smoke-quickstep.json
   ```

   （参数按本机 smoke 版本为准；起 VM 前确认没有其它实例占用 5555。）
2. 开机完成后 30 秒内：
   - 截图/肉眼看桌面：不应出现 “QuickStep Incompatible / Incompatible System Integration” 底部弹窗；桌面可正常滑动、打开应用。
   - `adb -s 127.0.0.1:5555 shell "dumpsys window | grep mCurrentFocus"` → 应为 `app.lawnchair/app.lawnchair.LawnchairLauncher`。
   - `adb -s 127.0.0.1:5555 shell "logcat -d | grep -E 'OverviewProxyService|Null binding|TouchInteractionService'"` →
     期望**没有** `Null binding of 'ComponentInfo{app.lawnchair/com.android.quickstep.TouchInteractionService}'` 和后续 attempt 重试；
     可看到 OverviewProxyService 连接成功/无告警。
   - `adb -s 127.0.0.1:5555 shell "logcat -d | grep -iE 'lawnchair.*(FATAL|Exception|ANR)|AndroidRuntime.*lawnchair'"` → 期望无崩溃。
   - `adb -s 127.0.0.1:5555 shell "su 0 dumpsys package app.lawnchair | grep -E 'versionName|versionCode|codePath|firstInstallTime'"` →
     `12.1.0 Alpha 4` / `12010005`，codePath `/system/priv-app/Lawnchair`。
   - `adb -s 127.0.0.1:5555 shell "su 0 sha256sum /system/priv-app/Lawnchair/Lawnchair.apk"` → `ea594da13a476615f7c26d0ed4f312e92964431a028b280e494c321c9327e142`（确认运行的是补丁包）。
3. 可选回归：从最近任务键/上滑手势进 Overview（recents 现在走 Lawnchair 的 TIS），确认无 `com.android.quickstep` 崩溃；
   若 recents 异常，见“回滚”。

## 风险与回滚

- 签名变更：Lawnchair 作为 `/system/priv-app` 平台应用，无 `sharedUserId`，原签名是发布密钥，本次用自建调试密钥重签。
  - 同一 userdata 上首次启动可能因签名不一致被系统拒绝加载（`Failed to collect certificates` / `INSTALL_FAILED_UPDATE_INCOMPATIBLE`）
    或直接按系统应用重载；若出现，清空 `/data/dalvik-cache` 或让系统重新扫描（`pm install-existing --user 0 app.lawnchair` /
    删除 `/data/system/packages.xml` 中的 app.lawnchair 条目，或换干净 userdata）。这只是测试镜像，可接受。
  - 不会触发 AOSP 的 signature 校验阻断（平台 app 不要求平台签名，除非 `sharedUserId=android.uid.system`，本包没有）。
- 逻辑改动：`isRecentsEnabled` 恒 true，即使 `config_recentsComponentName` 不指向 Lawnchair 也会启用 QuickStep；
  代码里所有 `isRecentsEnabled` 调用（`TouchInteractionService`、`RecentsView`、`QuickstepTransitionManager` 等）现在都走 QuickStep 路径。
  这些代码在 API 31 上可能触发原本被 `compatible=false` 挡住的路径（recents 崩溃/NPE 是潜在风险，需实测；弹窗与绑定问题本身已消除）。
- 弹窗若仍出现（说明运行的还是旧 APK 或另有弹窗来源）：先按步骤 2 的 sha256 确认 APK 已生效；再抓
  `adb logcat -d | grep -iE 'lawnchair|quickstep'` 与截图。
- 回滚：用 `debugfs -w` 把 `D:\crosvm-exp\Lawnchair.12.1.0.Alpha.4.apk` 以 rm+write 写回 `/system/priv-app/Lawnchair/Lawnchair.apk`（同 `apply_fast.sh` 的做法）；
  注意 `system.img.bak-before-quickstep` 备份在 10:53 已被外部清理，不在磁盘上。

## 产物

- `D:\crosvm-exp\qs-work\Lawnchair-qsfix-signed.apk`（最终 APK）
- `D:\crosvm-exp\qs-work\Lawnchair-qsfix-aligned.apk` / `Lawnchair-qsfix-unsigned.apk`（中间产物）
- `D:\crosvm-exp\qs-work\LawnchairApp.smali.orig`、`classes-smali\app\lawnchair\LawnchairApp.smali`、`classes-patched.dex`
- `D:\crosvm-exp\qs-work\apply_fast.sh`（实际写回脚本）、`inspect_patched.sh`（回读校验）
- 未改仓库内任何文件；本报告为唯一新增文档。
