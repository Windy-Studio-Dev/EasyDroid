# 2026-12-27 镜像修复：ndk_translation 补齐 + libhoudini 变体

这些是 `<data>` 之外的镜像工作记录（镜像不进 git，只记命令与结果）。

## 1. libndk_translation 镜像：原来只装了一半

`D:\crosvm-exp\images-mini160\system.img` 在 12-13 就已经带有 `ro.dalvik.vm.native.bridge=libndk_translation.so`
（vendor build.prop 也写了），并且 `/system/lib64/libndk_translation.so` 和
`/system/lib64/arm64/*`、`/system/bin/ndk_translation_program_runner_binfmt_misc*`、
`/system/etc/init/ndk_translation.rc`、`/system/etc/binfmt_misc/*` 都在。
但 **`/system/lib64` 的 23 个 `libndk_translation_proxy_*.so` + `libndk_translation_exec_region.so`
一个都没有**（`/system/lib` 的 23 个同样缺）。

第一次尝试跑 ARM app 的 logcat：

```
F ndk_translation: Couldn't load "/system/lib64/libndk_translation_exec_region.so": dlopen failed: ...
```

**修法**：从 `nb_research/ndk/.../prebuilts` 把缺的 46 个文件用 `debugfs write` 写进
`/system/lib64`（23）和 `/system/lib`（23），`set_inode_field ... mode 0100644`。
备份：`system.img.bak-before-ndk-20261227`（改前）。改后 sha256 前缀 `F9A492ACDA71E7939B7B`。
（system.img 与 lead4 三个 image 目录是 hardlink，同一次修改对它们一起生效。）

之后：`getprop ro.dalvik.vm.native.bridge=libndk_translation.so`，
`libndk_translation_exec_region.so` 可加载。但 ARM app（割绳子）仍崩：

```
#00 __cxa_thread_finalize+83 /apex/.../libc.so
#01 pthread_exit+19
#02 ndk_translation::AppProcessPostInit()+50 /system/lib64/libndk_translation.so
signal 11 SIGSEGV code 128 SI_KERNEL fault addr 0x0
#03 <anonymous> (native bridge 的线程入口)
```

同时草坪 `TouchInteractionService.onConfigurationChanged` NPE（config 在 land↔port 间抖动）。
**还没修**（下一步）。

## 2. libhoudini 变体：`D:\crosvm-exp\images-houdini-1280\`

用户要 「不止 ndk，还需要 libhoudini 版本」。新目录 = images-mini160 的 hardlink 拷贝
（userdata、product 等共享），只独立了 `system.img`（用 ndk 修复前的备份）与 `vendor.img`。

1. `vendor.img` 的 `/build.prop`：`ro.dalvik.vm.native.bridge=libndk_translation.so` → `libhoudini.so`。
2. `system.img` 写入 `nb_research/houdini/vendor_intel_proprietary_houdini-81f2.../prebuilts`：
   - `lib64/libhoudini.so` → `/system/lib64/libhoudini.so`；`lib64/arm64/*`（279）→ `/system/lib64/arm64/`
   - `lib/libhoudini.so` → `/system/lib/libhoudini.so`；`lib/arm/*`（281）→ `/system/lib/arm/`
   - `bin/houdini`、`bin/houdini64` → `/system/bin/`（0755）
   - `bin/arm/linker` → `/system/bin/arm/linker`、`bin/arm64/linker64` → `/system/bin/arm64/linker64`
   - `etc/init/houdini.rc` → `/system/etc/init/houdini.rc`（**把 rc 里的
     `/vendor/etc/binfmt_misc` 改成 `/system/etc/binfmt_misc`**）
   - `etc/binfmt_misc/*` → `/system/etc/binfmt_misc/`
3. 结果：`easydroid-smoke` 14/14 通过（boot 148s、`native_bridge_ready` 通过）。

选变体：`EASYDROID_CROSVM_IMAGES=D:\crosvm-exp\images-houdini-1280`
（默认仍然是 `D:\crosvm-exp\images-mini160`）。
