# EasyDroid browser + WebView modernization

Date: 2026-12-25 (deadline 23:30)  
Scope: **browser + WebView only** on the AOSP 12 x86_64 guest (`images-mini160`). Other AOSP apps are handled by the `modernize` agent.

**Status: browser/WebView image is BUILT and offline-verified; crosvm boot verification is PENDING** (lead held the crosvm slot for audio/net/gpu work; this agent never started a crosvm or stopped any process).

Artifact (browser/WebView base for the final merge):
`D:\crosvm-exp\modern-apps\webmodern\images\product.img`
- size **1,018,339,328** bytes
- sha256 **c33008f9233cae6e256f2c98b5c393c4d09e38f61e7d1af1ac328a5f62d89ef3**
- md5 `67dcc842caa7d72a63a7669eea8f6dc3`
- free after changes: 51,877 blocks = 212,488,192 B (~202.6 MiB), 835 free inodes
- `e2fsck -fn` clean
- Only `product.img` is modified. `system.img`, `vendor.img`, `userdata.img`, `ramdisk.img`, `kernel-ranchu` are untouched.

Lead's merge decision: `modernize` copies this image and injects its 10 app dirs (Fossify*/HeliBoard/OpenCamera, ~118 MB) plus `/bin/easydroid-modernize.sh` and `/etc/init/zz-easydroid-modernize.rc` (distinct paths), then delivers `D:\crosvm-exp\modern-merged\product.img`. The 202.6 MiB free space is enough for that set. This agent does not inject modernize's files.

---

## 1. Inventory of the current image (before changes)

Source images: `D:\crosvm-exp\images-mini160\{system,product}.img`. `product.img` before changes: 284,336,128 B, md5 `d4c60927ca0e35935d4bb6962c34c2cc`, 69,418 blocks, 661 free blocks (2,707,456 B). `system.img`: 731,136,000 B, 2,504 free blocks (~10.3 MB).

Build identity from `/system/build.prop` / `/product/build.prop`:
- fingerprint `EasyDroid/easydroid_x86_64/easydroid_x86_64:12/SP1A.210812.016.C2/root12122327:userdebug/test-keys`
- Android 12, SDK 31, ABI `x86_64`; `ro.build.type=userdebug`, `ro.debuggable=1`, `ro.secure=1`, security patch 2021-10-05
- kernel cmdline used by the run script: `androidboot.selinux=permissive`

| Role | Path in `product.img` | Package | Version | minSdk / targetSdk | ABI | Signing cert SHA-256 | Size | Notes |
|---|---|---|---|---|---|---|---|---|
| "Browser" entry | `/app/Browser2/Browser2.apk` | `org.chromium.webview_shell` | 1.0 (vc 1) | 31 / 29 | none (pure Java, uses system WebView) | AOSP testkey `a40da80a…f5dc` | 66,972 B | Label "WebView Shell", launchable "WebView Browser Tester". **This is the Chromium WebView shell test harness, not a real browser.** It renders with the system WebView (91). |
| System WebView | `/app/webview/webview.apk` | `com.android.webview` | 91.0.4472.114 (vc 447211456) | 21 / 31 | `x86_64` | AOSP testkey `a40da80a59d170caa950cf15c18c454d47a39b26989d8b640ecd745ba71bf5dc` | 192,761,764 B | Label "Android System WebView". Monolithic standalone build: one `lib/x86_64/libwebviewchromium.so` (85,785,576 B), no `uses-library`/Trichrome library, no `sharedUserId`. Meta-data `com.android.webview.WebViewLibrary=libwebviewchromium.so`. |

- There is **no Chrome** (`com.android.chrome`), **no Google WebView** (`com.google.android.webview`) and **no Trichrome library** (`com.google.android.trichrome`/`TrichromeLibrary`). `/system/app`, `/system/priv-app`, `/product/app`, `/product/priv-app` were listed with debugfs; `/system/system_ext` is empty; the apex list has no WebView apex. `aapt2 dump badging` on all browser/WebView APKs found none.
- The old WebView has precompiled oat: `/app/webview/oat/x86_64/{webview.odex (62,384 B), webview.vdex (122,940 B)}`; Browser2 likewise (`Browser2.odex`, `Browser2.vdex`).
- Framework WebView provider config (from `framework-res.apk`): `res/xml/config_webview_packages.xml` contains only
  ```xml
  <webviewproviders>
    <webviewprovider description="Android WebView"
                      packageName="com.android.webview" availableByDefault="true"/>
  </webviewproviders>
  ```
  (the AOSP 12 default; **no `<signature>` entries**). `framework-res.apk` is signed with the AOSP **platform** key, SHA-256 `c8a2e9bc…92ab8`; current image's framework-res is byte-identical to `D:\crosvm-exp\framework-res-original.apk` (md5 `0fe96c9e…63e4`).

