# Third-party notices

EasyDroid bundles or launches several third-party components. This file lists
what is included in a distributed build, under which license, and where to get
the corresponding source.

## QEMU — GPL-2.0-or-later

Included in the distribution as `qemu-system-x86_64.exe`.

- License text: [`GPL-2.0.txt`](GPL-2.0.txt), [`LGPL-2.1.txt`](LGPL-2.1.txt)
- Corresponding source and written offer: [`SOURCE-OFFER.txt`](SOURCE-OFFER.txt)
- Upstream: <https://www.qemu.org/>

QEMU's binary is a GPL work. Distributing it obliges the distributor to supply
the corresponding source. If you redistribute EasyDroid together with this
binary, you must pass on that same source or offer.

## ANGLE — BSD-3-Clause-style

Included as `libEGL.dll` and `libGLESv2.dll`.

- License text: [`ANGLE-BSD.txt`](ANGLE-BSD.txt)
- Copyright 2018 The ANGLE Project Authors. All rights reserved.
- Upstream: <https://chromium.googlesource.com/angle/angle>

The BSD-style license requires retaining the copyright notice, the list of
conditions, and the disclaimer in binary redistributions. That is what this file
and `ANGLE-BSD.txt` do.

ANGLE's build statically links additional third-party code (abseil, SPIRV-Tools,
zlib, and others) whose notices are recorded in the ANGLE source tree under
`third_party/`. Those components are redistributed inside the ANGLE DLLs.

## SDL2 / SDL3 — zlib license

Included as `SDL2.dll` and `SDL3.dll` (QEMU dependencies).

- zlib-style license: free use, modification and redistribution, provided the
  origin is not misrepresented and altered versions are marked.
- Upstream: <https://www.libsdl.org/>

## MinGW-w64 runtime and GLib stack — permissive

Included because the QEMU build links them:

| File | Component | License |
| --- | --- | --- |
| `libglib-2.0-0.dll`, `libgio-2.0-0.dll`, `libgobject-2.0-0.dll`, `libgmodule-2.0-0.dll` | GLib | LGPL-2.1-or-later |
| `libpixman-1-0.dll` | pixman | MIT |
| `libepoxy-0.dll` | libepoxy | MIT |
| `libpng16-16.dll`, `zlib1.dll`, `libz-1.dll` | libpng / zlib | libpng / zlib |
| `libjpeg-8.dll` | libjpeg-turbo | BSD-style |
| `libbz2-1.dll` | bzip2 | BSD-style |
| `libzstd.dll` | Zstandard | BSD-3-Clause |
| `libpcre2-8-0.dll` | PCRE2 | BSD-3-Clause |
| `libintl-8.dll`, `libiconv-2.dll` | gettext / libiconv | LGPL |
| `libffi-8.dll` | libffi | MIT |
| `libncursesw6.dll` | ncursesw | X11-style |
| `libwinpthread-1.dll` | mingw-w64 winpthreads | MIT / public domain |

For LGPL libraries distributed as separate DLLs, the source is available from
the MSYS2 MINGW-packages project: <https://github.com/msys2/MINGW-packages>

## Microsoft Visual C++ runtime — redistributable

`msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`,
`msvcp140_atomic_wait.dll`, `vccorlib140.dll` are redistributed under the
Microsoft Visual Studio redistributable terms.

## D3DCompiler — redistributable

`d3dcompiler_47.dll` ships with Windows SDK redistributables.

## LineageOS / AOSP images — not included

Images are not distributed with EasyDroid. They are installed separately by the
user and keep their own licenses (mostly Apache-2.0, plus non-redistributable
device blobs).

## libhoudini / libndk — not included

These are proprietary Intel / Google binaries. EasyDroid never bundles them.
They are installed only from a verified archive supplied through the component
manifest, at the user's request, and remain under their providers' licenses.

## DigitalisX64 / Berberis — not included

Digitalis is an Apache-2.0 ARM64-to-x86_64 translation layer. Its prebuilt
bundle is fetched from the upstream release when building a Flounder image or
when invoking `easydroid-image-patcher --layer digitalis`. EasyDroid does not
commit the binaries; redistributed images must keep the bundle's `LICENSE` and
`NOTICE`.
