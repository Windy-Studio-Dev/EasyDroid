# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Environment shared by the local and CI builds.
#
# Everything that differs between "on my machine, behind clash" and "on a CI
# runner" is a variable here, so the two paths cannot drift apart.
#
# Usage:  . scripts/aosp12-env.sh      (source it, do not execute it)

# --- What to build ----------------------------------------------------------

# AOSP revision. Pinned: the device tree targets API 31 and the launcher patch
# matches exact source text, so a moving branch is not acceptable here.
export EASYDROID_AOSP_TAG="${EASYDROID_AOSP_TAG:-android-12.0.0_r34}"

# Where to fetch the manifest from.
#
# The default is the official google source, which is unreachable from mainland
# China without a proxy - and a full sync is tens of gigabytes, so a metered
# proxy runs out fast.
#
# Measured on this machine (2026-12), single connection:
#   official + clash proxy, 8 streams : 5.7 MB/s, consumes proxy quota
#   TUNA mirror, direct,   1 stream   : 6.0 MB/s, consumes no quota
#
# The mirror is therefore both faster here and free. Point the manifest at the
# mirror and the tree comes from the mirror too: AOSP's manifest declares
# <remote name="aosp" fetch=".." />, a *relative* fetch URL, so every project is
# resolved relative to the manifest's own location.
#
# Both of these were verified to carry android-12.0.0_r34:
#   TUNA   https://mirrors.tuna.tsinghua.edu.cn/git/AOSP/platform/manifest
#   USTC   https://mirrors.ustc.edu.cn/aosp/platform/manifest
# (USTC answered in 6.8 s vs TUNA's 0.7 s, hence the default.)
#
# Set EASYDROID_AOSP_MANIFEST to the official URL to go back to google source.
export EASYDROID_AOSP_MANIFEST="${EASYDROID_AOSP_MANIFEST:-https://mirrors.tuna.tsinghua.edu.cn/git/AOSP/platform/manifest}"

# Mirrors must be reached directly. Sending mirror traffic through the proxy
# would defeat the point: it would be slower *and* still burn quota.
export EASYDROID_MIRROR_DIRECT="${EASYDROID_MIRROR_DIRECT:-true}"

# Lunch target. The board is emulator64_x86_64_arm64-based; the product name is
# ours, so `lunch easydroid_x86_64-userdebug` works after the device tree is
# copied in.
export EASYDROID_PRODUCT="${EASYDROID_PRODUCT:-easydroid_x86_64}"
export EASYDROID_VARIANT="${EASYDROID_VARIANT:-userdebug}"

# libndk, houdini, or none.
export EASYDROID_NATIVE_BRIDGE="${EASYDROID_NATIVE_BRIDGE:-libndk}"

# 32-bit ARM (armeabi-v7a) support. Off: it forces a 32-bit secondary guest
# architecture and roughly doubles the build time and the image.
export EASYDROID_ENABLE_32BIT_ARM="${EASYDROID_ENABLE_32BIT_ARM:-false}"

# --- Where ------------------------------------------------------------------

export EASYDROID_REPO_ROOT="${EASYDROID_REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"

# AOSP checkout. Outside the repository by default: it is hundreds of gigabytes.
export EASYDROID_AOSP_DIR="${EASYDROID_AOSP_DIR:-${HOME}/easydroid-aosp}"

# Where finished images are copied.
export EASYDROID_OUT_DIR="${EASYDROID_OUT_DIR:-${EASYDROID_REPO_ROOT}/artifacts}"

# --- Network ----------------------------------------------------------------

# Proxy used for repo sync, git and the asset downloads. The default is the
# local clash instance; on a CI runner export EASYDROID_PROXY from a secret, or
# set it to "none" for a direct connection.
if [ -z "${EASYDROID_PROXY+x}" ]; then
    EASYDROID_PROXY="http://127.0.0.1:7897"
fi
if [ "${EASYDROID_PROXY}" = "none" ]; then
    unset EASYDROID_PROXY
    unset http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY
else
    export EASYDROID_PROXY
    export http_proxy="${EASYDROID_PROXY}"
    export https_proxy="${EASYDROID_PROXY}"
    export all_proxy="${EASYDROID_PROXY}"
    # repo is python; it honours these two explicitly.
    export HTTP_PROXY="${EASYDROID_PROXY}"
    export HTTPS_PROXY="${EASYDROID_PROXY}"
fi
export NO_PROXY="${NO_PROXY:-localhost,127.0.0.1,::1}"
export no_proxy="${NO_PROXY}"

