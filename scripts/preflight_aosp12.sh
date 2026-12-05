#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Comprehensive pre-build audit for the EasyDroid AOSP 12 image.
#
# Purpose: fail *now*, cheaply, with a precise reason, instead of after an hour
# of compiling. Every check here corresponds to a failure this build has already
# hit once.
#
# Run inside the WSL distro from the EasyDroid repository root:
#     bash scripts/preflight_aosp12.sh
set -u

PASS=0
FAIL=0
WARN=0

ok()   { printf '  \033[32mOK\033[0m    %s\n' "$*"; PASS=$((PASS+1)); }
bad()  { printf '  \033[31mFAIL\033[0m  %s\n' "$*"; FAIL=$((FAIL+1)); }
warn() { printf '  \033[33mWARN\033[0m  %s\n' "$*"; WARN=$((WARN+1)); }
head2() { printf '\n\033[1m%s\033[0m\n' "$*"; }

REPO="${EASYDROID_REPO_ROOT:-$HOME/EasyDroid}"
AOSP="${EASYDROID_AOSP_DIR:-$HOME/easydroid-aosp}"
DT="$AOSP/device/easydroid/easydroid_x86_64"

head2 "0. locations"
printf '  repo : %s\n  aosp : %s\n  dt   : %s\n' "$REPO" "$AOSP" "$DT"
[ -d "$REPO" ] || { bad "repository missing: $REPO"; exit 1; }
[ -d "$AOSP/.repo" ] || { bad "AOSP checkout missing: $AOSP"; exit 1; }
[ -d "$DT" ] || { bad "device tree not installed into checkout: $DT"; exit 1; }

head2 "1. host tools"
for t in git python3 curl java javac ccache zip unzip make gcc g++ ld bison \
         flex gperf xsltproc rsync lz4 file patch; do
    if command -v "$t" >/dev/null 2>&1; then
        ok "$t"
    else
        bad "missing tool: $t"
    fi
done

head2 "2. python modules"
for mod in PIL yaml; do
    if python3 -c "import $mod" 2>/dev/null; then
        ok "python module: $mod"
    else
        bad "missing python module: $mod  (apt install python3-$( [ "$mod" = PIL ] && echo pil || echo yaml ))"
    fi
done

head2 "3. java version"
JV=$(java -version 2>&1 | head -1)
case "$JV" in
    *'"11'*)  ok "JDK 11: $JV" ;;
    *'"17'*)  warn "JDK 17 detected; AOSP 12 is built with 11: $JV" ;;
    *)        bad "unexpected JDK: $JV  (AOSP 12 wants 11)" ;;
esac

head2 "4. resources"
MEM_GB=$(awk '/MemTotal/ {printf "%d", $2/1024/1024}' /proc/meminfo)
[ "$MEM_GB" -ge 14 ] && ok "RAM ${MEM_GB} GB" || warn "RAM ${MEM_GB} GB (AOSP wants 16; use --jobs 4)"
FREE_GB=$(df -BG --output=avail "$AOSP" 2>/dev/null | tail -1 | tr -dc '0-9')
[ "${FREE_GB:-0}" -ge 120 ] && ok "free disk ${FREE_GB} GB" || bad "free disk ${FREE_GB} GB, need >=120"
NPROC=$(nproc)
ok "cpus $NPROC"

head2 "5. device tree files"
for f in AndroidProducts.mk BoardConfig.mk easydroid_x86_64.mk config.fs \
         README.md lawnchair/Android.bp \
         lawnchair/privapp-permissions-lawnchair.xml \
         nativebridge/nativebridge.mk; do
    [ -f "$DT/$f" ] && ok "$f" || bad "missing: $f"
done

head2 "6. generated payload"
[ -f "$DT/branding/bootanimation.zip" ] \
    && ok "bootanimation.zip ($(du -h "$DT/branding/bootanimation.zip" | cut -f1))" \
    || bad "missing branding/bootanimation.zip"
[ -f "$DT/branding/default_wallpaper.png" ] \
    && ok "default_wallpaper.png ($(du -h "$DT/branding/default_wallpaper.png" | cut -f1))" \
    || bad "missing branding/default_wallpaper.png"

# The launcher APK must be beside its Android.bp: soong rejects ../ paths.
if [ -f "$DT/lawnchair/Lawnchair.apk" ]; then
    ok "Lawnchair.apk in lawnchair/ ($(du -h "$DT/lawnchair/Lawnchair.apk" | cut -f1))"
