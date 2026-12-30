# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Fetches what others publish for KOMA: FFmpeg and NVIDIA's headers into third_party/, NVIDIA's libraries into dist/nvidia/,
the source code of libass and the three libraries it needs into build/downloads/ for tools/build_libass.py, and the crates.
After that nothing else needs the network.

  python tools/fetch.py

About 900 MB the first time. Every file is checked against the hash it had when KOMA was written, and what is there
already stays. NVIDIA's files are NVIDIA's: its licences allow using them on this PC, they do not belong into the
repository, and the libraries must not be passed on by themselves.
"""
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
import zlib
from pathlib import Path

sys.dont_write_bytecode = True
from places import place
from properties import home

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
THIRD, NVIDIA, KEEP = ROOT / 'third_party', ROOT / 'dist' / 'nvidia', ROOT / 'build' / 'downloads'

RAW = 'https://raw.githubusercontent.com/'
MAXINE = RAW + 'NVIDIA-Maxine/Maxine-VFX-SDK/f12bd18929e9065cff4f24cb93ac5f4202dc1c4a/'
FLOW = RAW + 'NVIDIA/NVIDIAOpticalFlowSDK/edb50da3cf849840d680249aa6dbef248ebce2ca/'
DLSS = RAW + 'NVIDIA/DLSS/v310.9.16/'

FILES = {
    # Video Effects SDK, MIT
    THIRD / 'vfx/LICENSE': (MAXINE + 'LICENSE', '7ecb1c29ee6e1ce821ec74c540f8eeda62040a8f8a8cc109c08db4ff9ae55e56'),
    THIRD / 'vfx/nvCVImage.h': (MAXINE + 'nvvfx/include/nvCVImage.h', 'ee3049816378ca612ad1b26044b7eaa202340d8c881c9ed5dde46050229650de'),
    THIRD / 'vfx/nvCVStatus.h': (MAXINE + 'nvvfx/include/nvCVStatus.h', '3ca630f750f87aac6775abceeb1e9854d20341f7d03cf866f9e932af14d91197'),
    THIRD / 'vfx/nvVideoEffects.h': (MAXINE + 'nvvfx/include/nvVideoEffects.h', 'efe1626654d5437ac549f95599fb8c34fcc026444871647d7945520cf3239aca'),
    # Optical flow interface, BSD
    THIRD / 'nvof/nvOpticalFlowCommon.h': (FLOW + 'nvOpticalFlowCommon.h', 'a83f6045e5c470b35a6c50672f92e082b78d55752fe51cc20eb1a2738be05b9d'),
    THIRD / 'nvof/nvOpticalFlowCuda.h': (FLOW + 'nvOpticalFlowCuda.h', '07defc79637fb9893f2a06204972eaa6bcf9e5bea400c88440439ebaaa39f115'),
    # NGX, NVIDIA RTX SDKs licence
    THIRD / 'ngx/nvsdk_ngx.h': (DLSS + 'include/nvsdk_ngx.h', 'dc38e7467cf415379c9d12ae1b6e4a494c453ed92720fb53e92aecb523e7b848'),
    THIRD / 'ngx/nvsdk_ngx_defs.h': (DLSS + 'include/nvsdk_ngx_defs.h', 'ea23f33497cd274860d1c25a97644fce807dcb0037c594547203343103fad03e'),
    THIRD / 'ngx/nvsdk_ngx_helpers.h': (DLSS + 'include/nvsdk_ngx_helpers.h', '5bcbadfe7478b802cf6d3aca4dc5ddd7d0889b99726e69c63f9e9bd555f44471'),
    THIRD / 'ngx/nvsdk_ngx_params.h': (DLSS + 'include/nvsdk_ngx_params.h', '943bc8cc5cdae03b6303016fbad3183636f2335ae27a2d18776798c3b4efabbc'),
    THIRD / 'ngx/lib/nvsdk_ngx_s.lib': (DLSS + 'lib/Windows_x86_64/x64/nvsdk_ngx_s.lib', '7b9a5239c1145af5f645ab472aa066f9ea79db36ac819562312aae69d65f3765'),
}

ARCHIVES = [
    # Super resolution and frame generation: the wheel of NVIDIA's own Python package index
    ('https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.1.0-cp312-abi3-win_amd64.whl',
     '2170cb0ae71e6bfe8524b7945dd21c6a81dbb3cb9292daa803cda2cb38b2f69d', {
         'nvvfx/libs/NVCVImage.dll': (NVIDIA, 'b3ec1993e8393970ed19f7e34a9851560dea46659376ee9296a57a7e820337d8'),
         'nvvfx/libs/NVVideoEffects.dll': (NVIDIA, 'c0c6df9719de374df252fa43532f08c7e0d5e29bee30672ee552de0566c1331f'),
         'nvvfx/libs/nvngxruntime.dll': (NVIDIA, '9afea42596924cf2a50b30d186e88441299e977b8a8d4929453bd3bdcdd92119'),
         'nvvfx/libs/nvngx_vsr.dll': (NVIDIA, '882a373e6f655f7e4dbcfd38773cf6e1c0f78345ed5bf87e9fd641c8d99433ab'),
         'nvvfx/libs/nvVFXVideoSuperRes.dll': (NVIDIA, '9c9ff3f7811d74921d31b78654f5cd285ce4aa9bcb41c8fa23fb7fed446f12f1'),
         'nvvfx/libs/nvVFXVideoFrameGeneration.dll': (NVIDIA, '1101955d455314ee7ed268d65c7351d40277b7232afde28518d2d91c256a3a56'),
         'nvvfx/libs/cudart64_12.dll': (NVIDIA, '3e9946360ba7b0e7bd730d77e4ca95a5977124a9ddc7cbdf1c57b66a871e91ce'),
         'nvvfx/libs/nppc64_12.dll': (NVIDIA, '018100075ada396a63525b0b5a0222b1e8a39f67dda013e2bc7f2a37416265a5'),
         'nvvfx/libs/nppial64_12.dll': (NVIDIA, '58e0d94effc335fe23e69d126a44eab4f02ac6f08ff769d211e14780b22eebb0'),
         'nvvfx/libs/nppicc64_12.dll': (NVIDIA, 'b6715563f6897cc500b6c4a8ba1164cbea96498d10246bfcfbd4b85d11512a1a'),
         'nvvfx/libs/nppidei64_12.dll': (NVIDIA, '4de879b6ee15b4560ef8a1a5b41e8fcf58d5f7ed1e3e5c511d4548a35ecc2691'),
         'nvvfx/libs/nppif64_12.dll': (NVIDIA, '5fb182ea6f3c298e68458102887cf07ca3dd317cf0736edd5aa37f2aa9fbfdfc'),
         'nvvfx/libs/nppig64_12.dll': (NVIDIA, 'cdf9fb9ee7701d70e6959c457cbd7d32e34cd40c63741d4215c4d95fb19b8a23'),
         'nvvfx/libs/nppim64_12.dll': (NVIDIA, '83df2a132cb108a01cdc4b7bd1590278282374ec03f48115f718306056ba4fa8'),
         'nvvfx/libs/nppist64_12.dll': (NVIDIA, 'd41da649ee47a74107123e777da21451c1965d344518bb44936c5f89702ed7c7'),
         'nvvfx/libs/nppitc64_12.dll': (NVIDIA, '2436188e8d27707929f99ce67c5f8bb93e738917d3de811c53fdcc587f0081fc'),
     }),
    # DLSS 5: the NGX package of NVIDIA's RTX Remix
    ('https://d1oqksizpb0e3d.cloudfront.net/rtx-remix-ngx_sdk_dlnr@2.7z',
     '4bb8651b3ac2180f23df1f39422c489810a13d445a94dc836c876c18c93ecefe', {
         'LICENSE.txt': (THIRD / 'ngx', '3027f23ca5a46dd9cb8183fbd522983a86f64d7daac5982912bf9f214671f294'),
         'include/nvsdk_ngx_defs_dlssnr.h': (THIRD / 'ngx', '16b0ff55b136e6dd65ab8ef23b530e91f2f4fcd11f36d75e1175b9d99d7e0c5c'),
         'include/nvsdk_ngx_helpers_dlssnr.h': (THIRD / 'ngx', 'd173bc9436406e144c8f2b955424569ff7215207acb08240401928175e1207a1'),
         'lib/Windows_x86_64/rel/nvngx_dlssnr.dll': (NVIDIA, '2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f'),
     }),
]

# FFmpeg as tools/ffmpeg/build.py makes it: only what the player uses, and nothing under the GPL, whose authors have not agreed
# that it is combined with NVIDIA's libraries. Whoever builds it anew puts the new hash here.
FFMPEG = ('ffmpeg-8cae55430e-win64-lgpl.zip', '73d3e80774b35ac7e91a466756aa0efe6752fc9499630b8447a0435b2ac1177b', f'{home()}/releases/download/v0.9.0/')

# The hashes are those GitHub publishes with each release. FreeType publishes a SHA-1 on SourceForge, which this file matches.
SOURCES = {
    'https://github.com/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz':
        '2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc',
    'https://downloads.sourceforge.net/project/freetype/freetype2/2.15.0/freetype-2.15.0.tar.xz':
        '93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5',
    'https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz':
        '1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f',
    'https://github.com/harfbuzz/harfbuzz/releases/download/15.2.0/harfbuzz-15.2.0.tar.xz':
        'e2ec49090744383cdbe7df808c1cedaafba06a97be8dc4211fe546ba585f12cb',
}


def digest(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        while block := f.read(1 << 22):
            h.update(block)
    return h.hexdigest()


def good(path, wanted):
    return path.exists() and digest(path) == wanted


def download(url, target, wanted):
    print(f'{url}', flush=True)
    part = target.with_name(target.name + '.part')
    part.parent.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(url, timeout=60) as source, open(part, 'wb') as out:
        while block := source.read(1 << 20):
            out.write(block)
    accept(part, target, wanted)


def accept(part, target, wanted):
    got = digest(part)
    if got != wanted:
        part.unlink()
        sys.exit(f'{target.name} is not the file KOMA was written for (sha256 {got}). Nothing was replaced.')
    target.parent.mkdir(parents=True, exist_ok=True)
    part.replace(target)


def unpack(archive, members):
    with tempfile.TemporaryDirectory(dir=KEEP) as folder:
        if archive.suffix == '.whl':
            with zipfile.ZipFile(archive) as z:
                z.extractall(folder, members=list(members))
        else:
            subprocess.run(['C:/Windows/System32/tar.exe', '-xf', archive, '-C', folder, *members], check=True)
        for name, (to, wanted) in members.items():
            accept(Path(folder) / name, to / Path(name).name, wanted)


def fetch_ffmpeg():
    name, wanted, address = FFMPEG
    target, archive = THIRD / 'ffmpeg', KEEP / name
    if not good(archive, wanted):
        download(address + name, archive, wanted)
    with zipfile.ZipFile(archive) as z:
        members = {Path(*Path(m.filename).parts[1:]): m for m in z.infolist() if not m.is_dir()}
        # Compared with what is there each time, so that nobody builds with other files than these.
        if target.exists() and {f.relative_to(target): zlib.crc32(f.read_bytes()) for f in target.rglob('*') if f.is_file()} == {p: m.CRC for p, m in members.items()}:
            return
        shutil.rmtree(target, ignore_errors=True)
        for path, member in members.items():
            (target / path).parent.mkdir(parents=True, exist_ok=True)
            with z.open(member) as source, open(target / path, 'wb') as out:
                shutil.copyfileobj(source, out)


def main():
    KEEP.mkdir(parents=True, exist_ok=True)
    fetch_ffmpeg()
    for target, (url, wanted) in FILES.items():
        if not good(target, wanted):
            download(url, target, wanted)
    for url, wanted, members in ARCHIVES:
        if all(good(to / Path(name).name, h) for name, (to, h) in members.items()):
            continue
        archive = KEEP / url.rsplit('/', 1)[1]
        if not good(archive, wanted):
            download(url, archive, wanted)
        unpack(archive, members)
    for url, wanted in SOURCES.items():
        archive = KEEP / url.rsplit('/', 1)[1]
        if not good(archive, wanted):
            download(url, archive, wanted)
    for crate in ('shell', 'kit'):
        # Every build after this one is offline, as their .cargo/config.toml says.
        if subprocess.run([place('CARGO'), 'fetch', '--locked'], cwd=ROOT / crate, env={**os.environ, 'CARGO_NET_OFFLINE': 'false'}).returncode:
            sys.exit(f'the crates of {crate}/ are not there')
    print('FFmpeg, all files of NVIDIA, the sources of libass, and the crates are in place')


if __name__ == '__main__':
    main()
