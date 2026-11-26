"""Generate Kanbas's app icon (the sidebar brand mark) with no dependencies.

An indigo rounded square with a white geometric "K", rendered with 4x4
supersampling at each size and written as:
  - kanbas.ico      (16-256 px, PNG-compressed entries) for the Windows exe
  - kanbas-256.png  for the window/taskbar icon at runtime

Run from anywhere:  python assets/icon/make_icon.py
"""

import os
import struct
import zlib

BG = (0x5E, 0x6A, 0xD2)
FG = (0xFF, 0xFF, 0xFF)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SS = 4  # supersampling factor per axis


def coverage(x, y):
    """(bg_alpha, fg_alpha) at a point in the unit square."""
    # Rounded square, corner radius 22% (inset half a pixel-ish margin).
    m, r = 0.02, 0.22
    lo, hi = m, 1.0 - m
    if not (lo <= x <= hi and lo <= y <= hi):
        return 0.0, 0.0
    cx = min(max(x, lo + r), hi - r)
    cy = min(max(y, lo + r), hi - r)
    if (x - cx) ** 2 + (y - cy) ** 2 > r * r:
        return 0.0, 0.0
    # Geometric "K": a vertical stem and two diagonal arms meeting it mid-height.
    stem = 0.30 <= x <= 0.43 and 0.24 <= y <= 0.76
    arms = near((x, y), (0.40, 0.55), (0.76, 0.19), 0.068) or near((x, y), (0.47, 0.45), (0.78, 0.81), 0.068)
    # Flat ends, square with the stem: clip the arms to the letter's box.
    arms = arms and 0.24 <= y <= 0.76 and x <= 0.72
    return 1.0, (1.0 if (stem or arms) else 0.0)


def near(p, a, b, half):
    """Whether `p` lies within `half` of the segment `a`-`b`."""
    (px, py), (ax, ay), (bx, by) = p, a, b
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    cx, cy = ax + t * dx, ay + t * dy
    return (px - cx) ** 2 + (py - cy) ** 2 <= half * half


def render(size):
    rows = []
    for py in range(size):
        row = bytearray([0])  # PNG filter: none
        for px in range(size):
            a_bg = a_fg = 0.0
            for sy in range(SS):
                for sx in range(SS):
                    x = (px + (sx + 0.5) / SS) / size
                    y = (py + (sy + 0.5) / SS) / size
                    b, f = coverage(x, y)
                    a_bg += b
                    a_fg += f
            n = SS * SS
            a_bg, a_fg = a_bg / n, a_fg / n
            # Blend white over indigo (fg only exists inside the bg shape).
            t = a_fg / a_bg if a_bg else 0.0
            rgb = [round(BG[i] * (1 - t) + FG[i] * t) for i in range(3)]
            row += bytes(rgb + [round(a_bg * 255)])
        rows.append(bytes(row))
    return png(size, size, b"".join(rows))


def png(w, h, raw):
    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico(images):
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries, blobs = b"", b""
    for size, data in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        blobs += data
        offset += len(data)
    return header + entries + blobs


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    images = [(s, render(s)) for s in SIZES]
    with open(os.path.join(here, "kanbas.ico"), "wb") as f:
        f.write(ico(images))
    with open(os.path.join(here, "kanbas-256.png"), "wb") as f:
        f.write(dict(images)[256])
    print("wrote kanbas.ico and kanbas-256.png")


if __name__ == "__main__":
    main()
