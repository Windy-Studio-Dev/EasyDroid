#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Keep the AOSP 12 build alive until it produces images.
#
# Why this exists
# ---------------
# The build takes 4-8 hours on this machine and has already died five times on
# different problems (soong module resolution, config.fs parsing, a py2 build
# tool, an ncurses5 gap, a SELinux neverallow). Each failure cost hours because
# nobody noticed until later. This supervisor polls, and when the build is gone
# it decides whether to restart it.
#
# What it deliberately does NOT do
# --------------------------------
#  * It never restarts blindly. A failed build is classified first: a soong
#    dependency error, a missing tool and an OOM kill need different responses,
#    and restarting into the same error just burns time.
#  * It never runs `make clean`. Incremental state is the most valuable thing in
#    this tree; out/ is 21 GB of finished work.
#  * It never touches device/, .repo/ or out/ itself.
#
# Usage:
#   bash scripts/watch-build.sh                 supervise, restart on failure
#   bash scripts/watch-build.sh --no-restart    only report
#   bash scripts/watch-build.sh --interval 120  poll every 2 minutes
#   bash scripts/watch-build.sh --once          single status check, exit
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AOSP_DIR="${EASYDROID_AOSP_DIR:-${HOME}/easydroid-aosp}"
PRODUCT="${EASYDROID_PRODUCT:-easydroid_x86_64}"
VARIANT="${EASYDROID_VARIANT:-userdebug}"
LOG_DIR="${EASYDROID_LOG_DIR:-${REPO_ROOT}/.tools}"

INTERVAL=300
RESTART=true
ONCE=false

while [ $# -gt 0 ]; do
    case "$1" in
        --interval) INTERVAL="$2"; shift 2 ;;
        --no-restart) RESTART=false; shift ;;
        --once) ONCE=true; shift ;;
        -h|--help) sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

log() { printf '[watch %s] %s\n' "$(date +%H:%M:%S)" "$*"; }

# --- state probes ---------------------------------------------------------

build_alive() {
    pgrep -x ninja >/dev/null 2>&1 && return 0
    pgrep -x soong_ui >/dev/null 2>&1 && return 0
    return 1
}

images_done() {
    # super.img is the last artifact the build produces, so its presence is the
    # cleanest "finished" signal. boot.img alone is not: it lands earlier.
    [ -f "${AOSP_DIR}/out/target/product/${PRODUCT}/super.img" ]
}

newest_log() {
    ls -t "${LOG_DIR}"/build-log*.txt 2>/dev/null | head -1
}

# The tee'd logs are UTF-16LE (PowerShell Tee-Object), so plain grep finds
# nothing. Convert on the fly; iconv is in coreutils and always present.
log_as_text() {
    local f="$1"
    [ -f "$f" ] || return 0
    if head -c 2 "$f" 2>/dev/null | od -An -tx1 | grep -qi 'ff fe'; then
        timeout 60 iconv -f UTF-16LE -t UTF-8 -c "$f" 2>/dev/null
    else
        timeout 60 cat "$f"
    fi
}

# --- failure classification ----------------------------------------------

# Returns one of: oom | dependency | tool | sepolicy | disk | unknown | none
classify_failure() {
    local f text
    f="$(newest_log)"
    [ -n "${f}" ] || { echo "none"; return; }
    text="$(log_as_text "$f" | tail -400)"

    if printf '%s' "$text" | grep -qiE 'out of memory|Killed process|oom-kill'; then
        echo "oom"; return
    fi
    if printf '%s' "$text" | grep -qE 'depends on undefined module|Path is outside directory'; then
        echo "dependency"; return
    fi
    if printf '%s' "$text" | grep -qE 'No such file or directory.*python2|libncurses\.so\.5|command not found'; then
        echo "tool"; return
    fi
    if printf '%s' "$text" | grep -qiE 'neverallow|libsepol'; then
        echo "sepolicy"; return
    fi
    if printf '%s' "$text" | grep -qiE 'No space left on device'; then
        echo "disk"; return
    fi
    if printf '%s' "$text" | grep -qE 'FAILED:|ninja: build stopped'; then
        echo "unknown"; return
    fi
    echo "none"
}

