# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Makes the FFmpeg of the package in a container, and packs it into build/downloads/ for tools/fetch.py. About ten minutes.

  python tools/ffmpeg/build.py [--wsl <distribution>]     the distribution of WSL that has Docker, when it is not on this PC

README.md beside this file says what is in it.
"""
import argparse
import re
import shutil
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import fetch

IMAGE = 'debian:trixie-slim'
WORK = fetch.ROOT / 'build' / 'ffmpeg'
GITHUB = 'https://github.com/{}/archive/{}.tar.gz'
SOURCES = {     # name: (repository, commit, sha256 of the archive that GitHub makes of it)
    'ffmpeg': ('FFmpeg/FFmpeg', '8cae55430ea92043a11c43772bb6b8c47d2a6fde', '1f05701e4e147fa74371f1f6e678a32373247d7d9e3e8fa1e4deea8e9fce2b84'),
    'dav1d': ('videolan/dav1d', '5d6387559f488f5f5216b8d057a917979c768e2b', '243b9d1f7b5c9e1b39ef9226283d20376e361e9ad4a40e4613576398778f7853'),
    'libaribcaption': ('xqq/libaribcaption', 'f1fb3be467dab1418a114439e2e74924d93bfbb0', '1617289c9b15fe9e7dc19b4db9e90744dbdc1c4f38146b30e5ee71799b7264a0'),
    'libxml2': ('GNOME/libxml2', '83ef3a465137a5cbddd9a41a3f426ffb105d6510', '51e136be877cce20790d79692441a566c0710ad8a48c0a27f4c3b40be4341040'),
    'zlib': ('madler/zlib', '3a4e51569cbdf19726935cd308e69d395d051935', '26e00dca289fe8faaf881c2103e28bd522b544e5de4f57c998ced27876d76c23'),
    'nv-codec-headers': ('FFmpeg/nv-codec-headers', 'ced4f8eba3ba5dd431932cba17928f0dffdaeb2b', '625ddd8f2a603699fdba101bebcde0e7a97bcc7b8a82ec7f45a7d06d61336597'),
}


LICENCES = {'ffmpeg': 'COPYING.LGPLv2.1', 'dav1d': 'COPYING', 'libaribcaption': 'LICENSE', 'libxml2': 'Copyright', 'zlib': 'LICENSE',
            'nv-codec-headers': 'include/ffnvcodec/nvEncodeAPI.h'}


def fetch_sources():
    """The archives, by their names in the container."""
    folder = WORK / 'sources'
    for name, (repository, commit, wanted) in SOURCES.items():
        target = folder / f'{name}-{commit}.tar.gz'
        if not fetch.good(target, wanted):
            fetch.download(GITHUB.format(repository, commit), target, wanted)
    return sorted(folder.glob('*.tar.gz'))


def in_wsl(path):
    return re.sub(r'^([A-Za-z]):', lambda m: f'/mnt/{m[1].lower()}', path.as_posix())


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--wsl')
    wsl = a.parse_args().wsl
    fetch_sources()
    for script in ('build.sh', 'finish.sh'):
        shutil.copyfile(HERE / script, WORK / script)       # it runs for a while, and must not change meanwhile
    command = ['docker', 'run', '--rm', '-v', f'{(in_wsl if wsl else str)(WORK)}:/work', IMAGE, 'sh', '/work/build.sh']
    if subprocess.run((['wsl.exe', '-d', wsl, '--exec'] if wsl else []) + command).returncode:
        sys.exit('FFmpeg was not built')
    pack()


def pack():
    """In the same form each time, so that the same files give the same archive."""
    for part, file in LICENCES.items():
        with tarfile.open(WORK / 'sources' / f'{part}-{SOURCES[part][1]}.tar.gz') as archive:
            text = archive.extractfile(f'{archive.next().name.split("/")[0]}/{file}').read().decode('utf-8')
        if file.endswith('.h'):
            text = text[:text.index('*/') + 2] + '\n'
        (WORK / 'out/licences' / f'{"FFmpeg" if part == "ffmpeg" else part}.txt').write_text(text, encoding='utf-8', newline='\n')
    name = f'ffmpeg-{SOURCES["ffmpeg"][1][:10]}-win64-lgpl'
    target = fetch.KEEP / f'{name}.zip'
    with zipfile.ZipFile(target, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in sorted((WORK / 'out').rglob('*')):
            if f.is_file() and f.suffix != '.def':
                entry = zipfile.ZipInfo(f'{name}/{f.relative_to(WORK / "out").as_posix()}', (2026, 1, 1, 0, 0, 0))
                entry.compress_type, entry.external_attr = zipfile.ZIP_DEFLATED, 0o644 << 16
                z.writestr(entry, f.read_bytes())
    print(f'{target}  {target.stat().st_size / 1e6:.1f} MB\nsha256 {fetch.digest(target)}')


if __name__ == '__main__':
    main()
