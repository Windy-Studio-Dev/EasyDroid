#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Build the EasyDroid AOSP 12 x86_64 system image.
#
# This runs on Linux (or WSL2). It syncs a pinned AOSP 12 tree, installs
# EasyDroid's device tree and patches, and builds the image set.
#
#   ./scripts/aosp12-build.sh                 # full: sync + prepare + build
#   ./scripts/aosp12-build.sh --skip-sync     # reuse an existing checkout
#   ./scripts/aosp12-build.sh --bridge houdini
#
# Network: all traffic (repo sync, git, downloads) goes through
# $EASYDROID_PROXY, default http://127.0.0.1:7897 (local clash). Set
# EASYDROID_PROXY=none for a direct connection.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=aosp12-env.sh
. "${SCRIPT_DIR}/aosp12-env.sh"

SKIP_SYNC=false
SKIP_PREPARE=false
CLEAN_OUT=false
PROXY_OVERRIDE=""

while [ $# -gt 0 ]; do
    case "$1" in
        --skip-sync)    SKIP_SYNC=true ;;
        --skip-prepare) SKIP_PREPARE=true ;;
        --clean)        CLEAN_OUT=true ;;
        --bridge)
            [ $# -ge 2 ] || { echo "--bridge needs a value" >&2; exit 2; }
            EASYDROID_NATIVE_BRIDGE="$2"; shift ;;
        --proxy)
            [ $# -ge 2 ] || { echo "--proxy needs a value" >&2; exit 2; }
            PROXY_OVERRIDE="$2"; shift ;;
        --jobs)
            [ $# -ge 2 ] || { echo "--jobs needs a value" >&2; exit 2; }
            EASYDROID_JOBS="$2"; shift ;;
        --help|-h)
            sed -n '2,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

# The proxy is resolved after argument parsing, so --proxy actually takes
# effect. (aosp12-env.sh set the env vars from the pre-parse value.)
if [ -n "${PROXY_OVERRIDE}" ]; then
    EASYDROID_PROXY="${PROXY_OVERRIDE}"
    if [ "${EASYDROID_PROXY}" = "none" ]; then
        unset EASYDROID_PROXY http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY
    else
        export EASYDROID_PROXY
        export http_proxy="${EASYDROID_PROXY}" https_proxy="${EASYDROID_PROXY}"
        export all_proxy="${EASYDROID_PROXY}"
        export HTTP_PROXY="${EASYDROID_PROXY}" HTTPS_PROXY="${EASYDROID_PROXY}"
    fi
fi

export EASYDROID_NATIVE_BRIDGE

if ! command -v python3 >/dev/null 2>&1; then
    echo "python3 is required" >&2
    exit 1
fi

# --- 0. sanity -------------------------------------------------------------

if [ "$(uname -s)" != "Linux" ]; then
    cat >&2 <<'EOF'
This script builds on Linux only: AOSP's build system needs case-sensitive
filesystems, GNU coreutils and a Linux JDK.

On Windows, use WSL2 (Ubuntu 22.04) or Cirrus CI. From PowerShell:

    wsl --install -d Ubuntu-22.04

Then inside WSL, clone the repository onto the Linux filesystem (not /mnt/c -
that is 5-20x slower and breaks on case), and run this script there.
EOF
    exit 1
fi

easydroid_log "AOSP tag     : ${EASYDROID_AOSP_TAG}"
easydroid_log "product      : ${EASYDROID_PRODUCT}-${EASYDROID_VARIANT}"
easydroid_log "bridge       : ${EASYDROID_NATIVE_BRIDGE}"
easydroid_log "32-bit ARM   : ${EASYDROID_ENABLE_32BIT_ARM}"
easydroid_log "checkout     : ${EASYDROID_AOSP_DIR}"
easydroid_log "jobs         : ${EASYDROID_JOBS}"
easydroid_log "proxy        : ${EASYDROID_PROXY:-(direct)}"

# --- 0b. resource preflight ------------------------------------------------
#
# AOSP fails in confusing ways when it runs out of disk or RAM: the kernel OOM
# kills a compiler mid-build, or the ext4 image step dies with ENOSPC afte
# hours. Check up front and say what to do about it.

