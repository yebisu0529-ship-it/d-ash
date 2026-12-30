# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Where the tools are that KOMA is built with. They are looked for where their installers put them. The environment comes first,
for example KOMA_CUDA, and then the lines `CUDA = <folder>` of the file places.local in the root, which is not in the repository.

  python tools/places.py          shows all of them
  python tools/places.py LLVM     one
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAMS, PROGRAMS_X86 = Path(os.environ.get('ProgramFiles', 'C:/Program Files')), Path(os.environ.get('ProgramFiles(x86)', 'C:/Program Files (x86)'))


def newest(folder, pattern):
    """The match with the highest version in its name."""
    return max(folder.glob(pattern), key=lambda p: [int(n) for n in re.findall(r'\d+', str(p.relative_to(folder)))], default=None)


def with_program(name):
    found = shutil.which(name)
    return Path(found).parent if found else None


def msvc():
    vswhere = PROGRAMS_X86 / 'Microsoft Visual Studio/Installer/vswhere.exe'
    if not vswhere.exists():
        return None
    out = subprocess.run([vswhere, '-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
                          '-property', 'installationPath'], capture_output=True, text=True).stdout.strip()
    return newest(Path(out) / 'VC/Tools/MSVC', '*') if out else None


def sdk():
    fxc = newest(PROGRAMS_X86 / 'Windows Kits/10/bin', '10.*/x64/fxc.exe')
    return fxc.parent if fxc else None


SEARCH = {
    'LLVM': ('folder with clang-cl, 19 or newer', lambda: next((f for f in (PROGRAMS / 'LLVM/bin',) if f.exists()), None) or with_program('clang-cl.exe')),
    'CUDA': ('the CUDA Toolkit, 13.3 or newer', lambda: os.environ.get('CUDA_PATH')),
    'MSVC': ('the C++ tools of Visual Studio, a version that nvcc accepts', msvc),
    'SDK': ('folder with fxc of the Windows SDK', sdk),
    'BLOOD': ('folder with the Blood compiler, https://github.com/anomalyco/blood', lambda: with_program('blood.exe')),
    'BASH': ('bash of Git for Windows', lambda: next((f for f in (PROGRAMS / 'Git/bin/bash.exe',) if f.exists()), None)),
    'CARGO': ('cargo', lambda: shutil.which('cargo') or Path.home() / '.cargo/bin/cargo.exe'),
    'FFMPEG': ('folder with a full shared build of FFmpeg 9 that has libx264, only for the checks', lambda: with_program('ffmpeg.exe')),
}


def local():
    file = ROOT / 'places.local'
    lines = file.read_text(encoding='utf-8').splitlines() if file.exists() else []
    return {name.strip(): value.strip() for name, _, value in (line.partition('=') for line in lines) if value}


def place(name):
    what, search = SEARCH[name]
    found = os.environ.get(f'KOMA_{name}') or local().get(name) or search()
    if not found or not Path(found).exists():
        sys.exit(f'{name} was not found: {what}. Set KOMA_{name}, or write `{name} = ...` into places.local.')
    return Path(found)


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    if len(sys.argv) > 1:
        print(place(sys.argv[1]).as_posix())
    else:
        for name in SEARCH:
            print(f'{name:7} {place(name)}')
