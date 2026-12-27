# EasyDroid ARM native bridge 诊断报告（2026-12-27，arm-bridge 子智能体）

**结论先行：** 已确认配置层有两类缺口，值得用候选镜像实测，但现有一跑日志不能断言 houdini 已运行、也不能把 140 s 退出归罪于 houdini。没有已证实的 ARM 指令翻译成功案例。只读分析+离线构建候选，不运行 crosvm、不动单槽、不改仓库源码、不 commit。主智能体负责真机验证。

## 1. 时间线与证据（只读）

| 项目 | 观测 | 解释 |
|---|---|---|
| `D:\EasyDroidData\instances\smoke-1798336445442\serial-logcat.log:388` | `W init: Overriding previous property 'ro.dalvik.vm.native.bridge':'0' with new value 'libhoudini.so'` | bridge 属性在加载期已设置；**只证明字符串存在，不等于 NativeBridge 初始化/翻译成功** |
| 同一实例 `smoke-houdini-1.log:19,25` | `booted in 148s`; `native_bridge_ready — ro.dalvik.vm.native.bridge="libhoudini.so" libhoudini.so_present=true` | 成功只是启动后 getprop+文件存在检查，工具并没跑 ARM test ELF、bump 或 logcat 断言 |
| `smoke-1798335921201\serial-logcat.log:2752,2960–2966`（参考原 NDK 日志） | `Fatal signal 11 (SIGSEGV), code 128 (SI_KERNEL), fault addr 0x0`，pid 2294/tid 2299 `eptolab.ctr.ad`；`__cxa_thread_finalize+83` ← `pthread_exit` | 进程换上 NDK 翻译后起线程就崩；与 Lawnchair NPE 是两个问题 |
| `smoke-1798336611672\serial-logcat.log:390–397, 2133, 2684` | 启动 `libhoudini.so`；系统服务只记录 `GameManagerService Invalid package config for com.zeptolab.ctr.ads`；没有 Bionic/linker `CANNOT LINK EXECUTABLE`、`dlopen failed` (translator)、arm64 tombstone、houdini fatal；最后行 09:59:21.822 还在 logcat | **内存转储最多到 09:59:21.822**，不是实际死亡定理；不能得出“安装完成”“包已 fork ARM” |
| `smoke-houdini-apk.log:21` | `[FAIL] boot_markers — crosvm exited before boot (t=140s)` | boot 148s 和 APK 跑 140s 退出很接近；可能受负载/内存，也可能 gfxstream/host。无足够证据 |
| `smoke-1798336611672\crosvm.log:1–4` | `Guest display size: 1280x720`，之后 `EASYDROID EventDevice drop` | 只显示输入设备在收尾时 drop；不说明崩溃根因 |
| 同实例 `crosvm-logs\main_stdout.log:1`、`main_stderr.log` 尾部 | `SharedLibrary::open ... vulkan-1.dll`、glGetIntegerv、createFence/callback、ASG from_host；无 panic/exception code；另有 `[gles2_dec.cpp(56)] ... invalid packetLen 0 (< 8) for opcode 0` | Windows 端 stderr 以 gfxstream 日志结束；不是 houdini 栈。Crosvm 退出状态码没保存在此日志 |
| `D:\crosvm-exp\images-houdini-1280\system.img` 只读 `llvm-readelf` | Packaged ABI、bionic 等不是可用的 Linux ELF。需 `debugfs` dump 后分析；**不能直接用 Windows 工具把裸 ext4 的 output 当 ELF** | 本次先核对分区内真实条目，未通过取无意义的 objdump 误报 |

## 2. 镜像实查（profile 属性为 `build.prop` 的精确行）

- `vendor.img` 根 `/build.prop`（2SI 下 `/vendor/build.prop`）原为 **libndk_translation / libhoudini 都同样**：
  - `ro.dalvik.vm.native.bridge=libndk_translation.so`（houdini 原件已改为 `libhoudini.so`）
  - `ro.dalvik.vm.isa.arm64=x86_64`
  - `ro.product.cpu.abilist=x86_64,x86,arm64-v8a,armeabi-v7a,armeabi`（旧式，存/读有报 W：`ro.product.cpu.abilist` 在 vendor 上下文不可读，不是 native bridge 的 ABI 主源）
  - `ro.vendor.product.cpu.abilist=x86_64,arm64-v8a`，`ro.vendor.product.cpu.abilist64=x86_64,arm64-v8a`，`ro.vendor.product.cpu.abilist32=` **空**
  - `ro.bionic.2nd_arch=`、`ro.bionic.arch=x86_64`
