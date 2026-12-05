# EasyDroid x86_64 device tree (AOSP 12)

Copied into an AOSP 12 checkout as `device/easydroid/easydroid_x86_64` by
`scripts/aosp12-build.sh`. Read
[`docs/aosp12-build.md`](../../../../docs/aosp12-build.md) first; this file only
covers the tree's own layout.

## Files

| Path | Purpose |
| --- | --- |
| `AndroidProducts.mk` | registers the product; `lunch easydroid_x86_64-userdebug` |
| `easydroid_x86_64.mk` | the product: inheritance order, removals, Launcher, branding |
| `BoardConfig.mk` | board: goldfish ARM-on-x86 base, native bridge ABI, AVB off, fs_config, sepolicy |
| `config.fs` | modes for the copied blobs (`PRODUCT_COPY_FILES` loses them) |
| `nativebridge/nativebridge.mk` | translator properties and the generated copy list |
| `nativebridge/copy_files_<bridge>.mk` | **generated**; one file per bridge |
| `nativebridge/<bridge>/sepolicy/` | **generated**; `/system`-targeted policy |
| `lawnchair/Android.bp` | `android_app_import` for Lawnchair + the allowlist module |
| `lawnchair/privapp-permissions-lawnchair.xml` | the signature/privileged permissions Lawnchair needs |
| `branding/` | **generated**; `bootanimation.zip`, `default_wallpaper.png` |
| `prebuilts/` | **generated**; translator payload and `Lawnchair.apk` |

Generated paths are gitignored. `scripts/easydroid_aosp.py prepare` creates them
and `scripts/ci_validate.py` checks them.

## Why the pieces are where they are

**Board, not product, for the bridge.** `BoardConfig.mk` inherits
`device/generic/goldfish/emulator64_x86_64_arm64`. That board is the one AOSP
uses for its own ARM-on-x86 images, so it already declares the
`TARGET_NATIVE_BRIDGE_*` variables; declaring them here again would fight it.
`BOARD_SEPOLICY_DIRS` must be appended from the board file as well: AOSP reads
product makefiles first and `BoardConfig.mk` afterwards, so an append in a
product file is discarded.

**`/system`, not `/vendor`.** The native bridge is loaded from the per-ISA search
paths `/system/lib64/arm64` and `/system/lib/arm`. The archives under
`nb_research/` install to `/vendor` because Android-x86 does that; the extraction
step rewrites their `/vendor` references to `/system` and the generated policy
follows.

**Lawnchair privileged.** It ships the QuickStep service and recents activity
that AOSP normally gets from `Launcher3QuickStep`, which this product removes.
Those need `STATUS_BAR` / `MANAGE_ACTIVITY_TASKS` / `READ_FRAME_BUFFER`.

**One source patch.** `PACKAGE_RECENTS` is resolved through
`com.android.internal.R.string.config_recentsComponentName`, which AOSP points at
`com.android.launcher3`, and no `<overlayable>` exists for framework resources in
AOSP 12 — so the launcher swap needs `patches/easydroid-launcher.json`, applied by
the build script. The allowlist alone is not sufficient.

## Adding an app

```make
PRODUCT_PACKAGES += SomeApp
```

in `easydroid_x86_64.mk`, below the existing blocks. If the app is a prebuilt
APK, model it on `lawnchair/Android.bp`; if it needs signature permissions, add a
`privapp-permissions-*.xml` next to it and list it in `required:`.

## Removing an app

Add the module name to the `filter-out` block. Only remove modules nothing else
links against: removing a library that a retained app depends on fails at link
time, hours in. If a removed app was a `required:` dependency of something kept,
remove the dependent module too, and check `ci_validate.py` still passes.