if [ -f /proc/meminfo ]; then
    MEM_GB=$(awk '/MemTotal/ {printf "%d", $2/1024/1024}' /proc/meminfo)
    if [ "${MEM_GB}" -lt 14 ]; then
        easydroid_log "WARNING: ${MEM_GB} GB RAM. AOSP wants 16 GB."
        easydroid_log "  Reduce further with --jobs $(( MEM_GB / 3 ))."
        easydroid_log "  If this is WSL2, the default cap is 50% of host RAM:"
        easydroid_log "  set memory=12GB in %UserProfile%\\.wslconfig and 'wsl --shutdown'."
    else
        easydroid_log "RAM          : ${MEM_GB} GB"
    fi
fi

# Disk: the checkout plus out/ is the binding constraint on small machines.
#
# The threshold is configurable because the requirement differs wildly by
# target. The default assumes a full local build of the whole image set with a
# complete source tree. A CI runner that only has ~40 GB after cleanup and only
# builds one target is a legitimate configuration, so it sets
# EASYDROID_MIN_FREE_GB lower instead of being blocked here.
MIN_FREE_GB="${EASYDROID_MIN_FREE_GB:-120}"
CHECK_DIR="${EASYDROID_AOSP_DIR}"
while [ ! -d "${CHECK_DIR}" ]; do CHECK_DIR=$(dirname "${CHECK_DIR}"); done
FREE_GB=$(df -BG --output=avail "${CHECK_DIR}" 2>/dev/null | tail -1 | tr -dc '0-9')
if [ -n "${FREE_GB}" ]; then
    easydroid_log "free disk    : ${FREE_GB} GB on ${CHECK_DIR} (need ${MIN_FREE_GB} GB)"
    if [ "${FREE_GB}" -lt "${MIN_FREE_GB}" ]; then
        cat >&2 <<EOF
[ easydroid ] Not enough free disk: ${FREE_GB} GB, need ${MIN_FREE_GB} GB.

  A partial clone plus the trimmed device set needs roughly:
     .repo + working tree   ~110 GB   (with --partial-clone and --depth=1)
     out/                   ~ 60 GB   (grows per architecture built)

  Two things to put on the same volume: the checkout and out/.

  On a CI runner, lower the bar explicitly rather than silently:
     export EASYDROID_MIN_FREE_GB=35
  A GitHub-hosted runner has 14 GB of SSD and recovers ~25-30 GB by deleting
  preinstalled toolchains; that is enough for ONE target, not the full set.

Host-side checklist (WSL2):
  1. Move the distro off C: - it defaults to %LOCALAPPDATA% and the C: drive
     usually cannot hold both:
         wsl --export Ubuntu-22.04 D:\\wsl\\ubuntu.ta
         wsl --unregister Ubuntu-22.04
         wsl --import Ubuntu-22.04 D:\\wsl\\ubuntu D:\\wsl\\ubuntu.ta
  2. Keep ONE copy of the repository checkout on the Linux filesystem. Cloning
     into /mnt/d from WSL is 5-20x slower and mixes two filesystems.
  3. Optionally trim:
         export EASYDROID_SYNC_DROP_DIRS="prebuilts/clang/host/linux-x86/googletest"
  4. Delete Rust build leftovers, which are large and reproducible:
         rm -rf target/ qemu/work/
EOF
        if [ "${EASYDROID_ALLOW_TIGHT_DISK:-false}" != true ]; then
            exit 1
        fi
        easydroid_log "continuing anyway (EASYDROID_ALLOW_TIGHT_DISK=true)"
    fi
fi

