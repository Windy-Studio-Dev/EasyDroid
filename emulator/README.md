# Android Emulator (QEMU)

EasyDroid uses Google's Android Emulator package as the runtime, because
upstream QEMU's WHPX support cannot boot AOSP/LineageOS system images.

## Why not upstream QEMU

Tested on Windows 11 / WHPX 10.0.26100 with the AOSP x86_64 API 35 image:

| Configuration | Result |
| --- | --- |
| Upstream QEMU 9.1.3 + WHPX, 4 vCPU | `Unexpected VP exit code 4` |
| Upstream QEMU 9.1.3 + WHPX, 1 vCPU | same |
| Upstream QEMU 9.1.3 + WHPX, MSI disabled | same |
| Upstream QEMU 9.1.3 + WHPX, `qemu64` CPU | same |
| Upstream QEMU 9.1.3 + TCG | boots |
| **Android Emulator QEMU + WHPX** | **WHPX reported usable** |

The MSI injection failure `MSI (0, 0) ... vector: 0, lost (c0350005)` happens
before any device is initialised, so it is not a device or CPU-model problem.

## What is used

The emulator package from Google's SDK repository:

```text
https://dl.google.com/android/repository/emulator-windows_x64-16982698.zip
```

Pinned in `components.json` with SHA-256
`bbcf2c400eef89950b947069cc006e421b1e9188c2a9f72e798ed9cba000f9e8`
(451,667,809 bytes, SHA-1 `7c3653178d1c61e073b2c245ece357eda7dd4a03`,
matching Google's `repository2-3.xml`).

## Which binary is launched

The package contains two programs with **different option languages**:

| Binary | Accepts | Needs an AVD? |
| --- | --- | --- |
| `emulator.exe` (launcher) | `-avd`, `-accel on\|off\|auto`, `-gpu`, ... | **Yes**, plus a valid SDK root |
| `qemu/windows-x86_64/qemu-system-x86_64-headless.exe` | the launcher's options *plus* QEMU's | No, with `-data` |

**EasyDroid runs the launcher**, from `<data>/sdk/emulator/emulator.exe`.

### Why not the raw QEMU (this cost the most debugging time)

Invoking the package's QEMU directly produces a cascade of modal dialogs:

```text
qemu-system-x86_64-headless.exe - 系统错误
由于找不到 libandroid-emu-metrics.dll，无法继续执行代码。
```

followed by the same for `libglib2_windows_msvc-x86_64.dll`, `liblibprotobuf.dll`,
and so on. The cause is not a missing file — those DLLs exist in the package
root and in `lib64` — but that Windows resolves a DLL from the *executable's own
directory* before `PATH`, and QEMU lives in `qemu/<triple>/` while the libraries
are one level up.

Copying DLLs beside QEMU or beside the app's exe does **not** fix this. The two
copies in the package (`<root>` and `lib64`) are **different builds** of the same
DLLs, so mixing them creates version conflicts instead of resolving anything.

The launcher exists precisely to own this resolution, so the fix is to run it.
It requires:

- a valid **SDK root**: `platform-tools/` beside `emulator/`, else
  *"Cannot find valid sdk root path"*;
- a **system image** under `system-images/android-35/default/x86_64/`, else
  *"Broken AVD system path"*;
- an **AVD** whose `config.ini` has `image.sysdir.1=system-images\...\`, else
  *"You did not provide the name of an Android Virtual Device"*;
- `ramdisk.img` (AOSP images ship it as `initrd.img`, so it is copied);
- ~7 GiB free on the AVD's volume, else *"Not enough space to create userdata
  partition"*.

`AppPaths::ensure_sdk` and `AppPaths::ensure_avd` build that layout under
`<data>/sdk` and `<data>/avd`, and `LaunchSpec::env` sets `ANDROID_SDK_ROOT`,
`ANDROID_HOME` and `ANDROID_AVD_HOME` on the child. Set `EASYDROID_AVD_HOME` to
move the AVD (and its userdata image) to a roomier disk.

Verified working argument set (emulator 37.4.2.0):

```text
emulator.exe -avd EasyDroid -no-window -no-audio -no-snapshot
             -accel on -gpu swiftshader_indirect
```

Other facts worth knowing:

- `-accel` takes `on` / `off` / `auto`, **not** `whpx`.
- `-machine`, `-smp`, `-m` and `-display` are **rejected** by the launcher.
- The guest registers with adb as **`emulator-5554`**, not `127.0.0.1:5555`.
- Upstream QEMU (a plain `qemu-system-x86_64.exe`) cannot boot these images
  under WHPX at all — see the table above.

## License

The Android Emulator is distributed by Google under GPL-2.0 (it is a QEMU
derivative) plus its own terms. It is **not** bundled with EasyDroid: the app
downloads it from Google at the user's request, exactly like the system images.
See [`../LICENSES/SOURCE-OFFER.txt`](../LICENSES/SOURCE-OFFER.txt) for how the
corresponding source is obtained.

SPDX-License-Identifier: GPL-2.0-or-later
