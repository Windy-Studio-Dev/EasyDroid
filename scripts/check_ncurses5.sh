#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
#
# Verify libncurses.so.5 / libtinfo.so.5 are resolvable for AOSP's RenderScript
# clang, and say exactly how to fix it if not.
#
# Background
# ----------
# AOSP 12 pins RenderScript to clang-3289846 in
# build/soong/cc/config/global.go, with no override:
#
#     pctx.SourcePathVariable("RSClangVersion", "clang-3289846")
#
# That clang links libncurses.so.5 and libtinfo.so.5. Modern distros ship only
# the .so.6 generation and do not package the old sonames at all, so the binary
# cannot load and the build dies compiling RenderScript bitcode.
#
# Why a system symlink rather than LD_LIBRARY_PATH
# -----------------------------------------------
# AOSP runs every compile through `env -i`, which clears the environment, so an
# LD_LIBRARY_PATH shim never reaches ninja's children. The symlink has to sit in
# a default loader path. scripts/install_ncurses5_compat.sh does that (needs
# sudo); this script only checks.
#
# The four symbols involved (setupterm, set_curterm, del_curterm, tigetnum) are
# present in ncurses 6 with unchanged signatures, which is what makes the
# substitution safe. Verified by compiling real RenderScript bitcode.
set -u

RS_CLANG_REL="prebuilts/clang/host/linux-x86/clang-3289846/bin/clang.real"

easydroid_check_ncurses5() {
    local aosp="${EASYDROID_AOSP_DIR:-$HOME/easydroid-aosp}"
    local clang="$aosp/$RS_CLANG_REL"

    if [ ! -x "$clang" ]; then
        printf 'no clang-3289846 at %s; nothing to check\n' "$clang"
        return 0
    fi

    # The real test: the loader must resolve it with an empty environment,
    # because that is how the build invokes it.
    if ( cd "$aosp" && env -i "$RS_CLANG_REL" --version >/dev/null 2>&1 ); then
        printf 'OK: clang-3289846 loads under env -i (libncurses.so.5 resolves)\n'
        return 0
    fi

    printf 'FAIL: clang-3289846 cannot load; RenderScript bitcode will fail\n'
    printf '\n'
    printf '  Fix (needs sudo, modifies nothing in the AOSP tree):\n'
    printf '      sudo bash %s/scripts/install_ncurses5_compat.sh\n' \
           "${EASYDROID_REPO_ROOT:-$HOME/EasyDroid}"
    printf '\n'
    printf '  Or by hand:\n'
    printf '      sudo ln -sfn /usr/lib/x86_64-linux-gnu/libncurses.so.6 \\\n'
    printf '                   /usr/lib/x86_64-linux-gnu/libncurses.so.5\n'
    printf '      sudo ln -sfn /usr/lib/x86_64-linux-gnu/libtinfo.so.6 \\\n'
    printf '                   /usr/lib/x86_64-linux-gnu/libtinfo.so.5\n'
    printf '      sudo ldconfig\n'
    return 1
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
    easydroid_check_ncurses5
fi