- `system.img` 的 `/system/build.prop`：`ro.system.product.cpu.abilist=x86_64,arm64-v8a`、`abilist64=x86_64,arm64-v8a`、`abilist32=`空、`ro.product.cpu.abi=x86_64`。因此：**64 位 ARM ABI 已宣告；32 位 ARM ABI 未在有效 ro.vendor/ro.product 里宣告**。用户 APK 仅 arm64，故 32 位缺失不是这次启动的首要阻断。
- `ro.enable.native.bridge.exec` 与 `ro.enable.native.bridge.exec64` **原 vendor 文档里不存在**；application ld.config/how to exec 的主要路径不是靠把属性写进 vendor。packaging `houdini.mk` 明确要求 exec=1、exec64=1、isa.arm=x86、isa.arm64=x86_64、native.bridge=libhoudini.so。原 `ro.dalvik.vm.isa.arm` 也没看到，因此 32-bit exec 配置不齐。
- `android.houdini.*`、`persist.sys.nativebridge=1` 在已有配置中未找到。不是本次首选：前者厂商调优，不可把未知号抄进镜像；后者的优先级与前一个只作假设，未证实不可缺。使用确定性两个 ro.enable / ro.dalvik.vm.isa 替代，别为 run-once 破坏 native bridge 配置。
- libhoudini ABI 正确：`prebuilts/lib64/libhoudini.so` 是 ELF64 x86_64 DYN，NEEDED `libdl.so`、`libdl_android.so`、`libc.so`；32-bit `prebuilts/lib/libhoudini.so` 是 ELF32 x86（与 x86_64 guest 32 位槽相关）。`bin/houdini64`是 x86_64 ELF64 EXEC；`bin/houdini`是 x86 ELF32 EXEC。README 给出 WSA 11 版本 x86 `11.0.1b_y.38765.m` / x86_64 `11.0.1b_z.38765.m`。payload 的完整 referential `lib64` 目录有多种架构（工具用了错误顶层目录最初没有结果，不能据此判缺库）。
- NDK payload README：`google/guybrush/guybrush_cheets:11/R112-15359.58.0/9891653:user/release-keys`，`ro.ndk_translation.version=0.2.3`。NDK 的 `libndk_translation.so` ELF 是 x86_64，ARM64 `libc.so` 是 AArch64。**不等于仅凭 Android 11 版本字符串就断定 A12 完全不兼容**；还需要 A12 guest 中的 arm64 test_app / bump，不启动 VM 无法说必然不行。
- 库：两份镜像 `/system/lib64/arm64/` 是带大量 `.so` 的 AArch64 runtime，包含 libc.so；不是只拷贝 279 个后缺 libc（双方同一套目录）。准确库数量与所有 DT_NEEDED 闭包未在本快速审查内穷尽。`/system/lib64/libndk_translation.so` 和 33 个 proxy/exec_region 文件都在；houdini 分区 `lib64/arm64` 是与原 NDK 目录共享的，不全删。此候选不替换底层库。

## 3. rc、linkerconfig 的兼容性与修正重点

