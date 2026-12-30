# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Puts the note about the licence at the top of every source file. The GPL wants it there because of the permission for
NVIDIA's libraries.

  python tools/headers.py            adds it where it is missing
  python tools/headers.py --check    only names the files without it
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTE = ('SPDX-License-Identifier: GPL-3.0-or-later',
        "Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt")
MARK = {**dict.fromkeys(('.c', '.cpp', '.h', '.cu', '.hlsl', '.rs', '.blood'), '// '), **dict.fromkeys(('.py', '.sh'), '# ')}


def sources():
    listed = subprocess.run(['git', 'ls-files', '--cached', '--others', '--exclude-standard'], cwd=ROOT, capture_output=True, text=True, encoding='utf-8', check=True)
    return [ROOT / name for name in listed.stdout.splitlines() if Path(name).suffix in MARK and (ROOT / name).exists()]


def without_note():
    return [f for f in sources() if NOTE[0] not in f.read_text(encoding='utf-8')[:400]]


def add(file):
    text = file.read_bytes().decode('utf-8')
    end = '\r\n' if '\r\n' in text[:2000] else '\n'
    note = ''.join(MARK[file.suffix] + line + end for line in NOTE)
    first, _, rest = text.partition(end)
    text = first + end + note + rest if first.startswith('#!') else note + text
    file.write_bytes(text.encode('utf-8'))


def main():
    missing = without_note()
    only = [ROOT / a for a in sys.argv[1:] if not a.startswith('--')]
    missing = [f for f in missing if not only or any(o == f or o in f.parents for o in only)]
    if '--check' in sys.argv:
        print(*(f.relative_to(ROOT).as_posix() for f in missing), sep='\n')
        return 1 if missing else 0
    for f in missing:
        add(f)
    print(f'{len(missing)} files have the note now')
    return 0


if __name__ == '__main__':
    sys.exit(main())