report() {
    local f pct done total
    f="$(newest_log)"
    if build_alive; then
        log "build RUNNING"
    elif images_done; then
        log "build COMPLETE (super.img present)"
        return
    else
        log "build NOT running"
    fi

    if [ -n "${f}" ]; then
        pct="$(log_as_text "$f" | grep -oE '\[ *[0-9]+% [0-9]+/[0-9]+\]' | tail -1)"
        [ -n "${pct}" ] && log "progress: ${pct}"
    fi
    log "memory: $(free -g | awk 'NR==2{printf "%sG used / %sG total", $3, $2}')"
    log "disk:   $(df -h "${AOSP_DIR}" | awk 'NR==2{print $4" free"}')"
}

restart_build() {
    local why="$1"
    local stamp
    stamp="$(date +%Y%m%d-%H%M%S)"
    local logfile="${LOG_DIR}/build-log-watch-${stamp}.txt"

    log "restarting build (reason: ${why}) -> ${logfile}"

    # setsid detaches from this shell's session so the build survives even if
    # this supervisor is interrupted. This is what happened to build-log13: the
    # ninja process ended up in its own session and outlived the launcher.
    cd "${REPO_ROOT}" || return 1
    setsid nohup bash ./scripts/aosp12-build.sh --skip-sync \
        > "${logfile}" 2>&1 < /dev/null &
    local pid=$!
    log "started pid ${pid}; log: ${logfile}"
    echo "${pid}" > "${LOG_DIR}/.watch-build.pid"
}

# --- main loop ------------------------------------------------------------

log "supervising ${PRODUCT}-${VARIANT}"
log "checkout: ${AOSP_DIR}"
log "interval: ${INTERVAL}s, restart-on-failure: ${RESTART}"

if [ "${ONCE}" = true ]; then
    report
    why="$(classify_failure)"
    [ "${why}" != "none" ] && log "last failure looks like: ${why}"
    images_done && exit 0
    build_alive && exit 0
    exit 1
fi

# Consecutive "not running and no images" observations before acting. A single
# sample can catch the gap between two make targets, so require two.
missing=0

while true; do
    if images_done; then
        log "build COMPLETE - super.img is present"
        log "artifacts:"
        ls -lh "${AOSP_DIR}/out/target/product/${PRODUCT}"/*.img 2>/dev/null \
            | awk '{print "  "$5"  "$9}'
        exit 0
    fi

    if build_alive; then
        missing=0
        report
        sleep "${INTERVAL}"
        continue
    fi

    missing=$((missing + 1))
    if [ "${missing}" -lt 2 ]; then
        log "build not visible, re-checking in ${INTERVAL}s"
        sleep "${INTERVAL}"
        continue
    fi

    why="$(classify_failure)"
    report
    log "build stopped; failure class: ${why}"

    case "${why}" in
        oom)
            log "looks like an OOM kill. Recommend a lower -j before restarting:"
            log "    EASYDROID_JOBS=4 bash scripts/aosp12-build.sh --skip-sync"
            if [ "${RESTART}" = true ]; then
                log "restarting at -j4 to avoid a repeat"
                EASYDROID_JOBS=4 restart_build oom
            fi
            ;;
        dependency|tool|sepolicy)
            log "this is a code/config problem, not a transient one."
            log "restarting would hit the same error, so NOT restarting."
            log "inspect: $(newest_log)"
            exit 2
            ;;
        disk)
            log "out of disk. Not restarting. Free space first."
            exit 2
            ;;
        *)
            if [ "${RESTART}" = true ]; then
                restart_build "${why}"
            else
                log "--no-restart given; stopping here"
                exit 1
            fi
            ;;
    esac

    missing=0
    sleep 30
done
