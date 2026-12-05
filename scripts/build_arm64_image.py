#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Build an ARM64-capable Android system image for EasyDroid.

The Google AOSP `google_apis` x86_64 image already declares `arm64-v8a` in its
build.prop and only disables the native bridge with `ro.dalvik.vm.native.bridge=0`.
This script:

  1. Reads the GPT disk image and locates the `super` dynamic partition.
  2. Parses liblp metadata (pure Python) to find the `system` logical partition.
  3. Mounts its ext4 filesystem, patches build.prop to activate the native
     bridge, and injects the translation layer libraries.
  4. Writes the filesystem back into the exact physical extents in `super`.
  5. Disables AVB verification in vbmeta so the modified ext4 boots.

Everything is done with Python + standard Linux tools (mount, avbtool). No
lpunpack/lpmake/lpdump needed: the images have a single linear extent for
`system`, so writing it back by sector is both simpler and lossless.

Proprietary translation binaries are NEVER redistributed here: they are
downloaded from a URL supplied by the caller and verified against a SHA-256
before use.

Designed for GitHub Actions Ubuntu runners (needs root for loop mounts).
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path
from typing import Any

SECTOR_SIZE = 512
LP_METADATA_GEOMETRY_MAGIC = 0x616C4467
LP_METADATA_HEADER_MAGIC = 0x414C5030
LP_METADATA_GEOMETRY_SIZE = 4096
LP_PARTITION_RESERVED_BYTES = 4096
LP_TARGET_TYPE_LINEAR = 0
LP_TARGET_TYPE_ZERO = 1
SPARSE_HEADER_MAGIC = 0xED26FF3A
SIZEOF_GEOMETRY = 52
SIZEOF_HEADER_V1_0 = 128
SIZEOF_HEADER_V1_2 = 256
SIZEOF_PARTITION = 52
SIZEOF_EXTENT = 24
SIZEOF_GROUP = 48

# Native bridge properties. The google_apis base already has most of these;
# we set them all so the script also works with a default image.
BRIDGE_PROPS = {
    "libndk": {
        "ro.dalvik.vm.native.bridge": "libndk_translation.so",
        "ro.ndk_translation.version": "0.2.3",
        "ro.product.cpu.abilist": "x86_64,x86,arm64-v8a,armeabi-v7a,armeabi",
        "ro.product.cpu.abilist32": "x86,armeabi-v7a,armeabi",
        "ro.product.cpu.abilist64": "x86_64,arm64-v8a",
        "ro.dalvik.vm.isa.arm": "x86",
        "ro.dalvik.vm.isa.arm64": "x86_64",
        "ro.enable.native.bridge.exec": "1",
    },
    "houdini": {
        "ro.dalvik.vm.native.bridge": "libhoudini.so",
        "ro.product.cpu.abilist": "x86_64,x86,arm64-v8a,armeabi-v7a,armeabi",
        "ro.product.cpu.abilist32": "x86,armeabi-v7a,armeabi",
        "ro.product.cpu.abilist64": "x86_64,arm64-v8a",
        "ro.dalvik.vm.isa.arm": "x86",
        "ro.dalvik.vm.isa.arm64": "x86_64",
        "ro.enable.native.bridge.exec": "1",
        "ro.enable.native.bridge.exec64": "1",
    },
}


class ImageError(Exception):
    pass


def run(cmd: list[str], *, capture: bool = False) -> str:
    print("+ " + " ".join(str(c) for c in cmd), flush=True)
    proc = subprocess.run(
        [str(c) for c in cmd], check=True, text=True,
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.STDOUT if capture else None,
    )
    return proc.stdout or ""


