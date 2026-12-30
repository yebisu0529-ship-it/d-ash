# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Plays in full screen on the first monitor and says how evenly pictures arrived. Covers the screen for about a minute,
so start it through tools/when_idle.py, which ends it as soon as somebody touches the PC:

  python tools/when_idle.py 120 3600 -- python tools/check_full.py <film> [monitor]
"""
import os
import re
import subprocess
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
FILM, MONITOR = sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else '0'
UHD = ROOT / 'build' / 'media' / 'uhd60_hevc.mp4'
CASES = [
    ('smooth, super resolution', FILM, ['--smooth', '2', '--upscale', '1', '--start', '5', '--seconds', '6']),
    ('film pictures only', FILM, ['--smooth', '0', '--upscale', '1', '--start', '5', '--seconds', '3']),
    ('with DLSS 5', FILM, ['--smooth', '2', '--upscale', '1', '--neural', '700', '--start', '5', '--seconds', '6']),
    ('with heavy subtitles', FILM, ['--smooth', '2', '--upscale', '1', '--start', '5', '--seconds', '6',
                                    '--subtitles', str(ROOT / 'build' / 'media' / 'karaoke.ass')]),
    ('4K at 60', UHD, ['--smooth', '2', '--upscale', '1', '--loop', '--seconds', '4']),
    ('in and out of full screen', FILM, ['--smooth', '2', '--upscale', '0', '--start', '5', '--seconds', '10', '--swap', '2']),
]
for number, (name, film, options) in enumerate(CASES):
    trace = ROOT / 'build' / 'run' / f'full{number}.csv'
    trace.parent.mkdir(parents=True, exist_ok=True)
    done = subprocess.run([ROOT / 'build/core/koma_play.exe', film, '--runtime', ROOT / 'dist/nvidia', '--monitor', MONITOR, '--full', *options],
                          capture_output=True, text=True, encoding='utf-8', errors='replace', env={**os.environ, 'KOMA_TRACE': str(trace)})
    print(f'== {name}')
    for line in done.stdout.splitlines():
        if re.search(r'pictures go to|level \d|300 ms|^\d.*fps .*->|^in |against|per picture', line):
            print('  ', line)
    told = subprocess.run([sys.executable, ROOT / 'tools/trace.py', trace], capture_output=True, text=True, encoding='utf-8')
    print('  ', told.stdout.strip().replace('\n', '\n   '), flush=True)
