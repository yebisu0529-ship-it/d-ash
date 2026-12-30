# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Draws the icon: a play sign in three pictures, of which the middle one is made. Writes shell/res/icon.ico and docs/icon.svg.

  python tools/icon.py             both files
  python tools/icon.py --look <f>  also a picture with every size, to look at

Up to 32 pixels the slabs stand on whole pixels, so every size is drawn for itself.
"""
import argparse
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
WHITE, TEAL, BLACK = '#ffffff', '#3cbfa4', '#0d1011'
FINE = 16       # drawn so many times larger and then averaged

# Size of the icon: edge of the tile, its corner, and of the slabs the left edge, the width, and the gap.
DRAWN = {16: (0, 3, 3, 3, 1), 20: (0, 4, 4, 3, 2), 24: (0, 5, 5, 4, 2), 32: (0, 6.6, 7, 5, 2)}
SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]


def shape(size):
    """The tile and three slabs, in pixels."""
    if size in DRAWN:
        edge, corner, left, width, gap = DRAWN[size]
    else:
        edge, corner, left, width, gap = (v * size / 32 for v in (1, 6.6, 7.2, 5, 2))
    length = 3 * width + 2 * gap
    point = length + 0.6 * size / 32
    middle = size / 2
    slabs = []
    for i, color in enumerate((WHITE, TEAL, WHITE)):
        a = i * (width + gap)
        b = a + width
        p, q = (point - a) / 2, (point - b) / 2
        slabs.append((color, [(left + a, middle - p), (left + b, middle - q), (left + b, middle + q), (left + a, middle + p)]))
    return edge, corner, slabs


def picture(size):
    edge, corner, slabs = shape(size)
    big = Image.new('RGBA', (size * FINE,) * 2, BLACK + '00')
    draw = ImageDraw.Draw(big)
    draw.rounded_rectangle((edge * FINE, edge * FINE, (size - edge) * FINE - 1, (size - edge) * FINE - 1), corner * FINE, fill=BLACK)
    for color, points in slabs:
        # PIL counts the last pixel in.
        left, right = points[0][0], points[1][0]
        (_, top_a), (_, top_b), (_, bottom_b), (_, bottom_a) = points
        for x in range(round(left * FINE), round(right * FINE)):
            t = (x + 0.5 - left * FINE) / ((right - left) * FINE)
            draw.line((x, round((top_a + (top_b - top_a) * t) * FINE), x, round((bottom_a + (bottom_b - bottom_a) * t) * FINE) - 1), fill=color)
    return big.resize((size, size), Image.BOX)


def bitmap(image):
    """The old form of an entry, which every program can read: a header, rows from below, and a mask of one bit."""
    n = image.width
    rows = image.transpose(Image.FLIP_TOP_BOTTOM).tobytes('raw', 'BGRA')
    alpha = image.getchannel('A').transpose(Image.FLIP_TOP_BOTTOM).load()
    line = (n + 31) // 32 * 4
    mask = bytearray(line * n)
    for y in range(n):
        for x in range(n):
            if alpha[x, y] == 0:
                mask[y * line + x // 8] |= 0x80 >> x % 8
    return struct.pack('<IiiHHIIiiII', 40, n, 2 * n, 1, 32, 0, len(rows) + len(mask), 0, 0, 0, 0) + rows + bytes(mask)


def png(image):
    out = io.BytesIO()
    image.save(out, 'PNG', optimize=True)
    return out.getvalue()


def icon(images):
    data = [png(i) if i.width == 256 else bitmap(i) for i in images]
    head = struct.pack('<HHH', 0, 1, len(images))
    at = len(head) + 16 * len(images)
    for image, entry in zip(images, data):
        head += struct.pack('<BBBBHHII', image.width % 256, image.height % 256, 0, 0, 1, 32, len(entry), at)
        at += len(entry)
    return head + b''.join(data)


def svg():
    edge, corner, slabs = shape(320)
    number = lambda v: f'{v / 10:.2f}'.rstrip('0').rstrip('.')
    side = number(320 - 2 * edge)
    body = ''.join(f'<polygon fill="{color}" points="{" ".join(f"{number(x)},{number(y)}" for x, y in points)}"/>' for color, points in slabs)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="256" height="256">'
            f'<rect x="{number(edge)}" y="{number(edge)}" width="{side}" height="{side}" rx="{number(corner)}" fill="{BLACK}"/>{body}</svg>\n')


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--look', type=Path)
    look = a.parse_args().look
    images = [picture(n) for n in SIZES]
    (ROOT / 'shell' / 'res' / 'icon.ico').write_bytes(icon(images))
    (ROOT / 'docs' / 'icon.svg').write_text(svg(), encoding='utf-8', newline='\n')
    if look:
        sheet = Image.new('RGB', (1240, 760), '#f3f4f4')
        for row, back in enumerate(('#ffffff', '#202324')):
            ImageDraw.Draw(sheet).rectangle((0, row * 170, 1240, row * 170 + 160), fill=back)
            x = 20
            for image in images[:9]:
                sheet.paste(image, (x, row * 170 + 80 - image.height // 2), image)
                x += image.width + 30
        x = 20
        for image in images[:4]:
            large = image.resize((image.width * 12,) * 2, Image.NEAREST)
            sheet.paste(large, (x, 350), large)
            x += large.width + 20
        sheet.save(look)


if __name__ == '__main__':
    main()