def sha256_of(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def download_verified(url: str, sha256: str, dest: Path) -> None:
    if dest.is_file() and sha256_of(dest) == sha256.lower():
        print(f"using cached {dest}")
        return
    if not url.startswith("https://"):
        raise ImageError("--layer-url must be HTTPS")
    print(f"downloading {url}")
    req = urllib.request.Request(url, headers={"User-Agent": "EasyDroid-CI/1.0"})
    with urllib.request.urlopen(req, timeout=600) as response, dest.open("wb") as out:
        shutil.copyfileobj(response, out)
    actual = sha256_of(dest)
    if actual != sha256.lower():
        dest.unlink(missing_ok=True)
        raise ImageError(f"SHA-256 mismatch: expected {sha256}, got {actual}")


def is_sparse(path: Path) -> bool:
    with path.open("rb") as handle:
        head = handle.read(4)
    return len(head) == 4 and struct.unpack_from("<I", head)[0] == SPARSE_HEADER_MAGIC


def parse_gpt(path: Path) -> list[dict[str, Any]]:
    with path.open("rb") as handle:
        header = handle.read(SECTOR_SIZE)
    if header[:8] != b"EFI PART":
        raise ImageError("no GPT signature at LBA1")
    entries_lba = struct.unpack_from("<Q", header, 72)[0]
    num = struct.unpack_from("<I", header, 80)[0]
    esize = struct.unpack_from("<I", header, 84)[0]
    with path.open("rb") as handle:
        handle.seek(entries_lba * SECTOR_SIZE)
        table = handle.read(num * esize)
    parts = []
    for i in range(num):
        entry = table[i * esize:(i + 1) * esize]
        if len(entry) < esize or entry[:16] == b"\0" * 16:
            continue
        first, last = struct.unpack_from("<QQ", entry, 32)
        name = entry[56:92].decode("utf-16-le", "replace").split("\0")[0]
        parts.append({
            "name": name, "first_byte": first * SECTOR_SIZE,
            "size_bytes": (last - first + 1) * SECTOR_SIZE,
        })
    return parts


def find_part(parts: list[dict[str, Any]], name: str) -> dict[str, Any]:
    for part in parts:
        if part["name"] == name:
            return part
    raise ImageError(f"GPT partition {name!r} not found")


def _check_geometry(buf: bytes) -> dict[str, Any]:
    magic, ssize = struct.unpack_from("<II", buf, 0)
    if magic != LP_METADATA_GEOMETRY_MAGIC or ssize != SIZEOF_GEOMETRY:
        raise ImageError(f"bad geometry magic 0x{magic:x} size {ssize}")
    zeroed = bytearray(buf[:ssize]); zeroed[8:40] = b"\0" * 32
    if hashlib.sha256(bytes(zeroed)).digest() != bytes(buf[8:40]):
        raise ImageError("geometry checksum mismatch")
    mms, slots, block = struct.unpack_from("<III", buf, 40)
    return {"metadata_max_size": mms, "slots": slots, "block_size": block}


def parse_super(data: bytes, slot: int = 0) -> dict[str, Any]:
    geom = None
    for off in (LP_PARTITION_RESERVED_BYTES,
                LP_PARTITION_RESERVED_BYTES + LP_METADATA_GEOMETRY_SIZE):
        try:
            geom = _check_geometry(data[off:off + SIZEOF_GEOMETRY]); break
        except ImageError:
            continue
    if geom is None:
        raise ImageError("no valid liblp geometry")
    base = LP_PARTITION_RESERVED_BYTES + 2 * LP_METADATA_GEOMETRY_SIZE
    mms = geom["metadata_max_size"]
    for off in (base + mms * slot,
                base + mms * geom["slots"] + mms * slot):
        if off >= len(data):
            continue
        blob = data[off:off + mms]
        try:
            return _parse_metadata(blob, geom)
        except ImageError:
            continue
    raise ImageError("no valid liblp metadata slot")


def _parse_metadata(blob: bytes, geom: dict[str, Any]) -> dict[str, Any]:
    magic, major, minor = struct.unpack_from("<IHH", blob, 0)
    if magic != LP_METADATA_HEADER_MAGIC:
        raise ImageError(f"bad metadata magic 0x{magic:x}")
    hsize = struct.unpack_from("<I", blob, 8)[0]
    if hsize != (SIZEOF_HEADER_V1_2 if minor >= 2 else SIZEOF_HEADER_V1_0):
        raise ImageError("unexpected metadata header size")
    zeroed = bytearray(blob[:hsize]); zeroed[12:44] = b"\0" * 32
    if hashlib.sha256(bytes(zeroed)).digest() != bytes(blob[12:44]):
        raise ImageError("metadata header checksum mismatch")
    tables_size = struct.unpack_from("<I", blob, 44)[0]
    tables = blob[hsize:hsize + tables_size]
    if hashlib.sha256(tables).digest() != bytes(blob[48:80]):
        raise ImageError("metadata tables checksum mismatch")
    def desc(off: int) -> tuple[int, int, int]:
        return struct.unpack_from("<III", blob, off)
    def rows(d: tuple[int, int, int]) -> list[bytes]:
        o, n, s = d
        return [tables[o + i * s:o + (i + 1) * s] for i in range(n)]
    parts = []
    for raw in rows(desc(80)):
        name = raw[0:36].split(b"\0")[0].decode("ascii", "replace")
        attrs, fe, ne, gi = struct.unpack_from("<IIII", raw, 36)
        parts.append({"name": name, "first_extent": fe, "num_extents": ne})
    extents = []
    for raw in rows(desc(92)):
        ns, tt, tdata, tsource = struct.unpack_from("<QIQI", raw, 0)
        extents.append({"sectors": ns, "type": tt, "physical": tdata, "source": tsource})
    for part in parts:
        fe, ne = part["first_extent"], part["num_extents"]
        part["extents"] = extents[fe:fe + ne]
        part["sectors"] = sum(e["sectors"] for e in part["extents"])
    return {"geometry": geom, "partitions": parts, "extents": extents}


def read_partition(image: Path, part: dict[str, Any], base: int) -> bytes:
    out = bytearray()
    with image.open("rb") as handle:
        for extent in part["extents"]:
            size = extent["sectors"] * SECTOR_SIZE
            if extent["type"] == LP_TARGET_TYPE_ZERO:
                out.extend(b"\0" * size); continue
            if extent["type"] != LP_TARGET_TYPE_LINEAR:
                raise ImageError(f"unsupported extent type {extent['type']}")
            if extent["source"] != 0:
                raise ImageError("retrofit/multi-device super is not supported")
            offset = base + extent["physical"] * SECTOR_SIZE
            handle.seek(offset)
            data = handle.read(size)
            if len(data) != size:
                raise ImageError("short extent read")
            out.extend(data)
    return bytes(out)


def write_partition(image: Path, part: dict[str, Any], base: int, data: bytes) -> None:
    capacity = sum(e["sectors"] * SECTOR_SIZE for e in part["extents"])
    if len(data) > capacity:
        raise ImageError(f"patched system ({len(data)}) exceeds partition ({capacity})")
    pos = 0
    with image.open("r+b") as handle:
        for extent in part["extents"]:
            size = extent["sectors"] * SECTOR_SIZE
            take = min(size, len(data) - pos)
            if take <= 0:
                break
            if extent["type"] == LP_TARGET_TYPE_ZERO:
                pos += take; continue
            offset = base + extent["physical"] * SECTOR_SIZE
            handle.seek(offset)
            handle.write(data[pos:pos + take])
            pos += take
    print(f"wrote {pos} bytes into {len(part['extents'])} extent(s)")


def patch_props(mount: Path, layer: str) -> None:
    prop = mount / "build.prop"
    text = prop.read_text(encoding="utf-8")
    for key, value in BRIDGE_PROPS[layer].items():
        pattern = re.compile(rf"(?m)^{re.escape(key)}=.*$")
        if pattern.search(text):
            text = pattern.sub(f"{key}={value}", text)
        else:
            text = text.rstrip("\n") + f"\n{key}={value}\n"
    with prop.open("w", encoding="utf-8") as handle:
        handle.write(text)
    print(f"patched build.prop for {layer}")


def inject_layer(archive: Path, mount: Path, layer: str) -> None:
    # Map archive suffixes -> destination paths under /system.
    layout = {
        "libndk": [
            ("lib/libndk_translation.so", "lib64/libndk_translation.so"),
            ("lib/libndk_translation.so", "lib/libndk_translation.so"),
        ],
        "houdini": [
            ("lib/libhoudini.so", "lib/libhoudini.so"),
            ("lib64/libhoudini.so", "lib64/libhoudini.so"),
        ],
    }[layer]
    with zipfile.ZipFile(archive) as zf:
        names = zf.namelist()
        for src_rel, dst_rel in layout:
            matches = [n for n in names if n.endswith("/" + src_rel)]
            if not matches:
                raise ImageError(f"{src_rel} not found in {archive}")
            dst = mount / dst_rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            with zf.open(matches[0]) as reader, dst.open("wb") as writer:
                shutil.copyfileobj(reader, writer)
            os.chmod(dst, 0o644)
            subprocess.run(["chcon", "u:object_r:system_file:s0", str(dst)], check=False)
            print(f"injected {dst_rel}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--system-img", type=Path, required=True)
    parser.add_argument("--layer", choices=sorted(BRIDGE_PROPS), default="libndk")
    parser.add_argument("--layer-url")
    parser.add_argument("--layer-sha256")
    parser.add_argument("--layer-zip", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path)
    parser.add_argument("--avbtool", type=Path)
    args = parser.parse_args()

    work = args.work_dir or Path(tempfile.mkdtemp(prefix="easydroid-arm64-"))
    work.mkdir(parents=True, exist_ok=True)
    print(f"work directory: {work}")

    if args.layer_zip:
        layer_zip = args.layer_zip
        if args.layer_sha256 and sha256_of(layer_zip) != args.layer_sha256.lower():
            raise ImageError(f"SHA-256 mismatch for {layer_zip}")
    elif args.layer_url and args.layer_sha256:
        layer_zip = work / "layer.zip"
        download_verified(args.layer_url, args.layer_sha256, layer_zip)
    else:
        raise ImageError("provide --layer-zip or --layer-url + --layer-sha256")

    disk = work / "disk.raw"
    if is_sparse(args.system_img):
        run(["simg2img", str(args.system_img), str(disk)])
    else:
        shutil.copyfile(args.system_img, disk)
    print(f"disk image: {disk.stat().st_size} bytes")

    parts = parse_gpt(disk)
    super_part = find_part(parts, "super")
    vb_part = find_part(parts, "vbmeta")
    with disk.open("rb") as handle:
        handle.seek(super_part["first_byte"])
        super_data = handle.read(super_part["size_bytes"])
    meta = parse_super(super_data)
    system = next(p for p in meta["partitions"] if p["name"] == "system")
    print(f"system partition: {system['sectors'] * SECTOR_SIZE // 1048576} MB, "
          f"{len(system['extents'])} extent(s)")

    system_fs = work / "system.ext4"
    system_fs.write_bytes(read_partition(disk, system, super_part["first_byte"]))
    if system_fs.read_bytes()[0x438:0x43A] != b"\x53\xef":
        raise ImageError("system partition is not ext4")

    mount = work / "mount"
    mount.mkdir(exist_ok=True)
    run(["sudo", "mount", "-o", "loop,rw", str(system_fs), str(mount)])
    try:
        patch_props(mount, args.layer)
        inject_layer(layer_zip, mount, args.layer)
    finally:
        run(["sudo", "umount", str(mount)])

    write_partition(disk, system, super_part["first_byte"], system_fs.read_bytes())

    if args.avbtool:
        vbmeta = work / "vbmeta_off.img"
        vb_size = vb_part["size_bytes"]
        run([sys.executable, str(args.avbtool), "make_vbmeta_image",
             "--output", str(vbmeta), "--algorithm", "NONE", "--flags", "3",
             "--pad_size", str(vb_size)])
        vb_bytes = vbmeta.read_bytes()[:vb_size]
        vb_bytes += b"\0" * (vb_size - len(vb_bytes))
        with disk.open("r+b") as handle:
            handle.seek(vb_part["first_byte"])
            handle.write(vb_bytes)
        print("AVB verification disabled")

    if is_sparse(disk):
        run(["img2simg", str(disk), str(args.output), "4096"])
    else:
        shutil.copyfile(disk, args.output)
    print(f"wrote {args.output} ({args.output.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except ImageError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        raise SystemExit(1)
