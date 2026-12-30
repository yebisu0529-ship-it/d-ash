# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Makes what is published, into build/release/.

  python tools/release.py            the package for viewers, <name>-<version>-win64.zip, with everything in it checked
  python tools/release.py --sources  and everything it is made of, <name>-<version>-sources.zip: the repository with the sources
                                     of the libraries where its scripts look for them
  python tools/release.py --code "What has changed"
                                     instead of all that: the next commit of the public repository, on top of what is there now

Nothing here publishes anything.
"""
import argparse
import hashlib
import importlib.util
import json
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True
import fetch
import headers
from build import PROGRAM, SHELL, TARGET, build
from places import ROOT, place
from properties import home, name, version

NAME, VERSION = name(), version()
OUT = ROOT / 'build' / 'release'
PACKAGE = OUT / NAME
TEXTS = ROOT / 'docs' / 'package'
THIRD, KEEP = fetch.THIRD, fetch.KEEP
LLVM = place('LLVM')

spec = importlib.util.spec_from_file_location('ffmpeg_build', ROOT / 'tools/ffmpeg/build.py')
ffmpeg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ffmpeg)

# What comes with every Windows 10. The C runtime (ucrt) does, the one of the compiler (vcruntime140.dll) does not.
WINDOWS = set('''advapi32 avrt bcrypt bcryptprimitives cfgmgr32 combase crypt32 d2d1 d3d11 d3d12 dcomp dnsapi dwmapi dwrite dxgi gdi32 imm32
    iphlpapi kernel32 msimg32 ncrypt normaliz ntdll ole32 oleaut32 powrprof propsys rpcrt4 secur32 shell32 shlwapi user32 userenv usp10
    windowscodecs winhttp ws2_32'''.split())
WINDOWS_SETS = re.compile(r'api-ms-win-(crt-[a-z]+-l1-1-0|core-synch-l1-2-0|core-winrt-(error-)?l1-1-0|core-winrt-string-l1-1-0)')
# There since the first Windows 10, but in no import library.
UNLISTED = {'ProcessPrng'}
LATE = {'nvcuda'}


def output(*command, cwd=ROOT):
    done = subprocess.run([str(c) for c in command], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace')
    if done.returncode:
        sys.exit(f'failed: {command[0]}\n{done.stderr[-2000:]}')
    return done.stdout


def terms():
    """What the program lets the viewer agree to."""
    found = re.findall(r'name: "([^"]+)",\s+address: "(https://[^"]+)"', (ROOT / 'kit/src/parts/mod.rs').read_text(encoding='utf-8'))
    if len(found) < 4:
        sys.exit("NVIDIA's terms are not in kit/src/parts/mod.rs any more")
    return '\n'.join(f'  {name}\n  {address}' for name, address in found)


def fill(text):
    values = {'{NAME}': NAME, '{VERSION}': VERSION, '{HOME}': home(), '{TERMS}': terms()}
    return re.sub(r'\{[A-Z]+\}', lambda m: values[m[0]], text)


def write(path, text):
    """With the line ends and the mark that every editor of Windows understands."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text.replace('\r\n', '\n'), encoding='utf-8-sig', newline='\r\n')


# ---------------------------------------------------------------- licences

def crates():
    """The crates that are compiled into the program, with the texts of their licences."""
    graph = json.loads(output(place('CARGO'), 'metadata', '--offline', '--format-version', '1', '--filter-platform', TARGET, cwd=SHELL))
    packages = {p['id']: p for p in graph['packages']}
    nodes = {n['id']: n for n in graph['resolve']['nodes']}
    seen, todo = set(), [graph['resolve']['root']]
    while todo:
        here = todo.pop()
        if here in seen or any('proc-macro' in t['kind'] for t in packages[here]['targets']):
            continue
        seen.add(here)
        todo += [d['pkg'] for d in nodes[here]['deps'] if any(k['kind'] is None for k in d['dep_kinds'])]
    return sorted((packages[p] for p in seen if packages[p]['source']), key=lambda p: p['name'])


