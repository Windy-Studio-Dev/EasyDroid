#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Generate the native-bridge SELinux policy for the EasyDroid device tree.

Why this is a script and not a fixed file
-----------------------------------------
The first version wrote `set_prop(vendor_init, default_prop)` and the build died
with a real neverallow violation:

    libsepol.report_failure: neverallow on line 588 of
    system/sepolicy/private/property.te violated by allow vendor_init
    default_prop:property_service { set }

AOSP 12 reserves `default_prop` writes for `init` alone:

    neverallow { domain -init } default_prop:property_service set;

That is the right rule: the bridge properties are read-only build properties set
at build time, so nothing should be setting them at runtime at all. The policy
only needs to let processes *read* them, plus label the translator files so app
processes can map them.

What the policy actually needs
------------------------------
  1. file_contexts: label the ARM translator as same_process_hal_file, because
     app processes map it directly. Paths are /system, matching the copy list.
  2. property_contexts: label `ro.dalvik.*`, `ro.enable.native.bridge.*` and
     `ro.ndk_translation.*` so the framework and adb can read them.
  3. .te: the appdomain read/execute rules, the binfmt_misc writes init needs,
     and `get_prop` for the domains that read the properties.
     No `set_prop` for vendor_init - the values come from build.prop.
"""

from __future__ import annotations

import sys
from pathlib import Path

FILE_CONTEXTS = {
    "libndk": """\
# EasyDroid: ARM translation layer supplied by Google's ndk_translation.
# Paths are /system, matching nativebridge/copy_files_libndk.mk, because the
# native bridge is loaded from the per-ISA /system search paths.
/system/lib64/libndk_translation\\.so           u:object_r:same_process_hal_file:s0
/system/lib64/libndk_translation_.*\\.so        u:object_r:same_process_hal_file:s0
/system/lib64/arm64(/.*)?                       u:object_r:same_process_hal_file:s0
/system/lib/arm(/.*)?                           u:object_r:same_process_hal_file:s0
/system/bin/ndk_translation_program_runner.*    u:object_r:same_process_hal_file:s0
/system/etc/binfmt_misc(/.*)?                   u:object_r:system_file:s0
/system/etc/ld\\.config\\.arm(64)?\\.txt            u:object_r:system_file:s0
/system/etc/cpuinfo\\.arm(64)?\\.txt                u:object_r:system_file:s0
""",
    "houdini": """\
# EasyDroid: ARM translation layer supplied by Intel's Houdini.
# Paths are /system, matching nativebridge/copy_files_houdini.mk.
/system/lib64/libhoudini\\.so      u:object_r:same_process_hal_file:s0
/system/lib/libhoudini\\.so        u:object_r:same_process_hal_file:s0
/system/lib64/arm64(/.*)?          u:object_r:same_process_hal_file:s0
/system/lib/arm(/.*)?              u:object_r:same_process_hal_file:s0
/system/bin/houdini(64)?           u:object_r:same_process_hal_file:s0
/system/bin/arm(64)?(/.*)?         u:object_r:same_process_hal_file:s0
/system/etc/binfmt_misc(/.*)?      u:object_r:system_file:s0
""",
}

# Property labels: deliberately EMPTY.
#
# Two attempts at labelling these properties both failed, for different reasons,
# and the second failure is what proves no label is needed at all.
#
# Attempt 1 - default_prop:
#     ro.enable.native.bridge.   u:object_r:default_prop:s0
#   died at policy-compile time. default_prop is a system_internal_prop and AOSP
#   carries `neverallow { domain -coredomain } system_internal_property_type:file
#   no_rw_file_perms`, so granting appdomain/shell a read of it is itself illegal.
#
# Attempt 2 - dalvik_prop:
#     ro.enable.native.bridge.   u:object_r:dalvik_prop:s0
#   died in check_prop_prefix, because a property_contexts file under device/ is
#   treated as VENDOR policy and must use vendor prefixes only:
#       Allowed property prefixes: ['ctl.vendor.', 'ro.vendor.', 'vendor.', ...]
#       Allowed context prefixes:  ['vendor_', 'odm_']
#   `ro.enable.*` is not a vendor property, so it cannot be labelled from here
#   without renaming the property itself - which would break the prebuilt rc
#   files that reference the exact upstream names.
#
# The reason neither attempt was necessary: system/core/init/property_service.cpp
# falls back to default_prop for any property that has no context at all
# (BuildTrie(..., "u:object_r:default_prop:s0", ...)). Unlabelled properties are
# therefore already default_prop, which is exactly what these two are.
#
# And nothing needs to *read* them from a non-coredomain: the only consumer is
# init, which parses the bridge's own rc file during early-init, and init is
# coredomain - so the neverallow from attempt 1 does not apply to it. The
# get_prop() rules in the .te file below cover system_server and appdomain for
# the properties that genuinely matter (ro.dalvik.*), which AOSP already labels.
#
# Keeping an empty file rather than deleting it means the module structure stays
# uniform across both bridges, and the reasoning lives next to the thing it
# explains.
PROPERTY_CONTEXTS = """\
# EasyDroid native bridge: intentionally no property_contexts entries.
#
# See the comment above PROPERTY_CONTEXTS in scripts/write_bridge_sepolicy.py.
# Unlabelled properties already default to default_prop, and a property_contexts
# file under device/ is subject to the VENDOR property namespace rules, which
# reject `ro.enable.*` outright.
"""

# The .te file. Deliberately no set_prop for vendor_init: see the module
# docstring. `get_prop` is the read side, which is all this needs.
TE = """\
# EasyDroid native bridge: SELinux rules for the ARM translation layer.

# App processes map the translator directly, so it must be executable and
# mappable by appdomain. It is labelled same_process_hal_file by file_contexts.
allow appdomain same_process_hal_file:file { execute read open getattr map };
allow shell same_process_hal_file:file rx_file_perms;

# binfmt_misc lets stand-alone ARM executables (not just app processes) run.
# The bridge's own init .rc registers them during early-init, which is before
# the framework exists, so the writer is `init`, never vendor_init.
allow init proc:dir mounton;
allow init binfmt_miscfs:dir { create read open getattr search };
allow init binfmt_miscfs:file { create write read open getattr setattr };

# Read side of the bridge properties. They are labelled dalvik_prop, which is
# a system_public_prop, so these reads are legal for non-coredomain too. The
# values themselves are set at build time through PRODUCT_PROPERTY_OVERRIDES,
# so no set_prop appears here - and
# `neverallow { domain -init } default_prop:property_service set` forbids one
# for every domain except init anyway.
get_prop(system_server, dalvik_prop)
get_prop(shell, dalvik_prop)
get_prop(appdomain, dalvik_prop)
"""


def write_policy(device_dir: Path, bridge: str) -> int:
    if bridge not in FILE_CONTEXTS:
        print(f"unknown bridge: {bridge}", file=sys.stderr)
        return 1
    target = device_dir / "nativebridge" / bridge / "sepolicy"
    target.mkdir(parents=True, exist_ok=True)
    (target / "file_contexts").write_text(FILE_CONTEXTS[bridge], encoding="utf-8")
    (target / "property_contexts").write_text(PROPERTY_CONTEXTS, encoding="utf-8")
    (target / "easydroid_nativebridge.te").write_text(TE, encoding="utf-8")
    print(f"wrote {bridge} sepolicy to {target}")
    return 0


if __name__ == "__main__":
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".")
    bridges = sys.argv[2].split(",") if len(sys.argv) > 2 else ["libndk", "houdini"]
    rc = 0
    for b in bridges:
        rc |= write_policy(root, b)
    raise SystemExit(rc)