# Linux filesystem check: /mnt/* is the Windows drive via 9p.
case "${EASYDROID_AOSP_DIR}" in
    /mnt/*)
        easydroid_log "WARNING: checkout is on a Windows drive (${EASYDROID_AOSP_DIR})."
        easydroid_log "  /mnt/* under WSL is 5-20x slower and can break case sensitivity."
        easydroid_log "  Move it inside the distro, e.g. \$HOME/easydroid-aosp."
        ;;
esac

# --- 1. tools --------------------------------------------------------------

mkdir -p "${HOME}/bin"
if ! command -v repo >/dev/null 2>&1; then
    easydroid_log "installing repo"
    easydroid_fetch "https://storage.googleapis.com/git-repo-downloads/repo" "${HOME}/bin/repo"
    chmod a+x "${HOME}/bin/repo"
fi
export PATH="${HOME}/bin:${PATH}"

# --- 2. sync ---------------------------------------------------------------

if [ "${SKIP_SYNC}" = false ]; then
    mkdir -p "${EASYDROID_AOSP_DIR}"
    cd "${EASYDROID_AOSP_DIR}"

    # Confirm the split routing works before committing hours to a sync:
    # the source should come direct from the mirror, while `repo` itself and the
    # APK downloads need the proxy. If the mirror is down, fall back to the
    # official source through the proxy rather than failing outright.
    if ! easydroid_net_preflight; then
        easydroid_log "network preflight failed"
        if [ "${EASYDROID_MIRROR_DIRECT}" = true ] && easydroid_fallback_to_official; then
            easydroid_log "continuing with the official source"
        else
            easydroid_log "set EASYDROID_PROXY, or EASYDROID_AOSP_MANIFEST to a working mirror"
            exit 1
        fi
    fi

    PARTIAL_ARGS=""
    if [ "${EASYDROID_PARTIAL_CLONE}" = true ]; then
        # Fewer bytes in .repo/objects; blobs are fetched on demand at checkout.
        PARTIAL_ARGS="--partial-clone --clone-filter=blob:none"
    fi
    if [ ! -d .repo ]; then
        easydroid_log "repo init ${EASYDROID_AOSP_TAG}"
        easydroid_log "  depth=${EASYDROID_SYNC_DEPTH} partial-clone=${EASYDROID_PARTIAL_CLONE}"
        # shellcheck disable=SC2086 # PARTIAL_ARGS is intentionally word-split
        repo init \
            -u "${EASYDROID_AOSP_MANIFEST}" \
            -b "${EASYDROID_AOSP_TAG}" \
            --depth="${EASYDROID_SYNC_DEPTH}" \
            ${PARTIAL_ARGS} \
            --no-clone-bundle
    fi

    # Install the trim manifest *before* the first sync, so the download itself
    # is skipped rather than the files being deleted afterwards.
    if [ "${EASYDROID_TRIM_MANIFEST}" = true ]; then
        mkdir -p .repo/local_manifests
        TRIM_SRC="${EASYDROID_REPO_ROOT}/system/aosp12/local_manifests/easydroid-trim.xml"
        if [ -f "${TRIM_SRC}" ]; then
            # Validate first: repo ignores a remove-project whose name does not
            # exist, so a typo would silently reduce the saving to zero.
            if ! python3 "${EASYDROID_REPO_ROOT}/scripts/check_trim_manifest.py" \
                    --manifest .repo/manifests/default.xml \
                    --trim "${TRIM_SRC}"; then
                easydroid_log "trim manifest failed validation; continuing untrimmed."
                easydroid_log "  Set EASYDROID_TRIM_MANIFEST=false to silence this."
                rm -f .repo/local_manifests/easydroid-trim.xml
            else
                cp "${TRIM_SRC}" .repo/local_manifests/easydroid-trim.xml
                easydroid_log "trim manifest installed (78 projects excluded)"
            fi
        else
            easydroid_log "WARNING: trim manifest not found at ${TRIM_SRC}"
        fi
    fi

    # sync-j is deliberately separate from the build job count: this phase is
    # network-bound, so it can overlap far more streams than the box has cores.
    #
    # --force-jobs is required, not optional: AOSP's default manifest sets
    # sync-j="4", and repo clamps --jobs/--jobs-network to the manifest's
    # sync-j-max unless it is told to override. Without it, a larger -j is
    # silently reduced back to the manifest limit.
    easydroid_log "repo sync -j${EASYDROID_SYNC_JOBS} (the long part)"
    SYNC_LOG="${EASYDROID_AOSP_DIR}/../easydroid-sync.log"
    attempt=1
    while :; do
        # --force-sync survives an interrupted previous attempt; the checkout is
        # regenerated from the manifest on every run anyway.
        if repo sync -c -j"${EASYDROID_SYNC_JOBS}" --force-jobs --force-sync \
                --no-clone-bundle --no-tags --retry-fetches=3 \
                2>&1 | tee "${SYNC_LOG}"; then
            break
        fi
        if [ "${attempt}" -ge "${EASYDROID_SYNC_RETRIES}" ]; then
            easydroid_log "repo sync failed after ${attempt} attempt(s); log tail:"
            tail -n 40 "${SYNC_LOG}" >&2
            cat >&2 <<'EOF'

  If the failures are fetch errors through the proxy, try:
    - lowering concurrency:  EASYDROID_SYNC_JOBS=8 ./scripts/aosp12-build.sh
    - confirming the proxy:  curl -x "$EASYDROID_PROXY" -I https://android.googlesource.com/
  A partial download is not lost: re-running resumes from .repo/.
EOF
            exit 1
        fi
        attempt=$(( attempt + 1 ))
        easydroid_log "sync attempt ${attempt}/${EASYDROID_SYNC_RETRIES} in 10s (resumes from .repo/)"
        sleep 10
    done

    # Reclaim space before building. These are the large trees this product
    # never reads; the goldfish build only needs device/generic/goldfish,
    # build/, the frameworks it links and the kernel prebuilts.
    if [ -n "${EASYDROID_SYNC_DROP_DIRS}" ]; then
        for dir in ${EASYDROID_SYNC_DROP_DIRS}; do
            if [ -d "${dir}" ]; then
                easydroid_log "dropping ${dir}"
                rm -rf "${dir}"
            fi
        done
    fi
else
    easydroid_log "skipping repo sync (--skip-sync)"
fi

# Enter the checkout, or explain precisely why we cannot. `cd` alone produces
# "No such file or directory" plus a bare exit, which on CI reads like a runner
# problem rather than "the sync step did not run".
if ! cd "${EASYDROID_AOSP_DIR}" 2>/dev/null; then
    easydroid_log "ERROR: cannot enter ${EASYDROID_AOSP_DIR}"
    easydroid_log "       The directory does not exist."
    if [ "${SKIP_SYNC}" = true ]; then
        easydroid_log "       --skip-sync was given, so nothing was fetched."
        easydroid_log "       Run without --skip-sync once to create the checkout,"
        easydroid_log "       or point EASYDROID_AOSP_DIR at an existing one."
    else
        easydroid_log "       repo sync was attempted; check the sync log above."
    fi
    exit 1
fi

# Same idea one level up: a directory can exist and still not be AOSP.
if [ ! -f build/envsetup.sh ]; then
    easydroid_log "ERROR: ${EASYDROID_AOSP_DIR} is not an AOSP checkout."
    easydroid_log "       build/envsetup.sh is missing."
    exit 1
fi

# --- 3. device tree -------------------------------------------------------

easydroid_log "installing device tree"
rm -rf device/easydroid/easydroid_x86_64
mkdir -p device/easydroid
cp -a "${EASYDROID_REPO_ROOT}/system/aosp12/device/easydroid_x86_64" \
      device/easydroid/easydroid_x86_64

# The generated payload (translator blobs, Lawnchair, branding) is produced
# before copying so `--skip-prepare` still works on a warm checkout.
if [ "${SKIP_PREPARE}" = false ]; then
    easydroid_log "preparing generated inputs"
    python3 "${EASYDROID_REPO_ROOT}/scripts/easydroid_aosp.py" prepare \
        --bridge "${EASYDROID_NATIVE_BRIDGE}" \
        --device-dir device/easydroid/easydroid_x86_64 \
        --proxy "${EASYDROID_PROXY:-}"
    # Re-copy: prepare wrote into the source tree, and the device tree copy
    # above predates it when --skip-prepare was not used.
    cp -a "${EASYDROID_REPO_ROOT}/system/aosp12/device/easydroid_x86_64/." \
          device/easydroid/easydroid_x86_64/
fi

python3 "${EASYDROID_REPO_ROOT}/scripts/easydroid_aosp.py" verify \
    --bridge "${EASYDROID_NATIVE_BRIDGE}" \
    --device-dir device/easydroid/easydroid_x86_64

# --- 3b. guard against a stale source copy --------------------------------
#
# The device tree installed above is copied from ${EASYDROID_REPO_ROOT}. When
# that path is a second clone (here: ~/EasyDroid inside WSL) rather than the tree
# being edited, a fix made elsewhere silently does not reach the build, and the
# symptom is the ORIGINAL error repeating after an apparent fix.
#
# That is exactly what happened with optional_uses_libs: the Windows working
# copy was fixed, the build kept reading a two-hour-old Android.bp from the WSL
# clone, and the same <uses-library> mismatch failed twice. Assert the property
# is present in what was actually installed, so the next occurrence is loud.
if ! grep -q 'optional_uses_libs' \
        device/easydroid/easydroid_x86_64/lawnchair/Android.bp; then
    easydroid_log "ERROR: the installed Lawnchair Android.bp is missing"
    easydroid_log "       optional_uses_libs, so AOSP 12's <uses-library> check"
    easydroid_log "       will reject the prebuilt APK. The copy at"
    easydroid_log "       ${EASYDROID_REPO_ROOT} is probably stale."
    exit 1
fi
easydroid_log "verified: Lawnchair declares its optional uses-libraries"

# --- 4. source edits ------------------------------------------------------

easydroid_log "applying AOSP source edits"
python3 "${EASYDROID_REPO_ROOT}/scripts/easydroid_aosp.py" patch \
    --aosp-root "${EASYDROID_AOSP_DIR}"

# The recents edit is the one whose absence is silent: the image still builds and
# boots, but Lawnchair never gets the `recents` permission and the recents view
# stays empty. Verify it by reading the result back rather than trusting the exit
# code of the patcher alone.
if ! grep -q 'app\.lawnchair/com\.android\.quickstep\.RecentsActivity' \
        frameworks/base/core/res/res/values/config.xml; then
    easydroid_log "ERROR: the recents component edit did not land."
    easydroid_log "Lawnchair would install but never become the recents provider."
    exit 1
fi
easydroid_log "verified: recents component points at Lawnchair"

# --- 4b. Python 2 build tools ---------------------------------------------
#
# AOSP 12 ships build/make/tools/fs_config/fs_config_generator.py as a Python 2
# script (`#!/usr/bin/env python2`, bare `print`, `import ConfigParser`). Ubuntu
# 26.04 dropped Python 2 entirely, so the build dies at:
#
#     /usr/bin/env: 'python2': No such file or directory
#
# and, once past that, on `Invalid section` because a config.fs path section is
# only recognised when mode, user, group AND caps are all present.
#
# The port rewrites that one file for Python 3. It is idempotent, so a warm
# checkout is unaffected.
easydroid_log "porting py2 build tools to python3"
python3 "${EASYDROID_REPO_ROOT}/scripts/patch_py2_buildtools.py"

# --- 4c. libncurses5 for RenderScript's clang ------------------------------
#
# RenderScript is pinned to clang-3289846, which links libncurses.so.5 and
# libtinfo.so.5. Current distros ship only .so.6, so that clang cannot load:
#
#     clang.real: error while loading shared libraries: libncurses.so.5
#
# An LD_LIBRARY_PATH shim does NOT work here: AOSP runs every compile through
# `env -i`, which clears the environment before ninja's children start. The
# compatibility symlinks must therefore live in a default loader path, which is
# what scripts/install_ncurses5_compat.sh installs (needs sudo, once).
#
# Check up front so the failure is a clear message here rather than a wall of
# "cannot open shared object file" lines 200 steps into ninja.
# shellcheck source=check_ncurses5.sh
. "${EASYDROID_REPO_ROOT}/scripts/check_ncurses5.sh"
if ! easydroid_check_ncurses5; then
    easydroid_log "continuing, but RenderScript will fail"
fi

# --- 5. build -------------------------------------------------------------

# ccache, when asked for.
#
# Read build/make/core/ccache.mk before changing this: setting USE_CCACHE makes
# AOSP put `ccache` in front of every clang invocation by exporting CC_WRAPPER
# and CXX_WRAPPER. Those wrappers end up in every command line in
# out/soong/build.ninja, so flipping this flag between two runs of the same tree
# invalidates all ~50,000 edges and forces a full recompile. Never enable it
# mid-build; scripts/setup-ccache.sh enforces that and refuses while ninja runs.
#
# It is only worth enabling for a SECOND build (the houdini variant, or a
# rebuild after `make clean`). A cold build gains nothing: the cache is empty,
# so every lookup misses and you pay the hashing on top of the compile.
#
# The size limit lives in ccache's own config (~/.ccache/ccache.conf), not here.
# `ccache -M` used to be called unconditionally with 50G, which on this machine
# would have filled D: (it has ~72 GB free). scripts/setup-ccache.sh sets 20G.
if [ "${EASYDROID_USE_CCACHE}" = true ]; then
    if command -v ccache >/dev/null 2>&1; then
        # AOSP 12's soong mount sandbox (`-R / -B <src> -B /tmp -B <out> -B
        # <dist>`) makes everything except out/ and /tmp read-only to the
        # compiler. ~/.ccache and anything under GITHUB_WORKSPACE/temp all
        # fail with "Failed to create temporary file ...: Read-only file
        # system" once ninja starts; /tmp is the only writable path outside
        # out/. CI pins CCACHE_DIR=/tmp/easydroid-ccache; this fallback keeps
        # local builds on a writable location too.
        CCACHE_DIR="${CCACHE_DIR:-/tmp/easydroid-ccache}"
        # USE_CCACHE=1 puts ccache in front of EVERY clang invocation. When the
        # directory is not writable (run 47484772175: "Failed to create
        # directory .../.ccache/tmp: Read-only file system" after restoring an
        # empty actions/cache entry), that converts every compile into a hard
        # failure. Prove writability up front and degrade to a plain build.
        if ! mkdir -p "${CCACHE_DIR}/tmp" 2>/dev/null || \
           ! touch "${CCACHE_DIR}/.write-test" 2>/dev/null; then
            easydroid_log "WARNING: ccache dir ${CCACHE_DIR} is not writable; building without ccache"
            EASYDROID_USE_CCACHE=false
        else
            rm -f "${CCACHE_DIR}/.write-test"
            export USE_CCACHE=1
            export CCACHE_DIR
            export CCACHE_EXEC="$(command -v ccache)"
            easydroid_log "ccache    : enabled (dir=${CCACHE_DIR})"
            # Report the hit rate up front so a stale/undersized cache is
            # visible instead of being blamed on the machine later.
            timeout 10 "${CCACHE_EXEC}" -s 2>/dev/null | head -3 || true
        fi
    else
        easydroid_log "ccache    : requested but not installed; building without it"
    fi
fi
export EASYDROID_ENABLE_32BIT_ARM

set +u
# shellcheck disable=SC1091
. build/envsetup.sh
lunch "${EASYDROID_PRODUCT}-${EASYDROID_VARIANT}" >/dev/null
set -u

easydroid_log "building (this is the other long part)"
# Build targets. Names verified against build/make/core/main.mk, which spells it
# `vendorbootimage` (no underscore):
#   1506 userdataimage   1558 bootimage
#   1522 vendorbootimage 1525 vendorbootimage_debug
# `systemimage`, `vendorimage`, `superimage` and `productimage` are defined the
# same way.
#
# NOTE on `bootimage`: this product uses a GKI kernel, so AOSP generates NO
# boot.img edge (verified: out/build-*.ninja has no
# out/target/product/<product>/boot.img rule). `make bootimage` therefore
# expands to an empty target and ninja reports "no work to do" while appearing
# to succeed -- run 47481084841 did exactly that and produced no artifact.
# vendorbootimage is the smallest target that really builds an image here.
#
# EASYDROID_TARGETS narrows this to a subset. That matters on a CI runner with a
# small disk and a hard job timeout: building `vendorbootimage` alone finishes
# in minutes, while the full set takes hours. Accepts a space-separated list, e.g.
#     EASYDROID_TARGETS="systemimage"      scripts/aosp12-build.sh --skip-sync
#     EASYDROID_TARGETS="vendorbootimage" scripts/aosp12-build.sh --skip-sync
# The default stays the complete image set. `bootimage` is included only for
# compatibility with other products that do define it; it is a no-op here.
EASYDROID_TARGETS="${EASYDROID_TARGETS:-systemimage vendorimage productimage userdataimage bootimage vendorbootimage superimage}"

# The workflow's `full` choice means "do not narrow anything". Expand it to the
# same list as the default above. A cold full build does not fit in one hosted
# job (350 min timeout, ~27 GB free after sync vs ~60 GB of out/), but ccache
# plus the always() collect step bank whatever finishes; re-run to continue.
case " ${EASYDROID_TARGETS} " in
    *" full "*|*" all "*)
        EASYDROID_TARGETS="systemimage vendorimage productimage userdataimage bootimage vendorbootimage superimage"
        easydroid_log "full image set requested"
        ;;
esac

# workflow_dispatch exposes the choice as "vendor_bootimage" (the output file
# name, vendor_boot.img), but main.mk's make target is "vendorbootimage" (no
# underscore). Normalise here so a CI input cannot fail with "No rule to make
# target 'vendor_bootimage'" after a full soong re-init. The already-correct
# spelling is left untouched.
EASYDROID_TARGETS="${EASYDROID_TARGETS//vendor_bootimage/vendorbootimage}"

# Word splitting is intentional: this is a list of make targets.
# shellcheck disable=SC2086
#
# On GitHub-hosted runners ccache has failed three times inside ninja with
#   ccache: error: Failed to create temporary file ...: Read-only file system
# (runs 47484772175, 47486886847, 47488769820), even though a standalone
# `ccache gcc` probe in a workflow step succeeds. USE_CCACHE=1 prefixes EVERY
# clang call, so that single error aborts the whole build. Keep the log and,
# when the failure is ccache's, retry the same make with ccache detached;
# ninja resumes from everything it already built. Any other error propagates.
BUILD_LOG="${EASYDROID_AOSP_DIR}/../easydroid-build.log"
set +e
make -j"${EASYDROID_JOBS}" ${EASYDROID_TARGETS} 2>&1 | tee "${BUILD_LOG}"
MAKE_RC=${PIPESTATUS[0]}
set -e
if [ "${MAKE_RC}" -ne 0 ]; then
    if [ -n "${USE_CCACHE:-}" ] && grep -q "ccache: error" "${BUILD_LOG}"; then
        easydroid_log "ccache failed inside ninja; retrying without ccache"
        unset USE_CCACHE CCACHE_EXEC
        make -j"${EASYDROID_JOBS}" ${EASYDROID_TARGETS}
    else
        exit "${MAKE_RC}"
    fi
fi

# --- 6. collect -----------------------------------------------------------

PRODUCT_OUT_DIR="out/target/product/${EASYDROID_PRODUCT}"
if [ "${CLEAN_OUT}" = true ]; then
    rm -rf "${EASYDROID_OUT_DIR}"
fi
mkdir -p "${EASYDROID_OUT_DIR}"

# Names EasyDroid's image installer understands (crates/easydroid-images).
for name in super.img system.img vendor.img product.img system_ext.img \
            userdata.img boot.img vendor_boot.img vbmeta.img; do
    if [ -f "${PRODUCT_OUT_DIR}/${name}" ]; then
        cp "${PRODUCT_OUT_DIR}/${name}" "${EASYDROID_OUT_DIR}/"
        easydroid_log "collected ${name}"
    fi
done
for name in kernel-ranchu kernel; do
    if [ -f "${PRODUCT_OUT_DIR}/${name}" ]; then
        cp "${PRODUCT_OUT_DIR}/${name}" "${EASYDROID_OUT_DIR}/"
        easydroid_log "collected ${name}"
        break
    fi
done

easydroid_log "writing SHA-256 manifest"
( cd "${EASYDROID_OUT_DIR}" && sha256sum ./*.img ./*kernel* 2>/dev/null \
    | grep -v 'No such file' > SHA256SUMS || true )

cat > "${EASYDROID_OUT_DIR}/BUILD-INFO.txt" <<EOF
EasyDroid AOSP 12 image set
aosp tag        : ${EASYDROID_AOSP_TAG}
product         : ${EASYDROID_PRODUCT}-${EASYDROID_VARIANT}
native bridge   : ${EASYDROID_NATIVE_BRIDGE}
32-bit ARM      : ${EASYDROID_ENABLE_32BIT_ARM}
built at        : $(date -u +%Y-%m-%dT%H:%M:%SZ)
built on        : $(uname -srm)
EOF

easydroid_log "done: ${EASYDROID_OUT_DIR}"
ls -lh "${EASYDROID_OUT_DIR}"
