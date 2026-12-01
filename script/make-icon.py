#!/usr/bin/env python3
"""Draws assist's app icon, a bullseye on a dark rounded square, as a 1024px PNG.

Standard library only. Usage: make-icon.py OUT.png
"""

import math
import struct
import sys
import zlib

SIZE = 1024
# macOS icon grid: an 824px body centered on the 1024px canvas.
BODY = 824
RADIUS = 185

TOP = (0x26, 0x2D, 0x40)
BOTTOM = (0x12, 0x16, 0x21)
LIGHT = (0xEC, 0xEF, 0xF5)
DARK = (0x1C, 0x22, 0x31)
ACCENT = (0xFF, 0x5A, 0x4E)

# Bullseye rings, outermost first: (radius, color).
RINGS = [(300, LIGHT), (238, DARK), (176, LIGHT), (114, DARK), (60, ACCENT)]


def clamp(v):
    return 0.0 if v < 0 else 1.0 if v > 1 else v


def rounded_rect_coverage(x, y):
    half = BODY / 2 - RADIUS
    qx = abs(x - SIZE / 2) - half
    qy = abs(y - SIZE / 2) - half
    outside = math.hypot(max(qx, 0), max(qy, 0))
    d = outside + min(max(qx, qy), 0) - RADIUS
    return clamp(0.5 - d)


def over(dst, color, alpha):
    return tuple(d + (c - d) * alpha for d, c in zip(dst, color))


def pixel(x, y):
    cx, cy = x + 0.5, y + 0.5
    body = rounded_rect_coverage(cx, cy)
    if body == 0:
        return (0, 0, 0, 0)
    t = (cy - (SIZE - BODY) / 2) / BODY
    rgb = tuple(a + (b - a) * clamp(t) for a, b in zip(TOP, BOTTOM))
    dist = math.hypot(cx - SIZE / 2, cy - SIZE / 2)
    for r, color in RINGS:
        cov = clamp(0.5 - (dist - r))
        if cov == 0:
            break
        rgb = over(rgb, color, cov)
    return (*(round(c) for c in rgb), round(body * 255))


def png(width, height, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\x00" + bytes(row) for row in rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: make-icon.py OUT.png")
    rows = []
    for y in range(SIZE):
        row = []
        for x in range(SIZE):
            row.extend(pixel(x, y))
        rows.append(row)
    with open(sys.argv[1], "wb") as f:
        f.write(png(SIZE, SIZE, rows))


if __name__ == "__main__":
    main()
