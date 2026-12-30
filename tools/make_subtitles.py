# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Writes subtitles for the checks into a folder. Usage: make_subtitles.py <folder>

  karaoke.ass   gives the painter as much to do as the busiest songs: two lines, every letter with three glowing layers that
                grow and turn, and a star that flies away. One minute.
  layers.ass    two lines with the same words at the same time, at the top and at the bottom, and one in a font that only
                komaxx.ttf has
  komaxx.ttf    Impact under another name
  long.sup      a disc's picture from 10 s to 100 s. Its parts have times of their own, up to 100 ms before it begins.
"""
import struct
import sys
from pathlib import Path


def at(ms):
    return f'{ms // 3600000}:{ms // 60000 % 60:02d}:{ms // 1000 % 60:02d}.{ms // 10 % 100:02d}'


def line(begin, end, text, layer=0, margin=0):
    return f'Dialogue: {layer},{at(begin)},{at(end)},Default,,0,0,{margin},,{text}\n'


HEADER = '''[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080
ScaledBorderAndShadow: yes
YCbCr Matrix: None

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Yu Gothic,60,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,3,1,2,40,40,40,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
'''


def karaoke():
    out, fade = HEADER, '\\fad(300,300)'
    for begin in range(0, 60000, 6000):
        for y in (120, 1000):
            for i, letter in enumerate('きみとみたほしぞらのしたでうたをうたおう'):
                x, on = 100 + i * 86, 300 + i * 220
                place, grow = f'\\an5\\pos({x},{y})\\fs80', f'\\t({on},{on + 400},'
                out += line(begin, begin + 6000, f'{{{place}\\bord8\\blur12\\3c&HFF8000&\\1a&HFF&{fade}{grow}\\bord14\\blur20)}}{letter}', 0)
                out += line(begin, begin + 6000, f'{{{place}\\bord4\\blur3\\3c&H000000&{fade}{grow}\\fscx140\\fscy140)}}{letter}', 1)
                out += line(begin, begin + 6000, f'{{{place}\\bord0\\shad0{fade}{grow}\\fscx140\\fscy140\\frz20\\1c&H00FFFF&)}}{letter}', 2)
                out += line(begin + on, begin + on + 900, f'{{\\an5\\move({x},{y},{x + 60},{y - 60})\\fs40\\bord0\\blur4\\fad(0,600)\\p1}}'
                            'm 20 0 l 25 15 40 20 25 25 20 40 15 25 0 20 15 15', 3)
    return out


def layers():
    return HEADER + line(1000, 4000, '同じことば', 0, 60) + line(1000, 4000, '同じことば', 1, 900) + line(1000, 4000, '{\\an5\\fnKomaxx\\fs120}ANOTHER FONT')


def renamed(font, old, new):
    for encoding in ('utf-16-be', 'latin-1'):
        font = font.replace(old.encode(encoding), new.encode(encoding))
    return font


def long_picture():
    """Segments as they lie on a disc: "PG", when it is shown and when it is read, in 90 kHz, its kind, its length."""
    out = bytearray()

    def segment(ms, kind, payload=b''):
        out.extend(struct.pack('>2sIIBH', b'PG', ms * 90, 0, kind, len(payload)) + payload)

    def composition(ms, number, state, objects):
        segment(ms, 0x16, struct.pack('>HHBHBBBB', 1920, 1080, 16, number, state, 0, 0, len(objects)) + b''.join(struct.pack('>HBBHH', 0, 0, 0, *o) for o in objects))

    width, height = 600, 60
    row = bytes([0, 0xC0 | width >> 8, width & 255, 1, 0, 0])
    composition(10000, 1, 0x80, [(660, 960)])
    segment(9960, 0x17, struct.pack('>BBHHHH', 1, 0, 660, 960, width, height))
    segment(9900, 0x14, bytes([0, 0, 1, 235, 128, 128, 255]))
    segment(9940, 0x15, struct.pack('>HBBBHHH', 0, 0, 0xC0, 0, len(row) * height + 4, width, height) + row * height)
    segment(9940, 0x80)
    composition(100000, 2, 0, [])
    segment(99940, 0x80)
    return bytes(out)


folder = Path(sys.argv[1])
(folder / 'karaoke.ass').write_text(karaoke(), encoding='utf-8', newline='\n')
(folder / 'layers.ass').write_text(layers(), encoding='utf-8', newline='\n')
(folder / 'komaxx.ttf').write_bytes(renamed(Path('C:/Windows/Fonts/impact.ttf').read_bytes(), 'Impact', 'Komaxx'))
(folder / 'long.sup').write_bytes(long_picture())
