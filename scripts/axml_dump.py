#!/usr/bin/env python3
"""Minimal Android binary-XML (AXML) reader.

Enough of the format to dump the permission list and the component list of an
APK's AndroidManifest.xml without pulling in aapt2 or any third-party package.
Used by EasyDroid's tooling to generate the private-app permission allowlist for
a preinstalled launcher.
"""

from __future__ import annotations

import struct
import sys
import zipfile

RES_STRING_POOL_TYPE = 0x0001
RES_XML_TYPE = 0x0003
RES_XML_START_ELEMENT_TYPE = 0x0102
RES_XML_END_ELEMENT_TYPE = 0x0103
RES_XML_RESOURCE_MAP_TYPE = 0x0180

UTF8_FLAG = 1 << 8


class StringPool:
    def __init__(self, data: bytes) -> None:
        (self.string_count, self.style_count, self.flags,
         self.strings_start, self.styles_start) = struct.unpack_from("<IIIII", data, 8)
        self.utf8 = bool(self.flags & UTF8_FLAG)
        self.offsets = [struct.unpack_from("<I", data, 28 + 4 * i)[0]
                        for i in range(self.string_count)]
        self.data = data

    def get(self, index: int) -> str:
        if index < 0 or index >= len(self.offsets):
            return ""
        off = self.strings_start + self.offsets[index]
        raw = self.data
        if self.utf8:
            # utf-16 length (1-2 bytes) then utf-8 length (1-2 bytes)
            off += 2 if raw[off] & 0x80 else 1
            n = raw[off]
            if n & 0x80:
                n = ((n & 0x7F) << 8) | raw[off + 1]
                off += 2
            else:
                off += 1
            return raw[off:off + n].decode("utf-8", "replace")
        n = struct.unpack_from("<H", raw, off)[0]
        off += 2
        if n & 0x8000:
            n = ((n & 0x7FFF) << 16) | struct.unpack_from("<H", raw, off)[0]
            off += 2
        return raw[off:off + n * 2].decode("utf-16-le", "replace")


def parse(data: bytes) -> list[dict]:
    """Return a flat list of start-element dicts: {tag, attrs{name: value}}."""
    pool: StringPool | None = None
    res_map: list[int] = []
    elements: list[dict] = []
    off = 8  # skip the XML file header
    while off + 8 <= len(data):
        ctype, hsize, size = struct.unpack_from("<HHI", data, off)
        if size < 8 or off + size > len(data):
            break
        chunk = data[off:off + size]
        if ctype == RES_STRING_POOL_TYPE:
            pool = StringPool(chunk)
        elif ctype == RES_XML_RESOURCE_MAP_TYPE:
            count = (size - hsize) // 4
            res_map = [struct.unpack_from("<I", chunk, hsize + 4 * i)[0]
                       for i in range(count)]
        elif ctype == RES_XML_START_ELEMENT_TYPE and pool is not None:
            name_idx = struct.unpack_from("<I", chunk, 20)[0]
            attr_start = struct.unpack_from("<H", chunk, 24)[0]
            attr_size = struct.unpack_from("<H", chunk, 26)[0]
            attr_count = struct.unpack_from("<H", chunk, 28)[0]
            attrs: dict[str, str] = {}
            for i in range(attr_count):
                base = 16 + attr_start + i * attr_size
                ns_idx, n_idx = struct.unpack_from("<II", chunk, base)
                raw_idx = struct.unpack_from("<I", chunk, base + 8)[0]
                vtype = chunk[base + 15]
                vdata = struct.unpack_from("<I", chunk, base + 16)[0]
                key = pool.get(n_idx) or (f"res:{res_map[ns_idx]:#x}" if ns_idx < len(res_map) else "")
                if vtype == 0x03:  # string reference
                    value = pool.get(vdata)
                elif vtype == 0x12:  # boolean
                    value = "true" if vdata else "false"
                elif vtype == 0x10:
                    value = str(vdata)
                else:
                    value = pool.get(raw_idx) if raw_idx != 0xFFFFFFFF else str(vdata)
                attrs[key] = value
            elements.append({"tag": pool.get(name_idx), "attrs": attrs})
        off += size
    return elements


def describe(apk: str) -> None:
    with zipfile.ZipFile(apk) as zf:
        data = zf.read("AndroidManifest.xml")
    elements = parse(data)

    permissions: list[str] = []
    components: list[tuple[str, str]] = []
    for el in elements:
        a = el["attrs"]
        if el["tag"] == "uses-permission" and "name" in a:
            permissions.append(a["name"])
        elif el["tag"] in ("activity", "service", "receiver", "provider") and "name" in a:
            components.append((el["tag"], a["name"]))
        elif el["tag"] == "manifest":
            print(f"package            : {a.get('package', '?')}")
            print(f"versionName        : {a.get('versionName', '?')} ({a.get('versionCode', '?')})")
            print(f"sharedUserId       : {a.get('sharedUserId', '-')}")
            for key in ("directBootAware", "debuggable", "targetSdkVersion"):
                if key in a:
                    print(f"{key:<19}: {a[key]}")

    print(f"\nuses-permission ({len(permissions)}):")
    for p in sorted(set(permissions)):
        print(f"  {p}")

    print(f"\ncomponents ({len(components)}):")
    for kind, name in components:
        print(f"  {kind:<9} {name}")

    home = [el for el in elements if el["tag"] == "action"
            and el["attrs"].get("name") == "android.intent.action.MAIN"]
    cats = {el["attrs"].get("name") for el in elements if el["tag"] == "category"}
    print("\nlauncher/recents categories present:")
    for c in sorted(x for x in cats if x):
        print(f"  {c}")
    print(f"\nMAIN activity elements: {len(home)}")


if __name__ == "__main__":
    describe(sys.argv[1])
