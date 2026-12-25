# EasyDroid — modernize the AOSP apps (first batch)

Date: 2026-12-25 (deadline 23:30) · owner: `modernize` · image family: **Android 12 / API 31 / x86_64**
(`D:\crosvm-exp\images-mini160`, AOSP GSI-style layout: `system.img`, `product.img`,
`system_ext.img`, `vendor.img`, `userdata.img`, `kernel-ranchu`).

Scope of this work: **non-browser default apps** in the Android 12 guest. Browser + WebView are
handled by `webmodern` (Cromite 153 / Cromite SystemWebView 147). I did not modify `system.img`,
`vendor.img`, `userdata.img`, `Lawnchair`, the locale/timezone/network setup, input devices or the
GPU/Vulkan config.

Status legend:

| status | meaning |
|---|---|
| **installed** | APK written into the product image copy, ownership/mode/SELinux label set, dumped back and **SHA-256 equals the official F-Droid download**. Not yet booted. |
| **verified** | installed **and** seen in a booted guest (package listed, launches, no crash) — see §5. |
| **deferred** | not replaced in this batch (reason given). |

> Current state (before the VM slot): everything in §2 is **installed**, nothing is **verified**
> on-device yet. §5 has the one-boot verification command + exact expected evidence.

---

## 1. Inventory of the current image (measured, not assumed)

