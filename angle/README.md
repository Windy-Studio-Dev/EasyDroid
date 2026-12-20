# ANGLE renderer

EasyDroid uses [ANGLE](https://github.com/google/angle) to provide OpenGL ES on
top of Direct3D 11. QEMU links ANGLE's EGL/GLES libraries and exposes GLES to
the guest; the WebView2 runtime used by the Tauri UI is unrelated.

ANGLE is **not vendored** in this repository and is built separately. It is
distributed under a BSD-3-Clause-style license plus third-party notices; carry
those notices with any binary distribution.

## Why ANGLE

- GLES-over-D3D11 works on a wide range of Windows GPUs and RDP/VM setups where
  a native OpenGL driver is absent or unreliable.
- It gives QEMU a portable EGL/GLES implementation that can be pinned and
  updated independently of the host driver.
- D3D11 debug layers and ANGLE's validation help diagnose graphics failures.

## Build outline (Windows x64)

Prerequisites: Windows 10/11, Visual Studio 2022 with C++ and Windows SDK,
Python 3, depot_tools, GN/Ninja.

```powershell
# from a depot_tools-enabled shell
fetch angle
cd angle
gn gen out/Release --args="is_debug=false is_component_build=true angle_enable_d3d11=true angle_enable_vulkan=false target_cpu=\"x64\""
ninja -C out/Release
```

Outputs include `libEGL.dll`, `libGLESv2.dll`, and their import libraries in
`out/Release`. Create a small `angle-dist/` staging tree:

```text
angle-dist/
  include/EGL/*.h
  include/GLES2/*.h
  include/GLES3/*.h
  include/KHR/*.h
  lib/            libEGL.dll.a, libGLESv2.dll.a (MinGW import libs)
  bin/            libEGL.dll, libGLESv2.dll, d3dcompiler_47.dll? (system-provided)
```

QEMU's MinGW build consumes `-I angle-dist/include` and
`-L angle-dist/lib`. Copy the DLLs next to `qemu-system-x86_64.exe` at runtime
(the app does not load ANGLE itself).

## Integration notes

- QEMU's `-display sdl,gl=es` asks SDL to create a GLES context; ANGLE must be
  selected as the EGL implementation on the loader path. Confirm with the QEMU
  log and a simple guest GLES app.
- ANGLE builds can be component or static; component builds are easier to swap
  during bring-up.
- Keep ANGLE and QEMU versions pinned together in release notes.
- If Vulkan is enabled in ANGLE for other projects, do not assume it is used by
  EasyDroid; the supported backend here is D3D11.
- ANGLE is built with MSVC. QEMU is built with MinGW; the ABI boundary is C
  (EGL/GLES), so matching import libraries matters more than the compiler.

## Troubleshooting

- `eglGetDisplay failed` – DLL search path/bitness mismatch; place x64 DLLs next
  to the QEMU binary and confirm no 32-bit copies shadow them.
- `EGL_BAD_ALLOC` under memory pressure – this is a graphics resource failure;
  the report analyzer classifies it as ANGLE and suggests a lower resolution.
- Black screen but ADB works – guest GLES/gralloc path, not the host ANGLE
  context; check the serial/QEMU logs before blaming ANGLE.

SPDX-License-Identifier: GPL-3.0-or-later (this document); ANGLE itself keeps its own
license.