Evidence commands:
```
debugfs -R 'ls -l /app' product.img ; debugfs -R 'ls -l /app/webview' product.img
debugfs -R 'ls -l /app/Browser2' product.img
aapt2 dump badging inventory/Browser2.apk
aapt2 dump badging inventory/webview.apk
apksigner verify --print-certs inventory/webview.apk
aapt2 dump xmltree --file res/xml/config_webview_packages.xml framework-res-original.apk
```

---

## 2. Upgrade feasibility on Android 12 x86_64

### 2.1 How AOSP 12 chooses and validates a WebView provider (source evidence)

AOSP 12 sources (`refs/heads/android12-release`):

- [`WebViewUpdateServiceImpl.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/webkit/WebViewUpdateServiceImpl.java)
  - `validityResult()` requires: `targetSdkVersion >= 31` (`UserPackage.MINIMUM_SUPPORTED_SDK = Build.VERSION_CODES.S`, see [`UserPackage.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/core/java/android/webkit/UserPackage.java)), a valid version code, a valid signature, and the WebView library meta-data (`WebViewFactory.getWebViewLibrary(...) != null`).
  - `providerHasValidSignature()` skips the signature check when the **build** is debuggable, and allows any **system app** regardless of signature. That is only about choosing a provider; it does **not** bypass PackageManager's signature-update check (next bullet).
  - `getValidWebViewPackagesAndInfos()` only considers packages listed in `config_webview_packages`; the user-chosen provider comes from `Settings.Global.WEBVIEW_PROVIDER` (key `webview_provider`), and can be changed with `cmd webviewupdate set-webview-implementation <package>` (shell command: [`WebViewUpdateServiceShellCommand.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/webkit/WebViewUpdateServiceShellCommand.java)).
- [`SystemImpl.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/webkit/SystemImpl.java) parses `com.android.internal.R.xml.config_webview_packages` from framework resources. Therefore a **different package name** (e.g. `org.cromite.webview`) would require editing that XML inside `framework-res.apk` (or an RRO overlay over it) and re-signing framework-res with the platform key. Possible, but invasive; unnecessary here.
- [`PackageManagerServiceUtils.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/pm/PackageManagerServiceUtils.java) `verifySignatures()` throws `INSTALL_FAILED_UPDATE_INCOMPATIBLE` if the APK signature does not match the previously installed package; there is **no debuggable-build bypass** in this path. A reused `userdata.img` that still has the old `com.android.webview` (testkey-signed) would reject a differently signed same-package APK. This is why the new WebView was re-signed with the AOSP **testkey** (see §3).

### 2.2 Browser candidates

| Candidate | Version / date | x86_64? | Runs on API 31? | License | Verdict |
|---|---|---|---|---|---|
| **Cromite (ChromePublic x64)** | 153.0.8010.37, release 2026-09-15 | yes (`x86_64`, `native-code:'x86_64'`) | yes: minSdk 29, targetSdk 36 | GPL-3.0 (`uazo/cromite`) | **Chosen.** Standalone Chromium 153 fork with ad-blocking/privacy, no GMS dependency, full browser (`VIEW http/https/BROWSABLE`, launcher alias `com.google.android.apps.chrome.Main` → `ChromeTabbedActivity`). |
| Brave (BraveMonox64.apk) | 1.101.68, 2026-12-22 | yes, 408,709,348 B | not tested; Android APK | MPL-2.0 | Viable fallback but larger; not chosen. |
| Fennec F-Droid | 162.0.1, F-Droid index | **no** — only 64-bit ARM and 32-bit ARM entries | — | MPL-2.0 | Not usable on x86_64. |
| Chromium (F-Droid, `org.chromium.chrome.fdroid`) | 160.0.8195.60 | **no** — `arm64-v8a` only | — | BSD-style | Not usable. |
| Chromium snapshot `AndroidDesktop_x64` | rev 1782271; zip 519,424,093 B → `apks/{ChromePublic.apk (431 MB), SystemWebView.apk (423 MB), ContentShell.apk, SystemWebViewShell.apk}` | yes (x64 build) | trunk build; `minSdk` not checked | open-source Chromium (BSD-3) | Fallback / future newer-WebView source; not chosen for the deadline (download via GCS was very slow from here; trunk). |
| Mull (DivestOS) / Vanadium (GrapheneOS) | — | arm64-oriented / OS-integrated | — | — | Not feasible quickly on generic AOSP 12 x86_64; Vanadium depends on GrapheneOS framework/signing; Mull is not in the main F-Droid index used here. Not pursued. |
| Google Chrome / Google Android System WebView | — | x86_64 exists | yes | proprietary | Not open source; uses Trichrome library and Google signature; excluded. |

The F-Droid checks used the F-Droid index (Tsinghua mirror `fdroid/repo/index-v1.jar`): `org.mozilla.fennec_fdroid` latest three are 162.0.0 arm64, 162.0.1 armeabi-v7a, 162.0.1 arm64; `org.chromium.chrome.fdroid` only 160.0.8195.60 arm64. No F-Droid x86_64 browser was found.

### 2.3 WebView candidates

| Path | Feasibility | Verdict |
|---|---|---|
| **Cromite SystemWebView x64** (v147.0.7727.56, 2026-04-10) | APK's manifest already has `package="com.android.webview"` (no rename needed), targetSdk 36 (≥31), `x86_64`, meta-data `com.android.webview.WebViewLibrary`, **standalone monolithic** (no Trichrome). Original signer `CN=CromiteOrg`; re-signed with AOSP testkey for signature continuity. | **Chosen and installed.** |
| Google `com.google.android.webview` + TrichromeLibrary | Requires Google signature + matching Trichrome shared library; closed source; also not in this image's `config_webview_packages`. | Rejected. |
| Mulch (`us.spotco.mulch_wv`) or any differently-named open-source WebView | Would need adding the package to `config_webview_packages` in framework-res (and changing framework signing) or repackaging the APK under `com.android.webview`; not needed because Cromite's WebView already uses the AOSP package name. | Not needed. |
| Vanadium / GrapheneOS WebView | OS-coupled, requires GrapheneOS framework/signing; not a drop-in for generic AOSP 12. | Rejected. |
| Build latest Chromium from source (`system_webview_apk`, 64-bit) | Correct long-term route but needs a Chromium checkout/build and integration time; not achievable inside this deadline. The Chromium snapshot `AndroidDesktop_x64` zip already contains `SystemWebView.apk` (423 MB), which is the natural next step once the framework/API compatibility is checked. | Future work. |

**Why WebView 147 and not 153?** In Cromite's release history, `x64_SystemWebView.apk` assets stop at **v147** (also present in v144/v143/…); latest v153 (and v148) publish only `x64_ChromePublic.apk` for x64 plus `arm64_SystemWebView.apk`. So the newest available x64 open-source WebView from Cromite is 147.0.7727.56; the browser is the latest 153.0.8010.37 (Sept 2026). That is a solid upgrade from Chromium 91.

### 2.4 Decision

1. Browser: preinstall **Cromite 153** (`org.cromite.cromite`) at `/product/app/Cromite/Cromite.apk`, remove the old WebView Shell test app, make Cromite the default browser via the BROWSER role (boot hook).
2. WebView: replace `/product/app/webview/webview.apk` with **Cromite SystemWebView 147.0.7727.56**, package stays `com.android.webview`, **re-signed with the AOSP testkey**; keep the AOSP framework config unchanged; pin the provider with `cmd webviewupdate set-webview-implementation com.android.webview` in the boot hook. No framework-res edit, no Trichrome, no package rename.
3. Keep hooks separate from the vendor Lawnchair/input/locale script; only `product.img` changes.

---

## 3. Implemented changes

Files under `D:\crosvm-exp\modern-apps\webmodern\` (staging): `downloads/` (original APKs), `build/webview-cromite147-testkey.apk` (re-signed), `inventory/` (extracted original APKs), `work/` (scripts/cmds), `evidence/` (logs and hashes), `images/product.img`, `keys/` (public AOSP testkey/platform keys for reproducibility).

### 3.1 Image operations (product.img only)

- `truncate -s +734003200 product.img` (grow by 700 MiB), `e2fsck -fy`, `resize2fs`.
  - before: 284,336,128 B / 69,418 blocks / 661 free blocks
  - after grow: 1,018,339,328 B / 248,618 blocks / 179,795 free blocks
  - after inject: 248,618 blocks / **51,877 free blocks = 212,488,192 B (~202.6 MiB)**; 445/1280 inodes used (835 free)
  - `e2fsck -fn` afterwards: clean (`product: 445/1280 files (3.6% non-contiguous), 196741/248618 blocks`).
  - The ramdisk fstab used by these runs mounts product as `/dev/block/vdd  /product  ext4  ro,barrier=1  wait,first_stage_mount` (`D:\crosvm-exp\fstab-work\fstab-ranchu-5disk`), so the larger raw ext4 image is a larger block device; there is no fixed-size GPT/super metadata to update.
- Removed: `/app/webview/webview.apk`, `/app/webview/oat/{x86_64/webview.odex,x86_64/webview.vdex}` + dirs; `/app/Browser2/{Browser2.apk,oat/x86_64/Browser2.odex,oat/x86_64/Browser2.vdex}` + dirs.
- Added/replaced (all uid 0, gid 0; SELinux xattr `security.selinux=u:object_r:system_file:s0` set explicitly with debugfs `ea_set`):

| Path | Type/mode | Size (bytes) | Source |
|---|---|---|---|
| `/app/webview/webview.apk` | file 0644 | 366,921,711 | `build/webview-cromite147-testkey.apk` (Cromite SystemWebView 147.0.7727.56, re-signed testkey) |
| `/app/Cromite/Cromite.apk` | file 0644 (dir 0755) | 350,059,855 | `downloads/cromite_browser_v153_x64.apk` (unmodified) |
| `/bin/easydroid-browser.sh` | file 0755 (dir 0755) | 2,621 | `work/easydroid-browser.sh` |
| `/etc/init/zz-easydroid-browser.rc` | file 0644 (dir 0755) | 345 | `work/zz-easydroid-browser.rc` |

- Old WebView and Browser2 APKs are preserved outside the image: `inventory/webview.apk` (192,761,764 B) and `inventory/Browser2.apk` (66,972 B). Restoring the old product.img (untouched `images-mini160/product.img`) is the rollback.
- WebView re-signing:
  ```
  apksigner sign --key keys/testkey.pk8 --cert keys/testkey.x509.pem \
      --v4-signing-enabled false --out build/webview-cromite147-testkey.apk \
      downloads/cromite_webview_v147_x64.apk
  ```
  - original signer: `CN=CromiteOrg` SHA-256 `633fa41d8211d6d0916a819b89668c6de92e64232da67f9d16fd81c3b7e923ff` (same key as the browser)
  - new signer: AOSP testkey SHA-256 `a40da80a59d170caa950cf15c18c454d47a39b26989d8b640ecd745ba71bf5dc` (identical to old WebView)
  - `apksigner verify`: Verifies, v3 scheme true; `zipalign -c -v 4`: Verification successful
  - package/version unchanged by signing: `com.android.webview`, versionCode 772705607, versionName 147.0.7727.56, minSdk 29, targetSdk 36, native-code `x86_64`.

### 3.2 Boot hook

`/etc/init/zz-easydroid-browser.rc`:
```
# EasyDroid: set Cromite as the default browser and pin the modern WebView.
# The script waits for boot_completed + 20s so it cannot race the vendor-side
# Lawnchair/input/locale script (which finishes around boot_completed + 18s).
on property:sys.boot_completed=1
    exec_background u:r:shell:s0 root root -- /product/bin/easydroid-browser.sh
```
`/product/bin/easydroid-browser.sh` (full file at `work/easydroid-browser.sh`):
- `sleep 20`; logs prefix `EASYDROID-BROWSER` to `/dev/kmsg`.
- waits up to 40 s for `cmd package path org.cromite.cromite`.
- loops `cmd role add-role-holder --user 0 android.app.role.BROWSER org.cromite.cromite`, then reads `cmd role get-role-holders --user 0 android.app.role.BROWSER`; retries 12×/3 s. If still not present, retries as uid 2000 via `su 2000 -c 'cmd role add-role-holder …'` (adb-shell uid definitely holds `MANAGE_ROLE_HOLDERS`; verified in AOSP Shell manifest; `RoleService.addRoleHolderAsUser` enforces that permission).
- runs `cmd webviewupdate set-webview-implementation com.android.webview` and logs the current provider from `dumpsys webviewupdate`.
- No launcher/input/locale commands; no UI automation. The role hook depends only on `/product/etc/init` being scanned by init (AOSP 12 init parses `/system/etc/init`, `/product/etc/init`, `/system_ext/etc/init`, `/vendor/etc/init`, `/odm/etc/init`).
- Role/command reference: [`RoleShellCommand.java`](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/service/java/com/android/role/RoleShellCommand.java) and [`Role.md`](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/PermissionController/src/com/android/permissioncontroller/role/Role.md): `cmd role add-role-holder [--user USER_ID] ROLE PACKAGE [FLAGS]`, role name `android.app.role.BROWSER`. Cromite's manifest has an activity filter `VIEW` + `DEFAULT` + `BROWSABLE` for schemes `http`/`https` (no host restriction), which satisfies [`BrowserRoleBehavior`](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/PermissionController/src/com/android/permissioncontroller/role/model/BrowserRoleBehavior.java)'s browser qualification (`queryIntentActivities(...).handleAllWebDataURI` check).

---

## 4. Sources, hashes, licenses

| Component | Source (tag / asset) | Downloaded size | SHA-256 | License |
|---|---|---|---|---|
| Cromite browser 153.0.8010.37 | [release v153.0.8010.37…](https://github.com/uazo/cromite/releases/tag/v153.0.8010.37-11507ac1061b5ea227806f5e84db5a57df6ccf6a), asset `x64_ChromePublic.apk` (2026-09-15) | 350,059,855 B; md5 `f5259af007b32d8124586804b7c77a14` | `f63e0c8e97a1796a82d1d2c18ae13115e5a88184e3911b43f903884fe358306a` | GPL-3.0 (`uazo/cromite`, GitHub API) |
| Cromite SystemWebView 147.0.7727.56 | [release v147.0.7727.56…](https://github.com/uazo/cromite/releases/tag/v147.0.7727.56-271900671db643de04aa9f909f0dcc3415c8b827), asset `x64_SystemWebView.apk` (2026-04-10) | 366,860,074 B original; re-signed **366,921,711 B**; md5 `f11862aa84aaca99c16050dcc36263e1` | original `2e80d9b3fb9cb66fac89091c6efb166b12d969d355ede1ad0fb15ec8e7ceba51`; re-signed **`f4b1a82cbd142a46d038e6376eb1046d744302e9f84391643ba9a91bbfc8a58d`** | GPL-3.0; this copy is modified (re-signed with testkey) — see compliance note |
| AOSP testkey (public test keys) | [build/target/product/security](https://android.googlesource.com/platform/build/+/refs/heads/android12-release/target/product/security/) `testkey.pk8`, `testkey.x509.pem` (also `platform.*` for reference) | small | cert SHA-256 `a40da80a…f5dc` (testkey), platform `c8a2e9bc…92ab8` | Apache-2.0 (AOSP) |
| AOSP 12 WebView/Role sources | links in §2 | — | — | Apache-2.0 |

- **License compliance**: Cromite is GPL-3.0. The WebView APK is redistributed in modified form (re-signed). The corresponding source is the upstream Cromite tag `v147.0.7727.56-271900671db643de04aa9f909f0dcc3415c8b827`; include source offer/attribution in EasyDroid notices before public distribution. The browser APK is the unmodified official Cromite asset. GPL-3.0 requires preserving notices and providing the corresponding source for modified binaries.
- Other candidates: Brave (MPL-2.0), Chromium (BSD-3-Clause), Fennec F-Droid (MPL-2.0), AOSP (Apache-2.0).
- Download note: GitHub release assets were throttled per connection here (~10 KB/s single stream); `work/pardl.py` fetched them with parallel HTTP ranges (~3 MB/s). `work/build_product_local.sh` documents the exact image build.

---

## 5. Verification

### 5.1 Completed offline verification (evidence in `D:\crosvm-exp\modern-apps\webmodern\evidence\`)

- `aapt2 dump badging` on the new APKs:
  - browser: `package: name='org.cromite.cromite' versionCode='801003708' versionName='153.0.8010.37'`, `sdkVersion:'29'`, `targetSdkVersion:'36'`, `native-code: 'x86_64'`, label `Cromite`
  - WebView (signed): `package: name='com.android.webview' versionCode='772705607' versionName='147.0.7727.56'`, `sdkVersion:'29'`, `targetSdkVersion:'36'`, `native-code: 'x86_64'`, label `Android System WebView`, meta-data `com.android.webview.WebViewLibrary`
- `apksigner verify --print-certs` on `build/webview-cromite147-testkey.apk`: **Verifies**, v3 scheme true; signer cert DN `EMAILADDRESS=android@android.com, CN=Android, …`, SHA-256 `a40da80a…f5dc` (AOSP testkey). `zipalign -c -v 4`: success.
- Browser cert: `CN=CromiteOrg`, SHA-256 `633fa41d…23ff`; unmodified.
- debugfs layout: `/app/webview/webview.apk` 366,921,711 B; `/app/Cromite/Cromite.apk` 350,059,855 B; `/bin/easydroid-browser.sh` 0755; `/etc/init/zz-easydroid-browser.rc` 0644; no `/app/Browser2`; no old `/app/webview/oat`; SELinux xattr `u:object_r:system_file:s0` on all new files/dirs (and on the replaced webview.apk). See `evidence/verify-layout.txt`.
- Extracted the two APKs back out of the final image and compared md5 with the sources: match (`evidence/verify-md5.txt`): webview `f11862aa…63e1`, browser `f5259af0…7a14`.
- Final image sha256/md5 in `evidence/final.sha256` and `evidence/final.md5`; `evidence/e2fsck-readonly.log` confirms clean fs.
- `evidence/e2fsck-post.log` shows only expected free-block-count fixups after debugfs writes; final read-only check is clean.

### 5.2 Boot verification checklist — PENDING (do when lead grants a crosvm slot)

Constraints for whoever runs it: **Windows-native crosvm.exe/WHPX + Windows GUI** (not WSL/QEMU); do not start the host adb server (devlog 2026-12-20 §15: it probes 127.0.0.1:5555 and kills slirp). Use the project's guest console pipe (`console-daemon.ps1` + `console-cmd.txt`), or the slot owner's guest shell/adb path. Use the final merged `D:\crosvm-exp\modern-merged\product.img` once modernize has injected its files, or this base `images/product.img` for an isolated browser test.

1. Boot with the current kernel/ramdisk/vendor/system/userdata and the new product.img (the 4th `-b` disk, `ro=true`).
2. Confirm boot still reaches Lawnchair/home and existing `EASYDROID` markers (regression: Lawnchair, input, locale, hardware Vulkan unaffected).
3. Guest checks (expected):
   ```
   getprop sys.boot_completed
   dumpsys webviewupdate | grep -E "Current WebView|Valid package|Invalid package|WebView packages"
     # expect: Current WebView package (name, version): (com.android.webview, 147.0.7727.56)
     #         Valid package com.android.webview (versionName: 147.0.7727.56, versionCode: 772705607, targetSdkVersion: 36) is installed/enabled for all users
   cmd package list packages | grep -E "org.cromite.cromite|com.android.webview"
   dumpsys package org.cromite.cromite | grep -E "versionName|versionCode|primaryCpuAbi"
     # expect 153.0.8010.37 / 801003708 / x86_64
   cmd role get-role-holders --user 0 android.app.role.BROWSER
     # expect: org.cromite.cromite
   dmesg | grep EASYDROID-BROWSER        (or grep the serial/kmsg log)
     # expect: start, pkg_path=..., role_try=0 rc=0 ... holders=org.cromite.cromite, role_ok=1,
     #         webview_set=Success, webview_current="Current WebView package ... 147.0.7727.56", done
   dumpsys window | grep -m1 mCurrentFocus   # lawnchair home still focused at boot
   ```
4. Launch browser:
   ```
   am start -n org.cromite.cromite/com.google.android.apps.chrome.Main
   am start -a android.intent.action.VIEW -d "https://example.com"
   ```
   Expect `org.cromite.cromite` focus and a visible Chromium 153 page; screenshot it. If network is not yet working, use a local offline page or `data:text/html,<h1>EasyDroid Cromite OK</h1>` to prove rendering and the default-browser path (the second command goes through the BROWSER role; check the resolver picks Cromite). `cmd package resolve-activity --brief -a android.intent.action.VIEW -d https://example.com` should name `org.cromite.cromite`.
5. WebView runtime sanity (old Browser2 was removed): temporarily install the old WebView Shell test APK only for the test, e.g. copy `inventory/Browser2.apk` to the guest and `pm install -r /data/local/tmp/Browser2.apk` (it is testkey-signed, 66,972 B), then
   ```
   am start -n org.chromium.webview_shell/.WebViewBrowserActivity
   ```
   navigate to a simple page/data URL and confirm it renders with WebView 147 (no "WebView missing" dialog); `dumpsys webviewupdate` must still show 147.0.7727.56. Uninstall/ignore afterwards. Alternative WebView host: `com.android.htmlviewer` (`am start -a android.intent.action.VIEW -d file:///… -t text/html`) or any app using an embedded WebView. Check `logcat` for chromium/WebView errors.
6. If network exists, also load a modern site (e.g. `https://example.com`, `https://www.google.com`) in Cromite and confirm HTTP/TLS works via slirp; slirp net is being fixed by the net agent, so if it fails, distinguish browser vs network in the report.
7. Reboot once and re-check: role holder persists (userdata) and the boot script re-runs cleanly (idempotent); `webviewupdate` still reports 147.0.7727.56.
8. Rollback if needed: restore the original `D:\crosvm-exp\images-mini160\product.img` (or just restore the two APKs under `inventory/`); no other partition was changed.

Not yet verified: actual boot/launch of the new browser/WebView under Windows-native crosvm; API 31 runtime compatibility of WebView 147 (static requirements are satisfied: minSdk 29, targetSdk 36, x86_64, standalone, library meta-data, package name). Everything else above was verified offline.

---

## 6. Risks, limits, next steps

- **Boot not yet tested** — the only remaining gate. Boot hook may need adjustment if `/product/etc/init` is not parsed in this ramdisk layout or if the role command is rejected; the script logs each attempt, and there is a `su 2000` fallback. Manual fallback if the hook fails: from a guest root shell run the same two commands (`cmd role add-role-holder --user 0 android.app.role.BROWSER org.cromite.cromite`; `cmd webviewupdate set-webview-implementation com.android.webview`), or set Default apps → Browser in Settings.
- **WebView version gap**: 147.0.7727.56 is the newest x64 Cromite SystemWebView asset found (2026-04-10); latest Cromite is 153.0.8010.37 (browser). Next step: either a newer Cromite x64 WebView release when published, or Chromium snapshot `SystemWebView.apk` from `AndroidDesktop_x64` (423 MB) after checking its minSdk/API 31 compatibility and re-signing with testkey.
- **Re-signing with AOSP testkey** is correct for this userdebug/test-keys image (matches old WebView's signer; avoids signature-update failure on reused userdata). For a future production/user build, sign WebView with the release/platform key instead (the provider's signature is skipped only if debuggable or system app; PackageManager still requires update-signature continuity).
- **GPL-3.0** obligations for the modified WebView APK: ship corresponding source/offer and notices with any public release.
- **Image growth**: product.img +700 MiB (final 1,018,339,328 B with ~202.6 MiB free). If the run environment ever switches to a fixed-size `super`/logical-partition layout, the growth would need to be reflected there; current `fstab-ranchu-5disk` mounts `/dev/block/vdd` directly, and run scripts pass the image file directly with `ro=true`.
- **First boot after the change** will recompile/dexopt WebView (no oat in the image; a 367 MB APK), so the first boot may spend extra time in background dexopt. Old `/data/dalvik-cache` entries for com.android.webview from v91 are invalidated by the version code change.
- **Userdata headroom / native-lib extraction**: current `userdata.img` has 83,004 free blocks (339,984,384 B, ~324 MiB). The Cromite WebView manifest does not declare `android:extractNativeLibs`, whose platform default is `true` in AOSP 12 (`ParsingPackageUtils.setExtractNativeLibs(bool(true, …))`); its `lib/x86_64/libwebviewchromium.so` is 192,285,104 B (stored uncompressed/aligned in the APK), so an extraction would still fit in the free space. In the old userdata, `/app` and `/app-lib` contain no extracted com.android.webview payloads (system WebView libs are loaded from the APK), so extraction in practice may be skipped. The browser declares `extractNativeLibs=false`. First-boot dexopt of the new large APKs adds data usage; if `/data` runs full, watch for extraction/dexopt errors (a fresh userdata has much more headroom). Neither the old nor the new WebView ships 32-bit libs (parity: both `x86_64` only).
- Removed `/app/Browser2` (only WebView Shell test UI). `inventory/Browser2.apk` is available for temporary WebView testing.
- No changes were made to Lawnchair, input, locale, hardware Vulkan, vendor, ramdisk, or userdata.

---

## 7. Files and where to find them

Base artifact:
- `D:\crosvm-exp\modern-apps\webmodern\images\product.img` — final browser/WebView product image (sha256 above)
- `D:\crosvm-exp\modern-apps\webmodern\evidence\` — final.sha256, final.md5, space-after-*.txt, verify-layout.txt, verify-md5.txt, e2fsck*.log, apk-sha256.txt, debugfs-*.log
- `D:\crosvm-exp\modern-apps\webmodern\build\webview-cromite147-testkey.apk`
- `D:\crosvm-exp\modern-apps\webmodern\downloads\cromite_browser_v153_x64.apk` (also md5 in evidence)
- `D:\crosvm-exp\modern-apps\webmodern\work\easydroid-browser.sh`, `zz-easydroid-browser.rc` (installed copies in the image)
- `D:\crosvm-exp\modern-apps\webmodern\work\build_product_local.sh`, `build_product.sh`, `pardl.py`, `inventory*.sh`, `zipremote.py` — reproducible build/download helpers
- `D:\crosvm-exp\modern-apps\webmodern\inventory\{Browser2.apk,webview.apk}` — original APKs (backup, not in the new image)
- `D:\crosvm-exp\modern-apps\webmodern\work\aosp-*.java`, `aosp-*.xml`, `aosp-*.md` — fetched AOSP 12 source excerpts used as evidence
- Final merged image (owned by modernize/lead): `D:\crosvm-exp\modern-merged\product.img` — modernize copies this base and injects its 10 app dirs + 2 files into the 202.6 MiB free space; distinct paths (`/app/Fossify*`, `/app/HeliBoard`, `/app/OpenCamera`, `/bin/easydroid-modernize.sh`, `/etc/init/zz-easydroid-modernize.rc`).

## 8. References

- Cromite: https://github.com/uazo/cromite (GPL-3.0); releases [v153.0.8010.37](https://github.com/uazo/cromite/releases/tag/v153.0.8010.37-11507ac1061b5ea227806f5e84db5a57df6ccf6a), [v147.0.7727.56](https://github.com/uazo/cromite/releases/tag/v147.0.7727.56-271900671db643de04aa9f909f0dcc3415c8b827)
- Brave browser releases: https://github.com/brave/brave-browser/releases (v1.101.68, MPL-2.0)
- Chromium snapshots (AndroidDesktop_x64 rev 1782271): https://storage.googleapis.com/chromium-browser-snapshots/AndroidDesktop_x64/1782271/chrome-android-desktop.zip
- AOSP 12 sources (android12-release): [WebViewUpdateServiceImpl.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/webkit/WebViewUpdateServiceImpl.java), [SystemImpl.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/webkit/SystemImpl.java), [UserPackage.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/core/java/android/webkit/UserPackage.java), [PackageManagerServiceUtils.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/services/core/java/com/android/server/pm/PackageManagerServiceUtils.java), [config_webview_packages.xml](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/core/res/res/xml/config_webview_packages.xml), [RoleShellCommand.java](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/service/java/com/android/role/RoleShellCommand.java), [RoleService.java](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/service/java/com/android/role/RoleService.java), [Role.md](https://android.googlesource.com/platform/packages/modules/Permission/+/refs/heads/android12-release/PermissionController/src/com/android/permissioncontroller/role/Role.md)
- AOSP public test keys: https://android.googlesource.com/platform/build/+/refs/heads/android12-release/target/product/security/
- EasyDroid devlog 2026-12-20 §15 (host adb server must stay closed; slirp early-exit note): `D:\easydroid\docs\devlog-2026-12-20.md`
