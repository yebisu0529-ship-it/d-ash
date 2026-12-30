# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Builds libass, which paints ASS subtitles, with the three libraries it needs, into third_party/libass/.

  python tools/build_libass.py              whatever is missing or made by an older version of this script
  python tools/build_libass.py --everyone   for every PC that KOMA is meant for, not only this one, into lib-everyone/
  python tools/build_libass.py --checked    for tests: with AddressSanitizer and assertions, into build/libass/checked/

Run tools/fetch.py once before. The sources are compiled directly and the configuration headers are written here, so neither
CMake, Meson nor NASM is needed. libass works without its assembler parts.

libass is under the ISC licence, HarfBuzz under the MIT licence, FreeType under the FreeType licence, and FriBidi under the
LGPL 2.1. So FriBidi becomes a library of its own, fribidi.dll, which everybody can replace. Whoever passes KOMA on has to
pass on its source as well: that is the archive in build/downloads/.
"""
import argparse
import hashlib
import inspect
import re
import shutil
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
from fetch import KEEP, ROOT, SOURCES, THIRD, good
from places import place

for stream in (sys.stdout, sys.stderr):
    stream.reconfigure(encoding='utf-8', errors='replace')

LLVM = place('LLVM')
WORK = ROOT / 'build' / 'libass'
TARGET = THIRD / 'libass'
LIBRARIES = ('ass', 'freetype', 'fribidi', 'harfbuzz')

HEADERS = {
    'ass/config.h': '''#pragma once
#define CONFIG_ASM 0
#define CONFIG_DIRECTWRITE 1
#define CONFIG_SOURCEVERSION "0.17.5 in KOMA"
#define HAVE_STRDUP 1
/* painter.cpp answers whether the present picture may take more time, whether what has begun may go on, whether there is
   room for a bitmap, and how often it has said no. See PATCHES in tools/build_libass.py. */
#include <stddef.h>
int koma_ass_go_on(void);
int koma_ass_hold_out(void);
int koma_ass_room(size_t bytes);
unsigned koma_ass_refused(void);
''',
    # What MPC can use as well: TrueType and OpenType. Nothing here draws, that is up to libass.
    'freetype/koma_modules.h': '''
FT_USE_MODULE( FT_Module_Class, autofit_module_class )
FT_USE_MODULE( FT_Driver_ClassRec, tt_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, cff_driver_class )
FT_USE_MODULE( FT_Module_Class, psaux_module_class )
FT_USE_MODULE( FT_Module_Class, psnames_module_class )
FT_USE_MODULE( FT_Module_Class, pshinter_module_class )
FT_USE_MODULE( FT_Module_Class, sfnt_module_class )
''',
    'fribidi/fribidi-config.h': '''#pragma once
#define FRIBIDI "fribidi"
#define FRIBIDI_NAME "GNU FriBidi"
#define FRIBIDI_BUGREPORT "https://github.com/fribidi/fribidi/issues/new"
#define FRIBIDI_VERSION "1.0.18"
#define FRIBIDI_MAJOR_VERSION 1
#define FRIBIDI_MINOR_VERSION 0
#define FRIBIDI_MICRO_VERSION 18
#define FRIBIDI_INTERFACE_VERSION 4
#define FRIBIDI_INTERFACE_VERSION_STRING "4"
#define FRIBIDI_SIZEOF_INT 4
''',
    # In older Windows SDKs it is a product that clang does not take for a constant.
    'harfbuzz/koma_math.h': '''#pragma once
#include <math.h>
#undef NAN
#define NAN __builtin_nanf("")
''',
}

# Files from the net must neither stop the player nor fill its memory. libass has few limits of its own, so these are added
# where its work and its memory grow. Each old text has to be there exactly once.
PATCHES = {
    'ass_cache.c': [(
        # All that takes long is made here: fonts, outlines, and bitmaps. libass never lets go of a font, so 500 have to do.
        '    item = malloc(key_offs + desc->key_size);\n',
        '    bool full = desc == &font_cache_desc && cache->cache_size >= 500;\n'
        '    item = !full && koma_ass_go_on() ? malloc(key_offs + desc->key_size) : NULL;\n'), (
        # What lacks something because there was no more time or room is good for this picture only.
        '    size_t size, ref_count;\n} CacheItem;\n',
        '    size_t size, ref_count;\n    bool partial;\n} CacheItem;\n'), (
        '        if (desc->compare_func(key, (char *) item + key_offs)) {\n',
        '        if (!item->partial && desc->compare_func(key, (char *) item + key_offs)) {\n'), (
        '    item->size = desc->construct_func(new_key, value, priv);\n',
        '    const unsigned refused = koma_ass_refused();\n'
        '    item->size = desc->construct_func(new_key, value, priv);\n'
        '    item->partial = koma_ass_refused() != refused;\n')],
    'ass_utils.c': [(
        # All bitmaps come from here.
        '    if (size >= SIZE_MAX - alignment - sizeof(void *))\n',
        '    if (size >= SIZE_MAX - alignment - sizeof(void *) || !koma_ass_room(size))\n')],
    'ass_rasterizer.c': [(
        # Drawings can have so many long strokes that a single one takes seconds.
        '    if (!check_capacity(rst, index ^ 1, n_lines[0] + n_lines[1]))\n',
        '    if (!check_capacity(rst, index ^ 1, n_lines[0] + n_lines[1]) || (n_lines[0] + n_lines[1] > 1000 && !koma_ass_hold_out()))\n')],
    'ass_font.c': [(
        # A sign that no font has makes Windows search for one in every picture.
        '        face_idx = *face_index = add_face(fontsel, font, symbol);\n',
        '        face_idx = *face_index = koma_ass_go_on() ? add_face(fontsel, font, symbol) : -1;\n')],
    'ass_render.c': [(
        # The events that are left when the time is over.
        '        if ((event->Start <= now)\n',
        '        if (koma_ass_go_on() && (event->Start <= now)\n')],
}


def flags_of(name, checked):
    """What a library needs besides the flags for all."""
    include = lambda *folders: [f'-I{WORK / f}' for f in folders]
    if name == 'ass':
        return ['/std:c17', *(['-DFRIBIDI_LIB_STATIC'] if checked else []), *include('config/ass', 'libass-0.17.5/libass', 'freetype-2.15.0/include', 'config/fribidi',
                                                              'fribidi-1.0.18/lib', 'harfbuzz-15.2.0/src')]
    if name == 'freetype':
        return ['/std:c17', '-DFT2_BUILD_LIBRARY', '-DFT_CONFIG_MODULES_H=<koma_modules.h>', *include('config/freetype', 'freetype-2.15.0/include')]
    if name == 'fribidi':
        return ['/std:c17', '-DFRIBIDI_LIB_STATIC' if checked else '-DFRIBIDI_BUILD', '-DHAVE_STDLIB_H=1', '-DHAVE_STRING_H=1', '-DSTDC_HEADERS=1', '-DHAVE_STRINGIZE=1',
                *include('config/fribidi', 'fribidi-1.0.18/lib')]
    return ['/std:c++17', '/EHs-c-', '/GR-', *include('harfbuzz-15.2.0/src'), f'/FI{WORK / "config/harfbuzz/koma_math.h"}']


def files_of(name):
    """What to compile of a library, once it is unpacked."""
    if name == 'ass':
        folder = WORK / 'libass-0.17.5' / 'libass'
        return [f for f in [*folder.glob('*.c'), *folder.glob('c/*.c')] if f.stem not in ('ass_coretext', 'ass_fontconfig')]
    if name == 'freetype':
        base = [f'base/{f}' for f in ('ftsystem', 'ftinit', 'ftdebug', 'ftbase', 'ftbitmap', 'ftmm', 'fttype1')]
        rest = ['autofit/autofit', 'cff/cff', 'gzip/ftgzip', 'psaux/psaux', 'pshinter/pshinter', 'psnames/psnames', 'sfnt/sfnt', 'truetype/truetype']
        return [WORK / 'freetype-2.15.0' / 'src' / f'{f}.c' for f in base + rest]
    if name == 'fribidi':
        return [f for f in (WORK / 'fribidi-1.0.18' / 'lib').glob('*.c') if 'char-sets' not in f.name]
    # One file includes all of HarfBuzz. In six parts it is done sooner.
    whole = re.findall(r'#include ".+\.cc"', (WORK / 'harfbuzz-15.2.0' / 'src' / 'harfbuzz.cc').read_text())
    parts = [WORK / 'config' / 'harfbuzz' / f'part{i}.cc' for i in range(6)]
    for i, part in enumerate(parts):
        part.write_text('\n'.join(whole[i::6]) + '\n')
    return parts


LICENCES = {'ass': 'libass-0.17.5/COPYING', 'freetype': 'freetype-2.15.0/docs/FTL.TXT', 'fribidi': 'fribidi-1.0.18/COPYING',
            'harfbuzz': 'harfbuzz-15.2.0/COPYING'}


def run(command):
    r = subprocess.run([str(c) for c in command], capture_output=True, text=True, encoding='utf-8', errors='replace')
    if r.returncode:
        sys.exit(f'failed: {command[-1]}\n{(r.stdout + r.stderr)[-4000:]}')


def unpack():
    """The sources as they were published, then with KOMA's changes."""
    for url, wanted in SOURCES.items():
        archive = KEEP / url.rsplit('/', 1)[1]
        if not good(archive, wanted):
            sys.exit(f'{archive.name} is missing: run tools/fetch.py')
        folder = WORK / archive.name.removesuffix('.tar.xz')
        shutil.rmtree(folder, ignore_errors=True)
        with tarfile.open(archive) as t:
            # HarfBuzz comes with thousands of fonts for its tests.
            t.extractall(WORK, [m for m in t.getmembers() if '/test/' not in m.name and '/perf/' not in m.name], filter='data')
    for name, text in HEADERS.items():
        path = WORK / 'config' / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')
    for name, changes in PATCHES.items():
        path = WORK / 'libass-0.17.5' / 'libass' / name
        text = path.read_text(encoding='utf-8')
        for old, new in changes:
            if text.count(old) != 1:
                sys.exit(f'{name} is not the file these changes were written for')
            text = text.replace(old, new)
        path.write_text(text, encoding='utf-8', newline='\n')


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('--everyone', action='store_true')
    a.add_argument('--checked', action='store_true')
    args = a.parse_args()
    checked, everyone = args.checked, args.everyone
    target = WORK / 'checked' if checked else TARGET
    into = target / ('lib-everyone' if everyone else 'lib')
    optimize = ['/O1', '/Z7', '-fsanitize=address'] if checked else ['/O2', '/Oi', f'-march={"x86-64-v3" if everyone else "native"}', '-DNDEBUG']
    flags = ['/nologo', '/c', '/MT', '/Gy', '/utf-8', '-w', '-D_CRT_SECURE_NO_WARNINGS', '-D_CRT_NONSTDC_NO_WARNINGS', *optimize]

    into.mkdir(parents=True, exist_ok=True)
    due = {}
    for name in LIBRARIES:
        # libass is compiled against the headers of the other three.
        needs = [SOURCES, HEADERS, PATCHES] if name == 'ass' else [[s for s in SOURCES if name in s], [h for h in HEADERS.items() if name in h[0]]]
        made = hashlib.sha256(repr([needs, flags, flags_of(name, checked), inspect.getsource(files_of)]).encode()).hexdigest()
        lib, stamp = into / f'{name}.lib', into / f'{name}.made'
        if not (lib.exists() and stamp.exists() and stamp.read_text() == made):
            stamp.unlink(missing_ok=True)
            due[name] = lib, stamp, made

    if due:
        unpack()
    with ThreadPoolExecutor(8) as pool:
        objects, running = {}, []
        for name in due:
            folder = WORK / ('objects-checked' if checked else 'objects-everyone' if everyone else 'objects') / name
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
            files = files_of(name)
            objects[name] = [folder / f'{f.stem}.obj' for f in files]
            running += [pool.submit(run, [LLVM / 'clang-cl.exe', *flags, *flags_of(name, checked), f'/Fo{o}', f]) for o, f in zip(objects[name], files)]
        for r in running:
            r.result()

    for name, (lib, stamp, made) in due.items():
        if name == 'fribidi' and not checked:
            run([LLVM / 'lld-link.exe', '/nologo', '/dll', '/Brepro', '/opt:ref', f'/out:{into / "fribidi.dll"}', f'/implib:{lib}', *objects[name]])
        else:
            run([LLVM / 'llvm-lib.exe', '/nologo', f'/out:{lib}', *objects[name]])
        shutil.copyfile(WORK / LICENCES[name], target / f'LICENSE.{name}.txt')
        if name == 'ass':
            (target / 'include' / 'ass').mkdir(parents=True, exist_ok=True)
            for header in ('ass.h', 'ass_types.h'):
                shutil.copyfile(WORK / 'libass-0.17.5' / 'libass' / header, target / 'include' / 'ass' / header)
        stamp.write_text(made)
        print(f'built {lib.relative_to(ROOT)}, {lib.stat().st_size / 1024:.0f} KB')
    print(f'libass is ready in {target.relative_to(ROOT)}')


if __name__ == '__main__':
    main()
