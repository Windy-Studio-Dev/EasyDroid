# Flounder 计划：在 Cuttlefish 基座上补 Goldfish 能力（分析 / 计划稿）

- 日期：2026-12-25（晚）
- 状态：**仅分析 / 计划**。未修改 AOSP 源码，未 build，未启动模拟器，未改任何生产镜像。
- 证据环境：`ssh root@100.102.154.42`（WSL2，**仅 build host**；48 vCPU，47 GiB，`Linux 6.18.40.1-microsoft-standard-WSL2`）；
  `/root/easydroid-aosp`，AOSP 12（`PLATFORM_VERSION=12`，`BUILD_ID=SP1A.210812.016.C2`）。
  当晚服务器上有一个无关的 `/root/kernel-audio` 内核 `make bzImage` 在跑（未干扰）。
- 本地：`D:\easydroid`（EasyDroid）。
- 说明：为确认可否 lunch，在服务器 `out/` 上跑过两次 `lunch` 的 dumpvars（`aosp_cf_x86_64_phone` → 再恢复 `easydroid_x86_64`），未执行 `m`，未生成任何 cf 镜像。

## 硬性要求（用户 2026-12-25 晚明确）

- **Flounder 的整套东西必须能在 Windows 上原生运行**：`crosvm.exe` + WHPX，不依赖 WSL / Linux / QEMU。
- **WSL / Linux 只允许用于构建、改镜像、跑测试**；远程 AOSP 服务器只是 build host。
- 因此下文所有「验收」最终都必须在 **Windows 原生 `crosvm.exe`** 上复现；
  Linux 上的 `launch_cvd` / cvd 堆栈**只能作为测试台（诊断用）**，不能作为交付路径，也不能作为 M1 的验收依据。

> **一句话**：Flounder 建议做成「新的 Cuttlefish 产品外壳（改名 + 选装 HAL）」，而不是把 Goldfish 设备树整体搬过来。
> 本树里 Cuttlefish 的 HAL 覆盖面其实 **不小于** Goldfish；真正缺的是 Goldfish 的 QEMU 专有胶水
> （`qemud` / goldfish pipe），以及 4 项真功能：Wi‑Fi HAL、动态电量、传感器数据源、GNSS ranchu。
> 其中只有前两项能低成本在 Cuttlefish 上补齐（且都要靠「Goldfish 选的通用 HAL 模块」或移植 `libwifi-hal-emu`）。
> 最大的实际工作量在 **EasyDroid 的 Windows crosvm 启动适配**，不在 HAL 代码。

---

## 0. 结论清单

| 结论 | 依据 |
| --- | --- |
| **交付形态：必须 Windows 原生（`crosvm.exe`/WHPX）可运行；WSL/Linux 只做 build / 改镜像 / 测试** | 用户 2026-12-25 晚硬性要求；本文件 §2.4 / §4 已按此调整 |
| `aosp_cf_x86_64_phone` 产品存在，能 dry lunch | `device/google/cuttlefish/AndroidProducts.mk`；lunch exit 0（§1.1） |
| Cuttlefish 的 HAL 表面不小于 Goldfish，两者不是子集关系 | 包清单对比：cf 881 个包 / EasyDroid 860 个（§1.3） |
| 本树 Cuttlefish **确实缺 Wi‑Fi HAL 服务**（连 hostapd 也没有） | `manifest.xml` 的 wifi/hostapd/offload 块被注释；`PRODUCT_PACKAGES` 无 `android.hardware.wifi@1.0-service`、无 `hostapd`（§1.4-1） |
| Cuttlefish 电量写死 85%，不跟 crosvm `--battery` | `guest/hals/health/health.cpp` L58-75（§1.4-2） |
| Goldfish 的 sensors / gnss / qemud 被 QEMU 管道绑死，不能原样搬 | `qemud_channel_open("sensors")`、`qemu_pipe_open_ns("qemud","gps")`（§1.4-3/4） |
| 真正的新工作在 Windows crosvm 启动链（u-boot BIOS + composite 盘 + vsock） | EasyDroid `emulator.rs` 对比 cf `crosvm_manager.cpp`（§2.4） |
| AOSP 服务器不能 boot 验证（无 KVM） | `/dev/kvm` 不存在；`/proc/cpuinfo` 无 `vmx\|svm`；WSL2（§6 风险 1） |

---

## 1. 盘点

### 1.1 树、产品与构建状态

- `device/generic/goldfish` 592 个文件；`device/google/cuttlefish` 853 个；均为 sc-release 快照
  （`git log -1`：goldfish `023d729`、cuttlefish `edc19b9`）。
- 当前 EasyDroid 产品 `device/easydroid/easydroid_x86_64/`：
  - `BoardConfig.mk` include `device/generic/goldfish/emulator64_x86_64_arm64/BoardConfig.mk`，再加
    `TARGET_NATIVE_BRIDGE_*`、`QEMU_DISABLE_AVB := true` / `BOARD_AVB_ENABLE := false`、sepolicy、`config.fs`。
  - `easydroid_x86_64.mk` 继承 `device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64.mk`，
    再叠 nativebridge（libndk/houdini）、Lawnchair、品牌、gfxstream/minigbm 组合、属性。
  - 目录：`branding/`、`nativebridge/`、`prebuilts/`、`lawnchair/`、`sepolicy/`。
- Cuttlefish x86_64 产品（`device/google/cuttlefish/AndroidProducts.mk`）：
  - **`aosp_cf_x86_64_phone` → `vsoc_x86_64/phone/aosp_cf.mk`**（`COMMON_LUNCH_CHOICES` 里也有）
  - 另有 `aosp_cf_x86_64_pc` / `_auto` / `_tv` / `_foldable` / `_only_phone`。
  - board：`vsoc_x86_64/BoardConfig.mk`（`TARGET_ARCH := x86_64`、2nd `x86`、`TARGET_NATIVE_BRIDGE_*` arm64+arm 已声明，L33-41）；
    kernel：`vsoc_x86_64/kernel.mk`（`TARGET_KERNEL_USE ?= 5.10` → `kernel/prebuilts/5.10/x86_64/kernel-5.10`）；
    bootloader：`vsoc_x86_64/bootloader.mk`（u-boot：`device/google/cuttlefish_prebuilts/bootloader/crosvm_x86_64/u-boot.rom`）。
- `out/target/product` 里只有 `easydroid_x86_64`；`out/host/linux-x86/bin` 104 个文件里**没有** `cvd`/`crosvm`/`launch_*`。
  `external/crosvm`、`device/google/cuttlefish_prebuilts`、`kernel/prebuilts/5.10/x86_64`、
  `kernel/prebuilts/common-modules/virtual-device/5.10/x86-64` 都在。
- 现有 EasyDroid 产物规模（`out/target/product/easydroid_x86_64`，12-20）：`super.img` 4.30 GB、
  `system.img` 0.73 GB、`vendor.img` 109 MB、`product.img` 284 MB、`userdata.img` 577 MB。

**dry lunch 实测**（18:46；无 Android build 在跑，只有 kernel make）：

```text
$ source build/envsetup.sh && lunch aosp_cf_x86_64_phone-userdebug
TARGET_PRODUCT=aosp_cf_x86_64_phone
TARGET_BUILD_VARIANT=userdebug
TARGET_ARCH=x86_64
TARGET_2ND_ARCH=x86
PRODUCT_SOONG_NAMESPACES=... vendor/google_devices/common/proprietary/confirmatioui_hal
exit=0

$ get_build_var PRODUCT_PACKAGES | wc -w
881
```

