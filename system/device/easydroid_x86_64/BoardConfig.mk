#
# Copyright (C) 2026 EasyDroid contributors
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# Reuse the AOSP goldfish x86_64 board (kernel, fstab, ramdisk, partition
# layout). The product layer above replaces the SDK product with a small
# LineageOS mini phone product.
include device/generic/goldfish/board/emu64x/BoardConfig.mk

# Keep the image small and deterministic for the emulator.
TARGET_NO_BOOTLOADER := true
BOARD_AVB_ENABLE := false

# Emulator runtime properties live in the device tree.
TARGET_SYSTEM_PROP := device/easydroid/easydroid_x86_64/system.prop

# 6 GiB dynamic super partition, 2 GiB writable userdata.
BOARD_SUPER_PARTITION_SIZE := 6442450944
BOARD_EMULATOR_DYNAMIC_PARTITIONS_SIZE := 6434062336
BOARD_USERDATAIMAGE_PARTITION_SIZE := 2147483648
TARGET_USERIMAGES_USE_EXT4 := true