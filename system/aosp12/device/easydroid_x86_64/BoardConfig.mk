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

# EasyDroid x86_64 emulator board.
#
# It inherits the goldfish board AOSP itself uses for ARM-on-x86 emulator
# images (`emulator64_x86_64_arm64`): that board already declares the native
# bridge toolchain variables, which is exactly what libhoudini / libndk need.
# Everything below only narrows or re-points what that board already set.

include device/generic/goldfish/emulator64_x86_64_arm64/BoardConfig.mk

TARGET_CPU_ABI := x86_64
TARGET_ARCH := x86_64
TARGET_ARCH_VARIANT := x86_64
TARGET_2ND_ARCH_VARIANT := x86_64

# --- ARM native bridge ------------------------------------------------------
#
# These variables declare the *native bridge* architecture. They make
# build/make/core/board_config.mk append the ARM ABIs to
# ro.product.cpu.abilist* and tell system/linkerconfig which per-ISA
# subdirectories (/vendor/lib64/arm64) exist.
#
# The translator binaries themselves are prebuilt blobs copied in by
# nativebridge/nativebridge.mk, which scripts/easydroid_aosp.py generates from
# EasyDroid's nb_research archives.
TARGET_NATIVE_BRIDGE_ARCH := arm64
TARGET_NATIVE_BRIDGE_ARCH_VARIANT := armv8-a
TARGET_NATIVE_BRIDGE_CPU_VARIANT := generic
TARGET_NATIVE_BRIDGE_ABI := arm64-v8a

# 32-bit ARM apps (armeabi-v7a) need a 32-bit secondary *guest* architecture,
# which builds every native module twice. Off by default; see
# docs/aosp12-build.md for when it is worth the extra hours.
ifeq ($(EASYDROID_ENABLE_32BIT_ARM),true)
TARGET_2ND_ARCH := x86
TARGET_2ND_ARCH_VARIANT := x86_64
TARGET_2ND_CPU_ABI := x86
TARGET_2ND_CPU_ABI2 := x86
TARGET_SUPPORTS_32_BIT_APPS := true
TARGET_NATIVE_BRIDGE_2ND_ARCH := arm
TARGET_NATIVE_BRIDGE_2ND_ARCH_VARIANT := armv7-a-neon
TARGET_NATIVE_BRIDGE_2ND_CPU_VARIANT := generic
TARGET_NATIVE_BRIDGE_2ND_ABI := armeabi-v7a
endif

# --- Prebuilt ELF files -----------------------------------------------------
#
# AOSP 12 refuses to copy ELF files through PRODUCT_COPY_FILES:
#
#     found ELF prebuilt in PRODUCT_COPY_FILES,
#     use cc_prebuilt_binary / cc_prebuilt_library_shared instead
#
# (enforced in build/make/core/Makefile and definitions.mk, which runs
# llvm-readobj on every copied file under bin/, lib/ and lib64/).
#
# The ARM translation layer is ~500 prebuilt ELF files - the translator itself,
# its program runners, linkers and the whole per-ISA library set - all of them
# third-party binaries with no source available. Declaring each as a
# cc_prebuilt_library_shared module is not viable: they are not built against
# this tree, their symbols would not resolve, and the ARM set has to land in the
# native-bridge search paths verbatim.
#
# The switch is named BUILD_BROKEN_ELF_PREBUILT_PRODUCT_COPY_FILES (see
# build/make/core/Makefile:46-50). Note it is NOT
# BUILD_BROKEN_PREBUILT_ELF_FILES: that one only relaxes the separate
# check_elf_file.mk symbol check and does nothing for PRODUCT_COPY_FILES.
# Getting the name wrong looks like the flag being ignored.
BUILD_BROKEN_ELF_PREBUILT_PRODUCT_COPY_FILES := true

# --- Verified boot ----------------------------------------------------------
#
# The translation layer is a set of prebuilt blobs that AVB cannot describe,
# and the desktop app boots the image with a debug emulator that does not
# verify. Disabling AVB also cuts a few minutes off the build.
QEMU_DISABLE_AVB := true
BOARD_AVB_ENABLE := false

# --- Partition sizing -------------------------------------------------------
#
# Keep goldfish's defaults (4 GiB dynamic super, 550 MiB userdata seed). The
# desktop launcher grows userdata itself; a larger userdata.img here would only
# make the image set heavier to download.

# --- Ownership/mode of the copied ARM blobs ---------------------------------
#
# PRODUCT_COPY_FILES preserves the source file's mode, which does not survive a
# ZIP round-trip through CI. Declaring the modes explicitly keeps `linker`,
# `houdini` and the binfmt program runners executable.
TARGET_FS_CONFIG_GEN := device/easydroid/easydroid_x86_64/config.fs

# --- Device policy ----------------------------------------------------------
#
# BOARD_SEPOLICY_DIRS has to be set here, not in the product makefile: the
# build system reads product makefiles first and BoardConfig.mk afterwards
# (build/make/core/envsetup.mk: product_config.mk at ~L312, board_config.mk at
# ~L323), so anything a product appends would be overwritten.
# Device-level policy, independent of which translator is selected. It labels
# minigbm's allocator service so init can start it; see sepolicy/file_contexts.
BOARD_SEPOLICY_DIRS += device/easydroid/easydroid_x86_64/sepolicy

ifeq ($(EASYDROID_NATIVE_BRIDGE),houdini)
BOARD_SEPOLICY_DIRS += device/easydroid/easydroid_x86_64/nativebridge/houdini/sepolicy
else ifeq ($(EASYDROID_NATIVE_BRIDGE),libndk)
BOARD_SEPOLICY_DIRS += device/easydroid/easydroid_x86_64/nativebridge/libndk/sepolicy
endif
