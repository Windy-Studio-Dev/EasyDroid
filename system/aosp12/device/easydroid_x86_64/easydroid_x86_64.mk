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

# EasyDroid x86_64: AOSP 12 goldfish phone, trimmed, with an ARM native bridge,
# Lawnchair instead of Launcher3, and EasyDroid branding.
#
# Inheritance order matters:
#   1. the goldfish x86_64 product (defines the base package list),
#   2. the native bridge (translator blobs, properties, init hooks),
#   3. EasyDroid overrides (removals, Lawnchair, branding).
# `PRODUCT_PACKAGES` accumulates through inheritance, so step 3 can filter it.
#
# QEMU_DISABLE_AVB must be set *before* the goldfish product is inherited:
# product makefiles are parsed before BoardConfig.mk (envsetup.mk runs
# product_config.mk first, board_config.mk afterwards), and goldfish's
# x86_64-vendor.mk checks `ifeq ($(QEMU_DISABLE_AVB),true)` at product parse
# time to copy dummy.vbmeta.img into $(PRODUCT_OUT). Declared only in
# BoardConfig.mk, that check sees an unset variable, skips the copy, and the
# QEMU packaging rules (mk_vbmeta_boot_params.sh / mk_combined_img) fail later
# for lack of vbmeta.img. Declaring it here also makes the two settings
# consistent; BoardConfig.mk repeats it for the board-level
# BOARD_AVB_ENABLE=false that BoardConfigEmuCommon.mk derives from it.
QEMU_DISABLE_AVB := true

$(call inherit-product, device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64.mk)

# ---------------------------------------------------------------------------
# Identity
# ---------------------------------------------------------------------------
PRODUCT_BRAND := EasyDroid
PRODUCT_NAME := easydroid_x86_64
PRODUCT_DEVICE := easydroid_x86_64
PRODUCT_MODEL := EasyDroid x86_64
PRODUCT_MANUFACTURER := EasyDroid

# Two UI languages only: every extra locale is another copy of every string
# resource in the framework and in every system app.
PRODUCT_LOCALES := en_US,zh_CN

# ---------------------------------------------------------------------------
# ARM translation layer
# ---------------------------------------------------------------------------
# EASYDROID_NATIVE_BRIDGE selects the prebuilt translator baked into the image:
#   libndk  - Google ndk_translation (default; matches Android 11/12)
#   houdini - Intel libhoudini (from the WSA image)
#   none    - x86_64 only, no ARM support (useful to bisect boot problems)
EASYDROID_NATIVE_BRIDGE ?= libndk
include $(LOCAL_PATH)/nativebridge/nativebridge.mk

# ---------------------------------------------------------------------------
# Drop what an emulator never needs
# ---------------------------------------------------------------------------
# Whole, self-contained apps only. Filtering a module that something else links
# against fails at link time, which is why the launcher is handled separately.
PRODUCT_PACKAGES := $(filter-out \
    Browser2 \
    Calendar \
    Camera2 \
    Contacts \
    DeskClock \
    Gallery2 \
    LiveWallpapersPicker \
    Music \
    PhotoTable \
    QuickSearchBox \
    WAPPushManager \
    messaging \
    ,$(PRODUCT_PACKAGES))

# Kept on purpose: `webview` (Lawnchair and the search UI depend on the
# provider existing), `WallpaperPicker` (the user can still change the
# wallpaper), `Settings`, `SystemUI`, `Provision`, `StorageManager`.

# ---------------------------------------------------------------------------
# Launcher: Lawnchair instead of Launcher3
# ---------------------------------------------------------------------------
# Two modules have to go:
#   * Launcher3           - the plain launcher (not in this product's list, but
#                           filtered for safety if a base product adds it),
#   * Launcher3QuickStep  - what handheld_system_ext.mk actually installs.
#
# Removing Launcher3QuickStep also removes the QuickStep service, which the
# Launcher3 libraries normally provide to SystemUI for recents. Lawnchair ships
# its own (`com.android.quickstep.TouchInteractionService`) and declares
# `android.intent.action.QUICKSTEP_SERVICE`, so recents keeps working - but only
# if Lawnchair is a *privileged* app, because that service needs
# STATUS_BAR_SERVICE and READ_FRAME_BUFFER. Hence /system/priv-app plus the
# permission allowlist below.
PRODUCT_PACKAGES := $(filter-out \
    Launcher3 \
    Launcher3QuickStep \
    Launcher3Go \
    Launcher3QuickStepGo \
    ,$(PRODUCT_PACKAGES))

PRODUCT_PACKAGES += \
    Lawnchair \
    privapp-permissions-lawnchair.xml

# Android 12 resolves the "recents" role through
# com.android.internal.R.string.config_recentsComponentName, which AOSP points at
# com.android.launcher3. Without the source edit in
# system/aosp12/patches/easydroid-launcher.json the platform never grants
# Lawnchair the `recents` protection flag (MANAGE_ACTIVITY_TASKS,
# READ_FRAME_BUFFER, ...), its QuickStep service cannot start, and the recents
# view stays empty even though the allowlist below is correct.
#
# `scripts/easydroid_aosp.py patch` applies that edit and verifies it took;
# this variable only documents the dependency and lets a build fail early if
# somebody removes the patch step.
EASYDROID_REQUIRES_LAUNCHER_PATCH := true

# ---------------------------------------------------------------------------
# Branding: boot animation and default wallpaper
# ---------------------------------------------------------------------------
# `bootanimation` probes these paths, first hit wins:
#   /apex/com.android.bootanimation/etc/bootanimation.zip  (no such APEX in AOSP 12)
#   /product/media/bootanimation.zip
#   /oem/media/bootanimation.zip
#   /system/media/bootanimation.zip
#
# AOSP 12 ships **no** bootanimation.zip anywhere - nothing in build/make or
# frameworks/base installs one - so a stock build falls back to the compiled-in
# Android logo (BootAnimation::android()). Installing ours under /product/media
# is therefore the whole change: no AOSP source edit, and the product partition
# takes precedence over /system anyway.
PRODUCT_COPY_FILES += \
    $(LOCAL_PATH)/branding/bootanimation.zip:$(TARGET_COPY_OUT_PRODUCT)/media/bootanimation.zip

# Default wallpaper. WallpaperManager.openDefaultWallpaper() resolves, in order:
#   ro.config.wallpaper  ->  /product/wallpaper/image/...  ->  @drawable/default_wallpaper
# so setting the property and shipping the file needs no resource overlay.
# (An RRO would also work - framework resources stay overlayable through the
# legacy CHANGE_OVERLAY_PACKAGES path when no <overlayable> is declared - but a
# property plus a file has no permission dependency and cannot be silently left
# un-enabled, which is what an overlay needs to be.)
PRODUCT_COPY_FILES += \
    $(LOCAL_PATH)/branding/default_wallpaper.png:$(TARGET_COPY_OUT_PRODUCT)/etc/easydroid_wallpaper.png

PRODUCT_PROPERTY_OVERRIDES += ro.config.wallpaper=/product/etc/easydroid_wallpaper.png

# ---------------------------------------------------------------------------
# Runtime defaults
# ---------------------------------------------------------------------------
PRODUCT_PROPERTY_OVERRIDES += \
    ro.setupwizard.mode=OPTIONAL \
    ro.config.low_ram=false \
    persist.sys.usb.config=adb \
    ro.adb.secure=0 \
    ro.logd.size=1M

PRODUCT_SHIPPING_API_LEVEL := 31
