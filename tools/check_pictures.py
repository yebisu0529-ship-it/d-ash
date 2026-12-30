# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Checks what is on screen, pixel by pixel, against the same frame decoded and scaled by FFmpeg.

  python tools/check_pictures.py [folder with koma_play.exe]

Plain pictures must match. The effects must change them a little, not break them. Uses small windows on the
second monitor, three at a time, and the test videos of tools/make_media.sh. About half a minute.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from places import place

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT / 'build' / 'media'
OUT = ROOT / 'build' / 'checks' / 'pictures'
PLAY = (Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / 'build' / 'core') / 'koma_play.exe'
FFMPEG = place('FFMPEG') / 'ffmpeg.exe'
FPS = {'av1_2997.webm': 30000 / 1001, 'vp9_25_silent.webm': 25, 'uhd60_hevc.mp4': 60}    # the others have 24
NEAR = 2.0        # seconds; the frame closest to it is compared

# film, window, options of koma_play, lowest and highest PSNR against the plain frame, what FFmpeg scales with
PLAIN = ['--upscale', '0']
CASES = [
    ('hevc10.mkv', '960x540', PLAIN, 40, 99, 'area'),
    ('av1_2997.webm', '640x360', PLAIN, 40, 99, 'area'),
    ('vp9_25_silent.webm', '854x480', PLAIN, 40, 99, 'bicubic'),
    ('prores.mov', '640x360', PLAIN, 40, 99, 'area'),
    ('h264_444.mp4', '640x360', PLAIN, 40, 99, 'area'),
    ('uhd60_hevc.mp4', '960x540', PLAIN, 40, 99, 'area'),
    ('vertical.mp4', '304x540', PLAIN, 40, 99, 'area'),
    ('mpeg4_old.avi', '640x360', PLAIN, 28, 99, 'bicubic'),
    ('rgb_ffv1.mkv', '640x360', PLAIN, 36, 99, 'bicubic'),
    ('vp9_25_silent.webm', '1281x720', PLAIN, 40, 99, 'bicubic'),
    ('vp9_25_silent.webm', '1281x720', ['--upscale', '1'], 26, 48, 'bicubic'),
    ('vp9_25_silent.webm', '1281x720', ['--upscale', '2'], 26, 48, 'bicubic'),
    ('hevc10.mkv', '960x540', ['--upscale', '0', '--neural', '700'], 22, 46, 'area'),
    ('vp9_25_silent.webm', '854x480', ['--upscale', '0', '--neural', '1000'], 20, 46, 'bicubic'),
    ('bars.mp4', '960x540', ['--upscale', '0', '--neural', '700'], 22, 60, 'area'),
]


def check(job):
    number, (film, size, options, low, high, scaler) = job
    shot = OUT / f'{number:02d}.png'
    shot.unlink(missing_ok=True)
    slot = number % 3
    fps = FPS.get(film, 24)
    frame = round(NEAR * fps)
    played = subprocess.run([PLAY, MEDIA / film, '--runtime', ROOT / 'dist' / 'nvidia', '--monitor', '1', '--slot', str(slot), '--size', size,
                             '--smooth', '0', '--pause', '--start', str(frame / fps + 0.004), '--seconds', '2' if '--neural' in options else '0.4', '--shot', shot, *options],
                            capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=60)
    what = f'{film} {size} {" ".join(options)}'
    if not shot.exists() or played.returncode:
        return False, f'{what}: no picture, exit code {played.returncode}\n{played.stdout[-600:]}'
    w, h = size.split('x')
    graph = (f'[1:v]select=gte(t\\,{(frame - 0.5) / fps:.4f}),trim=end_frame=1,setpts=0,scale={w}:{h}:flags={scaler}+accurate_rnd+full_chroma_int:in_color_matrix=bt709:force_original_aspect_ratio=decrease,format=gbrp[r];'
             f'[0:v]setpts=0,format=gbrp[s];[r][s]scale2ref=flags={scaler}[r2][s2];[s2][r2]psnr')
    judged = subprocess.run([FFMPEG, '-hide_banner', '-i', shot, '-i', MEDIA / film, '-lavfi', graph,
                             '-frames:v', '1', '-f', 'null', '-'], capture_output=True, text=True, encoding='utf-8', errors='replace')
    found = re.search(r'average:(\S+)', judged.stderr)
    if not found or judged.returncode:
        return False, f'{what}: not compared\n{judged.stderr[-600:]}'
    psnr = float(found[1])
    return low <= psnr <= high, f'{what}: {psnr:.1f} dB, wanted {low} to {high}'


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    good = True
    with ThreadPoolExecutor(3) as pool:
        for ok, text in pool.map(check, enumerate(CASES)):
            print(('  ok    ' if ok else '  FAIL  ') + text, flush=True)
            good &= ok
    print('pictures: ' + ('passed' if good else 'FAILED'))
    return 0 if good else 1


if __name__ == '__main__':
    sys.exit(main())
