#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Fetch the translation-layer archives a CI build needs.

The layers are proprietary and are never committed, so a CI run has to download
them. `--url` accepts either a direct archive URL or a JSON manifest:

    {"libndk": "https://.../ndk11.zip",
     "houdini": "https://.../houdini11.zip"}

The download is verified against the SHA-256 pinned in scripts/easydroid_aosp.py,
so a substituted file fails the job instead of silently shipping a different
translator.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from easydroid_aosp import LAYERS, REPO_ROOT, NB_RESEARCH, download, sha256_of  # noqa: E402


def resolve(url: str, bridge: str) -> str:
    """Accept a direct archive URL or a JSON manifest of per-bridge URLs."""
    if not url.lower().endswith(".json"):
        return url
    opener = urllib.request.build_opener()
    proxy = os.environ.get("EASYDROID_PROXY") or os.environ.get("HTTPS_PROXY")
    if proxy and proxy != "none":
        opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({"http": proxy, "https": proxy}))
    with opener.open(url, timeout=120) as response:
        manifest = json.load(response)
    if bridge not in manifest:
        raise SystemExit(f"{url} has no entry for {bridge}: {sorted(manifest)}")
    return manifest[bridge]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bridge", required=True, choices=sorted(LAYERS))
    parser.add_argument("--url", required=True,
                        help="archive URL, or a JSON manifest with one URL per bridge")
    parser.add_argument("--proxy", default=os.environ.get("EASYDROID_PROXY", "none"),
                        help="HTTP proxy; 'none' for a direct connection")
    args = parser.parse_args(argv)

    spec = LAYERS[args.bridge]
    destination: Path = spec["zip"]
    destination.parent.mkdir(parents=True, exist_ok=True)

    url = resolve(args.url, args.bridge)
    if not url.lower().startswith("https://"):
        raise SystemExit(f"refusing a non-HTTPS URL: {url}")

    proxy = None if args.proxy in ("", "none") else args.proxy
    print(f"fetching {args.bridge} from {urllib.parse.urlsplit(url).netloc}")
    download(url, destination, proxy)

    actual = sha256_of(destination)
    if actual != spec["sha256"]:
        destination.unlink(missing_ok=True)
        raise SystemExit(
            f"{args.bridge}: SHA-256 mismatch\n"
            f"  expected {spec['sha256']}\n"
            f"  actual   {actual}\n"
            "The pinned hash is in scripts/easydroid_aosp.py (LAYERS)."
        )
    print(f"{args.bridge}: ok, sha256={actual} ({destination.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except KeyboardInterrupt:
        raise SystemExit(130) from None