随后用 `lunch easydroid_x86_64-userdebug` 恢复（`PRODUCT_PACKAGES` 860 个词）。**没有运行 `m`。**
两次 `lunch` 只会写 `out/soong` 的 dumpvars 结果，不改镜像。

### 1.2 Goldfish 设备树提供什么

（`device/generic/goldfish/...`；行号来自 `64bitonly/product/vendor.mk`，即 EasyDroid 的基底。）

| 类别 | 实现 / 路径 |
| --- | --- |
| 音频 | `audio/`：`android.hardware.audio@6.0-impl.ranchu`（L177）、`android.hardware.audio.service`、`audio.effect@6.0-impl`、`soundtrigger@2.2-impl.ranchu`（L178）、`audio/policy/*.xml`；tinyalsa（card 0 / dev 0，`talsa.h` L28-29） |
| 相机 | `camera/` + `hardware/google/camera`：`camera.provider@2.4-service_64` / `camera.ranchu`（旧，L165-171）+ `@2.7-service-google`；`emu_camera_{back,front,depth}.json` |
| 传感器 | `sensors/`：`sensors@2.1-service.multihal` + `sensors@2.1-impl.ranchu`（L132-133）+ `hals.conf`；数据来自 qemud `"sensors"`（`multihal_sensors.cpp` L31） |
| GNSS | `gnss/`：`android.hardware.gnss@2.0-service.ranchu`（L127）；`qemu_pipe_open_ns("qemud","gps")`（`gnss_hw_conn.cpp` L55） |
| 电话 / RIL | `radio/rild`（`libgoldfish-rild`，L43）、`radio/RadioConfig`（`EmulatorRadioConfig`，L65）；`x86_64-vendor.mk` L4 `vendor.rild.libpath=/vendor/lib64/libgoldfish-ril.so`；qemud |
| Wi‑Fi | `wifi/`：`libwifi-hal-emu`（`wifi/wifi_hal`）、`mac80211_create_radios`、`createns`/`execns`、`hostapd`/`hostapd_nohidl`（L200-201）、`wpa_supplicant.conf`；`network/wifi_forwarder`、`network/netmgr`、`dhcp/dhcpclient`（L198-203）；`init.wifi.sh`、`init.ranchu-net.sh`；`android.hardware.wifi@1.0-service`（L54） |
| QEMU 胶水 | `qemud/`、`qemu-props/`（L45）、`qemu-adb-keys/`（L44）；`init.ranchu.rc` 里的 `qemu-props`、`qemu-adb-keys`、`netmgr`、`dhcpclient_{def,rtr,wifi}`、`wifi_forwarder`、`emu_hostapd`、`rancho-net` 服务 |
| 输入 | `input/`：`qwerty.kl`、11 个 `virtio_input_multi_touch_*.idc`、`goldfish_rotary.idc`；`input-mt/` |
| 电量 / 健康 | `android.hardware.health@2.1-service`、`health@2.1-impl`（L91-92，通用实现，经 sysfs 读 `goldfish_battery`）、`health.storage@1.0-service`（L93） |
| 图形 | `device/generic/goldfish-opengl`（gfxstream）、`hwcomposer.ranchu`、allocator/mapper ranchu、`vulkan.ranchu` |
| 其他 HAL | keymaster 4.1、gatekeeper 1.0 software、power / lights / vibrator 的 example、thermal mock、dumpstate、rebootescrow、authsecret、identity、input.classifier、drm、`fingerprint.ranchu`、face、contexthub、usb、atrace、power.stats |
| 模拟器数据 | `data/etc/config.ini*`、`advancedFeatures.ini`、`device_state_configuration.xml`、`display_settings*.xml`、`apns-conf.xml`、`task_profiles.json`；`MultiDisplayProvider`（L67）、`EmulatorTetheringConfigOverlay`、`rro_overlays/TetheringOverlay`；`fstab.ranchu*`、`init.ranchu.rc`、`sepolicy/` |

### 1.3 Cuttlefish 设备树提供什么

- `device/google/cuttlefish/`：
  - `host/commands/`（23 个）与 `host/libs/`（11 个）；`guest/hals/`：audio、bt、gatekeeper、health、keymaster、keymint、ril、rild；
  - `guest/commands/`：`bt_vhci_forwarder`、`rename_netiface`、`sensor_injection`、`setup_wifi`、`vsoc_input_service`；
  - `guest/libs/wpa_supplicant_8_lib`（`lib_driver_cmd_simulated_cf`）、`guest/monitoring`（`CuttlefishService`、`tombstone_transmit`）、`guest/services/suspend_blocker`；
  - `shared/{config,phone,pc,tv,auto,foldable,overlay,permissions,sepolicy}`；`vsoc_*` boards；`tests/`；`build/cvd-host-package.go`。
- **宿主工具**：`assemble_cvd`、`run_cvd`、`launch`（`launch_cvd`）、`stop_cvd` / `restart_cvd` / `powerwash_cvd`、`config_server`、`modem_simulator`、`gnss_grpc_proxy`、`bt_connector`、`secure_env`、`console_forwarder`、`adbshell`、`cvd_status`、`logcat_receiver`、`tombstone_receiver`、`fetcher`（`fetch_cvd`）等；
  host libs：`allocd`、`audio_connector`、`config`、`confui`、`graphics_detector`、`image_aggregator`、`msg_queue`、`screen_connector`、`vm_manager`、`wayland`、`websocket`。
- **产品**：`vsoc_x86_64/phone/aosp_cf.mk` 继承 `generic_system.mk`、`handheld_system_ext.mk`、`telephony_system_ext.mk`、
  `aosp_product.mk`、`shared/phone/device_vendor.mk` → `shared/device.mk`；
  身份：`PRODUCT_NAME := aosp_cf_x86_64_phone`、`PRODUCT_DEVICE := vsoc_x86_64`、`PRODUCT_MANUFACTURER := Google`、
  `PRODUCT_MODEL := Cuttlefish x86_64 phone`（L55-57）。
- **HAL 包**（`shared/device.mk` 选中，行号为该文件）：
  - audio：`audio.primary.cutf`、`audio.r_submix.default`、`android.hardware.audio@6.0-impl`、`audio.effect@6.0-impl`、
    `android.hardware.audio@2.0-service`（L406-411）；
  - camera 2.7 google（`android.hardware.camera.provider@2.7-service-google` 等，camera 块）；
  - gnss：`android.hardware.gnss-service.example`（L490）；
  - health：`android.hardware.health@2.1-impl-cuttlefish` + `android.hardware.health.storage-service.cuttlefish`（L495-499）；
  - sensors：`android.hardware.sensors@2.1-service.mock`（L516，`LOCAL_SENSOR_PRODUCT_PACKAGE` 默认值）；
  - lights：`android.hardware.lights-service.example`（L530）；vibrator：`android.hardware.vibrator-service.example`（L580）；
  - power / power.stats example、keymint（`android.hardware.security.keymint-service`）、gatekeeper、weaver、oemlock、
    memtrack、fastboot、boot@1.2、drm 1.4、neuralnetworks sample；
  - bluetooth：`android.hardware.bluetooth@1.1-service.btlinux`（`shared/device.mk` L387-398 的选择逻辑；`TARGET_USE_BTLINUX_HAL_IMPL ?= true` L46）；
  - atrace、usb、rebootescrow、authsecret 等。
- **传输 / 启动**（`host/libs/vm_manager/crosvm_manager.cpp`）：
  `--bios=<u-boot.rom>`（L397）、`--rwdisk=`（L248-253；盘列表见 `assemble_cvd/flags.cc` L707-717：
