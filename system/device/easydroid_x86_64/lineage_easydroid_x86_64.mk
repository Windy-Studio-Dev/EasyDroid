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

# Base: AOSP goldfish/ranchu x86_64 phone image.
$(call inherit-product, device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64.mk)

# mini is the smallest official LineageOS phone configuration: launcher,
# telephony, audio and core services without the full app suite.
WITH_LINEAGE_CHARGER := false
$(call inherit-product, vendor/lineage/config/common_mini_phone.mk)

# This is an emulator image, not an SDK add-on.
PRODUCT_SDK_ADDON_NAME :=
PRODUCT_SDK_ADDON_SYS_IMG_SOURCE_PROP :=

PRODUCT_NAME := lineage_easydroid_x86_64
PRODUCT_DEVICE := easydroid_x86_64
PRODUCT_BRAND := EasyDroid
PRODUCT_MODEL := EasyDroid x86_64 emulator
PRODUCT_MANUFACTURER := EasyDroid
PRODUCT_CHARACTERISTICS := emulator

# Keep the resource footprint small: only the two UI languages we test.
PRODUCT_LOCALES := en_US,zh_CN

# Drop optional apps that are not useful in a headless emulator. filter-out is
# safe when a package was not inherited in the first place.
PRODUCT_PACKAGES := $(filter-out \
    AvatarPicker \
    Backgrounds \
    Browser2 \
    Camera2 \
    Calendar \
    Eleven \
    Email \
    FMRadio \
    Gallery2 \
    Glimpse \
    Jelly \
    LineageSetupWizard \
    QuickAccessWallet \
    QuickSearchBox \
    Recorder \
    Seedvault \
    Snap \
    ThemePicker \
    Updater \
    ,$(PRODUCT_PACKAGES))

PRODUCT_DEXPREOPT_SPEED_APPS := $(filter-out \
    Gallery2 \
    ThemePicker \
    ,$(PRODUCT_DEXPREOPT_SPEED_APPS))

# Emulator-friendly defaults carried into the product build.
PRODUCT_PROPERTY_OVERRIDES += \
    ro.setupwizard.mode=OPTIONAL \
    ro.config.low_ram=false \
    persist.sys.usb.config=adb