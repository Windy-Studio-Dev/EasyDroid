# EasyDroid x86_64 device tree

This is the LineageOS device tree for the EasyDroid emulator image.

## Base and trimming

- Hardware/board: AOSP `device/generic/goldfish/board/emu64x` (emulator kernel,
  fstab, ramdisk and dynamic partitions).
- Product: AOSP `sdk_phone64_x86_64` plus LineageOS
  `vendor/lineage/config/common_mini_phone.mk`.
- `common_mini_phone` is the smallest official LineageOS phone configuration.
  The product also filters out Gallery, Email, Calendar, browser, wallpaper,
  theme picker and wallet apps that are not needed for the emulator.
- `PRODUCT_LOCALES` is limited to `en_US,zh_CN`.
- The writable data partition is 2 GiB; the dynamic super partition is 6 GiB.

## Build

The CI workflow copies this directory to
`device/easydroid/easydroid_x86_64` inside the LineageOS checkout, then builds:

```bash
source build/envsetup.sh
breakfast easydroid_x86_64
m -j"$(nproc)"
```

Outputs land in `out/target/product/easydroid_x86_64/`.

## Status / caveat

The board is the goldfish/ranchu emulator board. The stock QEMU build in this
repository does not yet expose the goldfish devices expected by that board;
booting this image on EasyDroid's QEMU requires the QEMU-side emulator/ANGLE
work tracked in [`qemu/README.md`](../../../qemu/README.md). The device tree is
intentionally small so the image can be iterated on independently of the host
emulator.

## Licensing

Original device-tree files are Apache-2.0. The inherited AOSP and LineageOS
projects keep their own licenses and notices.