`overlay.img` + `persistent_composite.img`）、`--tap-fd`（L52、L268-269）、`--wayland-sock`（L240）、
  `--cid` vsock（L296-298）、`--socket`（控制）、多端口 virtio-console（hvc0/1/2/5…）、`--shared-dir` virtiofs、
  `--pstore` / `--rw-pmem-device`。
- **启动链**：GKI 5.10（`BOARD_USES_GENERIC_KERNEL_IMAGE := true`，`shared/BoardConfig.mk` L250）+ boot header v4 +
  vendor_boot + u-boot BIOS；`BOARD_BOOTCONFIG += androidboot.hardware=cutf_cvm`（L213）；AVB + A/B + Virtual A/B；
  动态分区（super 7 GiB，L190）、userdata 默认 6 GiB（`shared/device.mk` 的 `TARGET_USERDATAIMAGE_PARTITION_SIZE ?= 6442450944`）、
  `BOARD_DISK_IMAGE_MINIMUM_SIZE := 10737418240`（L137）。
- 本 checkout 的两个缺目录：`PRODUCT_SOONG_NAMESPACES += vendor/google_devices/common/proprietary/confirmatioui_hal`
  （`shared/device.mk` L655，目录不存在，lunch 仍通过）；`BOARD_SEPOLICY_DIRS += system/bt/vendor_libs/linux/sepolicy`
  （`shared/BoardConfig.mk` L160，子目录不存在）。

### 1.4 Cuttlefish 相对 Goldfish 的具体缺失 / 更弱项

**1) Wi‑Fi HAL 服务 + hostapd（确实缺）**

- Goldfish：`vendor.mk` L54 `android.hardware.wifi@1.0-service`；L200-203 `hostapd` / `hostapd_nohidl` / `netmgr` / `wifi_forwarder`；
  `wifi/wifi_hal` 的 `libwifi-hal-emu`（`BOARD_WLAN_DEVICE := emulator` 时由
  `frameworks/opt/net/wifi/libwifi_hal/Android.mk` L120 选中；`libwifi-hal-emu` 自己的 `Android.bp` 在 `device/generic/goldfish/wifi/wifi_hal`）。
- Cuttlefish：`shared/config/manifest.xml` L255-283 的 `android.hardware.wifi`、`.hostapd`、`.offload` 三段都在 `<!-- TODO -->` 里；
  `get_build_var PRODUCT_PACKAGES` 里只有接口库 `android.hardware.wifi@1.0`，**没有** `android.hardware.wifi@1.0-service`，
  也没有 `hostapd`；只有 `wpa_supplicant`、`wificond`、`setup_wifi`（`shared/device.mk` L158、L184）与 `wifi.rc`。
- 另有一个坑：cf 的 `BOARD_WLAN_DEVICE := wlan0`（`shared/BoardConfig.mk` L147）会让 `libwifi-hal` 落到
  `libwifi-hal-fallback`（`wifi_hal_fallback.cpp` 的 `init_wifi_vendor_hal_func_table` 直接返回 `WIFI_ERROR_NOT_SUPPORTED`）。
  **只加 service 不够**，要把 `BOARD_WLAN_DEVICE` 改成 `emulator`（链接 Goldfish 的 `libwifi-hal-emu`），或自带后端。
- Cuttlefish 的 guest 侧 wifi 基础是在的：`setup_wifi`（建 `virt_wifi` 包装）、`wpa_supplicant`、`wificond`；
`BOARD_BOOTCONFIG kernel.mac80211_hwsim.radios=0`（`shared/BoardConfig.mk` L222）。

**2) 动态电量 / health（缺）**

- Goldfish：`android.hardware.health@2.1-impl`（通用实现，经 sysfs 读 `goldfish_battery` 驱动）+ `health.storage@1.0-service`（L91-93）。
- Cuttlefish：`android.hardware.health@2.1-impl-cuttlefish`；`guest/hals/health/health.cpp` L58-75 写死
  `chargerAcOnline=true`、`batteryLevel=85`、`batteryStatus=CHARGING`……；`crosvm_manager.cpp` 全文没有 `--battery`。
- 而 EasyDroid 的 Windows 启动器已经传 `--battery type=goldfish`（`crates/easydroid-core/src/emulator.rs`）——
  crosvm 侧和内核侧是现成的；GKI 5.10 x86-64 模块目录里也有 `goldfish_battery.ko`
  （`kernel/prebuilts/common-modules/virtual-device/5.10/x86-64/`，并被 `vsoc_x86_64/BoardConfig.mk` 的 glob 收进
  `BOARD_VENDOR_RAMDISK_KERNEL_MODULES`）。需要 boot 后确认它真被加载/绑定（`lsmod`、`/sys/class/power_supply`）。

**3) 真实传感器数据源（弱）**

- Goldfish：`sensors@2.1-service.multihal` + `sensors@2.1-impl.ranchu` + `hals.conf`；`multihal_sensors.cpp` L31
  `qemud_channel_open("sensors")`，依赖 QEMU 的 goldfish sensors 设备。
- Cuttlefish：`sensors@2.1-service.mock`（`shared/device.mk` L516）+ `cuttlefish_sensor_injection`：
  guest 内 binder 调 `ISensors::setOperationMode(DATA_INJECTION)`（`guest/commands/sensor_injection/main.cpp`），
  只做 ACCELEROMETER 与 HINGE_ANGLE 的注入；没有连续的主机传感器源。crosvm 也没有 goldfish sensors 设备。

**4) GNSS（不同 transport）**

- Goldfish：`android.hardware.gnss@2.0-service.ranchu`，`gnss_hw_conn.cpp` L55 `qemu_pipe_open_ns("qemud","gps")`。
- Cuttlefish：`android.hardware.gnss-service.example`（L490）+ host `gnss_grpc_proxy`。ranchu 实现不能直接复用（没 qemud）。

**5) 电话 / RIL（不同 transport，但数据共享）**

- Goldfish：`libgoldfish-rild` + `libgoldfish-ril.so`（`x86_64-vendor.mk` L4）经 qemud；
- Cuttlefish：`libcuttlefish-rild` + `libcuttlefish-ril-2`（`shared/phone/device.mk`）经 vsock 到 host `modem_simulator`；
- Goldfish 的 `vendor.mk` 还直接 copy 了
  `device/google/cuttlefish/host/commands/modem_simulator/files/iccprofile_for_sim0_for_CtsCarrierApiTestCases.xml`
  → 数据本来就是共享的。**保留 cf 的 RIL，不搬 Goldfish 的。**

**6) 网络用户态工具**

- Goldfish：`dhcpclient`、`netmgr`、`wifi_forwarder`、`mac80211_create_radios`、`createns` / `execns`、`init.ranchu-net.sh`，
  在 `init.ranchu.rc` 里起 `dhcpclient_{def,rtr,wifi}`、`netmgr`、`wifi_forwarder`、`emu_hostapd`、`create_router_ns`；
- Cuttlefish：只有 `setup_wifi`、`rename_netiface`（`rename_eth1` → `rmnet0`）与 host 侧 TAP（`--tap-fd`）/ DHCP；
  **不做 guest 内 DHCP client**。

**7) qemud / qemu-props / qemu-adb-keys（Goldfish 独有，不可搬）**

- Goldfish：`vendor.mk` L44-45、272；`init.ranchu.rc` 的 `qemu-props`、`qemu-adb-keys` 服务；
- Cuttlefish：`config_server` + vsock、`socket_vsock_proxy`。crosvm 没有 `qemud` 设备，这层是 QEMU pipe 胶水。

**8) 输入**

