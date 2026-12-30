# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Lists the flips of a KOMA_TRACE file where picture and sound moved against each other."""
import csv, sys
rows = [r for r in csv.DictReader(open(sys.argv[1])) if r['what'] == 'sent' and r['again'] == '0']
start, before = float(rows[0]['at_ms']), None
for r in rows:
    av = float(r['av_ms'])
    if before is None or r['new_run'] == '1' or abs(av - before) > float(sys.argv[2] if len(sys.argv) > 2 else 8):
        print(f"{float(r['at_ms']) - start:8.0f} ms  id {r['id']:>5}  ready {r['ready']:>3}  media {float(r['media_ms']):8.0f}  against sound {av:7.1f}"
              f"  planned {r['planned']} slips {r['slips']} total {r['total']}{'  START' if r['new_run'] == '1' else ''}")
    before = av
print(len(rows), 'flips sent')
