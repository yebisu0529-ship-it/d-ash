# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Builds all of KOMA.

  python tools/build.py                  whatever has changed, for the processor and the cards of this PC, into dist/
  python tools/build.py --test           also runs the tests of the Blood planner and the Rust crates
  python tools/build.py --into <folder>  somewhere else, to try it while the one in dist/ stays as it is
  python tools/build.py --everyone       for every PC that KOMA is meant for, into build/everyone/try; tools/release.py
                                         makes the package of it

Run tools/fetch.py and then tools/build_libass.py once before, the latter with --everyone as well for the last line.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.dont_write_bytecode = True
from places import ROOT, place
from properties import name

sys.stdout.reconfigure(encoding='utf-8')
DIST, PACE, SHELL = ROOT / 'dist', ROOT / 'pace', ROOT / 'shell'
FFMPEG = ROOT / 'third_party' / 'ffmpeg' / 'bin'
TARGET = 'x86_64-pc-windows-msvc'
# What the program is called inside of the package, and where cargo and core/build.py leave it.
PROGRAM = f'{name()}.exe'


def run(*command, cwd=ROOT, env=None):
    print('>', *(str(c) for c in command), flush=True)
    if subprocess.run([str(c) for c in command], cwd=cwd, env={**os.environ, **(env or {})}).returncode:
        sys.exit(f'failed: {command[0]}')


def older(target, sources):
    return not target.exists() or target.stat().st_mtime < max(s.stat().st_mtime for s in sources)


def put(source, target):
    """Copies a file that has changed, also over one that is in use."""
    if target.exists() and target.stat().st_size == source.stat().st_size and target.read_bytes() == source.read_bytes():
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    try:
        shutil.copy2(source, target)
    except PermissionError:
        # Windows lets a loaded file be renamed, and the running player keeps the old one.
        target.rename(target.with_name(f'{target.name}.old-{os.getpid()}'))
        shutil.copy2(source, target)
    print(f'  {target}')


def build(everyone=False, test=False):
    """Compiles whatever has changed. Returns the program and the files it needs beside it or in bin/, as {name: file}."""
    pace = PACE / 'out' / 'koma_pace.dll'
    if test or older(pace, [*PACE.glob('*.blood'), *PACE.glob('package.*'), PACE / 'cc.c', PACE / 'build.sh']):
        run(place('BASH'), 'pace/build.sh')
    run(sys.executable, 'core/build.py', *(['--everyone'] if everyone else []))
    core = ROOT / 'build' / ('everyone/core' if everyone else 'core')

    cargo, target, env = place('CARGO'), SHELL / 'target', {'KOMA_LLVM': str(place('LLVM'))}
    if everyone:
        # The program itself runs on every processor, so that it can say when one is too old for the core. And where this PC keeps
        # its sources is nobody's business.
        hidden = [f'--remap-path-prefix={Path.home() / ".cargo"}=cargo', f'--remap-path-prefix={ROOT}=koma']
        target = target / 'everyone'
        env['CARGO_ENCODED_RUSTFLAGS'] = '\x1f'.join(['-Ctarget-feature=+crt-static', *hidden, '-Clink-arg=/DEBUG:NONE'])
    if test:
        for crate in (ROOT / 'kit', SHELL):
            run(cargo, 'test', '--offline', '-j', '8', cwd=crate, env=env)
    run(cargo, 'build', '--release', '--offline', '-j', '8', '--target-dir', target, cwd=SHELL, env=env)

    fribidi = ROOT / 'third_party/libass' / ('lib-everyone' if everyone else 'lib') / 'fribidi.dll'
    libraries = {f.name: f for f in (*FFMPEG.glob('*.dll'), fribidi)}
    beside = {'koma_core.dll': core / 'koma_core.dll', 'koma_export.exe': core / 'koma_export.exe', 'koma_pace.dll': pace, **libraries}
    for file in ('koma_pace.dll', *libraries):
        put(beside[file], core / file)      # for the test programs
    return target / TARGET / 'release' / 'koma.exe', beside


def link_nvidia(folder):
    """A link to the libraries, so removing it must not remove what is in it: rmdir, never rm -r."""
    if not folder.exists():
        run('cmd', '/c', 'mklink', '/J', folder, DIST / 'nvidia')


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--test', action='store_true')
    a.add_argument('--everyone', action='store_true')
    a.add_argument('--into', type=Path)
    args = a.parse_args()
    into = (args.into or (ROOT / 'build' / 'everyone' / 'try' if args.everyone else DIST)).resolve()

    program, beside = build(args.everyone, args.test)
    into.mkdir(parents=True, exist_ok=True)
    # Only what `put` has renamed itself.
    for stale in into.glob('*.old-*'):
        if re.fullmatch(r'(.+)\.old-\d+', stale.name) and stale.name.rsplit('.old-', 1)[0] in {PROGRAM, 'koma.exe', *beside}:
            try:
                stale.unlink()
            except PermissionError:
                pass
    put(program, into / PROGRAM)
    if (into / 'koma.exe').exists():
        put(program, into / 'koma.exe')     # its name until 0.9; links to it go on working
    for file, source in beside.items():
        put(source, into / file)
    if into != DIST:
        link_nvidia(into / 'nvidia')
    if not (DIST / 'nvidia' / 'NVVideoEffects.dll').exists():
        print('dist/nvidia is empty: run tools/fetch.py, or let the program fetch them')
    print(f'ready: {into / PROGRAM}')


if __name__ == '__main__':
    main()