- Goldfish：`qwerty.kl` + 11 个 multi-touch idc + `goldfish_rotary.idc`；
- Cuttlefish：只 copy 了一个 `Crosvm_Virtio_Multitouch_Touchscreen.idc`（`shared/device.mk` 的 `PRODUCT_COPY_FILES`），
  输入走 `vsoc_input_service`（vsock，`init.vendor.rc`）或 crosvm 的 `--single-touch` / `--keyboard` / `--switches`
  （仅 VNC/WebRTC 时，`crosvm_manager.cpp` L256-271）。
- 若 Flounder 走 crosvm 的 `--multi-touch`，需要补 keylayout/idc（可从 Goldfish 拷，低风险）。

**9) 多屏 / USB 网络共享 UI**

- Goldfish：`MultiDisplayProvider`（`vendor.mk` L67）、`EmulatorTetheringConfigOverlay`、`rro_overlays/TetheringOverlay`；
- Cuttlefish：host `screen_connector` / `cvd_config`（多显示器来自 config JSON），guest 没有 MultiDisplayProvider。

**10) 音频（实现不同，但底层相同）**

- Goldfish：`android.hardware.audio@6.0-impl.ranchu`（HIDL 直连 tinyalsa，card 0 / dev 0，`talsa.h` L28-29）+ 自定义 audio policy、soundtrigger；
- Cuttlefish：`audio.primary.cutf`（legacy HAL，`PCM_CARD 0` / `PCM_DEVICE 0`，`audio_hw.c` L40-42）
  由 `android.hardware.audio@6.0-impl` + `android.hardware.audio@2.0-service` 包装（L406-411）。
- 两边到底层都是 ALSA card 0 → Goldfish 音频 HAL **理论上能换但没收益**；可只复用它的 policy XML。
- 注意：`shared/BoardConfig.mk` 有 `kernel.snd-hda-intel.enable=0`（L224），GKI 5.10 x86-64 模块集里没有
  `virtio_snd.ko`（只有 `snd-hda*`）→ 音频到底落在哪张卡，需要 boot 后 `/proc/asound/cards`、`tinymix` 实测（风险 9）。

**11) 相机**

- Goldfish 多一套 legacy 2.4 provider（`camera.ranchu`，vendor.mk L165-171）；Cuttlefish 只有 2.7 google。
- 两边的 JSON 配置相同（`hardware/google/camera/devices/EmulatedCamera/hwl/configs/emu_camera_{back,front,depth}.json`，cf 也 copy）。

**12) 配置下发**

- Goldfish：`config.ini` / `advancedFeatures.ini`（host 读，QEMU）；
- Cuttlefish：`cvd_config_{phone,tablet,auto,tv}.json` + `cuttlefish_config.json`，launch 经 vsock/config server 下发；
  `qemu-props` 那套属性下发要换成 cf 的。

> **归纳**：Goldfish 的「更多」主要是模拟器硬件模型（qemud 管道 + host 后台服务）带来的功能；
> Cuttlefish 的「更多」是标准 HAL 的广度、安全与现代启动链。

### 1.5 小结：Flounder 要补什么（按优先级）

- **P0（M1 前，成本低、价值高）**
  1. 动态电量：`android.hardware.health@2.1-impl` + `goldfish_battery` + crosvm `--battery`。
  2. Wi‑Fi：`android.hardware.wifi@1.0-service` + `BOARD_WLAN_DEVICE := emulator`（`libwifi-hal-emu`）+ VINTF/SELinux；
     网络后端另算（§2.4）。
- **P1（以后）**：传感器数据源（vsock 注入桥，或保持 mock）；GNSS（cf `gnss_grpc_proxy` 已可用，不必 ranchu）；
  输入 keylayout 补齐；多屏（`screen_connector` / config）。
- **明确不做**：qemud / qemu-props / qemu-adb-keys、Goldfish RIL、wifi_forwarder / netmgr / dhcpclient、Goldfish audio HAL。

---

## 2. 移植策略

### 2.1 总体：新产品目录（叠加，不改 Cuttlefish / Goldfish）

- 建议目录 `device/google/flounder/`（或 `device/easydroid/flounder/`）；目录名最好与 `PRODUCT_DEVICE` 一致
  （`TARGET_DEVICE_DIR` 由它推导，见 §2.5）。
- 原则：**不改** `device/google/cuttlefish/`、`device/generic/goldfish/`、`device/easydroid/easydroid_x86_64/` 的既有文件
  （都是 repo 管理）；所有差异放自己的目录，用 `inherit-product` / `include BoardConfig` / `+=` 追加。
  这样 `aosp_cf_x86_64_phone` 始终可做回退基线，`repo sync` 也不冲突。
- 先做 **「纯改名、不加功能」**（F0）建立基线，再叠 HAL——一次只改一个变量。

骨架（草稿，**本次未提交**）：

```mk
# device/google/flounder/AndroidProducts.mk
PRODUCT_MAKEFILES := \
    $(LOCAL_DIR)/flounder_x86_64.mk
COMMON_LUNCH_CHOICES := \
    flounder_x86_64-userdebug
```

```mk
# device/google/flounder/flounder_x86_64.mk
$(call inherit-product, device/google/cuttlefish/vsoc_x86_64/phone/aosp_cf.mk)

PRODUCT_NAME := flounder_x86_64
PRODUCT_BRAND := EasyDroid
PRODUCT_MANUFACTURER := EasyDroid
PRODUCT_MODEL := Flounder x86_64 phone
# 第一版保留 PRODUCT_DEVICE := vsoc_x86_64（见 §2.5）
PRODUCT_VENDOR_PROPERTIES += \
    ro.soc.manufacturer=$(PRODUCT_MANUFACTURER) \
    ro.soc.model=flounder
```

```mk
# device/google/flounder/BoardConfig.mk
include device/google/cuttlefish/vsoc_x86_64/BoardConfig.mk
# 需要时再追加：
# BOARD_SEPOLICY_DIRS += device/google/flounder/sepolicy
```

叠加 HAL 时（P4/P5）示意：

```mk
# 在 flounder_x86_64.mk 里，inherit 之后
PRODUCT_PACKAGES := $(filter-out android.hardware.health@2.1-impl-cuttlefish,$(PRODUCT_PACKAGES))
PRODUCT_PACKAGES += android.hardware.health@2.1-impl
PRODUCT_PACKAGES += android.hardware.wifi@1.0-service
PRODUCT_SOONG_NAMESPACES += device/generic/goldfish   # 让 libwifi-hal-emu 等 goldfish 模块可见
DEVICE_MANIFEST_FILE += device/google/flounder/manifest.flounder.xml
```

```mk
# BoardConfig.mk
BOARD_WLAN_DEVICE := emulator   # 覆盖 cf 的 wlan0，让 libwifi-hal 选 libwifi-hal-emu
```

- 新目录的 `Android.bp` 必须带 Soong license 元数据（A12 强制）：

```bp
package { default_applicable_licenses: ["device_google_flounder_license"] }
license {
  name: "device_google_flounder_license",
  visibility: [":__subpackages__"],
  license_kinds: ["SPDX-license-identifier-Apache-2.0", "SPDX-license-identifier-MIT"],
}
```
  照抄 cf `Android.bp` 的 `device_google_cuttlefish_license`；若从 goldfish 拷源码/资源，其 license 块是
  `Apache-2.0, BSD`，要一并带上。

### 2.2 复用 / 适配 / 不搬 一览

