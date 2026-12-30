# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Builds koma_core.dll and its test program.

  python core/build.py               for the processor and the cards of this PC, into build/core
  python core/build.py --everyone    for every PC that KOMA is meant for, into build/everyone/core
  python core/build.py --debug       with symbols and without optimization, into build/core-debug

Objects are cached by content. Run tools/fetch.py and tools/build_libass.py once before, the latter with --everyone as well.
"""
import argparse
import hashlib
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

for stream in (sys.stdout, sys.stderr):
    stream.reconfigure(encoding='utf-8', errors='replace')

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tools'))
sys.dont_write_bytecode = True
from places import place
from properties import name, properties

PROGRAM = name()
SRC = ROOT / 'core' / 'src'
LLVM, CUDA, MSVC, SDK = place('LLVM'), place('CUDA'), place('MSVC'), place('SDK')
THIRD = ROOT / 'third_party'
FFMPEG = THIRD / 'ffmpeg'
PACE = ROOT / 'pace' / 'out'

# From the first RTX on, each generation of cards has code of its own, and what comes later compiles the last entry for itself.
CARDS = ['-gencode', 'arch=compute_75,code=sm_75', '-gencode', 'arch=compute_86,code=sm_86', '-gencode', 'arch=compute_89,code=sm_89',
         '-gencode', 'arch=compute_120,code=[sm_120,compute_120]']

INCLUDE = [ROOT / 'core' / 'include', SRC, PACE, THIRD / 'vfx', THIRD / 'ngx', THIRD / 'nvof', CUDA / 'include', FFMPEG / 'include', THIRD / 'libass' / 'include']
WARN = ['/W4', '-Wno-unused-parameter', '-Wno-missing-field-initializers', '-Wno-nonportable-system-include-path']
LIBS = ['cuda.lib', 'avcodec.lib', 'avformat.lib', 'avutil.lib', 'avfilter.lib', 'swscale.lib', 'koma_pace.lib', 'd3d11.lib',
        'dxgi.lib', 'dxguid.lib', 'd3d12.lib', 'advapi32.lib', 'nvsdk_ngx_s.lib', 'user32.lib', 'gdi32.lib', 'ole32.lib', 'avrt.lib', 'windowscodecs.lib', 'dwmapi.lib',
        'ass.lib', 'freetype.lib', 'fribidi.lib', 'harfbuzz.lib', 'delayimp.lib']
# A PC without NVIDIA's driver can still load the library, and hears from it what is missing.
LATE = ['/DELAYLOAD:nvcuda.dll']


def digest(*parts):
    h = hashlib.sha1()
    for p in parts:
        h.update(p.read_bytes() if isinstance(p, Path) else repr(p).encode())
    return h.hexdigest()[:14]


def run(command, env=None):
    r = subprocess.run([str(c) for c in command], capture_output=True, text=True, encoding='utf-8', errors='replace', env=env)
    return r.returncode == 0, (r.stdout + r.stderr).strip()


def produce(target, name, command, env=None):
    """Runs `command(part)` unless the target exists, then moves the finished file into place."""
    if target.exists():
        return True, name, ''
    part = target.with_name(f'{target.stem}.{os.getpid()}{target.suffix}')
    ok, text = run(command(part), env)
    if ok:
        os.replace(part, target)
    else:
        part.unlink(missing_ok=True)
    lines = [l for l in text.splitlines() if l.strip() and l.strip() not in (Path(name).name, 'kernels.cu', 'tmpxft')]
    return ok, name, '\n'.join(lines)


def embed(source, target, symbol):
    """Turns a binary file into a C++ array."""
    data = source.read_bytes()
    body = ','.join(str(b) for b in data)
    text = f'extern "C" const unsigned char {symbol}[] = {{{body}}};\nextern "C" const unsigned int {symbol}_size = {len(data)};\n'
    if not target.exists() or target.read_text() != text:
        target.write_text(text)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--everyone', action='store_true')
    a.add_argument('--debug', action='store_true')
    args = a.parse_args()
    debug, everyone = args.debug, args.everyone
    out = ROOT / 'build' / ('core-debug' if debug else 'everyone/core' if everyone else 'core')
    cache = out / 'cache'
    cache.mkdir(parents=True, exist_ok=True)

    optimize = ['/Od', '/Zi'] if debug else ['/O2', '/Oi', '/Gy', f'-march={"x86-64-v3" if everyone else "native"}', '-flto=thin']
    flags = ['/nologo', '/c', '/std:c++20', '/EHsc', '/MT', '/utf-8', '-D_CRT_SECURE_NO_WARNINGS', '-DWIN32_LEAN_AND_MEAN', '-DNOMINMAX',
             f'-DKOMA_PROGRAM=L"{PROGRAM}"', *WARN, *optimize]
    include = [f'-I{p}' for p in INCLUDE[:3]] + [f'-imsvc{p}' for p in INCLUDE[3:]]
    heads = sorted([*SRC.glob('*.h'), *(ROOT / 'core' / 'include').glob('*.h'), *PACE.glob('*.h')])

    env = {**os.environ, 'PATH': f'{MSVC / "bin" / "Hostx64" / "x64"};{os.environ["PATH"]}'}
    device = SRC / 'kernels.cu'
    nvcc = ['--fatbin', *(CARDS if everyone else ['-arch=native']), '--threads', '4', '-O3', '-std=c++17', '--use_fast_math', '-Xcompiler', '/utf-8 /wd4819']
    kernels = cache / f'kernels-{digest(nvcc, device, SRC / "kernels.h")}.fatbin'
    ok, name, text = produce(kernels, 'kernels.cu', lambda part: [
        CUDA / 'bin' / 'nvcc.exe', *nvcc, '-ccbin', MSVC / 'bin' / 'Hostx64' / 'x64', '-I', SRC, '-o', part, device], env)
    if not ok or 'warning' in text:
        print(f'--- {name}\n{text[-3000:]}')
    if not ok:
        return 1
    embed(kernels, cache / 'kernels_embedded.cpp', 'koma_kernels')

    shader = SRC / 'quad.hlsl'
    shader_heads = []
    if shader.exists():
        for entry, profile in (('vs_main', 'vs_5_0'), ('ps_main', 'ps_5_0')):
            h = cache / f'quad_{entry}.h'
            ok, text = run([SDK / 'fxc.exe', '/nologo', '/O3', '/T', profile, '/E', entry, '/Vn', f'koma_{entry}', '/Fh', h, shader])
            if not ok:
                print(f'--- quad.hlsl\n{text}')
                return 1
            shader_heads.append(h)

    units = [*sorted(SRC.glob('*.cpp')), cache / 'kernels_embedded.cpp']
    jobs = []
    for f in units:
        obj = cache / f'{f.stem}-{digest(flags, f, *heads, *shader_heads)}.obj'
        jobs.append((obj, f.name, lambda part, f=f: [LLVM / 'clang-cl.exe', *flags, *include, f'-I{cache}', f'/Fo{part}', f]))
    good = True
    with ThreadPoolExecutor(8) as pool:
        for ok, name, text in pool.map(lambda j: produce(*j), jobs):
            if text:
                lines = text.splitlines()
                print(f'--- {name}{"" if ok else " FAILED"}\n' + '\n'.join(lines[:40]))
            good &= ok
    if not good:
        return 1

    libs = [l for l in LIBS if l != 'koma_pace.lib' or (PACE / l).exists()]
    objects = {name: obj for obj, name, _ in jobs}
    tools = [n for n in objects if n.startswith('main_')]
    core = [o for n, o in objects.items() if n not in tools]
    paths = [f'/LIBPATH:{p}' for p in (CUDA / 'lib' / 'x64', FFMPEG / 'bin', PACE, THIRD / 'ngx' / 'lib', THIRD / 'libass' / ('lib-everyone' if everyone else 'lib'))]
    # The same sources give the same file, without the time in it.
    link = [LLVM / 'lld-link.exe', '/NOLOGO', '/Brepro', '/OPT:REF', '/OPT:ICF', *LATE, *(['/DEBUG'] if debug else [])]
    ok, text = run([*link, '/DLL', f'/OUT:{out / "koma_core.dll"}', f'/IMPLIB:{out / "koma_core.lib"}', properties(cache, 'koma_core.dll', '再生と映像処理'), *core, *paths, *libs])
    if not ok:
        print(f'--- link koma_core.dll\n{text[-4000:]}')
        return 1
    for name in tools:
        exe = out / f'{Path(name).stem.removeprefix("main_")}.exe'
        about = [properties(cache, exe.name, '動画の書き出し', program=True)] if exe.stem == 'koma_export' else []
        ok, text = run([*link, f'/OUT:{exe}', *about, objects[name], *core, *paths, *libs])
        if not ok:
            print(f'--- link {exe.name}\n{text[-4000:]}')
            return 1
    print(f'built {out / "koma_core.dll"} ({(out / "koma_core.dll").stat().st_size / 1024:.0f} KB)'
          + ''.join(f', {Path(n).stem.removeprefix("main_")}.exe' for n in tools))
    return 0


if __name__ == '__main__':
    sys.exit(main())
