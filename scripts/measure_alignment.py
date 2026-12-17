#!/usr/bin/env python3
"""Measure how far text baselines sit from the ruled lines in a takenote screenshot (acceptance A2).

Usage: measure_alignment.py shot.png [--scale 1.25] [--margin-x 54] [--frame 8]

For every ruled line it reports `gap` in device pixels = (first row of the rule) - (row just below the
text's baseline). 0 means letters rest directly on the rule; negative means the letters overlap the rule.
The baseline row is the most common lowest-ink row over the text columns of that text row, so letters
with descenders (g, y, p, q, dots below) do not move it. Standard library only.
"""
import argparse
import collections
import struct
import sys
import zlib


def read_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat, w, h, depth, ctype = 8, b"", 0, 0, 0, 0
    while pos < len(data):
        n, typ = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if typ == b"IHDR":
            w, h, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
            assert depth == 8 and interlace == 0 and ctype in (2, 6), "need 8-bit RGB/RGBA, non-interlaced"
        elif typ == b"IDAT":
            idat += body
        pos += 12 + n
    bpp = 3 if ctype == 2 else 4
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    i = 0
    for _ in range(h):
        f = raw[i]
        line = bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + ((a + b) >> 1)) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[x] = (line[x] + pr) & 255
        rows.append(line)
        prev = line
    return w, h, bpp, rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("png")
    ap.add_argument("--scale", type=float, default=1.25)
    ap.add_argument("--margin-x", type=int, default=48)
    ap.add_argument("--frame", type=int, default=2)
    a = ap.parse_args()
    w, h, bpp, rows = read_png(a.png)
    px = lambda x, y: tuple(rows[y][x * bpp:x * bpp + 3])

    # rule rows: look left of the red margin, where there is never any text
    x0, x1 = int((a.frame + 6) * a.scale), int((a.margin_x - 6) * a.scale)
    def is_rule(c):  # blue-ish, clearly bluer than red, not near white
        return c[2] > c[0] + 25 and c[0] < 225
    # only the paper interior: the blue frame above and below it is not a rule
    y_lo, y_hi = int(a.frame * a.scale) + 1, h - int(a.frame * a.scale) - 1
    rule_rows = [y for y in range(y_lo, y_hi) if sum(is_rule(px(x, y)) for x in range(x0, x1)) > 0.8 * (x1 - x0)]
    clusters = []
    for y in rule_rows:
        if clusters and y - clusters[-1][-1] <= 1:
            clusters[-1].append(y)
        else:
            clusters.append([y])
    rules = [c for c in clusters if len(c) <= 3]  # a rule is 1-2 device rows; thicker bands are not rules

    # text columns: right of the margin, inside the frame
    logical_w = w / a.scale  # window width in logical px, taken from the image itself
    t0, t1 = int((a.margin_x + 6) * a.scale), int((logical_w - a.frame - 6) * a.scale)
    def is_ink(c):  # dark glyph pixels (ink #2A2D30; the blue rules and dim markers are much lighter)
        return max(c) < 120

    print(f"image {w}x{h}, scale {a.scale}, rules found: {len(rules)}")
    gaps = []
    prev_top = None
    for r in rules:
        top, bot = r[0], r[-1]
        pitch = (top - prev_top) if prev_top is not None else None
        prev_top = top
        band_top = max(0, top - int(22 * a.scale))
        bottoms = []
        for x in range(t0, t1):
            low = None
            for y in range(band_top, min(h, bot + 1 + int(1 * a.scale))):
                if is_ink(px(x, y)):
                    low = y
            if low is not None:
                bottoms.append(low)
        if len(bottoms) < 6:
            print(f"rule rows {top}-{bot}  pitch={pitch}  (no text on this row)")
            continue
        base = collections.Counter(bottoms).most_common(1)[0][0]
        gap = top - (base + 1)
        gaps.append(gap)
        print(f"rule rows {top}-{bot}  pitch={pitch}  baseline_row={base}  gap={gap}  ({len(bottoms)} ink columns)")
    if gaps:
        print(f"rows with text: {len(gaps)}  min gap {min(gaps)}  max gap {max(gaps)}  (device px)")
        ok = all(-1 <= g <= 1 for g in gaps)
        print("A2:", "PASS (all within 1 device px)" if ok else "FAIL (some rows off by more than 1 device px)")
        return 0 if ok else 1
    print("no measurable rows")
    return 2


if __name__ == "__main__":
    sys.exit(main())