| 组件 | 方案 | 理由 / 依赖 |
| --- | --- | --- |
| Wi‑Fi HAL | **加** `android.hardware.wifi@1.0-service`（`hardware/interfaces/wifi/1.5/default`，与 Goldfish 同一模块）+ `BOARD_WLAN_DEVICE := emulator` → `libwifi-hal-emu` | cf 缺 service、manifest 注释、无 hostapd；`wlan0` 会落 `libwifi-hal-fallback` 空实现。需 VINTF fragment + SELinux（`hal_wifi_default` 既有）+ 网络后端 |
| Wi‑Fi softAP | 可选 `hostapd` / `hostapd_nohidl` + hostapd HIDL service（cf 也没有） | 先不做；STA 连接优先 |
| 电量 / health | **替换**为 `android.hardware.health@2.1-impl`（`hardware/interfaces/health/2.1/default`），配 `goldfish_battery` + crosvm `--battery type=goldfish`（EasyDroid 已传） | cf 硬编码 85%；`goldfish_battery.ko` 已在 GKI 模块目录；需确认加载 + health 服务名不冲突 |
| 传感器 | **暂不搬**：保持 `sensors@2.1-service.mock` + `cuttlefish_sensor_injection`；要真数据就写 host→vsock→guest 注入桥（基于 DATA_INJECTION） | goldfish multihal 依赖 qemud `"sensors"`，crosvm 无此设备；换数据源 > 换 HAL |
| GNSS | **用 cf**：`gnss-service.example` + host `gnss_grpc_proxy`（vsock/串口）。Goldfish ranchu 需要 qemud `"gps"`，不搬 | 要在 cvd config 里启 `enable_gnss_grpc_proxy`；Windows 启动器要给它串口/其它入口 |
| RIL / modem | **用 cf**：`libcuttlefish-rild` + `libcuttlefish-ril-2` + host `modem_simulator`（vsock）；数据两边共享 | 不改 |
| 音频 | **用 cf**：`audio.primary.cutf`（tinyalsa 0/0）+ wrapper；可选拷 Goldfish `audio/policy/*.xml` | 都是 ALSA card 0；goldfish ranchu HIDL 没收益；需 boot 验证 ALSA 卡 |
| 相机 | **用 cf**：2.7 google；legacy 2.4 低优先 | JSON 已共享 |
| 输入 | **用 cf** `vsoc_input_service`；若走 crosvm `--multi-touch`，从 Goldfish 拷 `qwerty.kl` / idc | 低风险 |
| 多屏 | **用 cf**：`screen_connector` / `cvd_config`；不搬 MultiDisplayProvider | |
| 图形 | **用 cf**：`hwcomposer.ranchu` + `minigbm` + gfxstream（与 EasyDroid 现在能 boot 的组合相同：`ro.hardware.gralloc=minigbm`、`hwcomposer=ranchu`、`egl=emulation`、`gltransport=virtio-gpu-asg`；见 `crosvm_manager.cpp` L127-132） | |
| nativebridge | cf `vsoc_x86_64/BoardConfig.mk` 已声明 arm64+arm（L33-41），可把 EasyDroid 的 `nativebridge.mk`（libndk/houdini）拷进 Flounder，按需调整 `TARGET_COPY_OUT_*`、sepolicy | 需验证 translator 的 ABI/路径与 cf 的 abilist 匹配；这是 EasyDroid 差异化的关键 |
| 品牌 | 复用 EasyDroid `branding/`、Lawnchair、`config.fs`、`PRODUCT_LOCALES` 等（拷文件，不改原 product） | |

### 2.3 AIDL / HIDL 说明

本树（A12）里 Goldfish 的 wifi（@1.0）、sensors（@2.1）、gnss（@2.0）、health（@2.1）、audio（@6.0）、
camera（@2.4/2.7）、radio（@1.x）**全是 HIDL**；Cuttlefish 的 keymint / weaver 等已是 AIDL，gatekeeper 等仍是 HIDL。
→ **这次补 Wi‑Fi / health 不需要 HIDL→AIDL 迁移**：`android.hardware.wifi@1.0-service` 是 HIDL 服务，
VINTF 用 `<hal format="hidl">` 声明。以后若跟 AOSP 13+ 升，两边都已有 AIDL 版本，届时按新树走（本计划不涉及）。

### 2.4 EasyDroid 的 Windows crosvm 启动适配（真正的硬骨头）

现状（`crates/easydroid-core/src/emulator.rs` 的 `build_crosvm_launch_spec`）：

- `--gpu backend=gfxstream,...,displays=[[mode=windowed...]]`、`--input mouse[path=dummy]`、
  `--battery type=goldfish`；
- `-b ro=…,path=` 5 个分区镜像（system / vendor / userdata / product / system_ext）；
- `-i <ramfs>`、`-p "... androidboot.hardware=ranchu androidboot.hardwareegl=emulation androidboot.qemu.gltransport.name=virtio-gpu-asg ..."`；
- `--serial ...`；末尾以 `kernel-ranchu` 作为内核。
- 即 **Goldfish 布局**：5 个分区镜像 + initramfs + 内核命令行 + qemu pipe 图形传输。

Cuttlefish（`host/libs/vm_manager/crosvm_manager.cpp`）：

- `--bios=<u-boot.rom>`（L397）+ `--rwdisk=overlay.img --rwdisk=persistent_composite.img`（L248-253，盘列表见
`assemble_cvd/flags.cc` L707-717）+ `--cid=<vsock cid>`（L296）+ `--tap-fd`（L52 / L268-269）+
  `--wayland-sock`（L240）+ 多端口 virtio-console（hvc0/1/2/3/5…）+ `--socket` 控制 +
  `--shared-dir`（virtiofs）+ `--pstore` / `--rw-pmem-device`。
- **没有** `--kernel/-i`；启动参数走 boot.img 的 bootconfig（`BOARD_BOOTCONFIG`，L213 `androidboot.hardware=cutf_cvm`）；
  分区在 `super.img`（动态分区）；AVB 开着。

→ **结论：现有 Windows 启动器不改就 boot 不了 cf 镜像。** 两条路：

**A（必须，唯一交付路径）：沿用 EasyDroid 的 Windows `crosvm.exe` + WHPX，做启动适配层。**

> 按用户的硬性要求，A 是唯一交付形态；B 只能当测试台。下面的 1–5 就是 A 的具体工作项。

1. `--bios` 传 `u-boot.rom`（`device/google/cuttlefish_prebuilts/bootloader/crosvm_x86_64/u-boot.rom`）。
   本地 `crosvm.exe run --help` 已确认支持 `--bios`；hypervisor 用 `--hypervisor whpx`（EasyDroid 现有启动 spec 即如此）。
2. 盘：不需要自己解析 super —— 只需要 `assemble_cvd` 生成的 composite 盘
   （`overlay.img`、`persistent_composite.img`）。它们由 cf host 工具（`mk_cdisk` / `image_aggregator` /
   `CreateCompositeDisk`，Linux 侧）生成：**可先在 Linux 上生成只读的 `overlay.img` 随镜像发布**，
   `persistent_composite.img`（userdata）首次启动前生成或给一个空白模板。需要在 Windows 复刻/移植这段组装
   （或把 assemble_cvd 拆出来）。注意这两个盘内含 GPT + 多分区（super / boot / vendor_boot / vbmeta…），不是单文件。
3. `--cid`（vsock）、多端口 virtio-console（hvc）——本地 crosvm 有 `--vsock` /
   `--serial hardware=virtio-console`（已确认）；但 hvc 编号与 `ro.boot.*` 端口要对齐 cf
   （`vsoc_input_service -touch_port=${ro.boot.vsock_touch_port}` 等）。不启 `vsoc_input_service`
   也可先用 crosvm 自己的 `--multi-touch` / `--keyboard`（cf 在 VNC/WebRTC 下就是这么做的）。