Method: `debugfs ls/dump` on the mini160 images + `aapt dump badging` on every dumped APK
(`D:\crosvm-exp\modern-apps\inventory\apks\`).

| Role | Package | Label | versionName (versionCode) | targetSdk | Location in image | Notes |
|---|---|---|---|---|---|---|
| Browser / WebView Shell | `org.chromium.webview_shell` | WebView Shell | 1.0 (1) | 29 | `/product/app/Browser2/Browser2.apk` | It is the Chromium **WebView Shell**, not a browser. webmodern replaces it with Cromite. |
| WebView provider | `com.android.webview` | Android System WebView | **91.0.4472.114** (447211456) | 31 | `/product/app/webview/webview.apk` (192,761,764 B) | webmodern replaces it with Cromite WebView 147. |
| Launcher | `app.lawnchair` | Lawnchair | 12.1.0 Alpha 4 (12010005) | 32 | `/system/priv-app/Lawnchair/Lawnchair.apk` | Already modernized earlier; AOSP Launcher3 not present. Keep. |
| Keyboard | `com.android.inputmethod.latin` | Android Keyboard (AOSP) | 12 (30) | 30 | `/product/app/LatinIME/LatinIME.apk` (18.5 MB) | Kept as IME fallback. |
| Contacts | `com.android.contacts` | Contacts | 1.7.33 (10733) | 30 | `/product/priv-app/Contacts/Contacts.apk` | |
| Phone | `com.android.dialer` | Phone | 23.0 (2900000) | 29 | `/product/priv-app/Dialer/Dialer.apk` | no replacement this batch |
| SMS | `com.android.messaging` | Messaging | 1.0.001 (10001080) | 24 | `/product/app/messaging/messaging.apk` | |
| Calendar | `com.android.calendar` | Calendar | 12 (31) | 29 | `/product/app/Calendar/Calendar.apk` | provider `CalendarProvider` in `/system/priv-app` stays |
| Clock | `com.android.deskclock` | Clock | 12 (31) | 29 | `/product/app/DeskClock/DeskClock.apk` | |
| Camera | `com.android.camera2` | Camera | 2.0.002 (20002000) | 1000 | `/product/app/Camera2/Camera2.apk` | |
| Gallery | `com.android.gallery3d` | Gallery | 1.1.40030 (40030) | 29 | `/product/app/Gallery2/Gallery2.apk` | |
| Music | `com.android.music` | Android Open Source Music Player | 12 (31) | 29 | `/product/app/Music/Music.apk` | |
| Files / SAF | `com.android.documentsui` | Files | 12 (31) | 30 | `/system/priv-app/DocumentsUI/DocumentsUI.apk` | **Keep** — Storage Access Framework picker, not a file manager. |
| Settings | `com.android.settings` | Settings | 12 (31) | 31 | `/system_ext/priv-app/Settings/Settings.apk` | **Keep** — no drop-in FOSS replacement exists. |
| Search | `com.android.quicksearchbox` | Search | 12 (31) | 29 | `/product/app/QuickSearchBox` | out of scope |
| Wallpaper / dream | `com.android.wallpaperpicker`, `com.android.dreams.phototable` | — | 1.0 / 12 | 29 | `/product/app/WallpaperPicker`, `PhotoTable` | out of scope |
| HTML viewer | `com.android.htmlviewer` | HTML Viewer | 12 (31) | 31 | `/system/app/HTMLViewer` | out of scope |
| **Calculator** | — | — | — | — | **not present** | AOSP 12 GSI ships no Calculator; nothing to replace, we add one. |

Other packages seen in `system/priv-app` (providers/services, not user-facing): `ContactsProvider`,
`CalendarProvider`, `TelephonyProvider`, `MessageService`/`MmsService`, `TeleService`, `Telecom`,
`SettingsProvider`, `PackageInstaller`, `Shell`, … — all untouched.

The measured image free space before edits: `system.img` 2504 free blocks (~9.8 MB) and only 19
free inodes; `product.img` 661 free blocks (~2.6 MB), 31 free inodes; `system_ext.img` 36 blocks.
All three use the ext4 `shared_blocks` feature (Android dedupe), so the product image had to be
grown before adding ~121 MiB of APKs.

---

## 2. Replacement matrix

All APKs were downloaded from the official F-Droid repository (via the Tsinghua F-Droid mirror,
because `f-droid.org/repo` timeouts from this host), then verified against F-Droid `index-v2.json`
(SHA-256 + size + signer) and with `apksigner verify`. Every APK carries **x86_64** (and
arm64-v8a / armeabi-v7a / x86); Open Camera is pure Java. `minSdk ≤ 26`, `targetSdk 36/37` (a
higher targetSdk is allowed on an API 31 device; the apps declare minSdk 21–26).

| Area | Current | Replacement | Version (vc) | Package | Official source | License | min/target SDK | status |
|---|---|---|---|---|---|---|---|---|
| Gallery | Gallery2 `com.android.gallery3d` 1.1.40030 | **Fossify Gallery** | 1.14.3 (50) | `org.fossify.gallery` | https://github.com/FossifyOrg/Gallery · https://f-droid.org/packages/org.fossify.gallery/ | GPL-3.0-only | 26 / 36 | installed |
| File manager | none (DocumentsUI is only a SAF picker) | **Fossify File Manager** | 1.6.5 (17) | `org.fossify.filemanager` | https://github.com/FossifyOrg/File-Manager · https://f-droid.org/packages/org.fossify.filemanager/ | GPL-3.0-only | 26 / 36 | installed |
| Calendar | `com.android.calendar` 12 | **Fossify Calendar** | 1.12.2 (25) | `org.fossify.calendar` | https://github.com/FossifyOrg/Calendar · https://f-droid.org/packages/org.fossify.calendar/ | GPL-3.0-only | 26 / 36 | installed |
| Clock | DeskClock `com.android.deskclock` 12 | **Fossify Clock** | 1.6.0 (10) | `org.fossify.clock` | https://github.com/FossifyOrg/Clock · https://f-droid.org/packages/org.fossify.clock/ | GPL-3.0-only | 26 / 36 | installed |
| Contacts | `com.android.contacts` 1.7.33 | **Fossify Contacts** | 1.6.0 (13) | `org.fossify.contacts` | https://github.com/FossifyOrg/Contacts · https://f-droid.org/packages/org.fossify.contacts/ | GPL-3.0-only | 26 / 36 | installed |
| SMS/MMS | Messaging `com.android.messaging` 1.0.001 | **Fossify Messages** (SMS role holder via boot hook) | 1.10.3 (27) | `org.fossify.messages` | https://github.com/FossifyOrg/Messages · https://f-droid.org/packages/org.fossify.messages/ | GPL-3.0-only | 26 / 36 | installed (hook sets role on boot) |
| Music | `com.android.music` 12 | **Fossify Music Player** | 1.8.6 (19) | `org.fossify.musicplayer` | https://github.com/FossifyOrg/Music-Player · https://f-droid.org/packages/org.fossify.musicplayer/ | GPL-3.0-only | 26 / 36 | installed |
| Calculator | not present | **Fossify Calculator** | 1.4.0 (10) | `org.fossify.math` | https://github.com/FossifyOrg/Calculator · https://f-droid.org/packages/org.fossify.math/ | GPL-3.0-only | 26 / 36 | installed |
| Keyboard | LatinIME `com.android.inputmethod.latin` 12 | **HeliBoard** (default IME via boot hook; LatinIME kept as fallback) | 4.2 (4201) | `helium314.keyboard` | https://github.com/HeliBorg/HeliBoard · https://f-droid.org/packages/helium314.keyboard/ | GPL-3.0-only | 21 / 37 | installed (hook sets default IME) |
| Camera | Camera2 `com.android.camera2` 2.0.002 | **Open Camera** | 1.57 (97) | `net.sourceforge.opencamera` | https://sourceforge.net/p/opencamera/code · https://f-droid.org/packages/net.sourceforge.opencamera/ | GPL-3.0-or-later | 23 / 36 | installed |
| Browser | Browser2 (WebView Shell) 1.0 | Cromite | — | `org.cromite.cromite` | webmodern (separate deliverable) | — | — | deferred to webmodern |
| WebView | `com.android.webview` 91.0.4472.114 | Cromite SystemWebView 147 (re-signed testkey) | — | `com.android.webview` | webmodern | — | — | deferred to webmodern |
| Phone / Dialer | `com.android.dialer` 23.0 | — (keep AOSP Dialer) | — | — | Fossify Phone is still young / not pinned here | — | — | deferred |
| Settings | `com.android.settings` 12 | — (keep AOSP Settings) | — | — | no drop-in FOSS replacement | — | — | deferred |
| Files / SAF | `com.android.documentsui` 12 | — (keep DocumentsUI, add File Manager) | — | — | — | — | — | deferred (by design) |
| Launcher | Lawnchair 12.1.0 Alpha 4 | — (already modern) | — | — | — | — | — | keep |
| Search / wallpaper / dream | QuickSearchBox, WallpaperPicker, PhotoTable | — | — | — | — | — | — | deferred (out of scope) |

### APK provenance (SHA-256 = F-Droid index-v2 `file.sha256`)

| APK (F-Droid repo name) | bytes | SHA-256 |
|---|---|---|
| `org.fossify.gallery_50.apk` | 38,543,199 | `2d330eda61579d2ae499bc2accab6e4d6bb77de96d2877ff90e481fac96e1b76` |
| `org.fossify.filemanager_17.apk` | 10,033,818 | `ba653eade09420992b7d0168febf2bf2b7c0b5392c0c1199a5c2a752d20dc9f4` |
| `org.fossify.calendar_25.apk` | 8,228,441 | `2825816d0a972bd85eb289e556221293fadecfd3179a4a2531bde6f89c6f0238` |
| `org.fossify.clock_10.apk` | 9,110,265 | `43cf9f0ec45f1f1ff2df47286622e5b8f3acedaeb07b7f7641b5243dbedca079` |
| `org.fossify.contacts_13.apk` | 8,602,985 | `6a89be96b5ec39f5e2b11bd61dc7031f4b88261b324ab13af5743fbc62f0cddb` |
| `org.fossify.messages_27.apk` | 6,791,323 | `76cb0756d22fae9b8b24683d550d7391963b9b856d331dd536f74de8bf628674` |
| `org.fossify.musicplayer_19.apk` | 11,115,855 | `bdc2adc4e75399838eebda71b53906902ab7db2df8674d9f8700bb85b17c7b92` |
| `org.fossify.math_10.apk` | 7,047,681 | `7c5443c22d6d62c67dfe80df33ea9161ff0fa440f92590bcb45d7008b57613ed` |
| `helium314.keyboard_4201.apk` | 22,431,797 | `69b2b2fb349934371b1ed2d3569541cc0bda987f8aaf5eb5f5b157961f76de86` |
| `net.sourceforge.opencamera_97.apk` | 5,187,066 | `4a9c6d8c98d536e8858bb15c15aa405124e4190a23fe641e6e53cbeb35a930d9` |

- All 8 Fossify APKs: signer `C=IN, O=Fossify, CN=Naveen Singh`, certificate SHA-256
  `affdb124d3f4720c2f98dbca9eacba0514fba4306e20a2786c861c3c0d6ff292`.
- HeliBoard: signer `CN=Helium314, O=HeliBoard`, cert SHA-256
  `5ec0a5313aa43558ee75b20b58ccd8194cdbf066df94a43ba288d933d60b86ce`.
- Open Camera: F-Droid build (signer `CN=FDroid, O=fdroid.org`), cert SHA-256
  `438991c968e8d308ca34078d37511c90c502d596baf9f0d0c5fbd1c9bf67df6d`; upstream source
  `sourceforge.net/p/opencamera/code` (GPL-3.0-or-later per F-Droid metadata).
- License texts checked in the upstream repos' `LICENSE` files (GPLv3 for all Fossify projects and
  HeliBoard) and F-Droid metadata (`GPL-3.0-only`, Open Camera `GPL-3.0-or-later`).

Download provenance: F-Droid API `https://f-droid.org/api/v1/packages/<pkg>` for the
suggested versionCode, `https://mirrors.tuna.tsinghua.edu.cn/fdroid/repo/<apk>` for the bytes,
`index-v2.json` (79,537,131 B, sha256 `6fb4a8ad167e4279d4aba41fb09e58db11fe513c77b00680b68f6d061a2032ff`)

- verification script: `D:\crosvm-exp\modern-apps\scripts\verify_apks_against_index.py`
  → `ALL_MATCH` for all 10. `apksigner verify --print-certs` → all verified.

---

## 3. What was installed, where, and how

My image copy (before the final merge):

- `D:\crosvm-exp\modern-apps\images\product.img`
  - source `D:\crosvm-exp\images-mini160\product.img` (sha256 `a6291f36…7e9c`, 284,336,128 B)
  - after: **440,401,920 B** (420 MiB), `shared_blocks` removed, **e2fsck clean**
  - 10 new APK dirs under `/app` (inside the image; mounted at `/product/app`), **root:root**:
    - `FossifyGallery/FossifyGallery.apk`, `FossifyFileManager/FossifyFileManager.apk`,
      `FossifyCalendar/FossifyCalendar.apk`, `FossifyClock/FossifyClock.apk`,
      `FossifyContacts/FossifyContacts.apk`, `FossifyMessages/FossifyMessages.apk`,
      `FossifyMusicPlayer/FossifyMusicPlayer.apk`, `FossifyCalculator/FossifyCalculator.apk`,
      `HeliBoard/HeliBoard.apk`, `OpenCamera/OpenCamera.apk`
    - dirs `0755`, APKs `0644`, owner 0:0, xattr `security.selinux=u:object_r:system_file:s0`
  - `/bin/easydroid-modernize.sh` (`0755`, root:root, same SELinux label)
  - `/etc/init/zz-easydroid-modernize.rc` (`0644`, root:root, same SELinux label)
- command list: `D:\crosvm-exp\modern-apps\scripts\inject_product.cmds`
- verification: `scripts\verify_image.sh` → all 10 dump-back hashes **APK-OK**, both hook files
  **FILE-OK**, modes/owners as expected, `e2fsck -fn` clean.

Why `/product/app`: exact same place as the AOSP replacements, no `priv-app` permission allowlist
needed (these apps request only normal/dangerous permissions, no `signature|privileged` ones), and
`product.img` is read-only at runtime. Product images are scanned by PackageManager just like
`/system/app`.

### Boot hook (defaults / roles)

`/etc/init/zz-easydroid-modernize.rc`:

```
on property:sys.boot_completed=1
    exec_background u:r:shell:s0 shell shell -- /product/bin/easydroid-modernize.sh
```

`/bin/easydroid-modernize.sh` (runs once per boot as shell uid 2000, **waits 20 s** so the vendor
hook that starts Lawnchair / applies locale+network has finished first):

1. `ime enable --user 0 helium314.keyboard/helium314.keyboard.latin.LatinIME` +
   `ime set --user 0 …` → HeliBoard is the default keyboard. Falls back to writing
   `settings put secure default_input_method` if `ime set` did not stick. **LatinIME is kept
   installed and enabled** as a fallback.
2. `cmd role add-role-holder android.app.role.SMS org.fossify.messages` → Fossify Messages holds
   the exclusive SMS role (AOSP android12 `cmd role` syntax: `add-role-holder [--user ID] ROLE
   PACKAGE [FLAGS]`; default user = 0). The script then checks
   `settings get secure sms_default_application`; if it is not `org.fossify.messages` it retries
   once with `--user 0`. **Fossify Messages declares all required SMS-role components** from
   `PermissionController/res/xml/roles.xml` (`SMS_DELIVER` receiver + `BROADCAST_SMS`,
   `WAP_PUSH_DELIVER` receiver, `RESPOND_VIA_MESSAGE` service, `SENDTO:smsto` activity) so it
   qualifies for the role (also a system app). Role is exclusive → Telephony stops treating
   `com.android.messaging` as the SMS app.
3. Every step is logged to `/data/local/tmp/easydroid-modernize.log` and to logcat tag
   `EasyDroidModernize` at **priority W** (the image's serial logcat console is `*:w`, so INFO
   would not be visible in `serial-hvc1-*.log`). Final lines list each installed package +
   `versionName`, the IME and SMS state.

**Old AOSP apps are NOT disabled automatically.** They remain installed as a fallback. After the
first verification round a one-shot takeover can hide the duplicates:

```
adb shell sh /product/bin/easydroid-modernize.sh takeover
# or via the serial console:
#   /system/bin/sh /product/bin/easydroid-modernize.sh takeover
```

(Note: the image has no adb bridge in the crosvm launch — use the serial console, see §5.)

`takeover` runs `pm disable-user --user 0` for `com.android.gallery3d`, `com.android.calendar`,
`com.android.deskclock`, `com.android.music`, `com.android.contacts`, `com.android.camera2` (only
when the matching replacement package is installed) and for `com.android.messaging` only if
`sms_default_application` is already Fossify Messages. It deliberately keeps LatinIME,
DocumentsUI, Dialer, Settings, QuickSearchBox, WallpaperPicker, Browser2/WebView, Lawnchair.
Revert any app with `pm enable --user 0 <package>`. The disable state lives in userdata (a
userdata wipe resets it; run `takeover` again if wanted).

Not touched by the hook: browser role, home activity, locale, timezone, network, input devices,
GPU/Vulkan, `hidden_api_policy`.

### How to merge into webmodern's product image (lead)

`webmodern`'s product image (Cromite 153 + Cromite WebView 147 re-signed + browser hook, 1,018,339,328 B)
is the intended **base** (`D:\crosvm-exp\modern-apps\webmodern\images\product.img`). Path sets do
not collide: webmodern owns `/app/webview`, `/app/Browser2`, `/app/Cromite`,
`/bin/easydroid-browser.sh`, `/etc/init/zz-easydroid-browser.rc`; modernize owns the 10
`/app/Fossify*`/`HeliBoard`/`OpenCamera` dirs, `/bin/easydroid-modernize.sh`,
`/etc/init/zz-easydroid-modernize.rc`.

```
# WSL (image editing only; no VM must be using the file)
cp /mnt/d/crosvm-exp/modern-apps/webmodern/images/product.img \
   /mnt/d/crosvm-exp/modern-merged/product.img
wsl bash /mnt/d/crosvm-exp/modern-apps/scripts/merge-modernize-into-product.sh \
   /mnt/d/crosvm-exp/modern-merged/product.img
```

The merge script refuses to overwrite existing destinations, removes `shared_blocks` if present,
grows only if free blocks/inodes are insufficient, injects all 12 files, sets modes + SELinux
labels, runs e2fsck and verifies every dump-back SHA-256. Idempotent-safe re-run: pass `--replace`.
After the merge: **`D:\crosvm-exp\modern-merged\product.img`** is the single combined product
image. `system.img`, `system_ext.img`, `vendor.img`, `userdata.img` are unchanged from mini160
(net/audio changes from other owners, if any, come from `images-mini160` at boot time).

---

## 4. Compatibility notes / risks

- Device is API 31; apps `minSdk 21–26` → OK. `targetSdk 36/37` is allowed on API 31; no
  `targetSdk > device` install block on Android 12. The Fossify 1.x / HeliBoard 4.x builds are
  the same ones F-Droid serves to Android 12 devices (minSdk 26 / 21).
- All Fossify apps and HeliBoard contain x86_64 native libs; Open Camera is pure Java. No ARM
  translation (houdini) required.
- Runtime permissions (storage, contacts, SMS, camera, media, notifications) are **not**
  pre-granted: first launch asks. `org.fossify.messages` receives its SMS permission set as part
  of becoming the SMS role holder (AOSP `SmsRoleBehavior` onHolderAdded).
- System-app placement without priv-app: fine for normal/dangerous permissions; no allowlist
  needed. (If an app were moved to `/priv-app`, a `privapp-permissions*.xml` entry would be
  required or the boot fails — do not do that.)
- Boot is permissive (`androidboot.selinux=permissive`), but the files carry the same
  `u:object_r:system_file:s0` label as the rest of `/app` so the image stays consistent if
  enforcing is tried.
- Fossify apps use many disabled `activity-alias` launcher icons; exactly one (e.g. `…Green`) is
  enabled in the manifest by default, and `BootCompletedReceiver` (RECEIVE_BOOT_COMPLETED) may
  re-select it at boot. So icons should appear after boot without help from the hook.
- First boot: PackageManager scans 10 new apps (no prebuilt oat). ART will JIT/AOT them; first
  launch may be slower. `pm path` should list all of them; check logcat for `PackageManager`
  scan errors around `org.fossify.*` / `helium314.keyboard` / `net.sourceforge.opencamera`.
- `cmd role add-role-holder` qualification is checked in AOSP 12
  (`RoleControllerServiceImpl.onAddRoleHolder` → `role.isPackageQualified`); the hook logs the
  result and retries. If the role is refused, default SMS stays `com.android.messaging` and
  the script logs `sms_default_application=com.android.messaging` (no break: old app still works).
- Open Camera on this crosvm emulator: Camera2 HAL is the goldfish/emulated one; still to be
  boot-tested. Camera2 stays installed as fallback.
- `takeover` removes the old handlers; if a replacement misbehaves, `pm enable --user 0 <old>`
  restores it (and `pm disable-user --user 0 <new>` hides the new one).
- No AOSP Calculator existed, so Calculator is an "add", not a "replace".
- Not verified on-device yet (no VM slot, as instructed). Do not claim it works until §5 runs.

---

## 5. Verification

### 5.1 Status today

- Image-level: **verified** (hashes, modes, ownership, SELinux labels, e2fsck, boot files present).
- On-device: **NOT verified yet** — crosvm slot not granted while writing this. The existing
  merged verification at 19:00 (`merged-verify-hwvk-1900`) did not reach `BOOT_COMPLETED`; no
  claim is made that this batch fixes or relates to that.

### 5.2 One-boot hardware-Vulkan verification (gpu3 config)

Prepared after the merge, in `D:\crosvm-exp\modern-merged\verify\`:

- `run-modernize-hwvulkan.ps1` — same gpu3 config as `run_mini_merged_hwvulkan.ps1`
  (crosvm-merged, PATH `gfxstream_original;angle27045_vk;…`, `ANGLE_DEFAULT_PLATFORM=vulkan`,
  NVIDIA `VK_ICD_FILENAMES`/`VK_DRIVER_FILES`, `VK_LOADER_LAYERS_DISABLE=~implicit~`,
  `EASYDROID_NO_DIRECT_COMPOSITION=1`, `--gpu
  backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan=true,wsi=vk,displays=[[mode=windowed[1280,720],…]]`),
  with **my own** image copies under `verify\images\` and a unique console pipe
  `easydroid-modernize-console` so it cannot collide with another run.
- `one-boot-run.ps1` — one command: refresh `verify\images` from `images-mini160` + the merged
  `product.img` + a private `userdata.img` copy, launch, wait for boot + 60 s (hook sleeps 20 s),
  screenshot the window, then collect evidence from `serial-hvc1-*.log` and stop only my crosvm.
- `one-boot-evidence.ps1` (read-only) — parses the newest run's logs into
  `evidence\modernize-<stamp>.txt` and prints PASS/FAIL.

Run after lead grants the slot (it must be the only crosvm on the box; the script refuses to
start if it sees a crosvm it does not own):

```
pwsh -NoProfile -ExecutionPolicy Bypass -File D:\crosvm-exp\modern-merged\verify\one-boot-run.ps1
```

Expected evidence (in `serial-hvc1-*.log`, tag `EasyDroidModernize` at W):
`installed org.fossify.gallery versionName=1.14.3`, … all 10 packages; `ime set ->
helium314.keyboard/helium314.keyboard.latin.LatinIME`; `state: ime=… sms=org.fossify.messages`;
`done mode=default`; screenshot of the post-boot screen; no `FATAL EXCEPTION` for
`org.fossify.*` / `helium314.keyboard`.

If the boot completes but the hook log is missing: `cat /data/local/tmp/easydroid-modernize.log`
over the serial console; check `getprop sys.boot_completed`, `getprop init.svc.*` and
`dmesg | grep -i init` for the rc parse. If `/product/etc/init` is not parsed because /product
was not mounted at parse time, init re-parses late import paths after mount; a `getprop
init.svc.bootanim` check and `dmesg` will tell.

### 5.3 Manual checks over the guest serial console (equivalent to adb)

The crosvm launch has no adb bridge; the guest's init console shell is on
`\\.\pipe\easydroid-modernize-console` (hvc0). Send commands with
`D:\crosvm-exp\console.ps1`-style client or a persistent `console-daemon.ps1` with
`-PipeName easydroid-modernize-console`.

```
getprop sys.boot_completed
pm list packages | grep -E 'org\.fossify\.|helium314\.keyboard|net\.sourceforge\.opencamera|webview|cromite'
for p in org.fossify.gallery org.fossify.filemanager org.fossify.calendar org.fossify.clock org.fossify.contacts org.fossify.messages org.fossify.musicplayer org.fossify.math helium314.keyboard net.sourceforge.opencamera; do dumpsys package $p | grep -m1 versionName; done
settings get secure default_input_method            # expect helium314.keyboard/helium314.keyboard.latin.LatinIME
settings get secure enabled_input_methods           # HeliBoard present, LatinIME still present
settings get secure sms_default_application         # expect org.fossify.messages
dumpsys role | grep -A4 -E 'android\.app\.role\.SMS|org\.fossify\.messages'   # optional
cat /data/local/tmp/easydroid-modernize.log
logcat -d -s EasyDroidModernize

# launch checks (one at a time; look at the window screenshot)
am start -n org.fossify.gallery/org.fossify.gallery.activities.SplashActivity.Green
am start -n org.fossify.filemanager/org.fossify.filemanager.activities.SplashActivity.Green
am start -n org.fossify.calendar/org.fossify.calendar.activities.SplashActivity.Green
am start -n org.fossify.clock/org.fossify.clock.activities.SplashActivity.Green
am start -n org.fossify.contacts/org.fossify.contacts.activities.SplashActivity.Green
am start -n org.fossify.messages/org.fossify.messages.activities.SplashActivity.Green
am start -n org.fossify.musicplayer/org.fossify.musicplayer.activities.SplashActivity.Green
am start -n org.fossify.math/org.fossify.math.activities.SplashActivity.Green
am start -n net.sourceforge.opencamera/.MainActivity
# IME: open Settings > System > Languages & input > On-screen keyboard > HeliBoard, or
#   am start -a android.settings.INPUT_METHOD_SETTINGS
# then focus a text field to see the HeliBoard keyboard.
```

The `*.SplashActivity.Green` alias is the default-enabled launcher alias in these Fossify
builds; the app's launcher icon is the same. If a launch says the activity does not exist, use
`cmd package resolve-activity --brief -c android.intent.category.LAUNCHER <pkg> | tail -1` to get
the enabled alias.

After the basic checks pass:

```
sh /product/bin/easydroid-modernize.sh takeover   # optional: disable AOSP duplicates
pm list packages -d | grep -E 'gallery3d|deskclock|camera2|messaging|contacts|calendar|music'
# expect the six/eight disabled legacy packages; re-enable with: pm enable --user 0 <pkg>
```

### 5.4 Pass criteria for "verified"

1. `sys.boot_completed=1`, crosvm alive after 60 s, no new crosvm crash.
2. Logcat has `EasyDroidModernize` state lines and all 10 `installed …` lines with the versions
   from §2.
3. `default_input_method` is HeliBoard; `sms_default_application` is `org.fossify.messages`.
4. Each of the 10 apps launches (no `FATAL EXCEPTION` in logcat; window changes).
5. Screenshot(s) saved under `verify\runs\<stamp>\` and copied to
   `D:\crosvm-exp\modern-merged\evidence\`.
6. Lawnchair still the home screen, locale/timezone/network as before, no lockup.

---

## 6. Files (all under `D:\crosvm-exp\modern-apps\` unless noted)

| path | what |
|---|---|
| `images\product.img` | my standalone product image copy with the 10 apps + hook (440,401,920 B) |
| `downloads\modernize\*.apk` | the 10 official F-Droid APKs (original names) |
| `downloads\fdroid-index-v2.json` | F-Droid index used for hash verification |
| `inventory\apks\*.apk` | the 17 baseline AOSP APKs dumped from mini160 (for the version table) |
| `scripts\verify_apks_against_index.py` | verifies downloaded APK hashes/sizes/signers against index |
| `scripts\merge-modernize-into-product.sh` | merge script for lead (webmodern base → modern-merged) |
| `scripts\inject_product.cmds`, `inject_run.sh` | debugfs command list used for my own copy |
| `scripts\verify_image.sh`, `set_xattrs.sh`, `reinstall_hook_files.sh` | image-level verification / xattr / hook update helpers |
| `overlay\product\bin\easydroid-modernize.sh`, `overlay\product\etc\init\zz-easydroid-modernize.rc` | hook sources |
| `D:\easydroid\docs\modernize-plan.md` | this document |
| `D:\crosvm-exp\modern-merged\product.img` | **final merged product image** (webmodern base + this batch) — see §3 |
| `D:\crosvm-exp\modern-merged\verify\*` | one-boot verification scripts + evidence |

Not in this batch / deferred: browser & WebView (webmodern), Dialer replacement, Settings
replacement, AOSP Search/wallpaper/dream, **and the on-device verification + legacy-duplicate
takeover (waiting for a crosvm slot)**.
