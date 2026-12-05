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
# Filesystem modes for the prebuilt pieces the build system does not know about.
#
# TARGET_FS_CONFIG_GEN is read by tools/fs_config/fs_config_generator.py, which
# turns these sections into the fs_config_files entries used when the ext4
# images are built. PRODUCT_COPY_FILES does not preserve the source mode through
# a ZIP round trip, so every executable has to be listed here or the image boots
# with a non-executable /system/bin/arm64/linker.
#
# Format: [<destination path>] followed by mode, user, group and (optionally)
# caps. Paths are relative to the root of the image, with no leading slash.
#

# --- Translation layer: ARM program runners and linkers ---------------------
# These are ELF executables loaded by the native bridge, never launched by init.

[system/bin/arm/linker]
mode: 0755
user: root
group: root
caps: 0

[system/bin/arm64/linker64]
mode: 0755
user: root
group: root
caps: 0

[system/bin/houdini]
mode: 0755
user: root
group: root
caps: 0

[system/bin/houdini64]
mode: 0755
user: root
group: root
caps: 0

[system/bin/ndk_translation_program_runner_binfmt_misc]
mode: 0755
user: root
group: root
caps: 0

[system/bin/ndk_translation_program_runner_binfmt_misc_arm64]
mode: 0755
user: root
group: root
caps: 0

# --- Translation layer: libraries ------------------------------------------
# Readable, never executable as a process image.

[system/lib64/libhoudini\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib/libhoudini\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation\.so]
mode: 0644
user: root
group: root
caps: 0

# The proxy libraries and the exec region are loaded with dlopen() by the
# translator, so they need read access only as well.
[system/lib64/libndk_translation_exec_region\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libaaudio\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libamidi\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libandroid\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libandroid_runtime\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libbinder_ndk\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libc\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libcamera2ndk\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libEGL\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libGLESv1_CM\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libGLESv2\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libGLESv3\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libicui18n\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libicuuc\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libjnigraphics\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libmediandk\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libnativehelper\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libnativewindow\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libneuralnetworks\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libOpenMAXAL\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libOpenSLES\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libvulkan\.so]
mode: 0644
user: root
group: root
caps: 0

[system/lib64/libndk_translation_proxy_libwebviewchromium_plat_support\.so]
mode: 0644
user: root
group: root
caps: 0

# --- Branding and preinstalled app -----------------------------------------
# The launcher is a normal preinstalled APK; the platform's own priv-app rules
# cover /system/priv-app, this only pins the modes.

[system/priv-app/Lawnchair/Lawnchair\.apk]
mode: 0644
user: root
group: root
caps: 0

[system/etc/easydroid_wallpaper\.png]
mode: 0644
user: root
group: root
caps: 0

[product/media/bootanimation\.zip]
mode: 0644
user: root
group: root
caps: 0

[product/etc/easydroid_wallpaper\.png]
mode: 0644
user: root
group: root
caps: 0