4. **网络**：本地 crosvm 的 `run --help` **没有** `--net` / `--tap-fd`，只有 `--vhost-user`（`type=net`）。
   → Windows 上要么接 vhost-user-net 后端（slirp 等），要么接受「Flounder on EasyDroid 无网络」。
   **Wi‑Fi 不能作为 Windows 首启 M1 的验收项**；Wi‑Fi 的 HAL 调试可以在 Linux 测试台上做，
   但最终验收必须在 Windows 原生 crosvm 上复现（前提是先有 Windows 侧的网络后端）。
5. 显示：继续用 `--gpu backend=gfxstream,displays=[[windowed]]`；`ro.hardware.egl=emulation` /
   `gltransport=virtio-gpu-asg` 由 bootconfig 里的 `androidboot.hardware.egl=emulation` 等提供。
   cf 的 `--wayland-sock` 是 Linux 显示路径；Windows 用 EasyDroid 的 windowed gfxstream 路径——需确认
   u-boot 引导后 guest 也能读到这些 `androidboot.*`（在 bootconfig 里，非 cmdline）。

**B：Linux KVM + stock `cvd`（`launch_cvd`）——只作测试台**：快，但产物不是 EasyDroid 桌面能直接用的，
也不能作为交付或验收依据；只适合快速验证「镜像本身 / 某个 HAL 改动」是否成立。

> 关键含义：**「把 Goldfish HAL 搬到 Cuttlefish」的瓶颈不在 HAL 代码，在启动链与网络后端。**
> 按硬性要求，重心只能放在 A 的 Windows 启动适配；B 的结论必须回到 Windows 原生复现才算数。

### 2.5 改名矩阵（Flounder）

| 项 | 处理 | 说明 |
| --- | --- | --- |
| `PRODUCT_NAME` | 改：`flounder_x86_64`；`COMMON_LUNCH_CHOICES` 同 | `lunch flounder_x86_64-userdebug`；产物在 `out/target/product/flounder_x86_64` |
| `PRODUCT_BRAND` / `PRODUCT_MANUFACTURER` / `PRODUCT_MODEL` | 改：`EasyDroid` / `EasyDroid` / `Flounder x86_64 phone` | 对应 `ro.product.*`；`ro.soc.manufacturer` 跟随 |
| `PRODUCT_DEVICE` | **第一版不改**（保持 `vsoc_x86_64`） | 改了会动 `TARGET_DEVICE` / `PRODUCT_OUT` / `ro.product.device`；`TARGET_DEVICE_DIR` 按 `device/*/<product_device>` 找 BoardConfig，需目录同名。cf 的 mk 里没有 `TARGET_DEVICE` 引用（grep 空）→ 可作第二步验证后再改 |
| `TARGET_BOARD_PLATFORM` | **不改**（`vsoc_x86_64`） | 改了会动 HAL 模块/soong 选择 |
| `TARGET_BOOTLOADER_BOARD_NAME` | **不改**（`cutf`） | |
| `androidboot.hardware` / init rc 名 | **不改**（`cutf_cvm`；`init.cutf_cvm.rc`、`ueventd.rc`） | 改了 init 找不到 rc、sepolicy 标签也变 |
| `ro.hardware.{gralloc,hwcomposer,egl,vulkan,gltransport}` | 不改（由 bootconfig 下发） | |
| vendor（分区 / `ro.product.vendor.*`） | 自动由 PRODUCT_* 派生；Flounder 在 cf 的 `shared/device.mk` 之上追加 | 不需要另建 vendor 目录 |
| host / cvd 侧 | 不改：`cvd_config_phone.json`、`cuttlefish_config.json`、vsock 端口、实例名 | host 契约，改名的成本 >> 收益 |
| 开机动画 / Launcher / wallpaper | 用 EasyDroid 的（拷到 Flounder 目录并在 flounder.mk 引用） | `/product/media/bootanimation.zip`、`ro.config.wallpaper` 路径 EasyDroid 已验证 |
| 用户可见 `Flounder` 字符串 | 只在 PRODUCT_* + 文档/README | 注意 "Flounder" 是 Google Nexus 9 代号，发布前过商标检查（`TRADEMARK.md`） |

### 2.6 许可 / ATTRIBUTIONS

- Goldfish（`device/generic/goldfish`）与 Cuttlefish（`device/google/cuttlefish`）都是 Apache-2.0；
  goldfish 的 `Android.bp` license 块含 Apache-2.0 + BSD，cuttlefish 含 Apache-2.0 + MIT。拷源码时保留原版权头、
  `NOTICE`、`MODULE_LICENSE_*`（goldfish 有 `audio/NOTICE`、`radio/rild/NOTICE`、`radio/RadioConfig/NOTICE`、
  `audio/MODULE_LICENSE_APACHE2`、`radio/rild/MODULE_LICENSE_APACHE2`）。
- 新目录 `device/google/flounder/Android.bp` 必须带 `package{default_applicable_licenses}` + `license{...}`
  （本树 A12 强制 license 元数据）；照抄 cf 的写法；若拷贝 goldfish 文件，licence_kinds 再加 BSD。
- 构建自动生成 NOTICE：`build/make/core/Makefile` L1190-1300 → `$(PRODUCT_OUT)/obj/NOTICE*.txt/xml` 与
  `<partition>/etc/NOTICE.xml.gz`（vendor / product / system_ext）。Flounder 首次 build 后检查
  `out/target/product/flounder_x86_64/obj/NOTICE_VENDOR.txt` 是否包含新增模块
  （`android.hardware.wifi@1.0-service`、health、`libwifi-hal-emu`），以及 `vendor/etc/NOTICE.xml.gz`。
- 从 Goldfish 拿来的预编译（nativebridge 的 libndk / houdini）有独立专有许可，**不进 repo**；
  沿用 EasyDroid 的下载/哈希策略（`docs/licensing.md`、`TRADEMARK.md`）。Flounder 只引用其构建规则。
- 内核（GKI 5.10，GPLv2）与 u-boot（GPLv2）prebuilts 是独立组件，不改。

---

## 3. Cuttlefish 已经做得更好 / 不同的地方

- **现代启动链**：GKI 5.10 + boot header v4 + vendor_boot + u-boot + A/B + Virtual A/B + 动态分区 + AVB
  （`BOARD_USES_GENERIC_KERNEL_IMAGE := true`，L250）。远好于 goldfish 的 `kernel-ranchu` + initrd + 5 个裸分区 + 关 AVB
  （EasyDroid 的 `QEMU_DISABLE_AVB := true` / `BOARD_AVB_ENABLE := false`）。
- **native bridge 已在 board 层声明**：`vsoc_x86_64/BoardConfig.mk` L33-41（arm64 + arm、`arm64-v8a`、`armeabi-v7a armeabi`）。
  EasyDroid 不必再补 BoardConfig 的 `TARGET_NATIVE_BRIDGE_*`（goldfish `emulator64_x86_64_arm64` 里的那套），
  装 translator 即可——Flounder 更容易保留 EasyDroid 的 ARM 兼容卖点。
- **宿主工具链与自动化**：`assemble_cvd` / `run_cvd` / `launch_cvd` / `stop_cvd` / `restart_cvd` / `powerwash_cvd`、
  `config_server`（vsock）、`fetch_cvd`、`cvd_status`、`cvd-host_package`（可复现 tar，`build/cvd-host-package.go`）、
  `cvd-host_package` 进 `droidcore`（`host_package.mk`）；多实例（多 CID）、`--protected-vm`、pstore、sandbox/seccomp、`--no-smt`。
- **安全 / 密钥**：KeyMint、gatekeeper remote、`secure_env`、confirmationui（host `confui`）、weaver、oemlock、
  authsecret（AIDL 版本）；Goldfish 是 keymaster 4.1 software + gatekeeper software。
