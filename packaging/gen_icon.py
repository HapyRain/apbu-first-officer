#!/usr/bin/env python3
"""Generates assets/icons/apbu_first_officer.ico (16/32/48/256 px, PNG-compressed) with zero dependencies.

Design: dark slate disc, sky-blue ring, white aircraft chevron (car-nav arrow).
Usage: python packaging/gen_icon.py
"""
import math
import os
import struct
import zlib

SIZES = [16, 32, 48, 256]
SS = 4  # supersampling factor


def inside_arrow(x, y):
    """Normalized coords in [-1,1], +y down. Nav-arrow chevron polygon."""
    pts = [(0.0, -0.62), (0.50, 0.50), (0.0, 0.22), (-0.50, 0.50)]
    inside = False
    j = len(pts) - 1
    for i in range(len(pts)):
        xi, yi = pts[i]
        xj, yj = pts[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
            inside = not inside
        j = i
    return inside


def render(size):
    n = size * SS
    rows = []
    for py in range(size):
        row = bytearray()
        for px in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sy in range(SS):
                for sx in range(SS):
                    x = ((px * SS + sx + 0.5) / n) * 2 - 1
                    y = ((py * SS + sy + 0.5) / n) * 2 - 1
                    d = math.hypot(x, y)
                    if d > 0.96:
                        rgba = (0, 0, 0, 0)
                    elif d > 0.80:
                        rgba = (56, 189, 248, 255)  # #38BDF8 ring
                    elif inside_arrow(x, y):
                        rgba = (248, 250, 252, 255)  # #F8FAFC arrow
                    else:
                        rgba = (15, 23, 42, 255)  # #0F172A disc
                    a = rgba[3] / 255.0
                    acc[0] += rgba[0] * a
                    acc[1] += rgba[1] * a
                    acc[2] += rgba[2] * a
                    acc[3] += rgba[3]
            cnt = SS * SS
            alpha = acc[3] / cnt
            if alpha <= 0:
                row += bytes((0, 0, 0, 0))
            else:
                scale = cnt * (alpha / 255.0)
                row += bytes(
                    (
                        min(255, int(round(acc[0] / scale / (1.0)))) if scale else 0,
                        min(255, int(round(acc[1] / scale))) if scale else 0,
                        min(255, int(round(acc[2] / scale))) if scale else 0,
                        int(round(alpha)),
                    )
                )
        rows.append(bytes(row))
    return rows


def png_bytes(size, rows):
    raw = b"".join(b"\x00" + r for r in rows)

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main():
    images = []
    for s in SIZES:
        images.append((s, png_bytes(s, render(s))))

    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    blobs = b""
    for s, data in images:
        w = 0 if s >= 256 else s
        entries += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(data), offset + len(blobs))
        blobs += data

    root = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    out_dir = os.path.join(root, "assets", "icons")
    os.makedirs(out_dir, exist_ok=True)
    out = os.path.join(out_dir, "apbu_first_officer.ico")
    with open(out, "wb") as f:
        f.write(header + entries + blobs)
    print("wrote", out, os.path.getsize(out), "bytes")


if __name__ == "__main__":
    main()