def licence_files(folder):
    return sorted(f for f in folder.iterdir() if f.is_file() and re.match(r'(?i)(licen[cs]e|copying|notice|unlicense)', f.name))


def rust_text():
    parts, texts = [], {}
    for p in crates():
        parts.append(f'{p["name"]} {p["version"]}    {p["license"]}    {p["repository"] or ""}')
        files = licence_files(Path(p['manifest_path']).parent)
        if not files:
            sys.exit(f'{p["name"]} comes without the text of its licence')
        for f in files:
            texts.setdefault(re.sub(r'\s+', ' ', f.read_text(encoding='utf-8', errors='replace')).strip(), (f, []))[1].append(p['name'])
    sysroot = Path(output(place('CARGO').with_name('rustc.exe'), '--print', 'sysroot', cwd=SHELL).strip())
    release = output(place('CARGO').with_name('rustc.exe'), '--version', cwd=SHELL).strip()
    standard = sysroot / 'share/doc/rust/licenses'
    head = (f'The program is written in Rust. These crates are compiled into it, and the standard library of {release} (MIT OR Apache-2.0,\n'
            'https://github.com/rust-lang/rust).\n\n' + '\n'.join(parts))
    body = [f'{"=" * 100}\n{", ".join(sorted(set(users)))}\n{"=" * 100}\n\n{f.read_text(encoding="utf-8", errors="replace").strip()}' for f, users in texts.values()]
    for f in ('MIT.txt', 'Apache-2.0.txt'):
        if (standard / f).exists():
            body.append(f'{"=" * 100}\nRust standard library\n{"=" * 100}\n\n{(standard / f).read_text(encoding="utf-8").strip()}')
    return head + '\n\n\n' + '\n\n\n'.join(body) + '\n'


def licences(folder):
    read = lambda *parts: Path(*parts).read_text(encoding='utf-8', errors='replace')
    numbers = {Path(url).name.split('-')[0]: re.search(r'-([\d.]+)\.tar', url)[1] for url in fetch.SOURCES}
    library = lambda label: f'{label} {numbers[label.lower()]}'
    blood = place('BLOOD').parent

    def part(file, source, terms):
        version = f' {ffmpeg.SOURCES[source][1][:10]}' if source else ''
        return f'{file}.txt', read(THIRD, f'ffmpeg/licences/{file}.txt'), file.replace('-runtime', '') + version, terms
    files = [
        (f'{NAME}.txt', read(ROOT, 'LICENSE'), f'{NAME} itself', 'GPL-3.0-or-later'),
        (f'{NAME}-NVIDIA-exception.txt', read(ROOT, 'LICENSE-NVIDIA-EXCEPTION.txt'), '', 'and a permission to combine it with NVIDIA\'s libraries'),
        *(part(*entry) for entry in (
            ('FFmpeg', 'ffmpeg', 'LGPL-2.1-or-later. The six DLLs av*.dll and sw*.dll; you may replace them with your own'),
            ('dav1d', 'dav1d', 'BSD-2-Clause, in avcodec-63.dll'),
            ('libaribcaption', 'libaribcaption', 'MIT, in avcodec-63.dll'),
            ('libxml2', 'libxml2', 'MIT, in avformat-63.dll'),
            ('zlib', 'zlib', 'Zlib, in the DLLs of FFmpeg'),
            ('nv-codec-headers', 'nv-codec-headers', 'MIT, headers for FFmpeg'),
            ('MinGW-w64', None, 'its runtime, in the DLLs of FFmpeg'),
            ('GCC-runtime', None, 'GPL-3.0-or-later with the GCC Runtime Library Exception, in the DLLs of FFmpeg'))),
        ('libass.txt', read(THIRD, 'libass/LICENSE.ass.txt'), library('libass'), 'ISC, with small changes: tools/build_libass.py'),
        ('FreeType.txt', read(THIRD, 'libass/LICENSE.freetype.txt'), library('FreeType'), 'FreeType License. Portions of this software are copyright (C) 1996-2026 The FreeType Project (https://freetype.org)'),
        ('FriBidi.txt', read(THIRD, 'libass/LICENSE.fribidi.txt'), library('FriBidi'), 'LGPL-2.1-or-later. fribidi.dll; you may replace it with your own'),
        ('HarfBuzz.txt', read(THIRD, 'libass/LICENSE.harfbuzz.txt'), library('HarfBuzz'), 'MIT'),
        ('Blood.txt', read(blood, 'LICENSE'), 'Runtime of the language Blood', 'MIT'),
        ('Rust.txt', rust_text(), 'Rust and its crates', 'mostly MIT OR Apache-2.0'),
        ('NVIDIA.txt', fill(read(TEXTS, 'NVIDIA.txt')) + '\n\n' + read(THIRD, 'vfx/LICENSE').strip() + '\n\n\n' + optical_flow_text() + '\n',
         'NVIDIA', 'what is used of NVIDIA, and under which terms'),
        ('NVIDIA-RTX-SDKs.txt', read(THIRD, 'ngx/LICENSE.txt'), '', 'NVIDIA RTX SDKs License, for the part of the NGX SDK in koma_core.dll and koma_export.exe'),
    ]
    index = [f'What {NAME} {VERSION} consists of, and under which terms.', '',
             f'The sources of {NAME} and of the libraries are at', f'{home()}/releases/tag/v{VERSION}', '']
    for file, text, what, terms in files:
        write(folder / file, text)
        index.append(f'{what:34} {terms}\n{"":34} -> {file}')
    write(folder / 'README.txt', '\n'.join(index) + '\n')


