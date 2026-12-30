# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Feeds damaged subtitles and fonts to the painter, compiled with AddressSanitizer and assertions.

  python tools/fuzz_paint.py [seconds] [seed]      60 seconds and seed 1, unless told otherwise

Builds libass that way first, and the program into build/paint-work/checked/. Four of them run at the same time, at idle
priority. Exit code 1 when one finds something; its report is printed, and the same seed finds it again.
"""
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.stdout.reconfigure(encoding='utf-8', errors='replace')
sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'core'))
import build as core

CHECKED = ROOT / 'build' / 'libass' / 'checked'
OUT = ROOT / 'build' / 'paint-work' / 'checked'
RUNNERS = 4


def build():
    subprocess.run([sys.executable, ROOT / 'tools' / 'build_libass.py', '--checked'], check=True)
    OUT.mkdir(parents=True, exist_ok=True)
    exe = OUT / 'koma_paint.exe'
    command = [core.LLVM / 'clang-cl.exe', '/nologo', '/std:c++20', '/EHsc', '/MT', '/utf-8', '-D_CRT_SECURE_NO_WARNINGS', '-DWIN32_LEAN_AND_MEAN', '-DNOMINMAX',
               *core.WARN, '/O1', '/Z7', '-fsanitize=address', f'-I{ROOT / "core" / "include"}', f'-I{core.SRC}', f'-imsvc{core.THIRD / "libass" / "include"}',
               f'-imsvc{core.FFMPEG / "include"}', *(core.SRC / f'{f}.cpp' for f in ('painter', 'util', 'main_koma_paint')), f'/Fo{OUT}\\', f'/Fe{exe}', '-fuse-ld=lld',
               '/link', '/DEBUG', f'/LIBPATH:{CHECKED / "lib"}', f'/LIBPATH:{core.FFMPEG / "bin"}', 'ass.lib', 'freetype.lib', 'fribidi.lib', 'harfbuzz.lib',
               'avcodec.lib', 'avfilter.lib', 'avutil.lib', 'gdi32.lib', 'user32.lib', 'advapi32.lib', 'ole32.lib', 'avrt.lib']
    if subprocess.run([str(c) for c in command]).returncode:
        sys.exit('the program does not compile')
    return exe


def main():
    seconds, seed = [int(a) for a in (sys.argv[1:] + ['60', '1'][len(sys.argv) - 1:])]
    exe = build()
    runtime = next(core.LLVM.parent.glob('lib/clang/*/lib/windows'))
    env = {**os.environ, 'PATH': f'{core.place("FFMPEG")};{runtime};{os.environ["PATH"]}'}

    def one(n):
        r = subprocess.run([str(exe), 'fuzz', str(seconds), str(seed * 1000 + n)], capture_output=True, text=True, encoding='utf-8', errors='replace', env=env)
        # What comes after this line is about FFmpeg, which frees something of its own when the program ends.
        found, _, _ = r.stdout.partition(' 0 failed')
        return found != r.stdout, (r.stdout + r.stderr)[-6000:], [l.strip() for l in r.stdout.splitlines() if 'damaged scripts' in l]

    good = True
    with ThreadPoolExecutor(RUNNERS) as pool:
        for n, (fine, text, lines) in enumerate(pool.map(one, range(RUNNERS))):
            print(f'seed {seed * 1000 + n}: ' + (' '.join(lines) if fine else f'FAILED\n{text}'), flush=True)
            good &= fine
    return 0 if good else 1


if __name__ == '__main__':
    sys.exit(main())
