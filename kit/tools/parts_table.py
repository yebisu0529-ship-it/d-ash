# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Writes src/parts/table.rs: where each of NVIDIA's libraries lies inside of the archives on NVIDIA's servers.

  python kit/tools/parts_table.py

For a new version change the addresses here and the hashes in tools/fetch.py, which is where they are checked for the first
time. This reads only the directories of the archives, some 100 KB.
"""
import re
import struct
import urllib.request
from pathlib import Path

KIT = Path(__file__).resolve().parent.parent
WHEEL = 'https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.1.0-cp312-abi3-win_amd64.whl'
REMIX = 'https://github.com/NVIDIAGameWorks/rtx-remix/releases/download/remix-1.6.1/rtx-remix-for-x64-games-release-remix-1.6.1.zip'
DEFLATED = 8


def piece(address, first, last):
    """Some servers do not know `the last 100 bytes`, so both ends are said."""
    request = urllib.request.Request(address, headers={'Range': f'bytes={first}-{last}'})
    with urllib.request.urlopen(request, timeout=30) as answer:
        assert answer.status == 206, f'{answer.status} instead of a part'
        return answer.read(), int(answer.headers['Content-Range'].rsplit('/')[-1])


def members(address):
    """Name, compression, packed and real size, and where the head of each member is."""
    _, size = piece(address, 0, 0)
    tail, _ = piece(address, max(size - 65557, 0), size - 1)
    end = tail.rindex(b'PK\5\6')
    count, length, start = struct.unpack('<HII', tail[end + 10:end + 20])
    directory, _ = piece(address, start, start + length - 1)
    at = 0
    for _ in range(count):
        assert directory[at:at + 4] == b'PK\1\2'
        method, = struct.unpack('<H', directory[at + 10:at + 12])
        packed, real, name, extra, comment = struct.unpack('<IIHHH', directory[at + 20:at + 34])
        head, = struct.unpack('<I', directory[at + 42:at + 46])
        yield directory[at + 46:at + 46 + name].decode(), method, packed, real, head
        at += 46 + name + extra + comment


def main():
    hashes = dict(re.findall(r"'(?:[^']*/)?([^'/]+\.dll)': \(NVIDIA, '([0-9a-f]{64})'\)",
                             (KIT.parent / 'tools/fetch.py').read_text(encoding='utf-8')))
    found = []
    for constant, address in (('WHEEL', WHEEL), ('REMIX', REMIX)):
        for path, method, packed, real, head in members(address):
            name = path.rsplit('/', 1)[-1]
            if name in hashes and not any(name == other[1] for other in found):
                assert method == DEFLATED, f'{name} is packed in another way'
                start, _ = piece(address, head, head + 29)
                before = 30 + sum(struct.unpack('<HH', start[26:30]))
                found.append((packed, name, constant, head + before, real))
    assert len(found) == len(hashes), f'not found: {hashes.keys() - {name for _, name, *_ in found}}'
    lines = ''.join(f'    Part {{\n        name: "{name}",\n        archive: {constant},\n        at: {at},\n        packed: {packed},\n'
                    f'        bytes: {real},\n        sha256: "{hashes[name]}",\n    }},\n'
                    for packed, name, constant, at, real in sorted(found, reverse=True))
    text = f'''//! Made by `tools/parts_table.py`. The largest ones come first, so that the last one to arrive is a small one.

use super::Part;

const WHEEL: &str = "{WHEEL}";
const REMIX: &str = "{REMIX}";

pub const PARTS: [Part; {len(found)}] = [
{lines}];
'''
    (KIT / 'src/parts/table.rs').write_text(text, encoding='utf-8', newline='\n')
    print(f'{len(found)} libraries, {sum(p for p, *_ in found):,} bytes to fetch, {sum(f[4] for f in found):,} on the disk')


if __name__ == '__main__':
    main()