def optical_flow_text():
    """It stands at the head of the header."""
    text = (THIRD / 'nvof/nvOpticalFlowCuda.h').read_text(encoding='utf-8', errors='replace')
    comment = re.match(r'\s*/\*(.*?)\*/', text, re.DOTALL)[1]
    return 'NVIDIA Optical Flow SDK, headers\n' + '\n'.join(line.strip().lstrip('*').strip() for line in comment.splitlines()).strip()


# ---------------------------------------------------------------- checks

def imports(file):
    """{library: names}, and which of them are loaded late."""
    found, late, here, delayed = {}, set(), None, False
    for line in output(LLVM / 'llvm-readobj.exe', '--coff-imports', file).splitlines():
        if line.startswith(('Import', 'DelayImport')):
            delayed = line.startswith('Delay')
        elif match := re.match(r'\s+Name: (.+)', line):
            here = match[1].lower().removesuffix('.dll')
            found.setdefault(here, set())
            if delayed:
                late.add(here)
        elif match := re.match(r'\s+Symbol: (\S+)? ?\(', line):
            if match[1]:
                found[here].add(match[1])
    return found, late


def exports(file):
    return set(re.findall(r'^\s+Name: (\S+)', output(LLVM / 'llvm-readobj.exe', '--coff-exports', file), re.MULTILINE))


def known_functions():
    """Everything that the Windows SDK for Windows 10 can link to."""
    tools = place('SDK')                # .../bin/10.0.19041.0/x64
    folder = tools.parents[2] / 'Lib' / tools.parent.name
    names = set()
    for part in ('um', 'ucrt'):
        libs = sorted((folder / part / 'x64').glob('*.lib', case_sensitive=False))
        for i in range(0, len(libs), 100):
            done = subprocess.run([LLVM / 'llvm-nm.exe', '--extern-only', '--format=just-symbols', *libs[i:i + 100]], capture_output=True, text=True, errors='replace')
            names.update(line.removeprefix('__imp_') for line in done.stdout.splitlines())
    # The C runtime has more than its import library says.
    return names | exports(tools.parents[2] / 'Redist' / tools.parent.name / 'ucrt/DLLs/x64/ucrtbase.dll')


