# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""What the Explorer of Windows shows about a program: its icon, name, and version."""
import re
import subprocess
import sys
from pathlib import Path

from places import ROOT, place


def found(file, pattern):
    match = re.search(pattern, (ROOT / file).read_text(encoding='utf-8'), re.MULTILINE)
    if not match:
        sys.exit(f'{file} has changed: {pattern} is not in it')
    return match[1]


def name():
    return found('kit/src/lib.rs', r'^macro_rules! name \{[^"]*"([^"]+)"')


def home():
    return found('kit/src/lib.rs', r'^pub const HOME: &str = "([^"]+)";')


def version():
    return found('shell/Cargo.toml', r'^version = "(\d+\.\d+\.\d+)"')


COPYRIGHT = 'Copyright (C) 2026 Studio Yebisu. GPL-3.0-or-later'
# Names of files in every language, also for the libraries that a program loads.
MANIFEST = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
'''


def properties(folder, file, what, program=False):
    """Makes the .res to link `file` with. A program also gets the icon and a manifest."""
    numbers = version().replace('.', ',') + ',0'
    values = {'FileDescription': f'{name()} - {what}', 'FileVersion': version(), 'InternalName': file, 'LegalCopyright': COPYRIGHT,
              'OriginalFilename': file, 'ProductName': name(), 'ProductVersion': version()}
    lines = '\n'.join(f'      VALUE "{k}", "{v}"' for k, v in values.items())
    if program:
        (folder / f'{file}.manifest').write_text(MANIFEST, encoding='utf-8', newline='\n')
    extra = f'1 ICON "{(ROOT / "shell/res/icon.ico").as_posix()}"\n1 24 "{(folder / file).as_posix()}.manifest"' if program else ''
    text = f'''{extra}
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE {2 if file.endswith('.dll') else 1}
{{
  BLOCK "StringFileInfo"
  {{
    BLOCK "041104B0"
    {{
{lines}
    }}
  }}
  BLOCK "VarFileInfo"
  {{
    VALUE "Translation", 0x411, 1200
  }}
}}
'''
    source, made = folder / f'{file}.rc', folder / f'{file}.res'
    source.write_text(text, encoding='utf-8')
    done = subprocess.run([place('LLVM') / 'llvm-rc.exe', '/C', '65001', '/FO', made, source], capture_output=True, text=True)
    if done.returncode:
        sys.exit(f'llvm-rc: {done.stdout}{done.stderr}')
    return made