else
    bad "Lawnchair.apk must be in lawnchair/, not prebuilts/"
fi
if [ -f "$DT/prebuilts/Lawnchair.apk" ]; then
    warn "stale prebuilts/Lawnchair.apk present; removing it (module reads lawnchair/)"
    rm -f "$DT/prebuilts/Lawnchair.apk"
    [ -f "$DT/prebuilts/Lawnchair.apk" ] && bad "could not remove stale APK" \
                                         || ok "removed stale prebuilts/Lawnchair.apk"
fi

head2 "7. translation layer"
[ -f "$DT/nativebridge/copy_files_libndk.mk" ] \
    && ok "copy_files_libndk.mk ($(grep -c 'LOCAL_PATH' "$DT/nativebridge/copy_files_libndk.mk") entries)" \
    || bad "missing copy_files_libndk.mk"
[ -f "$DT/prebuilts/libndk/lib64/libndk_translation.so" ] \
    && ok "libndk_translation.so" || bad "missing libndk_translation.so"
[ -f "$DT/nativebridge/libndk/sepolicy/file_contexts" ] \
    && ok "libndk sepolicy" || bad "missing libndk sepolicy"
# The register files must point at /system, or no ARM binary ever runs.
if grep -rq '/vendor/' "$DT"/prebuilts/libndk/etc/init/*.rc 2>/dev/null; then
    bad "libndk .rc still references /vendor"
else
    ok "libndk .rc paths rewritten to /system"
fi

head2 "8. config.fs validity (runs the real generator)"
CAPS=$(grep -c '^caps:' "$DT/config.fs" 2>/dev/null || echo 0)
SECT=$(grep -c '^\[' "$DT/config.fs" 2>/dev/null || echo 0)
if [ "$CAPS" -eq "$SECT" ] && [ "$SECT" -gt 0 ]; then
    ok "every section has caps ($CAPS/$SECT)"
else
    bad "config.fs sections missing caps: $CAPS of $SECT"
fi
if ( cd "$AOSP" && python3 build/make/tools/fs_config/fs_config_generator.py fsconfig \
        --aid-header system/core/libcutils/include/private/android_filesystem_config.h \
        --capability-header bionic/libc/kernel/uapi/linux/capability.h \
        --partition system --all-partitions vendor --files \
        --out_file /tmp/preflight-fsconfig.out "$DT/config.fs" >/dev/null 2>&1 ); then
    ok "fs_config_generator accepts config.fs"
else
    bad "fs_config_generator rejects config.fs"
fi

head2 "9. python2 port of build tools"
FSGEN="$AOSP/build/make/tools/fs_config/fs_config_generator.py"
if head -1 "$FSGEN" 2>/dev/null | grep -q 'python3'; then
    ok "fs_config_generator shebang is python3"
else
    bad "fs_config_generator still uses python2 shebang"
fi
if grep -qE '^\s*print [A-Za-z]' "$FSGEN" 2>/dev/null; then
    bad "fs_config_generator still has py2 print statements"
else
    ok "no py2 print statements remain"
fi
if python3 -c "import py_compile,sys; py_compile.compile('$FSGEN', doraise=True)" 2>/dev/null; then
    ok "fs_config_generator compiles"
else
    bad "fs_config_generator does not compile"
fi
# Scan the whole tree for any other py2-only build script that the build invokes.
OTHER=$(grep -rl '^#!.*python2$\|^#!/usr/bin/env python2$' \
        "$AOSP/build/make/tools" "$AOSP/build/soong/scripts" 2>/dev/null | head -5)
if [ -n "$OTHER" ]; then
    warn "other py2 scripts present (not necessarily invoked):"
    printf '%s\n' "$OTHER" | sed 's/^/          /'
else
    ok "no other py2 build scripts in build/make/tools"
fi

head2 "9b. RenderScript clang can load"
# RenderScript is pinned to clang-3289846, which needs libncurses.so.5. The build
# runs compiles through `env -i`, so LD_LIBRARY_PATH shims do not reach it - the
# symlinks must be in a default loader path.
RS_CLANG_REL="prebuilts/clang/host/linux-x86/clang-3289846/bin/clang.real"
if [ -x "$AOSP/$RS_CLANG_REL" ]; then
    if ( cd "$AOSP" && env -i "$RS_CLANG_REL" --version >/dev/null 2>&1 ); then
        ok "clang-3289846 loads under env -i"
    else
        bad "clang-3289846 cannot load (libncurses.so.5 missing); RenderScript will fail"
        printf '          fix: sudo bash scripts/install_ncurses5_compat.sh\n'
    fi
else
    warn "clang-3289846 not present; skipping RenderScript check"
fi

head2 "10. AOSP source edits"
CFG="$AOSP/frameworks/base/core/res/res/values/config.xml"
if grep -q 'app\.lawnchair/com\.android\.quickstep\.RecentsActivity' "$CFG" 2>/dev/null; then
    ok "recents component -> Lawnchair"
else
    bad "recents component edit missing (recents view would stay empty)"
fi
if grep -q 'config_secondaryHomePackage" translatable="false">app\.lawnchair' "$CFG" 2>/dev/null; then
    ok "secondary home package -> Lawnchair"
else
    warn "secondary home package not updated"
fi

head2 "11. module providers present (soong resolves the whole tree)"
for m in device/generic/vulkan-cereal device/google/cuttlefish \
         device/generic/goldfish device/generic/goldfish-opengl \
         kernel/prebuilts/5.10/x86_64 \
         kernel/prebuilts/common-modules/virtual-device/5.10/x86-64; do
    [ -d "$AOSP/$m" ] && ok "$m" || bad "missing provider project: $m"
done

head2 "12. trim manifest"
TM="$AOSP/.repo/local_manifests/easydroid-trim.xml"
if [ -f "$TM" ]; then
    N=$(grep -c '<remove-project' "$TM")
    DEV=$(grep -c '<remove-project name="device/' "$TM" || true)
    ok "trim manifest installed ($N removals)"
    [ "${DEV:-0}" -gt 0 ] && bad "trim manifest removes device trees ($DEV) - unsafe" \
                          || ok "no device trees trimmed"
else
    warn "no trim manifest (sync will fetch the full tree)"
fi

head2 "13. build target names"
# `make <target>` names live across two files: build/make/core/main.mk defines
# userdataimage/bootimage/vendorbootimage, while systemimage/vendorimage/
# productimage are defined in build/make/core/Makefile. Checking only main.mk
# produced false failures.
check_target() {
    local t="$1"
    if grep -rqE "^$t:" "$AOSP/build/make/core/main.mk" \
       || grep -rqE "^$t:" "$AOSP/build/make/core/Makefile"; then
        ok "target $t"
    else
        bad "target $t not defined"
    fi
}
for t in systemimage vendorimage productimage userdataimage bootimage \
         vendorbootimage; do
    check_target "$t"
done

# superimage is special: BUILD_EMULATOR/BOARD_BUILD_SUPER_IMAGE_BY_DEFAULT makes
# the emulator product emit super.img as part of systemimage/vendorimage, with
# `superimage_dist` as the explicit dist target. Do not require `superimage`
# itself, and report which mechanism this product uses.
if grep -q 'BOARD_BUILD_SUPER_IMAGE_BY_DEFAULT := true' \
        "$AOSP/build/make/target/board/BoardConfigEmuCommon.mk" 2>/dev/null; then
    ok "super.img built by default (BoardConfigEmuCommon)"
elif grep -rqE '^superimage:' "$AOSP/build/make/core/Makefile"; then
    ok "superimage target available"
else
    warn "no superimage target; check PRODUCT_USE_DYNAMIC_PARTITIONS"
fi

head2 "14. product definition"
if grep -q 'PRODUCT_NAME := easydroid_x86_64' "$DT/easydroid_x86_64.mk"; then
    ok "PRODUCT_NAME easydroid_x86_64"
else
    bad "PRODUCT_NAME mismatch"
fi
if grep -q 'emulator64_x86_64_arm64' "$DT/BoardConfig.mk"; then
    ok "board inherits goldfish ARM-on-x86"
else
    warn "board does not inherit emulator64_x86_64_arm64"
fi
grep -q 'TARGET_NATIVE_BRIDGE_ABI' "$DT/BoardConfig.mk" \
    && ok "native bridge ABI declared" || bad "no TARGET_NATIVE_BRIDGE_ABI"

head2 "summary"
printf '  passed: %d   warnings: %d   failures: %d\n\n' "$PASS" "$WARN" "$FAIL"
if [ "$FAIL" -gt 0 ]; then
    printf '\033[31mNOT READY TO BUILD\033[0m - fix the failures above first.\n'
    exit 1
fi
printf '\033[32mREADY TO BUILD\033[0m\n'