def tells_about_this_pc(folder):
    """Where a file names a folder of this PC or an address of its user."""
    mail = subprocess.run(['git', 'config', '--global', 'user.email'], capture_output=True, text=True).stdout.strip()
    private = [str(Path.home()), Path.home().as_posix(), str(ROOT), ROOT.as_posix(), *([mail] if '@' in mail and 'noreply' not in mail else [])]
    wrong = []
    for f in folder.rglob('*'):
        if f.is_file() and '.git' not in f.relative_to(folder).parts:
            data = f.read_bytes().lower()
            wrong += [f'{f.relative_to(folder)} contains {word}' for word in private if any(word.lower().encode(e) in data for e in ('utf-8', 'utf-16-le'))]
    return wrong


def check(folder):
    """Whether the package is complete, runs on the PCs it is meant for, and says nothing about this one."""
    wrong = []
    programs = [f for f in folder.rglob('*') if f.suffix in ('.exe', '.dll')]
    inside = {f.stem.lower(): exports(f) for f in programs if f.suffix == '.dll'}
    known = known_functions()
    for f in programs:
        found, late = imports(f)
        for library, names in found.items():
            if library in inside:
                if missing := names - inside[library]:
                    wrong.append(f'{f.name} needs {", ".join(sorted(missing))} of {library}.dll, which is another version')
            elif library in LATE:
                if library not in late:
                    wrong.append(f'{f.name} does not start without {library}.dll')
            elif library not in WINDOWS and not WINDOWS_SETS.fullmatch(library):
                wrong.append(f'{f.name} needs {library}.dll, which a PC may not have')
            elif missing := names - known - UNLISTED:
                wrong.append(f'{f.name} needs {", ".join(sorted(missing))} of {library}.dll, which the SDK for Windows 10 does not know')

    # FFmpeg asks the processor before it uses what is new.
    for f in (f for f in programs if not (THIRD / 'ffmpeg/bin' / f.name).exists()):
        code = output(LLVM / 'llvm-objdump.exe', '-d', '--no-show-raw-insn', f)
        if match := re.search(r'^.*(%zmm|%k[1-7]\b|%[xy]mm(1[6-9]|2\d|3[01])|\bvaes|gf2p8|\bsha(1|256)|\bclzero).*$', code, re.MULTILINE):
            wrong.append(f'{f.name} is compiled for newer processors: {match[0].strip()}')
        # The C runtime has some hundred of them, and asks the processor before it uses them.
        if f.name == PROGRAM and (count := len(re.findall(r'\tv[a-z0-9]+\t', code))) > 2000:
            wrong.append(f'{f.name} cannot say that a processor is too old: it has {count} AVX instructions of its own')

    wrong += tells_about_this_pc(folder)
    for f in folder.rglob('*'):
        if re.search(r'(?i)^(nv|cudart|npp)', f.name) and f.suffix == '.dll':
            wrong.append(f'{f.name} belongs to NVIDIA')
    return wrong + nvidia_needs() + [f'{f.relative_to(ROOT)} lacks the note about the licence' for f in headers.without_note()]


def nvidia_needs():
    """What the libraries need that the program fetches later. It asks for Microsoft's runtime itself."""
    names = [Path(n).name for _, _, members in fetch.ARCHIVES for n, (to, _) in members.items() if to == fetch.NVIDIA]
    inside, wrong = {Path(n).stem.lower() for n in names}, []
    for name in names:
        for library in imports(fetch.NVIDIA / name)[0]:
            if library not in inside | WINDOWS | LATE | {'msvcp140', 'vcruntime140', 'version'} and not library.startswith('api-ms-win-'):
                wrong.append(f'{name} needs {library}.dll, which a PC may not have')
    return wrong


# ---------------------------------------------------------------- packing

def pack(folder, target, compress=zipfile.ZIP_DEFLATED):
    """The same files give the same archive."""
    target.unlink(missing_ok=True)
    with zipfile.ZipFile(target, 'w', compress, compresslevel=9) as z:
        for f in sorted(folder.rglob('*')):
            if f.is_file():
                entry = zipfile.ZipInfo(f.relative_to(folder.parent).as_posix(), (2026, 1, 1, 0, 0, 0))
                entry.compress_type, entry.external_attr = compress, 0o644 << 16
                z.writestr(entry, f.read_bytes())
    print(f'{target}  {target.stat().st_size / 1e6:.1f} MB  sha256 {hashlib.sha256(target.read_bytes()).hexdigest()}')


