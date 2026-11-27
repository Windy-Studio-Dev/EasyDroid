#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors
"""Generate the EasyDroid app icons.

Development helper only; requires Pillow. Run from the repository root:

    python scripts/generate-icons.py

The icon is a stylised head inside a rounded square. It is a placeholder
brand asset covered by TRADEMARK.md, not by the MIT code license.
"""

from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "apps" / "desktop" / "src-tauri" / "icons"


def lerp(a: int, b: int, t: float) -> int:
    return round(a + (b - a) * t)


def make_icon(size: int = 1024) -> Image.Image:
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)

    # Rounded square background with a vertical teal-to-indigo gradient.
    radius = int(size * 0.22)
    top = (18, 32, 42)
    bottom = (13, 17, 28)
    gradient = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    gdraw = ImageDraw.Draw(gradient)
    for y in range(size):
        t = y / max(size - 1, 1)
        gdraw.line(
            [(0, y), (size, y)],
            fill=(
                lerp(top[0], bottom[0], t),
                lerp(top[1], bottom[1], t),
                lerp(top[2], bottom[2], t),
                255,
            ),
        )
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        [(0, 0), (size - 1, size - 1)], radius=radius, fill=255
    )
    image.paste(gradient, (0, 0), mask)
    draw = ImageDraw.Draw(image)

    # Accent ring.
    ring = int(size * 0.035)
    inset = int(size * 0.06)
    draw.rounded_rectangle(
        [(inset, inset), (size - inset, size - inset)],
        radius=radius - inset // 2,
        outline=(64, 224, 190, 255),
        width=ring,
    )

    # Stylised head: clipped dome + eyes + antenna.
    head_w = int(size * 0.46)
    head_h = int(size * 0.40)
    cx = size // 2
    top_y = int(size * 0.34)
    left = cx - head_w // 2
    right = cx + head_w // 2
    bottom_y = top_y + head_h
    draw.rounded_rectangle(
        [(left, top_y), (right, bottom_y)],
        radius=int(head_h * 0.45),
        fill=(236, 248, 245, 255),
    )
    # Flatten the lower half so it reads as a droid head.
    draw.rectangle(
        [(left, top_y + head_h // 2), (right, bottom_y)],
        fill=(236, 248, 245, 255),
    )
    eye_r = max(2, int(size * 0.028))
    eye_y = top_y + int(head_h * 0.44)
    for offset in (-int(head_w * 0.22), int(head_w * 0.22)):
        draw.ellipse(
            [
                (cx + offset - eye_r, eye_y - eye_r),
                (cx + offset + eye_r, eye_y + eye_r),
            ],
            fill=(15, 28, 36, 255),
        )

    # Antenna.
    draw.line(
        [(cx, top_y - int(size * 0.055)), (cx, top_y - int(size * 0.012))],
        fill=(236, 248, 245, 255),
        width=max(2, int(size * 0.014)),
    )
    ant = max(2, int(size * 0.018))
    draw.ellipse(
        [(cx - ant, top_y - int(size * 0.07) - ant), (cx + ant, top_y - int(size * 0.07) + ant)],
        fill=(64, 224, 190, 255),
    )

    # Wordless badge strip: three dots suggesting a running emulator.
    dot_r = max(2, int(size * 0.018))
    dot_y = int(size * 0.79)
    for i, offset in enumerate((-int(size * 0.06), 0, int(size * 0.06))):
        color = (64, 224, 190, 255) if i < 2 else (94, 108, 128, 255)
        draw.ellipse(
            [
                (cx + offset - dot_r, dot_y - dot_r),
                (cx + offset + dot_r, dot_y + dot_r),
            ],
            fill=color,
        )
    return image


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    master = make_icon(1024)
    master.save(OUT / "icon.png")
    for size, name in [
        (32, "32x32.png"),
        (128, "128x128.png"),
        (256, "128x128@2x.png"),
        (512, "Square512x512Logo.png"),
        (512, "StoreLogo.png"),
    ]:
        master.resize((size, size), Image.LANCZOS).save(OUT / name)
    master.save(
        OUT / "icon.ico",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print(f"icons written to {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())