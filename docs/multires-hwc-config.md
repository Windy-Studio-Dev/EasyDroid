# Multi-resolution: guest HWC config is a vendor property

> **Superseded 2026-12-26 evening.** This describes the earlier per-resolution
> private `vendor.img` rewrite. The current path is
> `androidboot.easydisplay=0,W,H,dpi,dpi` → the vendor early-init hook
> `setprop hwservicemanager.external.displays ${ro.boot.easydisplay}`.
> `scripts/run-crosvm-*.ps1`, `run-crosvm-multires.ps1` and
> `verify-crosvm-multires.ps1` are obsolete (they copy a private vendor image
> and launch an old debug crosvm); do not use them. See
> `D:\crosvm-exp\multires-audit.md` for the current audit.

Status 2026-12-26. Private-image experiment only; shared images untouched.

## Root cause

crosvm `--gpu displays=[[mode=windowed[W,H]]]` drives:

- `GpuParameters.display_params` -> virtio-gpu scanout size, EDID, and the
  gfxstream host window (window_manager.rs).
- `--input multi-touch[width=W,height=H]` touch range.

It does **not** choose the Android HWC display config. In the shipped vendor
image, `ro.hardware.hwc=guest` selects `GuestComposer`. Disassembly of
`vendor/lib64/hw/hwcomposer.ranchu.so` shows:

1. `GuestComposer::createDisplays` reads `ro.hardware.hwc` and compares with
   `"guest"`.
2. On the guest branch it calls `getDisplayConfigsFromSystemProp`, which reads
   `hwservicemanager.external.displays`.
3. That value is split on `,` and consumed in groups of 5 ints
   (`displayId,width,height,dpiX/refresh...,dpiY`): the log shows
   `EASYDROID GC:createDisplay id=0 1280x720 dpi=160/160 rate=160` from
   `vendor/build.prop`:

   ```
   hwservicemanager.external.displays=0,1280,720,160,160
   ```

Hence `--gpu displays=[1600,900]` still reported HWC
`getDisplayAttribute field=1/2 = 1280/720`. `wm size 1600x900` only changes
SurfaceFlinger's logical size while HWC stays 1280x720; that mismatch is the
likely trigger of the prior gfxstream heap-corruption runs. Do not use `wm size`.

## Fix used here (guest, private image)

Rewrite the width/height ints of that property in a **private copy** of
`vendor.img`, then boot with matching `--gpu displays` and multi-touch size.
No `wm size`. Nothing else changes.

`scripts/run-crosvm-multires.ps1`:

- copies `vendor.img` + `userdata.img` to
  `D:\crosvm-exp\private-multires-WxH\images`;
- patches the 5-int property in place (same string length, ext4 stays valid);
- reads system/product/system_ext/kernel/ramfs read-only from
  `D:\crosvm-exp\images-mini160` / `mini-init-ramfs.img`;
- runs crosvm with `--gpu displays=[[mode=windowed[W,H],...]]` and
  `multi-touch[width=W,height=H]`.

Wrappers: `run-crosvm-1280.ps1`, `run-crosvm-1600.ps1`, `run-crosvm-1024.ps1`
(add `-HwVulkan` for the 3072 hardware-Vulkan baseline). Optional `-Density`
rewrites `ro.sf.lcd_density=320` in the same private vendor copy (3-digit dpi).

## Host window scaling

`D:\crosvm-src\gpu_display\src\gpu_display_win\virtual_display_manager.rs` and
`window_manager.rs` now default to:

- aspect-correct, centered letterbox/pillarbox projection + pointer transform;
- outer-window sizing from client-area padding so a 1280x720/1600x900 guest
  gets an exact client area when it fits.

Both can still be turned off for bisecting with
`EASYDROID_SCALE_LETTERBOX=0` and `EASYDROID_SCALE_CLIENT_FIT=0`.
`cargo test -p gpu_display --lib virtual_display_manager` -> 5 passed.

## Verification (after a boot reaches SurfaceFlinger)

```powershell
pwsh -File D:\easydroid\scripts\run-crosvm-1600.ps1 -HwVulkan
pwsh -File D:\easydroid\scripts\verify-crosvm-multires.ps1 -Width 1600 -Height 900
```

Look in `D:\crosvm-exp\private-multires-1600x900\logs\hvc1.log` for:

```
RanchuHwc: EASYDROID GC:createDisplays got 1 displayConfigs
RanchuHwc: EASYDROID GC:createDisplay id=0 1600x900 dpi=160/160 rate=160
RanchuHwc: EASYDROID getDisplayAttribute field=1 cfg=0 err=0 value=1600
RanchuHwc: EASYDROID getDisplayAttribute field=2 cfg=0 err=0 value=900
```

and confirm no `Fatal signal 11` / `BOOT TIMEOUT`. If adb is reachable later,
`adb shell wm size` must stay unset (physical = 1600x900) and
`adb shell dumpsys display` should show the 1600x900 config; do not run
`wm size` to force it.
