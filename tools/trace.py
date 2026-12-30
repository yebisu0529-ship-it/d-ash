# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Summarises a KOMA_TRACE file: how evenly pictures reached the monitor, and how far they were from the sound.

  python tools/trace.py <file> [lines of the timeline]
"""
import csv
import sys
from collections import Counter

rows = list(csv.DictReader(open(sys.argv[1])))
sent = [r for r in rows if r['what'] == 'sent']
seen = [r for r in rows if r['what'] == 'seen']
if len(sent) < 3:
    sys.exit('too few flips')
if len(seen) > 2:
    missed = Counter(int(r['seen']) - int(r['expect']) for r in seen)
    steps = Counter(int(b['seen']) - int(a['seen']) for a, b in zip(seen, seen[1:]) if int(b['id']) == int(a['id']) + 1)
    print(f'{len(sent)} flips sent, {len(seen)} reported by the monitor')
    print('refreshes late (+) or early (-):', dict(sorted(missed.items())))
    print('refreshes between neighbours:   ', dict(sorted(steps.items())))
first = [b for a, b in zip([{'media_ms': ''}] + sent, sent) if b['media_ms'] != a['media_ms']]     # not when a picture is sent once more
av = sorted(abs(float(r['av_ms'])) for r in first if r['new_run'] == '0')
if av:
    print(f'against sound: median {av[len(av) // 2]:.1f}, 99 % {av[len(av) * 99 // 100]:.1f}, max {av[-1]:.1f} ms')
if len(sys.argv) > 2:
    start = float(sent[0]['at_ms'])
    for r in sent[:int(sys.argv[2])]:
        print(f"{float(r['at_ms']) - start:8.1f} ms  id {r['id']:>5}  {'again' if r['again'] == '1' else '     '}  ready {r['ready']:>3}  media {float(r['media_ms']):9.1f}  "
              f"against sound {float(r['av_ms']):7.1f}  planned {r['planned']} slips {r['slips']} total {r['total']}{'  start' if r['new_run'] == '1' else ''}")