- **HAL 表面更大**（§1.3 清单）：weaver、oemlock、memtrack、fastboot、boot@1.2、health storage、power.stats、
  rebootescrow、contexthub 1.2、drm widevine 等 Goldfish 没有或版本更旧。
- **Bluetooth**：btlinux HAL（`android.hardware.bluetooth@1.1-service.btlinux`）+ host `bt_connector` /
  `bt_vhci_forwarder`（`init.vendor.rc` 的 `bt_vhci_forwarder` 服务），比 goldfish 的 `service.sim`（进程内模拟）
  更接近真机栈；Bluetooth audio HAL 也更新到 2.1（goldfish 2.0）。
- **输入 / 显示 / 摄像头服务化**：`vsoc_input_service`、`screen_connector` + `websocket`（WebRTC 推流）、`wayland`、
  `graphics_detector`、`image_aggregator`（composite 盘）、`allocd`（host 共享内存分配）、
  `cuttlefish_sensor_injection`（DATA_INJECTION 测试能力）。
- **现代系统特性**：updatable APEX（`updatable_apex.mk`）、userspace reboot、generic ramdisk、
  `PRODUCT_FS_COMPRESSION := 1`、`ro.hardware.virtual_device=1`、`virtual_ab_ota/compression.mk`、checkpoint GC、
  `BOARD_MOVE_RECOVERY_RESOURCES_TO_VENDOR_BOOT`。
- （判断，非本树证据）Cuttlefish 在 AOSP 是活跃跟踪 AOSP 的设备，长期维护性优于 goldfish。

---

## 4. 分阶段计划与工作量

前提：服务器 48 vCPU / 47 GiB；**无 KVM**；ccache 0.0 GiB（冷）；AOSP 文档记录冷 build 约 61.7 CPU·h / 124k edges，
4 CPU 的 CI 要 4–8 h（`docs/aosp12-build.md`）。本机 48 核、已有 easydroid out（不同产品，复用有限）→
cf 首次全量 build 预计 **3–6 h 挂钟**。

| 阶段 | 内容 | 预计 | 验证标准 |
| --- | --- | --- | --- |
| P0 ✅ | 只读盘点 + dry lunch + 本文件 | 已做（~1 h） | 有结论、有路径 |
| **P1 今晚可做，零风险** | `device/google/flounder/` 骨架（纯改名，无功能改动）+ dry lunch | 0.5–1 h | `lunch flounder_x86_64-userdebug` exit 0；`get_build_var PRODUCT_NAME=flounder_x86_64`、`PRODUCT_MODEL=Flounder x86_64 phone`；包清单与 `aosp_cf_x86_64_phone` 一致（仅名） |
| P2 次日起 | 基线 build：`aosp_cf_x86_64_phone-userdebug` 完整镜像（`m`），或直接 Flounder；cvd-host_package 仅测试台用 | 3–6 h 机器时间 | `out/target/product/vsoc_x86_64/{super.img,boot.img,vendor_boot.img,vbmeta.img,…}`；无 soong 错 |
| P3 | **启动（必须 Windows 原生）**：做 §2.4-A 的 Windows `crosvm.exe`/WHPX 启动适配上机；Linux KVM cvd 仅可选测试台 | 1–3 天 | **在 Windows 原生 crosvm**：`adb devices` 可见；`getprop sys.boot_completed` = 1；`dumpsys SurfaceFlinger` 有显示；`ro.product.model` = Flounder x86_64 phone |
| P4 | Goldfish 电量：health 替换 + `goldfish_battery` + crosvm `--battery` | 0.5–1 天 | `dumpsys battery` 的 level/status 随 crosvm `--battery` 变化（不再固定 85%）；`lsmod` / power_supply 正常；无 health 相关 avc |
| P5 | Wi‑Fi：wifi HAL service + `BOARD_WLAN_DEVICE=emulator` + `libwifi-hal-emu` + VINTF/SELinux（可选 hostapd） | 1–2 天（不含网络后端） | 先在 Linux 测试台调 HAL（可选），**最终在 Windows 原生 crosvm**（需先有网络后端）：`lshal` 有 `android.hardware.wifi`、`cmd wifi status`、扫到 `virt_wifi` 对端并可连接 |
| P6 | 传感器数据源 / GNSS（cf gnss_grpc_proxy 接入）/ 输入 keylayout / 多屏 | 2–4 天（可拆） | 可选；`lshal` 出现对应服务；sensor 有非 mock 数据；输入事件可用 |
| P7 | 品牌（bootanim / wallpaper / Launcher）、nativebridge、`PRODUCT_DEVICE` 改名、CI/文档 | 1–2 天 | 发布规范检查（`scripts/ci_validate.py` 类）通过；EasyDroid 安装包可试 |
| 合计 | 到「Windows crosvm 可 boot + 动态电量 + 音频」约 **4–7 天**（不含 Wi‑Fi/网络后端）；含 Wi‑Fi 且网络解决 **+2–4 天** | | |

**验收规则（硬性）**：每一阶段的结果都必须在 **Windows 原生 `crosvm.exe`（WHPX）** 上复现；
Linux 测试台（KVM + cvd）或 WSL 上的结果只用于诊断，**不算通过**。

**最小首个里程碑（M1 / Flounder-1）** 定义（建议）：

> `flounder_x86_64` 产品（继承 Cuttlefish x86_64 phone 的全部功能）：
> **能通过 EasyDroid 现有 Windows crosvm 启动到 `sys.boot_completed=1`**；有显示、adb 可用、
> `ro.product.model = Flounder x86_64 phone`；电量来自 crosvm `--battery type=goldfish` 的动态值（不是写死 85%）；
> 音频（`dumpsys media.audio_flinger` 能看到输出，走 cf 的 `audio.primary.cutf`）。

- 不进 M1：Wi‑Fi、GNSS、真实传感器、多屏、OTA、蓝牙。
- 音频受「ALSA 卡来源不明」风险影响（§6 风险 9）：若实测无卡，M1 可先把音频降级为「should-have」，
  不阻塞 boot / 电量。
- **仅测试台（不计交付、不算 M1 通过）**：有 KVM 的 Linux 上 stock `aosp_cf_x86_64_phone` + `cvd-host_package` 能 boot
  ——只能验证镜像本身，不能替代 Windows 原生验收。

验证命令清单（M1）：

```text
adb devices
adb shell getprop sys.boot_completed          # 1
adb shell getprop ro.product.model            # Flounder x86_64 phone
adb shell dumpsys SurfaceFlinger | head -40   # 有显示
adb shell dumpsys battery                     # level/status 随 --battery 变化
adb shell dumpsys media.audio_flinger | head  # 音频输出存在
adb shell lshal | grep -E 'health|audio|wifi|sensors'
adb logcat -b all | grep -E 'avc: denied|VINTF' # 无 fatal
```

---

## 5. 今晚就能做、且不影响当前 EasyDroid 的快赢

1. **本文件**（0 风险）。
2. **Flounder 产品骨架（纯改名）**：在 `device/google/flounder/` 新建 `AndroidProducts.mk` / `flounder_x86_64.mk` /
   `BoardConfig.mk` / `Android.bp`（license）；不改任何既有文件；再 `lunch flounder_x86_64-userdebug`（dry，不 build），
   验证 exit 0 + 包清单与 cf 一致。风险：只是多一个 product；下次 Android build 会重新 soong 解析（多几十秒），
   不影响现有 out 里的镜像。**不要在 EasyDroid 构建进行时做**（当前只有 kernel make，OK）。