def empty(folder):
    """Only below OUT, where nothing but this script puts something."""
    assert OUT in folder.parents
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)


def package():
    program, beside = build(everyone=True)
    empty(PACKAGE)
    shutil.copyfile(program, PACKAGE / PROGRAM)
    (PACKAGE / 'bin').mkdir()
    for file, source in beside.items():
        shutil.copyfile(source, PACKAGE / 'bin' / file)
    write(PACKAGE / 'はじめに読む.txt', fill((TEXTS / 'はじめに読む.txt').read_text(encoding='utf-8')))
    licences(PACKAGE / 'LICENSES')
    if wrong := check(PACKAGE):
        sys.exit('NOT fit for publishing:\n  ' + '\n  '.join(wrong))
    print('the package is complete, runs from Windows 10 and AVX2 on, and tells nothing about this PC')
    pack(PACKAGE, OUT / f'{NAME}-{VERSION}-win64.zip')


def committed(folder):
    """Puts what is committed now into an empty folder."""
    if output('git', 'status', '--porcelain').strip():
        sys.exit('there are changes that are not committed')
    if folder.exists():
        subprocess.run(['cmd', '/c', 'rmdir', '/s', '/q', str(folder)], check=True)      # git makes its files read-only
    folder.mkdir(parents=True)
    archive = OUT / 'committed.zip'
    output('git', 'archive', '--format=zip', '-o', archive, 'HEAD')
    with zipfile.ZipFile(archive) as z:
        z.extractall(folder)
    archive.unlink()


def sources():
    folder = OUT / f'{NAME}-{VERSION}-sources'
    committed(folder)
    for archive in [*ffmpeg.fetch_sources(), *(KEEP / address.rsplit('/', 1)[1] for address in fetch.SOURCES)]:
        target = folder / archive.relative_to(ROOT)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(archive, target)
    write(folder / 'SOURCES.txt', fill((TEXTS / 'sources.txt').read_text(encoding='utf-8')))
    pack(folder, OUT / f'{folder.name}.zip', zipfile.ZIP_STORED)


def code(changed):
    """What is committed now, as the next commit of the public repository. Its history has only what was published."""
    folder = OUT / 'code'
    committed(folder)
    who, mail = output('git', 'log', '-1', '--format=%an%n%ae').splitlines()
    if not re.fullmatch(r'\d+\+[\w-]+@users\.noreply\.github\.com', mail):
        sys.exit(f'{mail} is not the address that GitHub gives out instead of the real one')
    git = lambda *a: output('git', '-c', f'user.name={who}', '-c', f'user.email={mail}', '-c', 'core.autocrlf=false', '-c', 'commit.gpgsign=false', *a, cwd=folder)
    git('init', '-q', '-b', 'main')
    git('remote', 'add', 'origin', f'{home()}.git')
    git('fetch', '-q', 'origin', 'main')
    git('reset', '-q', '--soft', 'origin/main')
    git('add', '-A')
    git('commit', '-q', '-m', f'{changed}\n\nCo-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>')
    print(git('show', '--stat', '--format=', 'HEAD').rstrip())
    print(f'{folder}: {git("log", "-1", "--format=%h %an <%ae> %s").strip()}, {len(git("ls-files").splitlines())} files')
    if wrong := tells_about_this_pc(folder):
        sys.exit('NOT fit for publishing:\n  ' + '\n  '.join(wrong))


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--sources', action='store_true')
    a.add_argument('--code', metavar='CHANGED')
    args = a.parse_args()
    sys.stdout.reconfigure(encoding='utf-8')
    OUT.mkdir(parents=True, exist_ok=True)
    if args.code:
        return code(args.code)
    package()
    if args.sources:
        sources()


if __name__ == '__main__':
    main()
