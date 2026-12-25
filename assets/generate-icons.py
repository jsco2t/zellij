#!/usr/bin/env python3
"""Render the repo-native rectangle SVG into app icons and installer banners.

Uses only Python's standard library. Shape coordinates and colors are read from
logo.svg, which is the authoritative visual source. Run from any directory.
"""
from pathlib import Path
import struct
import zlib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parent
SVG = ET.parse(ROOT / 'logo.svg').getroot()
RECTS = []
for rect in SVG.findall('{http://www.w3.org/2000/svg}rect'):
    color = bytes.fromhex(rect.attrib['fill'][1:])
    RECTS.append((*(float(rect.attrib[k]) for k in ('x', 'y', 'width', 'height', 'rx')), color))


def inside(x, y, rect):
    left, top, width, height, radius, _ = rect
    if not (left <= x <= left + width and top <= y <= top + height):
        return False
    cx = min(max(x, left + radius), left + width - radius)
    cy = min(max(y, top + radius), top + height - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2


def render(size):
    # Four samples per pixel soften rounded corners while keeping pane edges crisp.
    output = bytearray()
    for y in range(size):
        for x in range(size):
            samples = []
            for dx, dy in ((.25, .25), (.75, .25), (.25, .75), (.75, .75)):
                px, py = (x + dx) * 1024 / size, (y + dy) * 1024 / size
                color = next((r[-1] for r in reversed(RECTS) if inside(px, py, r)), None)
                samples.append(color)
            opaque = [c for c in samples if c is not None]
            if opaque:
                output.extend(sum(c[i] for c in opaque) // len(opaque) for i in range(3))
                output.append(255 * len(opaque) // 4)
            else:
                output.extend(b'\0\0\0\0')
    return bytes(output)


def png(size, pixels):
    def chunk(kind, body):
        return struct.pack('>I', len(body)) + kind + body + struct.pack('>I', zlib.crc32(kind + body))
    rows = b''.join(b'\0' + pixels[y * size * 4:(y + 1) * size * 4] for y in range(size))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(rows, 9)) + chunk(b'IEND', b''))


def bitmap(width, height, icon_size, icon, icon_x, icon_y):
    stride = (width * 3 + 3) & ~3
    pixels = bytearray(stride * height)
    background = bytes.fromhex('14252d')
    for y in range(height):
        for x in range(width):
            rgb = background
            if icon_x <= x < icon_x + icon_size and icon_y <= y < icon_y + icon_size:
                pos = ((y - icon_y) * icon_size + x - icon_x) * 4
                rgba = icon[pos:pos + 4]
                if rgba[3]:
                    rgb = bytes((rgba[i] * rgba[3] + background[i] * (255 - rgba[3])) // 255 for i in range(3))
            pos = (height - 1 - y) * stride + x * 3
            pixels[pos:pos + 3] = rgb[::-1]
    header = struct.pack('<2sIHHI', b'BM', 54 + len(pixels), 0, 0, 54)
    header += struct.pack('<IiiHHIIiiII', 40, width, height, 1, 24, 0, len(pixels), 2835, 2835, 0, 0)
    return header + pixels


if __name__ == '__main__':
    icons = {}
    for size in (128, 256, 512, 1024):
        pixels = render(size)
        icons[size] = pixels
        target = ROOT.parent / 'zellij-utils/assets/icons' / f'logo{size}.png'
        target.write_bytes(png(size, pixels))
    (ROOT / 'logo.png').write_bytes(png(512, icons[512]))
    # PNG-compressed ICO entries are supported on all supported Windows versions.
    sizes = (128, 256)
    entries = [png(size, icons[size]) for size in sizes]
    offset = 6 + 16 * len(entries)
    ico = bytearray(struct.pack('<HHH', 0, 1, len(entries)))
    for size, entry in zip(sizes, entries):
        ico.extend(struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(entry), offset))
        offset += len(entry)
    (ROOT / 'logo128.ico').write_bytes(bytes(ico) + b''.join(entries))
    # Installer surfaces use the same mark; no upstream wordmark remains embedded.
    (ROOT.parent / 'wix/banner.bmp').write_bytes(bitmap(493, 58, 48, render(48), 435, 5))
    (ROOT.parent / 'wix/dialog.bmp').write_bytes(bitmap(493, 312, 128, icons[128], 16, 88))
