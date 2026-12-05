#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Launch the EasyDroid AOSP 12 build with the settings that suit this machine.
#
# These are the values chosen after measuring the host: 6 cores / 11 GB of RAM
# inside WSL2, a mechanical D: drive, and a metered proxy that is bypassed for
# source downloads via a domestic mirror. They are exported here rather than
# hard-coded in aosp12-build.sh so the script itself stays machine-agnostic.
#
#   ./scripts/aosp12-launch.sh              # sync + prepare + build
#   ./scripts/aosp12-launch.sh --skip-sync  # reuse an existing checkout
#
# Override anything by exporting it first; these assignments only set defaults.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Source downloads come from the mirror (aosp12-env.sh already defaults to it)
# and must not consume proxy quota. Only the few tool downloads use the proxy.
: "${EASYDROID_PROXY:=http://127.0.0.1:7897}"

# 16 network streams for sync: this phase is network-bound, so it can overlap
# far more connections than the machine has cores.
: "${EASYDROID_SYNC_JOBS:=16}"

# 4 build jobs. Each clang can take ~1.5 GB and the distro has 11 GB, so 6 is the
# theoretical maximum; 4 leaves room for the linker, javac and the ninja
# bookkeeping, and turns a would-be OOM kill into a slightly slower build. Raise
# it only after confirming the machine is not swapping.
: "${EASYDROID_JOBS:=4}"

: "${EASYDROID_NATIVE_BRIDGE:=libndk}"
: "${EASYDROID_TRIM_MANIFEST:=true}"
: "${EASYDROID_PARTIAL_CLONE:=true}"
: "${EASYDROID_SYNC_DEPTH:=1}"

# ccache does nothing on a cold first build and adds write load to a mechanical
# disk. Turn it on for subsequent builds instead.
: "${EASYDROID_USE_CCACHE:=false}"

export EASYDROID_PROXY EASYDROID_SYNC_JOBS EASYDROID_JOBS \
       EASYDROID_NATIVE_BRIDGE EASYDROID_TRIM_MANIFEST \
       EASYDROID_PARTIAL_CLONE EASYDROID_SYNC_DEPTH EASYDROID_USE_CCACHE

echo "[easydroid] machine-adapted settings:"
echo "[easydroid]   sync jobs  : ${EASYDROID_SYNC_JOBS}"
echo "[easydroid]   build jobs : ${EASYDROID_JOBS}"
echo "[easydroid]   bridge     : ${EASYDROID_NATIVE_BRIDGE}"
echo "[easydroid]   ccache     : ${EASYDROID_USE_CCACHE}"
echo

exec ./scripts/aosp12-build.sh "$@"