3. **把 health 替换 / wifi HAL 两段草稿写成未应用的补丁**（`patches/` 或文档附录），等 P2 基线 boot 后再应用。
4. **保存基线**：`/tmp/cf_packages.txt`（881）与 `/tmp/ed_packages.txt`（860）已在服务器；可拷回仓库做后续 diff 基线。
5. **不在今晚做**：任何 `m` / `ninja`、`launch_cvd`、改 `device/google/cuttlefish` / `device/generic/goldfish` /
   `device/easydroid/easydroid_x86_64`、`repo sync`、装 `cuttlefish-common`。

---

## 6. 风险 / 阻塞 / 待验证

| # | 风险 | 证据 / 影响 | 缓解 |
| --- | --- | --- | --- |
| 1 | AOSP 服务器无 KVM | `/dev/kvm` 不存在；WSL2 且 `cpuinfo` 无 `vmx\|svm` → 不能 `launch_cvd` | 验收只能在 **Windows 原生 crosvm（§2.4-A）**；服务器只做 build；Linux KVM 仅可选测试台 |
| 2 | Windows crosvm 无网卡后端 | `crosvm.exe run --help` 无 `--net` / `--tap-fd`，只有 `--vhost-user`（type=net） | M1 不含网络；以后接 vhost-user-net（slirp）后端 |
| 3 | cf 镜像不能直接被现有启动器 boot | 见 §2.4：需要 `--bios`、composite 盘、vsock、bootconfig | 做启动适配层（唯一交付路径）；Linux KVM 上 stock cvd 只作镜像/HAL 测试台 |
| 4 | 改名的连带坑 | `TARGET_DEVICE_DIR`、init rc、`ro.boot.hardware` 等 | 只改 PRODUCT_* 用户可见项；`PRODUCT_DEVICE` 最后再动 |
| 5 | checkout 缺目录 | `vendor/google_devices`（仅 PRODUCT_SOONG_NAMESPACES 引用；lunch 通过）；`system/bt/vendor_libs/linux/sepolicy`（BoardConfig L160 引用，目录不在） | 首次 build 前确认；btlinux sepolicy 若缺 → 运行期 avc；可先 `TARGET_USE_BTLINUX_HAL_IMPL := false`（回退 remote/sim）或补齐该 repo |
| 6 | 包体变大 | cf super 7 GiB + userdata 6 GiB（默认）+ min disk 10 GiB；EasyDroid 现 mini160 小得多 | 调整 EasyDroid 的镜像列表 / 磁盘检查 / 下载体积；第一批可 `PRODUCT_PACKAGES` filter-out 非必需 app |
| 7 | AVB / OTA 策略冲突 | EasyDroid 现在关 AVB（`QEMU_DISABLE_AVB := true`、`BOARD_AVB_ENABLE := false`）；cf 是 AVB + A/B + vbmeta | 明确 Flounder 是否保留 AVB；若关，要同步改 u-boot/boot 流程 |
| 8 | `libwifi-hal-emu` 与 `virt_wifi` 是否兼容未验证 | goldfish HAL 为 mac80211_hwsim 写的；cuttlefish `setup_wifi` 用 `virt_wifi` | 先在测试台验证，再在 Windows 原生复现；不行就换 HAL 后端 |
| 9 | `audio.primary.cutf` 的 ALSA 卡来源不明 | GKI 5.10 模块集无 `virtio_snd.ko`；cf `BOARD_BOOTCONFIG` 又有 `snd-hda-intel.enable=0` | boot 后 `/proc/asound/cards`、`tinymix` 实测；无声再决定换 goldfish audio 或补内核模块 |
| 10 | 「Flounder」商标 | 是 Google Nexus 9 代号 | 发布前走 `TRADEMARK.md` 检查 |
| 11 | 与当前 EasyDroid 工作并发 | 服务器在跑 `/root/kernel-audio` 内核 make；Android build 共用 out/soong | 任何 lunch/build 前先 `ps` 确认无 soong/ninja；不要在其构建期间加产品文件 |
| 12 | 树是 repo 管理、sc-release 快照 | 直接改 `device/google/cuttlefish` 会被 `repo sync` 覆盖/产生 diff | 全部放 `device/google/flounder` overlay，用 `inherit`，不改上游 |

---

## 附录 A：本次证据命令（可复现，只读）

```bash
ssh root@100.102.154.42
cd /root/easydroid-aosp

# 产品
grep -n "cf_x86_64_phone" device/google/cuttlefish/AndroidProducts.mk
ls device/google/cuttlefish/vsoc_x86_64/{BoardConfig.mk,kernel.mk,bootloader.mk,phone/aosp_cf.mk}

# dry lunch
source build/envsetup.sh && lunch aosp_cf_x86_64_phone-userdebug
get_build_var PRODUCT_PACKAGES | tr ' ' '\n' | grep -E 'wifi|sensor|gnss|health' | sort

# wifi 证据
grep -n 'hardware.wifi' device/google/cuttlefish/shared/config/manifest.xml
grep -n 'wifi' device/google/cuttlefish/shared/device.mk

# health 证据
sed -n '55,80p' device/google/cuttlefish/guest/hals/health/health.cpp

# Goldfish 对照
grep -n 'health@2.1-impl\|wifi@1.0-service\|sensors@2.1-service.multihal\|gnss@2.0-service.ranchu\|netmgr\|wifi_forwarder\|hostapd' \
  device/generic/goldfish/64bitonly/product/vendor.mk

# 无 KVM
ls -la /dev/kvm; grep -c -w 'vmx\|svm' /proc/cpuinfo

# 恢复当前产品的 lunch
lunch easydroid_x86_64-userdebug
```

（以上 lunch 会写 `out/soong` 的 dumpvars；已恢复。未执行 `m`。）

本地（Windows）：

```powershell
D:\easydroid\artifacts\android12-crosvm-2026-12-19\crosvm.exe run --help
# 有 --bios / --vsock / --serial(hardware=virtio-console) / --battery / --vhost-user；
# 无 --net / --tap-fd。
```

## 附录 B：本次拿到的包清单要点（用于后续 diff 基线）

- `aosp_cf_x86_64_phone`（881）：`android.hardware.wifi@1.0`（仅接口库）、`wpa_supplicant`、`wificond`、`setup_wifi`、
  `android.hardware.sensors@2.1-service.mock`、`android.hardware.gnss-service.example`、
  `android.hardware.health@2.1-impl-cuttlefish`、`android.hardware.health.storage-service.cuttlefish`、
  `audio.primary.cutf`、`android.hardware.audio@6.0-impl`、`android.hardware.camera.provider@2.7-service-google`、
  `android.hardware.bluetooth@1.1-service.btlinux`、`libcuttlefish-ril-2`、`libcuttlefish-rild`。
- `easydroid_x86_64`（860）：`android.hardware.wifi@1.0-service`、`hostapd`、`hostapd_nohidl`、`dhcpclient`、`netmgr`、
  `wifi_forwarder`、`mac80211_create_radios`、`android.hardware.sensors@2.1-service.multihal` +
  `android.hardware.sensors@2.1-impl.ranchu`、`android.hardware.gnss@2.0-service.ranchu`、
  `android.hardware.health@2.1-impl`、`android.hardware.health.storage@1.0-service`、
  `android.hardware.audio@6.0-impl.ranchu`、`android.hardware.audio.service`、`libgoldfish-rild`、
  `qemu-props`、`qemu-adb-keys`、`EmulatorRadioConfig`。
- 这些清单保存在服务器 `/tmp/cf_packages.txt`、`/tmp/ed_packages.txt`（可另存回仓库）。