1. **32→64-only 属性真可能让 init 跳过 binfmt 注册。** 原 `houdini.rc` 在 system 中已重写为 `on property:ro.enable.native.bridge.exec64=1` 时 copy `/system/etc/binfmt_misc/arm64_exe`、`arm64_dyn`（不是 `/system/etc/init/` 路径）；`on early-init` mount binfmt_misc。少属性 `ro.enable.native.bridge.exec64=1` 则 arm64 executable 分支不会触发；原 64-bit app ELF 用 ld-android/bionic native bridge 时可不靠 binfmt，所以这不能单独解释 APK arm64 的失败。
2. **ndk_translation.rc 保留在 system 会干扰。** 文件大小 633；`on property:ro.enable.native.bridge.exec=1 && property:ro.dalvik.vm.isa.arm=x86` 与 arm64 同样复合 `&&`；**AOSP 12 `ReadConfig` 只接受一个可选 property 条件；同 action 多个 property 会 parse error（init: property_trigger 重复）并且整条 action 不可用，甚至其它后续语句受影响**。此前单独补 exec 属性也不会让原两个 && action 同时成立。`on early-init && property:...` 也不合规范。全系统其它 3rd-party rc 未必兼容该 A11 package；最保守改法是抽取为 A12 兼容单 property action + exec-only 的 shell 命令可调试，而不是记作 rc 已被执行。
3. **A12 的 linker 不是 ONLY `/linkerconfig/ld.config.txt`。** 核对 AOSP bionic `android11-release` 与 `android12-release` 的 `linker/linker.cpp`，两份 `get_ld_config_file_path` 都先 `/system/etc/ld.config.<abi>.txt`；A12 分支若读到它直接返回，其次 `/linkerconfig/ld.config.txt`。CLI 新生成的 /linkerconfig 供 export namespace；但 A12 保留旧 [`kLdConfigArchFilePath`](https://raw.githubusercontent.com/aosp-mirror/platform_bionic/android12-release/linker/linker.cpp) API，不能把“文件不在 /linkerconfig”当确定根因。现有 system 的 `/etc/ld.config.arm64.txt` 与 vendor 的为相同文件（复制到 ext4 skeleton）。内容：`dir.system=/system`、`dir.system=/data`、`[system]`；default visible=true、isolated=false，search paths `/system/${LIB}/arm64/bootstrap` 和 `/system/${LIB}/arm64`；permitted paths `/system/${LIB}/arm64`。ASAN 路径 `/data/asan/system/${LIB}/arm64:/system/${LIB}/arm64`。`${LIB}` 是 loader 的 lib64/lib32，不是字面 “lib64”；32 的同类路径为 arm/bootstrap、arm。此外该旧配置声明两“假 APEX”namespace `com_android_neuralnetworks`、`com_android_art`；这是 payload 声明依赖的对外 names 而非全名兼容保证。System android linker64 的 default namespace 一开头读这个 **ABI 片段**，但 guest 实际从 boot log `[ Reading linker config ... ]`、tombstone及 `arm64` 库 success 来衡量。
4. 因硬约束不重写 `ld.config.txt` 的完整 linkerconfig：它要处理 APEX mapping、search_linked_namespaces、隔离/二进制白名单和任一已生成文件的覆盖关系。只将 `ld.config.arm64.txt` 原样保留（已有入口，不去硬动）；在真正 logcat 出现 `CANNOT LINK EXECUTABLE` / `dlopen` / `library "libc.so" not found` / `namespace` 时，再针对性修改并做**一个变量一轮**回归。不把 `/system/lib64/arm64` 当 `/lib64/arm64` 盲抄。
5. **真实 ARM→x86 linker 映射**：`system/bin/arm64/linker64` 输入 `AArch64` 路径；NDK 的 `/system/bin/arm64/app_process64` 是 ARM64 ELF；它需要原链接解释器 `/system/bin/linker64`，guest 的 X86_64 bionic linker 会通过 native bridge hooks 把该 ARM binary 和 `libc.so` 解析翻译，而不是无脑用 arm64 原生 linker 直接运行在 x86。必须依赖此机制；`dump /system/bin/linker64` 实际是 bionic x86_64。侦察时有个循环引用风险是必须先 linker 才能加载 bridge，因此 A12 原先 NDK 在 app post-init 的崩溃发生在 translator 运行期间（库已换）说明早先桥接、arm64 runtime 已走或部分走通。
6. init 载入系统 rc 的证据链：AOSP 12 标准加载 `/system/etc/init/*.rc`；此镜像 boot 日志能见别的 `/system/etc/init/*` 服务（如 `android.hardware.media.c2@1.0-service-goldfish`）；`ndk_translation` 正确 run/time 未由现日志直接打印。ramdisk 解码器在 WSL 首次因缺 python lz4 包失败；之后本端 `D:\crosvm-exp` 已存在提取工具也缺包。**我无法在这条时间线完成只读解码 ramdisk 的 init.rc 内容**，故不声称检查了 import action 顺序。若需要，请对 `smoke-1798337642173` 保存的开机 serial/init 日志设 root cause，而 candidate 没修改 init.rc/二进制。

## 4. 候选镜像改了什么与边界

**备份（已核实存在，原件 SHA-256 如下）：**
- `D:\crosvm-exp\images-houdini-1280\system.img.bak-armbridge-20261227`（999,571,456 bytes，SHA256 `2CF5E79E04C01CE86DF5007D64360904B672BDD5EB8CBA9DAD3BE171F6F4C2A4`）
- 同目录 `vendor.img.bak-armbridge-20261227`（108,761,088 bytes，SHA256 `C86D15562B8C9432EAF249FE1375E2F390A5FA9BFDD5EA8D4C8BD27382B5205C`）
- 不修改同目录同名原件的随附 `ramdisk.img.bak-armbridge-20261227`、`vendor_boot.img.bak-armbridge-20261227`。精确记录见 `D:\crosvm-exp\arm-bridge\original-hashes.json`。日志/脚本参考只用这个 baseline。候选文件名 `system.img.new`、`vendor.img.new`，不把正在实验的镜像称保证可用；主智能体启测前需确保唯一槽位已停，按工具所需替换 live 路径。
- 原件 `system.img` 我已计算哈希验证此时仍为上述 baseline。若该值已改变，说明其它任务同时修改，**不要覆盖它们**，记录并让 lead 合并。仅在 `copy` 模式执行，因此本报告最后撰写时 live 没有换成 candidate。
- **改了什么：**（1）vendor `/build.prop` 保留全部其他属性，只写一次 `ro.enable.native.bridge.exec=1`、`ro.enable.native.bridge.exec64=1`、`ro.dalvik.vm.isa.arm=x86`、`ro.dalvik.vm.isa.arm64=x86_64`、`ro.dalvik.vm.native.bridge=libhoudini.so`；实际 v1 **没有**内嵌 `/build.prop.bak-armbridge`，改用原件备份；vendor 启用了 ext4 inline_data 来容纳目录/rc，不增满块。（2）将会在 ext4 内 `/var/armbridge/orig/` 留原 system build.prop、denied 的 rc 副本；将 `/system/etc/init/ndk_translation.rc` 与旧 `/system/etc/init/houdini.rc` 内容替换为**非删除的禁用注释**，由 `fstab` style 普通加载安全跳过，不加载 `mount`/登记。（3）vendor 新增 `/etc/init/armbridge/binfmt_misc.rc` 0644，规范化为 `on early-init mount` + 两个**独立**单属性 action `ro.enable.native.bridge.exec64=1` 和 `exec=1`，既保证当对应目标 x86 wrapper 存在后业务注册不因语法被跳过，也保留原来的 `/system/etc/binfmt_misc/*` 引用。（4）候选 **没有**换 so、没覆盖现有 arm64 runtime、没改 ld.config 内容、没改 ramdisk。
- **风险：** executable binfmt 注册放在 `on early-init` 的 mount 后、后面的完整 property action 可早于两者的 system wrappers 可用而不触发（A12 属性已早设）；系统本身的 native-bridge .so 路径不依赖这个注册。for this user pure arm64 APK 核心路径应是 bionic nativebridge，不会因该补充注册就在无 vCPU/CPUID 支持时执行。新增 rc 在 early property 的 copy 可能打印 ENOENT 但应不会 crash boot；若观察到 early boot errors，移除新 vendor 子目录 rc 即可独立回滚，**不要**把 system 的注释文件改回旧两个 &&。`e2fsck -fn` 结果见下节。

## 5. 主智能体下一步测试（只有主智能体执行；本子智能体没执行）

1. 确认运行中的 crosvm/adb 已结束，核对 candidate 已完整复制并且 fsck 正常；`system.img.new` 与 `vendor.img.new` 替换至 `D:\crosvm-exp\images-houdini-1280` 的原件时保留当前备份。强制全镜像、别复用上一轮缓存的 userdata/crosvm 残留。若其它任务覆盖了 live，仅改副本路径，不回滚他们的其它修复。
2. 最小实验：**先**启动 Houdini 版加 APK，设 `EASYDROID_CROSVM_IMAGES='D:\crosvm-exp\images-houdini-1280'`，运行 `D:\easydroid\target\release\easydroid-smoke.exe --timeout 330 --soak 60 --apk D:\Download\gsz1_913230.apk --keep`（main lead 统一控制槽和超时；或者不加 --keep，再手动 adb）。
3. 不要只信 smoke 的 getprop。boot 后留下 logcat abd：
```powershell
adb -s 127.0.0.1:5555 shell 'getprop ro.dalvik.vm.native.bridge; getprop ro.enable.native.bridge.exec64; getprop ro.enable.native.bridge.exec; getprop ro.dalvik.vm.isa.arm64; getprop ro.dalvik.vm.isa.arm; ls /proc/sys/fs/binfmt_misc; cat /proc/sys/fs/binfmt_misc/arm64_dyn; cat /proc/sys/fs/binfmt_misc/arm; cat /proc/sys/fs/binfmt_misc/status; cat /proc/self/maps; dumpsys activity | grep mCurrentFocus'
adb -s 127.0.0.1:5555 logcat -b all -d | Select-String -Pattern 'houdini|native.bridge|init.*(property|binfmt|ndk_translation|armbridge)|linkerconfig|Reading linker|CANNOT LINK|dlopen failed|app_process|eptolab|DEBUG.*(signal|Aborted|backtrace)|Fatal signal'
```
4. 开机后用 `getprop ro.dalvik.vm.native.bridge` 检查字符串；`/proc/sys/fs/binfmt_misc/arm64_dyn` 要显示 enabled（不能仅看到目录）；从 guest 的 `/proc/<pid>/maps` 查 `libhoudini.so`、ARM app `libc`（不是只用文件存在）。若只有 `/system/lib64/arm64/libc.so` 可加载，不代表包特定的 lib 全 OK。
5. 若仍退出，冻结一边：先用同样 --apk 负载而 **agnostic** 关闭 arm test (先重启无 APK 保留 60s)，再比较是否是 140s boot timeout/宿主 memory，绝不把新 logcat 无记录当原因。检查 `D:\crosvm-exp\smoke-*.log`、最新 `D:\EasyDroidData\reports\smoke-*.json`、`D:\EasyDroidData\instances\smoke-*\crosvm-logs\main_stderr.log` 的实际新时间戳，别与旧日志混淆。Win eventlog 可能有资源内存压力；我不会在这里推断上一条旧 UCrt error 是新崩溃同一原因。

## 6. NDK AppProcessPostInit 崩溃判断与备选

- 已复核 .so 的 `AppProcessPostInit` 所在 c93a0（BuildId `e2eff268cea3f0e8bcbe84e27cc70699` 的 dump 里 frame #02 为 +50/c93d2）：函数形如 `push rax; rdi=&mutex; store &mutex; mutex.lock; mov rsp,rdi; 设标志; mutex.unlock; notify_all; xor edi,edi; call pthread_exit@plt`。它并不传垃圾字符串给 pthread_exit；`lpthread_exit(0)` 的主线调用 A12 `__cxa_thread_finalize` 扫本线程 TLS dtor。SI_KERNEL code 128/fault 0 是 A12 Android 寄存器/TLS 执行状态上的失败线索，不能断言是 AVX/SIMD 或 Android 11 payload 字节错误，也不要乱改 .so 的 call/pthread_exit/栈/寄存器。
- 更可能：A11 relocation/linker callback / ART native bridge ABI 与 A12 解释环境接口或 translator 的 TLS 路径不匹配。作为修复必须用 Google **A12 对应 x86_64 native bridge runtime**（A12 system/vendor hw profile 配齐 arm64，libndk_translation/ART 的 introspection, binfmt and runner, proxies），且走 HAL/com C++ 新 ABI 的 golden maintest；否则宁可报告“NDK11 在 A12 post-init 0.2.3 不可靠，需换 A12。**不是从症状就能修复的 1/0 地址补丁**”。只 update proxies 不会修到 AppProcessPostInit。
- 备选 Houdini 有两种合法绪：`libhoudini.so` Selected ↔ x86 NDK main route that has the associated arm64 host；不要同时注册两套 binfmt（目前 system NDK rc ++ Houdini rc 并存）。若 Houdini 12.0 native bridge cpt payload 可用，还需它的 `libhoudini.so` matching WSA 12，vendor boilerplate/props matching xy 与 ARM only .so 测试；Houdini11 有什么 Hard038 尚未定位，不可凭空排序不存在 iface。

## 7. 最终交付（2026-12-27 10:47 补记，优先于前文“进行中”状态）

- **已校验、可作为实验输入的两份：** `D:\crosvm-exp\arm-bridge\system.img.ready` 与 `D:\crosvm-exp\arm-bridge\vendor.img.final-candidate`。同一 pair 另放 `D:\crosvm-exp\images-houdini-1280\orig-armbridge-v1\`（只新增的实验子目录）。`system.img.ready` SHA-256 `D635F9CA9A5B0A45E390111E3A9602F849F45C1E582C158A3D43A121141AEA83`（999,571,456 bytes）；`vendor.img.final-candidate` SHA-256 `1DDF15B2DAFDE7200E32A8ABF259602E06950A67A8DE1D668036931558F51A31`（108,761,088 bytes）。两份 `fsck.ext4 -fn` 通过：system `2888/3584 files ... 220518/244036 blocks`、vendor `697/704 files ... 26477/26553 blocks`。`orig-armbridge-v1` 只有这对 images，主智能体需建完整实验镜像集（补齐 kernel/ramdisk/userdata 等），并在停槽时使用。**live Houdini 目录的 `system.img` 与 `vendor.img` 原件未换。** `*.img.new` 是未通过完整校验的中间 scratch，请不要用。
- **v1 实际变更：** system `/system/etc/init/ndk_translation.rc` 和 `/system/etc/init/houdini.rc` 内容改非加载注释（避免旧的二属性 action 干扰）。两份原件 + system build.prop 实际存于 system `/var/armbridge/orig/`（新 inodes 88/89/90）。vendor `/build.prop` 包含五条 ro（见前）；新 vendor `/etc/init/armbridge/binfmt_misc.rc` 0644 含 mount binfmt_misc 和两条单属性 action。vendor 启用 ext4 `inline_data` 并用 inode 696（目录）697（rc）避免耗块；`e2fsck` 已通过。**vendor 内无 ext4 内旧 `/build.prop` 备份**；若要回滚 vendor 用外部精确原件备份，勿用未验证 scratch。不要再用旧 fs 工具/离线 debugfs 原地编辑已启用 inline_data 的 vendor；从验证过的整镜像复制后测。原生 Linux 常用内核读 ext4 inline_data 无碍，但具体 guest 内核若不支持该 ext4 特性可能导致挂载问题，这是实验风险；目前没 VM 验证。
- 日志：`fsck-system.log` 与 `fsck-vendor.log`（10:43:43 校验，含文件/块统计），`ready-system-edit.log` 与 `final-vendor-edit.log`；原始备份元信息在 `original-hashes.json`。出现过若干 debugfs 并发/无空闲 inode/无权限写失败；失败 scratch 从未取代已验证 pair。复建时优先直接复制已验证 ready 文件到**新实验目录**，不要覆盖原件；若自行运行脚本，需要重验返回码和总是保留已验证原始图。只验证静态配置和 ext4 一致性，未证明包已经可运行；未启动/停止任何 VM、未 kill 任何 crosvm、未改仓库源码、未 commit。

## 9. Lead 真机复核：Houdini 已被 Java 加载器调用，游戏在 Houdini 内部信号路径崩溃（11:08）

**更新：** lead 将验证过的 v1 配置外加启动优化写回 `images-houdini-1280`，本轮 smoke 16/16、boot 139 秒。本节只读分析 lead 的日志，不启动 VM、不改本轮 live 镜像；旧 §1–§7 中“尚无实际 bridge 调用证据”的判断已被本节证实结果取代。

### 9.1 日志能证实的范围

- `D:\EasyDroidData\instances\smoke-1798340742739\serial-logcat.log:3331–3391`：游戏进程 pid 2460、tid 2460 `com.zeptolab.ctr.ads` 在 11:08:40.962 出现 `exiting due to SIG_DFL handler for signal 11`、`Fatal signal 6 (SIGABRT)`。tombstone 记录时间 11:08:46、内部 Timestamp 11:08:41.230013634+0800，`exiting due to SIG_DFL handler for signal 11`是对**最终 abort**的说明，不是首次 SIGSEGV 的 fault addr。tombstone_12 的 #00/#01 是 libc abort、libsigchain `art::SignalChain::Handler`，#02 是 `__restore_rt`，接着是 Houdini 栈。
- 真正有用的调用链：`System.loadLibrary` ← `<clinit>` ← `Runtime.loadLibrary0` ← `JavaVMExt::LoadNativeLibrary` ← `libnativeloader.so` 的 `OpenNativeLibrary` / `OpenNativeLibraryInNamespace` / `NativeLoaderNamespace::Load(char const*)` ← `libhoudini.so` 三个帧（返回地址 **0x2fe566 / 0x30475c / 0x35db64**）。这是包加载 native `.so` 时实际进入 Houdini，而不是单凭属性存在就判断“Houdini ready”。
- 上述调用链**没有打印游戏请求的具体 .so 文件名**，也没有 fatal 前的 Houdini 自身 stderr、linker dlopen failed 或首次 SIGSEGV 故障地址。本轮 11:08:39–40 的 AppLovin/Facebook/Google Play Services 提示仅说明 SDK 初始化先于崩点；不能推断 native crash 来自这些 SDK。Lawnchair `TouchInteractionService.onConfigurationChanged` NPE 是并行的另一进程故障，不证明这轮游戏崩因。

### 9.2 Houdini 实际哪里有故障（用本轮同版 ELF 只读反汇编）

首次 `debugfs dump` 只返回 4,083,712 字节（ELF section table 在 7,924,952 字节处，dump 截短）；这 4,083,712 字节与资料中的原 `prebuilts/lib64/libhoudini.so` 对应段**逐字节差异为 0**。所以用原始完整 payload 的离线副本反汇编此轮 PC 有确定的数据基础，**没改 `.so`**。Build ID `9f86677b1d5808b438d9f01fa7ae57376e763099`，原 payload SHA-256 `894844A3751FFA2C68FECBCD254DAFA4C704A295D988A42852C62C1AA1FFDEB0`。可复核摘录：`D:\crosvm-exp\arm-bridge\houdini-crash-disasm.log`。

| Houdini 偏移 | 指令证据 | 意义 |
|---|---|---|
| 0x304743–0x304758 | 加载 Fatal 格式（`0x019%05x`、0x1d1）、调用 0x2fbf30，再调用同内部函数 0x2fe4f0；#04 返回 **0x30475c** | 日志的 #04 已经落在此 fatal 分支 |
| 0x2fe4f0–0x2fe566 | 先建 sigaltstack、设置 SIGSEGV/SIGILL/SIGBUS 的 sigaction；+0x2fe558 `movabs $0xdead0000,%rax`，+0x2fe567 `movb $0x61,(%rax)` | 这是故意写无效地址再次发信号触发默认处理，不是游戏 `dlopen` 的普通执行点，也不是 NativeLoaderNamespace 到游戏的正常返回帧 |
| 0x35db60–0x35db6d | 调用 0x303fd0，返回后测试 eax；非零置位 0x84a1e8 的桥内清理/致命标志 | 上游 #05 是 Lib nativeloader 调到的 native bridge、内部 0x303fd0 返回失败的状态路径；不能据“返回 0 vs 非零”认定某个游戏库的 CRC/加载器失败 |

因此画面是：**Java 加载器请求 native bridge → Houdini 内部 0x303fd0 返回错误状态 / 进入自身异常处理 → 故意 `0xdead0000` trap → Android 信号链最终 SIGABRT → tombstone**。#03–#05 是死亡处理路径的符号，不能把它们等同于首次异常发生的库或完整翻译失败根因。反汇编**已经证实 Houdini 被调用并进入其致命路径**，但没有锁定 `NativeLoaderNamespace::Load` 的 ABI 布局不兼容是原因；类似地，也不能把全部问题归为游戏 `.so` 缺失、targetSdk 或某个未经过测试的属性。

### 9.3 能否修、下一步应查什么

1. **目前没有证据支持只改 `targetSdk`、改 CPU abilist、加某个 `android.houdini.*`、拆 ld.config 或复制另一套库就能修复。** 这些只会改变请求路径或扩大变量。先取首次 fault 和实际请求的库名，保持单一因素，不改 live 镜像。若需一笔明确探针，用 Android 12 匹配的 Houdini12/配套 runtime（或 A12 的同版 NDK native bridge+runtime）仅换 bridge 跑相同 APK；这是下一步验证方案，不是已证实成功。若连独立 ARM64 ELF 都失败，可更直接判定此 WSA 11 Houdini 和 A12 guest 该放行路径不兼容，再优先 A12 版 bridge；但本次仅证明 APK 在 `loadLibrary0` 路径触发它，不能复查其内部状态或证明所有 Houdini11 翻译都不可用。
2. **让 lead 在现有单槽抓完整证据**：新一次 SDK 初始化无误后，`monkey` 启动前保持 `logcat -b crash,all` 与 crosvm 的 `main_stderr.log` 留档，重启后以 `adb shell ls -lt /data/tombstones | head` 确认对应编号，取**完整 tombstone**（含 first fault 的 `fault addr`、`si_code`、寄存器、`Cause`），并查 fatal 前 200 行 Houdini 专用 `nbitf`/native_bridge 日志。若只有这次已结束的卷，主智能体可 ADB 取 tombstone_12；本轮只读可查的原始 userdata 经 debugfs 无法稳定打开（bitmap checksum），**没有**从已停数据硬扒 `/data/tombstones`，也不应启动另一 VM 专门提取。
3. 取证时还要对照 p2460 存活时 `/proc/2460/maps` 是否含 `/system/lib64/libhoudini.so` 和 `/system/lib64/arm64/libc.so`，以及新的日志 tag `nbitf`；只查 `libhoudini` 会漏掉桥内部报错。若再次在 `0xdead0000` 的同类 trap 结束，要保留日志中的前一个异常，而不能把 `SI_QUEUE`/SIGABRT 的 0xdead 二次 trap 当成首次根因。下轮最小命令保存在 `D:\crosvm-exp\arm-bridge\crash11\next-probes.txt`，只由 lead 执行。
4. **NDK 备选** 仍见 §6：新桥若换 NDK，要使用 Android 12 的 `libndk_translation.so` + `libndk_translation_program_runner*` + 匹配 arm64 bootstrap/APP post-init ABI；不把这里 Houdini 的 signal 栈与 NDK 的 `AppProcessPostInit → pthread_exit` 错当同一崩溃。本侧未修改镜像、未跑 VM、未 commit，未称当前 APK 可运行。

证据副本：`D:\crosvm-exp\arm-bridge\crash11\libhoudini-live.so` 是实际的截短 dump（不要加载）；`libhoudini-from-payload.so` 是原 payload 完整 ELF 的取证副本；`disasm-evidence.ps1` 校验前缀后用 `llvm-objdump` 输出。新核验外未动源码。
## 10. 辅助文件索引

- `D:\crosvm-exp\arm-bridge\binfmt_misc.rc`：新增 rc 文本（安全全 property 规则）。
- `D:\crosvm-exp\arm-bridge\apply-houdini-candidate.sh`：构建/测定或不测用的离线脚本，默认 `copy` 模式；`inplace` 必须主智能体批准并优先对候选确认、VM 已停。旧 `apply-houdini.sh` 为早期草案仅供参考，**不要执行草案**。
- `audit1.sh/.log`、`audit2.sh/.log`、`audit3.sh/.log`：debugfs 属性、rc、权限与 ld 配置 hash 证据。`elf-audit.log`：ELF/disasm 截取。`original-hashes.json`：备份时 meta；`fsck-system.log/fsck-vendor.log`：候选完整复制后的 ext4 只读校验。
- `ramdisk_init_read.py`：早期未成功的手写 decoder，**不准确不要使用**，以 ledgers 为准；`backup-images.ps1` 为全哈希慢作业已 kill，`backup-fast.ps1` 生成并验证上述备份。
- 仅对 baseline 的候选回滚：停 VM，从两个 `*.bak-armbridge-20261227` 还原 system/vendor，回滚仅补丁而不还原全部后续其它任务更新。ext4 内部恢复原 rc：以 `/var/armbridge/orig/ndk_translation.rc` 和 `/var/armbridge/orig/houdini.rc` debugfs dump 出 host 后替换；vendor `/build.prop` 无 ext4 内 backup（v1 用 inline_data 省 inode），从外部备份原件 vendor 镜像回滚，或从 `orig` 原件比对恢复；新 `/etc/init/armbridge/` 不能只 rm 旧版脚本猜用，直接还原已校验 object。任何新放 live 的替换不改 `original-hashes.json`。