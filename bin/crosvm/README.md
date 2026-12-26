# bin/crosvm

Staging folder for the crosvm runtime that the EasyDroid installer bundles.
The binaries are produced locally (crosvm + gfxstream builds) and are **not**
committed — only this README is (`/bin/crosvm/*` is ignored).

Expected layout (copied to `$INSTDIR\crosvm\` by the NSIS installer, where
`easydroid-core`'s `crosvm_binary()` finds `<exe dir>\crosvm\crosvm.exe`):

    bin/crosvm/
      crosvm.exe                viewport build + win_audio 48 kHz (PERIOD_COUNT=2)
      gfxstream_backend.dll     gfxstream host, ASG ring + blit fixes
      libslirp-0.dll
      r8Brain.dll
      ucrtbased.dll             debug CRT (crosvm is a debug build)
      vcruntime140d.dll
      angle27045_vk/
        libEGL.dll
        libGLESv2.dll
        vulkan-1.dll
        d3dcompiler_47.dll

Hashes of the current staging (2026-12-27):

- `crosvm.exe` — `ea64c0a38c80d9a51b313fa72de724f57a1206759e948340bb774b7a3783950b`
  (from `D:\crosvm-exp\lead4\crosvm-lat.exe`, the build the 48 kHz runs used)
- `gfxstream_backend.dll` — `e19a512aad6cbcf9e3ebffc608c0083c3869c968611c720ee6592998a1ce6294`

The AOSP image set is **not** bundled in the installer: it is downloaded from
the windyaosp mirror during installation (see
`docs/installer-design-20261227.md`).
