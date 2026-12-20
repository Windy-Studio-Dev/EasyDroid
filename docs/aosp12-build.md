# AOSP 12 image for EasyDroid

This is the supported way to build EasyDroid's guest system image from source
instead of downloading a prebuilt one. It produces an x86_64 Android 12 (API 31)
image set with:

- **`libndk_translation` or `libhoudini`** — an ARM translation layer built into
  the system partition, so `armeabi-v7a` / `arm64-v8a` apps run;
- **Lawnchair** as the home app, replacing AOSP's `Launcher3QuickStep`;
- a **trimmed** app set (no browser, calendar, camera, gallery, music, desk
  clock, contacts, photo table, quick search, messaging);
- **EasyDroid branding**: a boot animation built from `pictures/标志.png` and a
  default wallpaper from `pictures/壁纸.png`.

Everything is built from a pinned AOSP tag, so a given commit of this repository
always produces the same image.

> **This is a multi-hour, ~150 GB build.** It does not run on the machine you are
> reading this on unless that machine is Linux with a lot of free disk. See
> [Where to build](#where-to-build).

## What actually changes relative to stock AOSP

| | AOSP `sdk_phone64_x86_64` | EasyDroid |
| --- | --- | --- |
| Board | `device/generic/goldfish/emulator64_x86_64` | `device/generic/goldfish/emulator64_x86_64_arm64` (declares the native-bridge toolchain vars) |
| ARM ABIs | not listed | `ro.product.cpu.abilist=x86_64,x86,arm64-v8a,armeabi-v7a,armeabi` |
| Translator | none | `/system/lib64/libndk_translation.so` (or `libhoudini.so`), `/system/lib64/arm64/*`, init `.rc`, binfmt_misc |
| Launcher | `Launcher3QuickStep` | `Lawnchair` (privileged, `/system/priv-app`) |
| Recents provider | `com.android.launcher3` | `app.lawnchair`, via a source edit to `config_recentsComponentName` |
| Boot animation | none (compiled-in Android logo) | EasyDroid logo, `/product/media/bootanimation.zip` |
| Wallpaper | AOSP blue | `pictures/壁纸.png`, `ro.config.wallpaper` |
| Locales | all | `en_US,zh_CN` |
| AVB | on | off (`QEMU_DISABLE_AVB`) |

Two of these need a **source edit**, not just a device tree (see
[Why some things are patched](#why-some-things-are-patched)). The edits are
declarative, in `system/aosp12/patches/`, and applied by a script that fails
loudly if AOSP changes underneath it.

## Where to build

The build itself is Linux-only: AOSP needs a case-sensitive filesystem, GNU
coreutils and a Linux JDK. It also needs roughly:

| | Minimum | Comfortable |
| --- | --- | --- |
| Disk (checkout + `out/`) | 150 GB | 250 GB |
| RAM | 16 GB | 32 GB |
| Time | 1.5 h | 4 h |
| CPU | 8 | 16+ |

Three routes, cheapest first:

### 1. WSL2 on your own machine (free)

```powershell
wsl --install -d Ubuntu-22.04
```

Inside WSL, **do not** build under `/mnt/c`: it is 5-20x slower than the ext4
filesystem and AOSP breaks on case-insensitive paths.

```bash
cd /home/you
git clone https://github.com/Windy-Xiaofei/EasyDroid.git
cd EasyDroid
./scripts/aosp12-build.sh
```

The AOSP checkout goes to `~/easydroid-aosp`, images to `./artifacts`.

If this machine does not have 150 GB to spare, skip to route 2.

### 2. Oracle Cloud Always Free (free, and actually enough)

An Ampere A1 instance gives 4 OCPU and 24 GB of RAM indefinitely, and the 200 GB
of block storage included in the free tier is enough for this build. Create an
Ubuntu 22.04 Always Free instance, then run the same two commands as above. It
is aarch64, which is fine: the *guest* is x86_64, the build host architecture
does not matter.

This is the recommended route if the local machine cannot hold the checkout.

### 3. Cirrus CI

`.cirrus.yml` has three task groups: `validate` (seconds, runs on every push),
`prepare` (about a minute, produces the inputs), and `build` (the real thing).

**Read this before enabling `build`:** Cirrus's free Cloud containers are capped
at 8 CPU / 32 GB RAM, the **disk size is not configurable**, and a task is
**killed at 2 hours**. A cold AOSP 12 build does not fit in that. That is a
property of the free tier, not of this repository.

So on the free tier:

- `validate` and `prepare` run and are genuinely useful.
- `build` will generally die at the timeout or run out of disk.

To get a real CI build you need one of:

- a **self-hosted `persistent_worker:`** on any spare Linux box, or
- Cirrus **compute credits** (`gce_instance:` with `disk: 200`, `cpu: 16`,
  `memory: 64G`), which is paid, or
- route 1 or 2 above, which cost nothing and are the documented path.

The `build` task is kept because switching it to a paid or self-hosted runner is
then a two-line change, and because its cache/fingerprint setup is worth
validating.

### 4. GitHub Actions (free, no card, no self-hosted runner)

`.github/workflows/aosp12-images.yml` is the practical zero-cost path. It runs on
a standard `ubuntu-22.04` hosted runner and needs nothing paid.

**The runner's real limits** (measured on run 47470384182): 4 CPU, 16 GB RAM,
a 146 GB root filesystem with ~87 GB free before cleanup and ~118 GB after,
and a 6-hour hard job timeout (this workflow uses 350 minutes). The often-quoted
14 GB figure belongs to the `ubuntu-slim` single-CPU label, which is not used
here.

A shallow AOSP 12 tree plus `out/` needs roughly 80 GB, so disk is not the
binding constraint in general — but a FULL image build is a different story:
after `repo sync` only ~27 GB remains free (run 47479639376), while a full
`out/` needs ~60 GB. The workflow closes the general gap in four ways, each one
borrowed from a workflow in this same account that builds LineageOS 14.1
successfully on the same runner class:

1. **Delete preinstalled toolchains.** `/usr/share/dotnet`,
   `$AGENT_TOOLSDIRECTORY`, `/opt/ghc`, the extra JDKs and friends have nothing
   to do with Android and recover ~25-30 GB. The workflow aborts up front if
   fewer than 40 GB are free afterwards, so a disk shortfall is reported as a
   disk shortfall instead of as a mysterious compile error later.

2. **`repo sync --depth=1`** with the trimmed manifest. Shallow history is the
   single biggest saving: `.repo` drops from ~22 GB to a few GB.

3. **ccache, persisted across runs.** This is what makes the whole thing work:
   one job cannot finish a cold AOSP build, so run N+1 must continue rather than
   restart. Two details are load-bearing:

   - `actions/cache/save` is guarded by `if: always()`. The plain
     `actions/cache@v4` auto-save only fires on success, and a run killed by the
     timeout is not a success — so the cache would never be written and every
     attempt would start from zero. That exact trap is documented in the
     reference LineageOS workflow in this account.
   - `CCACHE_COMPILERCHECK=content`. ccache defaults to comparing the compiler's
     mtime, and a fresh checkout gives `prebuilts/clang` a new mtime every run,
     so every object would be treated as a different compiler and nothing would
     ever hit.
   - `Verify ccache` runs immediately after the restore. `CCACHE_DIR` is
     `$HOME/.ccache`, not `GITHUB_WORKSPACE` or `runner.temp`: AOSP 12's soong
     mount sandbox makes `/home/runner/work` read-only to the compiler, so
     ccache could not create temporary files there once ninja started
     (`Read-only file system`, runs 47484772175 / 47486886847 /
     47488769820), and `USE_CCACHE=1` turned that into a failure of every
     compile. `$HOME/.ccache` is the same location the GIONEE-Phoenix
     LineageOS 14.1 workflow in this account uses successfully. The step
     compiles a tiny probe through ccache and disables ccache for the run if
     the probe fails; `scripts/aosp12-build.sh` also detaches ccache and
     retries the same `make` if ccache breaks inside ninja.

4. **One target per run.** `EASYDROID_TARGETS` narrows `make` to a single goal.
   Use `vendor_bootimage` for a fast pipeline check: `bootimage` is deliberately
   absent because this product uses a GKI kernel and AOSP defines no `boot.img`
   edge for it, so `make bootimage` reports success while doing nothing (run
   47481084841). `full` expands to the complete image set and needs several
   runs. The build script normalises the workflow's `vendor_bootimage` spelling
   to main.mk's `vendorbootimage` (no underscore).

**Expect several runs.** A cold build measured 61.7 CPU-hours for 124k edges on
the development machine; at 4 CPUs that is far beyond one 6-hour job. The
intended pattern is:

```text
run 1   compiles as far as it can, banks the ccache   (likely times out)
run 2   ccache hits on everything already built, continues
run 3+  until super.img / system.img appears
```

Re-run the workflow until the `aosp12-<bridge>-images` artifact appears. Every
run that gets further leaves a bigger cache behind, so progress compounds. It is
slow, but it is free, needs no bank card, and needs no self-hosted runner.

**Full image set.** Pick `target: full` once `vendor_bootimage` has verified the
pipeline. It expands to every image target and will not finish in one job; on a
hosted runner it may also hit ENOSPC partway through (see the disk arithmetic
above). That is a runner limit, not a source error. ccache is saved with
`if: always()` and `Collect images` also runs with `if: always()`, so compiled
objects and any finished images survive the failure. For one uninterrupted full
build, use a machine with 200 GB+ free — WSL2 locally, Oracle Always Free, a
Cirrus persistent worker, or a paid `gce_instance` — as documented in
`.cirrus.yml`.

**arm64 is deliberately kept.** `TARGET_NATIVE_BRIDGE_ARCH := arm64` makes AOSP
build arm64 bionic, ART and friends — roughly half the edges. It is not optional:
libndk and houdini need real arm64 libraries in the image to translate ARM apps.
Removing it would produce an image that cannot do the one thing this project
exists for.

Inputs:

| Input | Default | Meaning |
| --- | --- | --- |
| `bridge` | `libndk` | which translator to bake in |
| `target` | `systemimage` | image goal: `vendor_bootimage` for a fast check, `full` for the complete set |
| `jobs` | `8` | `-j` for ninja |
| `layer_url` | *(required)* | HTTPS URL of the translator ZIP; `nb_research/` is gitignored so CI has none |

`layer_url` is mandatory because `nb_research/` holds Intel's and Google's
proprietary binaries and is never committed. `scripts/ci_fetch_layers.py`
downloads it to exactly where `prepare` looks and verifies the SHA-256 pinned in
`scripts/easydroid_aosp.py`, so a substituted archive fails the job.

## Network: the clash proxy

All network traffic — `repo sync`, `git`, and the asset downloads — honours
`EASYDROID_PROXY`.

**Locally**, the default is your clash instance at `http://127.0.0.1:7897`, so
nothing has to be configured. That is what the build will use.

To use a different proxy or none:

```bash
EASYDROID_PROXY=http://127.0.0.1:7890 ./scripts/aosp12-build.sh
EASYDROID_PROXY=none ./scripts/aosp12-build.sh     # direct
```

`./scripts/aosp12-build.sh --proxy URL` works too.

**On CI** the runner cannot reach your machine's `127.0.0.1`. Set the proxy from
the repository's encrypted variables — Cirrus CI → the repository → settings
(each value is encrypted, and is only decrypted for builds started by someone
with write access):

| Variable | Meaning |
| --- | --- |
| `EASYDROID_PROXY` | `http://host:port`, or `none` |
| `EASYDROID_LAYER_URL` | HTTPS URL of the translation-layer archive, or a JSON manifest `{"libndk": "...", "houdini": "..."}` |

`aosp12-env.sh` exports `http_proxy`, `https_proxy`, `all_proxy` and the
uppercase forms, because `repo` is a Python program and reads them directly.

`android.googlesource.com` is not reachable from mainland China without a proxy;
that is why the proxy is wired through everything rather than only the downloads.

## Building

```bash
./scripts/aosp12-build.sh                    # sync + prepare + build
./scripts/aosp12-build.sh --skip-sync        # reuse an existing checkout
./scripts/aosp12-build.sh --bridge houdini   # the other translator
./scripts/aosp12-build.sh --jobs 12
```

Steps, in order:

1. install `repo`, `repo init -b android-12.0.0_r34 --depth=1`, `repo sync`;
2. copy `system/aosp12/device/easydroid_x86_64` into the checkout as
   `device/easydroid/easydroid_x86_64`;
3. `scripts/easydroid_aosp.py prepare` — extract the translator, download the
   launcher, render the branding assets;
4. `scripts/easydroid_aosp.py patch` — apply the source edits;
5. `lunch easydroid_x86_64-userdebug && make systemimage …`;
6. copy the images to `artifacts/` with a `SHA256SUMS` and `BUILD-INFO.txt`.

Output files, matching what the desktop app's installer understands:

```text
artifacts/super.img        the dynamic partition set
artifacts/system.img
artifacts/vendor.img
artifacts/product.img
artifacts/system_ext.img
artifacts/userdata.img     seed; the launcher grows it
artifacts/boot.img
artifacts/vendor_boot.img
artifacts/kernel-ranchu
artifacts/SHA256SUMS
artifacts/BUILD-INFO.txt
```

### Watching progress

A build takes hours, so there is a read-only progress reporter:

```powershell
.\scripts\build-progress.ps1             # one report
.\scripts\build-progress.ps1 -Watch      # refresh every 15s
.\scripts\build-progress.ps1 -Json       # machine-readable
```

```bash
# inside WSL, if you prefer
python3 scripts/build-progress.py
python3 scripts/build-progress.py --watch 15
```

It reports the current phase, done/total ninja edges with a bar, elapsed
compile time, three ETA estimates (last 30 min / last hour / whole run), live
compiler counts, memory and disk, and any images that have appeared.

Two details it exists to handle:

- **The tee'd build logs are UTF-16LE.** PowerShell's `Tee-Object` writes UTF-16
  by default, so `grep '[0-9]%' build-log13.txt` matches nothing even though the
  file is full of progress lines. The script sniffs the codec from the BOM
  instead of assuming UTF-8.
- **`out/.ninja_log` is cumulative across attempts**, so its line count is not
  the done count. The done count comes from ninja's own `[NN% done/total]`
  line; the rate comes from the per-edge timestamps in `.ninja_log`.

It never opens `out/.ninja_fifo`: draining that would steal `[NN%]` events from
the build's own frontend. Nothing in the script writes to the tree, so it is
safe to run as often as you like, including mid-build.

On a machine with PowerShell's execution policy set to `Restricted`, use
`scripts\build-progress.cmd`, which applies `-ExecutionPolicy Bypass` to that one
invocation without changing the system setting.

### Keeping a long build alive

A build takes 4-8 hours here, and each of the five failures so far cost hours
because nobody noticed. `scripts/watch-build.sh` polls the build and restarts it
only when that is the right response:

```bash
bash scripts/watch-build.sh                 # supervise, restart on failure
bash scripts/watch-build.sh --no-restart    # report only
bash scripts/watch-build.sh --once          # one check, then exit
```

It classifies a stopped build before acting, because the responses differ:

| Class | Meaning | Action |
| --- | --- | --- |
| `oom` | kernel killed a compiler | restart at `-j4` |
| `dependency` | soong: undefined module / path outside directory | stop, needs a code fix |
| `tool` | missing python2 / libncurses.so.5 / command | stop, needs a package |
| `sepolicy` | `neverallow` / `libsepol` violation | stop, needs a policy fix |
| `disk` | `No space left on device` | stop, free space |
| `unknown` | anything else | restart |

It never runs `make clean` — `out/` holds tens of GB of finished work — and it
never modifies `device/`, `.repo/` or `out/` itself.

### ccache

ccache is **off by default**, and that is deliberate. Read
`build/make/core/ccache.mk`: setting `USE_CCACHE` makes AOSP prepend `ccache` to
every clang invocation via `CC_WRAPPER`/`CXX_WRAPPER`. Those wrappers are baked
into all ~50,000 command lines in `out/soong/build.ninja`, so **toggling the flag
between two runs of the same tree invalidates every edge and forces a full
recompile**. AOSP's own comment records that they stopped shipping it because the
gains did not justify the cost.

It is worth enabling for a *second* build — the `houdini` variant, or a rebuild
after `make clean`:

```bash
bash scripts/setup-ccache.sh --status     # current config and hit rate
bash scripts/setup-ccache.sh              # configure (refuses mid-build)
bash scripts/setup-ccache.sh --size 30G   # different cache size
```

Then:

```bash
export EASYDROID_USE_CCACHE=true
bash scripts/aosp12-build.sh --skip-sync --bridge houdini
```

The script refuses to configure while `ninja`/`soong_ui` is alive, because doing
so mid-build would discard the work in progress. `--force` overrides that, and
is safe for the *running* build (its command lines are already fixed) but means
that run will not populate the cache.

Size is capped at **20 GB**, not AOSP's old 50 GB default: `D:` has ~72 GB free
and the WSL vhdx already holds 114 GB.

## The translation layer

Neither `libndk` nor `libhoudini` is in this repository, and neither ever will
be: both are proprietary and this project has no redistribution rights. The
build extracts them from an archive you supply:

- locally, from `nb_research/ndk11.zip` / `nb_research/houdini11.zip`
  (`git clone` will not bring these; put them there yourself), or
- from `--layer-zip /path/to/archive.zip`, or
- on CI, from `EASYDROID_LAYER_URL`.

The SHA-256 is pinned in `scripts/easydroid_aosp.py`, so a substituted archive
fails the build instead of silently shipping a different translator. To re-pin
after an intentional upgrade:

```bash
python3 scripts/easydroid_aosp.py print-hashes
```

What the build does with the archive:

- extracts `prebuilts/**` and installs it under `/system`, because the native
  bridge is loaded from the per-ISA search paths `/system/lib64/arm64` and
  `/system/lib/arm`; a `/vendor` copy is not on that path;
- writes `nativebridge/copy_files_<bridge>.mk` (a generated
  `PRODUCT_COPY_FILES` list — one file per bridge, so preparing both layers
  cannot interleave them);
- writes a `/system`-targeted SELinux policy, replacing the archive's `/vendor`
  one, and labels the translator `same_process_hal_file` so app processes can
  map it;
- sets `ro.dalvik.vm.native.bridge`, `ro.dalvik.vm.isa.arm64` and the ABI lists.

`EASYDROID_ENABLE_32BIT_ARM=true` adds `armeabi-v7a` support by building a 32-bit
secondary guest architecture. It roughly doubles both the build time and the
image, so it is off by default; `arm64-v8a` apps work without it.

### Verification on the guest

```bash
adb shell getprop ro.dalvik.vm.native.bridge      # libndk_translation.so
adb shell getprop ro.product.cpu.abilist          # ...arm64-v8a...
adb logcat | grep -i -e nativebridge -e ndk_translation
```

## Branding

### Boot animation

There is **no stock `bootanimation.zip`** in AOSP 12: nothing in `build/make`,
`frameworks/base` or the goldfish device tree installs one, so a plain build
falls back to the logo compiled into the `bootanimation` binary
(`BootAnimation::android()`). `BootAnimation` probes
`/apex/com.android.bootanimation/…` (no such APEX exists in AOSP 12), then
`/product/media/`, `/oem/media/`, `/system/media/`, and uses the first file it
finds. Installing the generated zip under `/product/media` is therefore the whole
change — no AOSP source edit is involved.

The zip must be built with **stored** (uncompressed) entries. `BootAnimation`
skips deflated frames with `bootanimation.zip is compressed; must be only
stored` and then shows the fallback logo, which looks like a branding failure but
is a packaging one. `scripts/easydroid_aosp.py` writes it stored, and
`ci_validate.py` re-checks that.

Frames are drawn at their native size and only **centred** — `bootanimation`
never scales them — so the frame size has to match the AVD resolution
(`BOOT_W`/`BOOT_H` in the script, currently 1280x720, the desktop app's default).

### Wallpaper

`WallpaperManager.openDefaultWallpaper()` resolves, in order:
`ro.config.wallpaper` → `/product/wallpaper/image/…` → the framework's
`@drawable/default_wallpaper`. The build sets the property and ships the file, so
there is no overlay to enable and nothing to get wrong. If no wallpaper is
reachable at all, `WallpaperManagerService` binds
`com.android.systemui/.ImageWallpaper`, which is what draws the stock blue image.

## Lawnchair

`app.lawnchair` version `12.1.0-alpha.4` (the newest release that targets
Android 12), downloaded from the project's GitHub releases and hash pinned in
`scripts/easydroid_aosp.py`. It is installed as a **privileged** app because:

- it ships its own `com.android.quickstep.TouchInteractionService` and
  `RecentsActivity`, which AOSP normally gets from `Launcher3QuickStep` (removed
  here);
- that service needs `STATUS_BAR`, `MANAGE_ACTIVITY_TASKS` and
  `READ_FRAME_BUFFER`, which are `signature|privileged`.

`privapp-permissions-lawnchair.xml` allowlists exactly the permissions Lawnchair
declares that have a `signature`/`privileged` protection level. Getting this
list wrong is how a privileged app *fails to boot*: with
`ro.control_privapp_permissions=enforce` (the Android 12 default) a privileged app
requesting an allowlisted-only permission that is missing from the XML aborts
the boot. The list was generated from Lawnchair's actual manifest and the
protection levels in `frameworks/base/core/res/AndroidManifest.xml` at
`android-12.0.0_r34`; `scripts/axml_dump.py` and `scripts/privapp_levels.py` are
the tools used, and are kept so the list can be regenerated after an upgrade.

## Why some things are patched

`system/aosp12/patches/easydroid-launcher.json` describes two source edits that a
device tree alone cannot make:

1. **`config_recentsComponentName`** — Android 12 resolves the
   `PACKAGE_RECENTS` package through
   `com.android.internal.R.string.config_recentsComponentName`, and only the
   package named there is granted the `recents` protection flag:

   ```java
   if (!allowed && bp.isRecents()
           && ArrayUtils.contains(mPackageManagerInt.getKnownPackageNames(
                   PackageManagerInternal.PACKAGE_RECENTS, UserHandle.USER_SYSTEM),
                   pkg.getPackageName())) {
       allowed = true;
   }
   ```

   Left at `com.android.launcher3`, Lawnchair's QuickStep service is denied
   `MANAGE_ACTIVITY_TASKS` / `READ_FRAME_BUFFER` even with a correct allowlist,
   and the recents view stays empty.

2. **`config_secondaryHomePackage`** — the framework's secondary-display launcher
   lookup; left at `com.android.launcher3` it points at a package the image no
   longer contains.

A **runtime resource overlay is the wrong tool** here, for two independent
reasons. First, the framework caches `config_recentsComponentName` during
`SystemServer` startup, so an overlay has to be enabled before boot to win the
race. Second, with no `<overlayable>` declared, AOSP 12 falls back to the legacy
permission check in `OverlayActorEnforcer.isAllowedActor()` — the overlay needs
`CHANGE_OVERLAY_PACKAGES` and has to be enabled for the user, and a mis-enabled
overlay is *silent*: the image builds and boots with the stock value, which is
exactly the failure this patch exists to prevent. (Framework resources do remain
overlayable through that legacy path; they are just not the right mechanism
here.)

That reasoning is also why the **wallpaper** is set through `ro.config.wallpaper`
rather than an overlay of `@drawable/default_wallpaper`: `openDefaultWallpaper()`
checks the property first, so there is no enablement step to get wrong.

The edits are matched by exact text and are idempotent. If an AOSP update
rewords those lines the script fails with the file and the reason, rather than
silently building an image where the launcher is not the recents provider.

## Customising

| What | Where |
| --- | --- |
| Branding source art | `pictures/标志.png`, `pictures/壁纸.png` |
| Boot animation frames / wallpaper size | `BOOT_W`, `BOOT_H`, `WALLPAPER_SIZE` in `scripts/easydroid_aosp.py` (must match the AVD resolution; frames are never scaled by `bootanimation`) |
| Removed apps | the `filter-out` block in `device/easydroid_x86_64/easydroid_x86_64.mk` |
| Locales | `PRODUCT_LOCALES` in the same file |
| Translator | `EASYDROID_NATIVE_BRIDGE=libndk\|houdini\|none` |
| 32-bit ARM apps | `EASYDROID_ENABLE_32BIT_ARM=true` |
| Extra properties | `PRODUCT_PROPERTY_OVERRIDES` in the product makefile |
| File modes for copied blobs | `device/easydroid_x86_64/config.fs` |

After changing branding, regenerate and rebuild only the assets:

```bash
python3 scripts/easydroid_aosp.py assets
python3 scripts/ci_validate.py
```

## Local checks (no AOSP, no network)

```bash
python3 scripts/ci_validate.py
python3 scripts/easydroid_aosp.py verify --bridge libndk
```

`ci_validate.py` catches the mistakes that are cheap to make and expensive to
discover hours into a build: a makefile list with a missing continuation
backslash, an `android_app_import` that sets both `presigned` and `certificate`
(soong rejects it), a launcher allowlist naming the wrong package, a boot
animation whose frames are deflated (`bootanimation` then silently ignores them),
a translator installed under `/vendor` where the linker will not find it, and a
patch description that no longer matches the AOSP source.

## Troubleshooting

| Symptom | Cause |
| --- | --- |
| `copy_files_*.mk is missing` | `prepare` was not run, or `--bridge` differs from what was prepared |
| `SHA-256 mismatch` | wrong archive, or a proxy served an error page instead of the file |
| `repo sync` hangs | proxy not set, or `android.googlesource.com` unreachable; check `EASYDROID_PROXY` |
| `ninja: no space left on device` | needs ~150 GB; `out/` alone is 60-80 GB |
| Build kills with `signal: killed` | OOM; lower `--jobs` (each clang is ~1 GB) |
| Boot loops on the launcher | allowlist mismatch — check `logcat` for `privapp-permissions` |
| Recents empty | the `config_recentsComponentName` edit did not apply |
| ARM app `UnsatisfiedLinkError` | check `getprop ro.dalvik.vm.native.bridge` and the `arm64` search path |
| Boot shows the Android logo | the animation zip's frames are deflated, or it is not at `/product/media/bootanimation.zip` |

## Licensing

- The device tree and build scripts in the WindyAOSP repository are Apache-2.0
  (see its LICENSE), with per-file notes where a project carries another
  license; EasyDroid-side scripts and docs are GPL-3.0-or-later.
- AOSP is Apache-2.0 with per-project exceptions; a distributed image is a
  distribution of AOSP, with the notices that implies.
- Lawnchair is Apache-2.0.
- `libndk` and `libhoudini` are proprietary. This repository does not contain
  them, does not download them on your behalf, and its CI never publishes them:
  the `prepare` task uploads only the branding assets. Do not redistribute an
  image with a translator baked in unless you have the right to.

SPDX-License-Identifier: GPL-3.0-or-later
