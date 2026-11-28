# LineageOS system images

EasyDroid boots a LineageOS-based x86_64 guest. Images are build artifacts:
they are **not** committed to this repository, and neither are vendor blobs of
unclear provenance.

## Status

🚧 The device tree and boot protocol are not final. The desktop launcher
expects this layout in the images directory:

```text
system.img      required
vendor.img      optional but expected for modern LineageOS
userdata.img    optional; created by the image pipeline if absent
kernel          optional direct-kernel boot
initrd.img      optional with kernel
```

See [`docs/architecture.md`](../docs/architecture.md) for the QEMU argv and
[`docs/roadmap.md`](../docs/roadmap.md) for the boot work remaining.

## Build approach

LineageOS builds need a full source tree (hundreds of GB with ccache) and a
device tree that describes the emulator target: partitions, kernel, init,
graphics (virtio-gpu/gfxstream), SELinux policy, and the native-bridge hooks
for the optional translation layer.

1. Install the LineageOS build prerequisites and `repo`.
2. `repo init -u https://github.com/LineageOS/android.git -b lineage-23.2`
   (pin the branch in CI).
3. Copy `system/device/easydroid_x86_64` into the checkout as
   `device/easydroid/easydroid_x86_64` (the CI workflow does this). The tree is
   a thin wrapper around the AOSP goldfish board plus the LineageOS mini phone
   product; it removes optional apps and limits locales.
4. `source build/envsetup.sh && breakfast easydroid_x86_64 && m -j`.
5. Collect `system.img`, `vendor.img`, `userdata.img`, `kernel`, `initrd.img`
   from the out tree into the app's images directory.

The CI workflow (`.github/workflows/lineageos.yml`) is manual and refuses to
run until `system/device/easydroid_x86_64/BoardConfig.mk` exists, rather than
pretending to build. It also requires a runner with roughly 250 GB free disk;
GitHub-hosted `ubuntu-latest` is not sufficient for a full sync/build.

## Licensing

LineageOS is mostly Apache-2.0 with per-project exceptions. Vendor blobs and
Google apps are not redistributable and are not included. Anyone distributing
images is responsible for the notices and source availability of the projects
involved. See [`docs/licensing.md`](../docs/licensing.md).

## Translation layer

Do not bake proprietary libhoudini/libndk into a published image. Inject them
in a user-specific workspace copy (the installer payload), then apply the
compatibility properties/init files from `patches/`. Keep the image free of
translator binaries when sharing it.

SPDX-License-Identifier: MIT