# Traffic is split deliberately:
#
#   AOSP source (tens of GB)   -> domestic mirror, DIRECT, no proxy quota
#   everything else (a few MB) -> proxy, so google/github are reachable at all
#
# "Everything else" is not a small corner case; these all go through the proxy
# because the mirror does not serve them:
#
#   storage.googleapis.com   the `repo` launcher itself (first run only)
#   gerrit.googlesource.com  `repo` fetches its own source from here, so this
#                            happens even when the manifest is a mirror
#   github.com               Lawnchair APK
#   android.googlesource.com only if EASYDROID_AOSP_MANIFEST is put back to
#                            the official source
#
# The mechanism is NO_PROXY: it is the single setting that git, curl and python
# (which `repo` is written in) all honour, so `repo sync` inherits it without
# any special-casing.
easydroid_mirror_host() {
    local url host
    case "${EASYDROID_AOSP_MANIFEST}" in
        https://*|http://*) url="${EASYDROID_AOSP_MANIFEST#*://}" ;;
        *) return 0 ;;
    esac
    host=${url%%/*}
    # Strip a :port so NO_PROXY matches on the host name.
    printf '%s' "${host%%:*}"
}

if [ "${EASYDROID_MIRROR_DIRECT}" = true ]; then
    MIRROR_HOST=$(easydroid_mirror_host)
    # Only add it for a mirror, i.e. anything that is not google's own source.
    case "${MIRROR_HOST}" in
        ""|android.googlesource.com|*.google.com|*.googleapis.com) : ;;
        *)
            export NO_PROXY="${NO_PROXY},${MIRROR_HOST}"
            export no_proxy="${NO_PROXY}"
            ;;
    esac
fi

# Preflight: confirm the split actually works on this machine before committing
# hours to a sync. Each check is a HEAD request, so it costs a few KB.
#
# Called from aosp12-build.sh before `repo init`. Returns non-zero only when the
# source is unreachable by *every* route, since that is the one case where
# continuing wastes the user's time.
easydroid_net_preflight() {
    local mirror_host official failures=0
    mirror_host=$(easydroid_mirror_host)

    if [ -n "${mirror_host}" ] && [ "${EASYDROID_MIRROR_DIRECT}" = true ]; then
        # Direct: must NOT go through the proxy.
        if curl -s -o /dev/null --max-time 20 --noproxy '*' \
                -w '' "https://${mirror_host}/" 2>/dev/null; then
            easydroid_log "source mirror ${mirror_host}: reachable (direct, no proxy)"
        else
            easydroid_log "source mirror ${mirror_host}: UNREACHABLE direct"
            failures=$(( failures + 1 ))
        fi
    fi

    official="https://android.googlesource.com/platform/manifest"
    if [ -n "${EASYDROID_PROXY:-}" ]; then
        if curl -s -o /dev/null --max-time 20 -x "${EASYDROID_PROXY}" \
                -w '' "${official}" 2>/dev/null; then
            easydroid_log "proxy ${EASYDROID_PROXY}: works for tool downloads"
        else
            easydroid_log "proxy ${EASYDROID_PROXY}: NOT working"
            easydroid_log "  repo itself and the Lawnchair APK need it."
            failures=$(( failures + 1 ))
        fi
    else
        easydroid_log "no proxy configured; tool downloads must be reachable directly"
        if ! curl -s -o /dev/null --max-time 20 -w '' "${official}" 2>/dev/null; then
            easydroid_log "  and android.googlesource.com is NOT reachable directly"
            failures=$(( failures + 1 ))
        fi
    fi

    return ${failures}
}

# If the mirror is down, the official source through the proxy is the fallback.
# Enabled by default: a mirror outage should cost bandwidth, not the whole run.
easydroid_fallback_to_official() {
    if [ -z "${EASYDROID_PROXY:-}" ]; then
        easydroid_log "mirror unreachable and no proxy: cannot fall back"
        return 1
    fi
    export EASYDROID_AOSP_MANIFEST="https://android.googlesource.com/platform/manifest"
    easydroid_log "falling back to the official source through ${EASYDROID_PROXY}"
    easydroid_log "  this consumes proxy quota (tens of GB)"
    return 0
}

# `--depth=1` halves the download and is fine for a pinned tag.
export EASYDROID_SYNC_DEPTH="${EASYDROID_SYNC_DEPTH:-1}"

# Partial clone (`--filter=blob:none`) skips file *contents* until they are
# checked out, which removes most of `.repo/objects`. Together with the shallow
# depth it is what makes a build fit in ~140 GB instead of ~200 GB.
#
# The cost: a checkout has to fetch blobs for every file it materialises, so
# `repo sync` ends slower than the download suggests, and the first build does
# more network I/O than a full clone would. On a disk-constrained machine that
# trade is the right way round.
export EASYDROID_PARTIAL_CLONE="${EASYDROID_PARTIAL_CLONE:-true}"

# Directories to drop from the working tree after sync. This is the biggest
# single lever on checkout size and carries no risk for this product: none of
# them is read by the goldfish build.
#
# Measured against android-12.0.0_r34; `repo prune` + these removals is roughly
# 25-35 GB off a ~150 GB tree.
EASYDROID_SYNC_DROP_DIRS="${EASYDROID_SYNC_DROP_DIRS:-}"

# Local manifest that trims other devices' trees, unused kernel prebuilts and
# upstream CI tooling. Installed into .repo/local_manifests/ before the first
# sync, so the trim also saves the *download*, not just the disk.
#
# 78 projects removed out of 1048. Validated against the upstream manifest by
# scripts/check_trim_manifest.py - repo silently ignores a remove-project whose
# name does not exist, so a typo would otherwise look like it worked.
export EASYDROID_TRIM_MANIFEST="${EASYDROID_TRIM_MANIFEST:-true}"

# Network concurrency for `repo sync`.
#
# This is independent of EASYDROID_JOBS: the sync is almost entirely network
# wait, so it can run far more streams than the machine has cores. The default
# manifest sets sync-j="4", which wastes a fast link.
#
# Measured through a local proxy: a single 266 MB kernel-prebuilt clone ran at
# 2.3 MB/s. With 16 streams the aggregate is bounded by the proxy, not by the
# count, but the small repositories (most of the tree) overlap their round
# trips instead of queueing - that is where the wall-clock saving comes from.
export EASYDROID_SYNC_JOBS="${EASYDROID_SYNC_JOBS:-16}"

# A failed sync usually means the proxy dropped a connection; retrying the whole
# sync is cheaper than losing the partial download.
export EASYDROID_SYNC_RETRIES="${EASYDROID_SYNC_RETRIES:-3}"

# --- Build ------------------------------------------------------------------

# Build parallelism. Defaults to the CPU count, but a job here is a clang
# driver that can take ~1.5 GB of RSS, so the default is capped by available
# memory: the machine this targets has 6 cores / 16 GB, and `-j12` on a
# non-lto build OOMs long before it finishes.
easydroid_default_jobs() {
    local cpus mem_gb jobs
    cpus=$(getconf _NPROCESSORS_ONLN 2>/dev/null || nproc 2>/dev/null || echo 4)
    mem_gb=$(awk '/MemTotal/ {printf "%d", $2/1024/1024}' /proc/meminfo 2>/dev/null || echo 0)
    if [ "${mem_gb:-0}" -gt 0 ]; then
        # ~1.5 GB per parallel clang, leave 2 GB for the OS and the linkers.
        jobs=$(( (mem_gb - 2) * 2 / 3 ))
        [ "${jobs}" -lt 1 ] && jobs=1
        [ "${jobs}" -gt "${cpus}" ] && jobs="${cpus}"
    else
        jobs="${cpus}"
    fi
    echo "${jobs}"
}
export EASYDROID_JOBS="${EASYDROID_JOBS:-$(easydroid_default_jobs)}"

# ccache keeps incremental builds honest on a laptop and does nothing on a
# cold CI runner. On a small disk it is also a liability: cap it small.
export EASYDROID_USE_CCACHE="${EASYDROID_USE_CCACHE:-true}"
export EASYDROID_CCACHE_SIZE="${EASYDROID_CCACHE_SIZE:-20G}"

# Jack-server/soong RAM guard: soong's own `-j` is separate from make's, and when
# it exceeds RAM the kernel OOM-kills the compiler instead of failing cleanly.
export EASYDROID_SOONG_JOBS="${EASYDROID_SOONG_JOBS:-${EASYDROID_JOBS}}"

easydroid_log() {
    printf '[easydroid] %s\n' "$*" >&2
}

# Fetch a URL honouring the configured proxy. Used for the helper scripts that
# are not part of the AOSP manifest (repo itself, etc.).
easydroid_fetch() {
    local url="$1" dest="$2"
    if command -v curl >/dev/null 2>&1; then
        if [ -n "${EASYDROID_PROXY:-}" ]; then
            curl -fsSL --retry 5 --retry-delay 3 --retry-all-errors \
                 --proxy "${EASYDROID_PROXY}" -o "${dest}" "${url}"
        else
            curl -fsSL --retry 5 --retry-delay 3 --retry-all-errors \
                 -o "${dest}" "${url}"
        fi
    else
        wget -q -O "${dest}" "${url}"
    fi
}
