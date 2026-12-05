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

# Native bridge (ARM-on-x86 translation layer) wiring.
#
# EASYDROID_NATIVE_BRIDGE is read from the product makefile. The translator
# binaries themselves are NOT in this repository: `scripts/easydroid_aosp.py`
# extracts them from an archive under nb_research/ (or a user-supplied archive
# with a pinned SHA-256) into `prebuilts/<bridge>/` and writes
# `nativebridge/copy_files.mk` next to this file. That generated fragment is
# included below; the build fails loudly if it is missing, because an image
# that silently boots without the bridge is worse than a red CI job.

EASYDROID_NATIVE_BRIDGE ?= libndk

ifeq ($(filter $(EASYDROID_NATIVE_BRIDGE),libndk houdini none),)
$(error EASYDROID_NATIVE_BRIDGE must be one of libndk, houdini, none; got "$(EASYDROID_NATIVE_BRIDGE)")
endif

ifeq ($(EASYDROID_NATIVE_BRIDGE),libndk)
EASYDROID_BRIDGE_LIB := libndk_translation.so
EASYDROID_BRIDGE_INIT_RC := ndk_translation.rc
endif
ifeq ($(EASYDROID_NATIVE_BRIDGE),houdini)
EASYDROID_BRIDGE_LIB := libhoudini.so
EASYDROID_BRIDGE_INIT_RC := houdini.rc
endif

ifneq ($(EASYDROID_NATIVE_BRIDGE),none)

# --- Properties -------------------------------------------------------------
#
# `ro.dalvik.vm.native.bridge` is what ART/Zygote read to install the bridge.
# The isa/additional properties must agree with it or `native-bridge` silently
# declines to initialise:
#   * ro.dalvik.vm.isa.arm64  - which guest ISA the 64-bit bridge emulates,
#   * ro.product.cpu.abilist* - already extended by the board config, but set
#                               explicitly so a filtered base product cannot
#                               drop arm64-v8a from the list,
#   * ro.enable.native.bridge.exec - gates the binfmt_misc registration the
#                               bridge's init .rc performs.
PRODUCT_PROPERTY_OVERRIDES += \
    ro.dalvik.vm.native.bridge=$(EASYDROID_BRIDGE_LIB) \
    ro.dalvik.vm.isa.arm64=x86_64 \
    ro.enable.native.bridge.exec=1 \
    ro.enable.native.bridge.exec64=1 \
    ro.vendor.enable.native.bridge.exec=1 \
    ro.vendor.enable.native.bridge.exec64=1 \
    ro.product.cpu.abilist=x86_64,x86,arm64-v8a,armeabi-v7a,armeabi \
    ro.product.cpu.abilist64=x86_64,arm64-v8a

ifeq ($(EASYDROID_NATIVE_BRIDGE),libndk)
PRODUCT_PROPERTY_OVERRIDES += ro.ndk_translation.version=0.2.3
endif

ifeq ($(EASYDROID_ENABLE_32BIT_ARM),true)
PRODUCT_PROPERTY_OVERRIDES += \
    ro.dalvik.vm.isa.arm=x86 \
    ro.product.cpu.abilist32=x86,armeabi-v7a,armeabi
endif

# --- Binaries ---------------------------------------------------------------
#
# The translator lives on /system, not /vendor. Both reference implementations
# (Android-x86 and Google's own emulator images) install it there, because the
# native bridge is loaded from the per-ISA subdirectories /system/lib64/arm64 and
# /system/lib/arm that the linker configuration creates; a /vendor copy is not
# on that search path. The /system paths also match the property and init .rc
# files shipped in the archives (they reference /system/bin and
# /system/etc/binfmt_misc).
#
# The list itself is generated per bridge, so adding or removing a file in the
# archive needs no edit here and preparing both layers cannot interleave them.
EASYDROID_BRIDGE_COPY_FILES := nativebridge/copy_files_$(EASYDROID_NATIVE_BRIDGE).mk
ifeq ($(wildcard $(LOCAL_PATH)/$(EASYDROID_BRIDGE_COPY_FILES)),)
$(error $(EASYDROID_BRIDGE_COPY_FILES) is missing. Run `python3 scripts/easydroid_aosp.py bridge --bridge $(EASYDROID_NATIVE_BRIDGE)` (the Cirrus prepare step does this too): it extracts the $(EASYDROID_NATIVE_BRIDGE) prebuilts and writes the copy list.)
endif
include $(LOCAL_PATH)/$(EASYDROID_BRIDGE_COPY_FILES)

endif # EASYDROID_NATIVE_BRIDGE != none

# --- SELinux ----------------------------------------------------------------
#
# The bridge libraries are mapped into app processes, so they must be labelled
# same_process_hal_file. The per-bridge policy directory is added to
# BOARD_SEPOLICY_DIRS in BoardConfig.mk, not here: product makefiles are read
# before BoardConfig.mk, so an append at this point would be discarded.
