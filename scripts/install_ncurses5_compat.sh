#!/usr/bin/env bash
# Install libncurses.so.5 / libtinfo.so.5 as system-wide compat symlinks.
#
# Why LD_LIBRARY_PATH was not enough: AOSP runs every compile command through
# `env -i`, which clears the environment. The shim directory was never seen by
# ninja's child processes, so the build failed identically with and without it.
#
# Why this approach: the clang binaries in prebuilts link
#     libncurses.so.5
#     libtinfo.so.5
# and modern distros ship only the .so.6 generation. The four symbols the binary
# uses (setupterm, set_curterm, del_curterm, tigetnum) exist in ncurses 6 with
# unchanged signatures, so a symlink in /usr/lib/x86_64-linux-gnu resolves it.
#
# This modifies nothing inside the AOSP checkout, which keeps the tree pristine
# and reproducible, and it is exactly what a distro compat package would do.
#
# Requires sudo. Reversible with `sudo rm` of the two symlinks.
set -euo pipefail

LIBDIR=/usr/lib/x86_64-linux-gnu

echo "=== checking current state ==="
for lib in libncurses.so.5 libtinfo.so.5; do
    if [ -e "$LIBDIR/$lib" ]; then
        echo "  present: $LIBDIR/$lib -> $(readlink -f "$LIBDIR/$lib")"
    else
        echo "  missing: $lib"
    fi
done

echo
echo "=== creating compat symlinks ==="
[ -e "$LIBDIR/libncurses.so.6" ] || { echo "ERROR: libncurses.so.6 not found" >&2; exit 1; }
[ -e "$LIBDIR/libtinfo.so.6" ]   || { echo "ERROR: libtinfo.so.6 not found" >&2; exit 1; }

ln -sfn "$LIBDIR/libncurses.so.6" "$LIBDIR/libncurses.so.5"
ln -sfn "$LIBDIR/libtinfo.so.6"   "$LIBDIR/libtinfo.so.5"
echo "  $LIBDIR/libncurses.so.5 -> libncurses.so.6"
echo "  $LIBDIR/libtinfo.so.5   -> libtinfo.so.6"

echo
echo "=== refreshing the loader cache ==="
ldconfig
ldconfig -p | grep -E 'libncurses\.so\.5|libtinfo\.so\.5'

echo
echo "=== verify the real clang now runs with an empty environment ==="
cd "$HOME/easydroid-aosp"
if env -i prebuilts/clang/host/linux-x86/clang-3289846/bin/clang.real --version 2>&1 | head -3; then
    echo "OK: clang-3289846 loads under env -i"
else
    echo "FAILED: still cannot load" >&2
    exit 1
fi

echo
echo "=== and it still compiles RenderScript bitcode under env -i ==="
out=$(mktemp /tmp/rs-verify-XXXX.bc)
if env -i "$HOME/easydroid-aosp/prebuilts/clang/host/linux-x86/clang-3289846/bin/clang" \
      -Iframeworks/rs/script_api/include \
      -Iexternal/clang/lib/Headers \
      -DRS_VERSION=24 -std=c99 -c -O3 -fno-builtin -emit-llvm \
      -target renderscript64-linux-android -fsigned-char -D__x86_64__ \
      -Wno-deprecated -Wall -Wextra -Iframeworks/rs/cpu_ref \
      -DRS_DECLARE_EXPIRED_APIS \
      -x renderscript frameworks/rs/driver/runtime/rs_element.c \
      -o "$out" 2>&1; then
    echo "OK: produced $(stat -c%s "$out") bytes of $(file -b "$out")"
else
    echo "FAILED to compile RenderScript" >&2
    exit 1
fi
rm -f "$out"
