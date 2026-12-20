#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Configure ccache for the AOSP 12 build, safely.
#
# Why a script instead of "export USE_CCACHE=1"
# ---------------------------------------------
# Two facts make the naive version wrong on this machine.
#
# 1. AOSP's own build/make/core/ccache.mk sets CC_WRAPPER and CXX_WRAPPER to
#    ccache when USE_CCACHE is on. Those wrappers are baked into every clang
#    command line in out/soong/build.ninja. Turning ccache on mid-build
#    therefore rewrites ~50,000 command lines, ninja sees every edge as dirty,
#    and the compile restarts from zero. ccache must be enabled *between*
#    builds, never during one -- which is what this script enforces.
#
# 2. The default cache size is 5 GB, far too small to hold AOSP's objects
#    (~40 GB of .o files), so the cache thrashes and the hit rate stays nea
#    zero. But the disk is also nearly full: D: has ~72 GB free and the WSL
#    vhdx already holds 114 GB. 20 GB is the compromise this machine can afford.
#
# ccache is only a win for the *second* build of the same tree (the houdini
# variant, or a rebuild after `make clean`). For the first cold build it does
# nothing but add overhead, which is why the current run deliberately does not
# use it.
#
# Usage:
#   bash scripts/setup-ccache.sh              configure, refuse if building
#   bash scripts/setup-ccache.sh --size 30G   different cache size
#   bash scripts/setup-ccache.sh --force      configure even if a build runs
#   bash scripts/setup-ccache.sh --status     just report
set -euo pipefail

SIZE="${EASYDROID_CCACHE_SIZE:-20G}"
MODE="configure"

while [ $# -gt 0 ]; do
    case "$1" in
        --size) SIZE="$2"; shift 2 ;;
        --force) MODE="force"; shift ;;
        --status) MODE="status"; shift ;;
        -h|--help)
            sed -n '2,40p' "$0" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

log() { printf '[ccache] %s\n' "$*"; }

# ccache -p/-s take the stats lock, which the build holds while it is compiling.
# Without a timeout they can block for minutes, so every ccache query is bounded.
ccache_cfg() {
    timeout 15 "${CCACHE_BIN}" -p 2>/dev/null || echo "(timed out reading config)"
}
ccache_stats() {
    timeout 15 "${CCACHE_BIN}" -s 2>/dev/null || echo "(timed out reading stats)"
}

# --- locate ccache --------------------------------------------------------

if ! command -v ccache >/dev/null 2>&1; then
    log "ccache is not installed."
    log "  Ubuntu/Debian: sudo apt install ccache"
    exit 1
fi
CCACHE_BIN="$(command -v ccache)"
log "binary: ${CCACHE_BIN} ($("${CCACHE_BIN}" --version | head -1))"

# --- is a build running? --------------------------------------------------

# ninja or soong_ui present means a build owns out/, and changing the wrappe
# now would invalidate everything it has done so far.
build_running() {
    pgrep -x ninja >/dev/null 2>&1 && return 0
    pgrep -x soong_ui >/dev/null 2>&1 && return 0
    pgrep -f 'aosp12-build\.sh' >/dev/null 2>&1 && return 0
    return 1
}

if [ "${MODE}" != "status" ] && build_running; then
    if [ "${MODE}" = "force" ]; then
        log "WARNING: a build is running. --force was given, configuring anyway."
        log "         The running build is unaffected (its command lines are"
        log "         already fixed in build.ninja), but it will NOT populate"
        log "         the cache, and the NEXT build will still be a full one."
    else
        log "REFUSING: a build is running (ninja/soong_ui is alive)."
        log ""
        log "Enabling ccache now would rewrite every clang command line in"
        log "out/soong/build.ninja. ninja would then consider all ~50,000 edges"
        log "dirty and restart the compile from zero, discarding everything the"
        log "current run has finished."
        log ""
        log "Wait for the build to finish, then run this again."
        log "Use --status to inspect the current configuration, or --force to"
        log "configure anyway (the running build keeps going untouched)."
        exit 1
    fi
fi

# --- show state -----------------------------------------------------------

if [ "${MODE}" = "status" ]; then
    echo
    log "current configuration:"
    ccache_cfg | grep -E 'cache_dir|max_size|compression|sloppiness' || true
    echo
    log "statistics:"
    ccache_stats
    exit 0
fi

# --- configure ------------------------------------------------------------

# The build writes CCACHE_DIR/CCACHE_BASEDIR/CCACHE_SLOPPINESS itself when
# USE_CCACHE is set, but the persistent size limit has to live in the config
# file: it is read by ccache itself, not by the build.
CACHE_DIR="${CCACHE_DIR:-${HOME}/.ccache}"
mkdir -p "${CACHE_DIR}"

log "cache dir: ${CACHE_DIR}"
log "cache size: ${SIZE}"

"${CCACHE_BIN}" --set-config "cache_dir=${CACHE_DIR}"
"${CCACHE_BIN}" --set-config "max_size=${SIZE}"
# AOSP's ccache.mk already passes sloppiness and base dir on every invocation;
# setting them here too means a manual compile outside the build also hits.
"${CCACHE_BIN}" --set-config "sloppiness=time_macros,include_file_mtime,file_macro"
"${CCACHE_BIN}" --set-config "compression=true"
"${CCACHE_BIN}" --set-config "compression_level=6"

echo
log "verifying:"
ccache_cfg | grep -E 'cache_dir|max_size|compression|sloppiness' || true

echo
log "done. The next build will populate the cache; the one after that benefits."
log ""
log "To use it, export before running scripts/aosp12-build.sh:"
log "    export EASYDROID_USE_CCACHE=true"
log "    export CCACHE_DIR=${CACHE_DIR}"
log ""
log "scripts/aosp12-build.sh reads EASYDROID_USE_CCACHE and sets USE_CCACHE,"
log "CCACHE_EXEC and CCACHE_DIR for soong when it is true."
