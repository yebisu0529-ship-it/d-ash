# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Checks koma_export.exe: every codec and size, sound, parts, odd films, stopping and failing. About a minute, no window.

  python tools/check_export.py          needs the test videos of tools/make_media.sh
"""
import array
import json
import msvcrt
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from places import place

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
MEDIA, OUT, TOOL = ROOT / 'build/media', ROOT / 'build/checks/export', Path(os.environ.get('KOMA_CORE', ROOT / 'build/core')) / 'koma_export.exe'
BIN = place('FFMPEG')
TEXT = dict(capture_output=True, text=True, encoding='utf-8', errors='replace')


def export(film, name, *options, **more):
    target = OUT / name
    target.unlink(missing_ok=True)
    done = subprocess.run([TOOL, film if isinstance(film, Path) else MEDIA / film, target, '--runtime', ROOT / 'dist/nvidia', *map(str, options)],
                          timeout=120, stdin=subprocess.DEVNULL, **TEXT, **more)
    return target, done.returncode, done.stdout.strip().splitlines()


def probe(path):
    out = subprocess.run([BIN / 'ffprobe.exe', '-v', 'error', '-count_packets', '-show_streams', '-show_format', '-of', 'json', path], **TEXT)
    info = json.loads(out.stdout or '{}')
    kinds = {s['codec_type']: s for s in info.get('streams', [])}
    return kinds.get('video', {}), kinds.get('audio'), float(info.get('format', {}).get('duration', 0))


def times(path):
    """When every picture begins and when the last one ends, in seconds."""
    out = subprocess.run([BIN / 'ffprobe.exe', '-v', 'error', '-select_streams', 'v', '-show_entries', 'packet=pts_time:stream=start_time,duration', '-of', 'json', path], **TEXT)
    info = json.loads(out.stdout)
    track = info['streams'][0]
    return sorted(float(p['pts_time']) for p in info['packets']) + [float(track['start_time']) + float(track['duration'])]


def near(found, wanted):
    return len(found) == len(wanted) and all(abs(a - b) < 0.0015 for a, b in zip(found, wanted))


def psnr(new, film, new_frame, film_frame, scale):
    graph = (f'[0:v]select=eq(n\\,{new_frame}),setpts=0,format=gbrp[a];[1:v]select=eq(n\\,{film_frame}),setpts=0,'
             f'scale={scale}:flags=bicubic+accurate_rnd+full_chroma_int,format=gbrp[b];[a][b]psnr')
    out = subprocess.run([BIN / 'ffmpeg.exe', '-hide_banner', '-i', new, '-i', MEDIA / film, '-lavfi', graph, '-frames:v', '1', '-f', 'null', '-'], **TEXT)
    found = re.search(r'average:(\S+)', out.stderr)
    return float(found[1]) if found else 0.0


def samples(path, start, seconds):
    out = subprocess.run([BIN / 'ffmpeg.exe', '-v', 'error', '-i', path, '-af', f'atrim={start}:{start + seconds}', '-ac', '1', '-ar', '8000',
                          '-f', 'f32le', '-'], capture_output=True)
    return array.array('f', out.stdout[:len(out.stdout) // 4 * 4])


def delay_ms(new, film, start=1.0, seconds=1.5):
    """How much later the sound is in the new file, by correlation, up to 60 ms either way."""
    a, b = samples(new, start, seconds), samples(film, start, seconds)
    n = min(len(a), len(b))
    if n < 4000:
        return None
    best = max(range(-480, 481), key=lambda d: sum(a[i + d] * b[i] for i in range(500, n - 500, 3)))
    return best / 8


def plain():
    f, code, says = export('hevc10.mkv', 'plain.mp4', '--upscale', 0)
    v, a, length = probe(f)
    db = psnr(f, 'hevc10.mkv', 48, 48, '1920:1080')
    late = delay_ms(f, MEDIA / 'hevc10.mkv')
    return (code == 0 and says[-1].startswith('done') and v['codec_name'] == 'h264' and int(v['nb_read_packets']) == 192 and v['width'] == 1920
            and db > 38 and a['codec_name'] == 'aac' and late is not None and abs(late) < 3 and abs(length - 8.02) < 0.08,
            f'as it is: {v.get("nb_read_packets")} pictures, {db:.1f} dB, sound {late} ms late, {length:.2f} s')


def grown(codec, size, rate, name, frames, want):
    f, code, says = export('vertical.mp4' if name == 'upright' else 'hevc10.mkv', f'{name}.mp4', '--size', size, '--rate', rate, '--codec', codec, '--to', 2)
    v, a, length = probe(f)
    step = rate / 24 if rate else 1
    db = psnr(f, 'vertical.mp4' if name == 'upright' else 'hevc10.mkv', int(24 * step), 24, f'{want[0]}:{want[1]}')
    good = (code == 0 and v.get('codec_name') == {'h264': 'h264', 'hevc': 'hevc', 'av1': 'av1'}[codec] and (v['width'], v['height']) == want
            and int(v['nb_read_packets']) == frames and v['color_space'] == 'bt709' and db > 30 and abs(length - 2) < 0.06)
    return good, f'{name}: {v.get("width")}x{v.get("height")} {v.get("codec_name")} {v.get("pix_fmt")}, {v.get("nb_read_packets")} pictures, {db:.1f} dB'


def between():
    """A generated picture must lie between its neighbours, not repeat one of them."""
    f, code, _ = export('hevc10.mkv', 'between.mp4', '--rate', 120, '--to', 1.5, '--sound', -1, '--upscale', 0)
    near = [psnr(f, 'hevc10.mkv', 24 * 5 + k, 24 + n, '1920:1080') for k, n in ((0, 0), (2, 0), (3, 1), (5, 1))]
    v, a, _ = probe(f)
    return (code == 0 and a is None and near[0] > 38 and near[3] > 38 and near[1] < near[0] - 4 and near[2] < near[3] - 4 and min(near) > 14,
            f'generated pictures: real ones {near[0]:.1f} and {near[3]:.1f} dB, between them {near[1]:.1f} and {near[2]:.1f} dB')


def neural():
    f, code, _ = export('hevc10.mkv', 'neural.mp4', '--neural', 700, '--to', 1.5, '--sound', -1)
    db = psnr(f, 'hevc10.mkv', 24, 24, '1920:1080')
    return code == 0 and 22 < db < 38, f'DLSS 5: {db:.1f} dB from the film'


def sounds():
    f, code, says = export('av1_2997.webm', 'opus.mp4', '--upscale', 0)
    v, a, length = probe(f)
    late = delay_ms(f, MEDIA / 'av1_2997.webm')
    g, code2, _ = export('hole.mkv', 'hole.mp4')
    hole = samples(g, 2.5, 1.0)
    quiet = max((abs(x) for x in hole), default=1)
    after = delay_ms(g, MEDIA / 'hole.mkv', 4.2, 1.2)
    h, code3, _ = export('skip.mkv', 'skip.mp4', '--upscale', 0)
    skipped = delay_ms(h, MEDIA / 'skip.mkv', 3.0, 1.5)
    good = [d is not None and abs(d) < 3 for d in (late, after, skipped)]
    return (code == code2 == code3 == 0 and a['codec_name'] == 'aac' and any(s.startswith('note the sound') for s in says) and all(good)
            and v['avg_frame_rate'] == '30000/1001' and quiet < 0.002,
            f'converted sound {late} ms late, {after} and {skipped} ms behind holes, which stay quiet ({quiet:.4f}), {v.get("avg_frame_rate")} pictures per second')


def odd():
    f, code, _ = export('slides.mkv', 'slides.mp4')
    shown = times(f)
    g, code2, _ = export('twice.mkv', 'twice.mp4', '--rate', 60)
    v, _, length = probe(g)
    h, code3, _ = export('slides.mkv', 'held.mp4', '--rate', 60)
    held = [psnr(h, 'slides.mkv', n, k, '640:360') for n, k in ((60, 0), (180, 0), (299, 0), (300, 1))]
    return (code == 0 and near(shown, [0, 5, 5.0417, 5.125, 5.1667]) and code2 == 0 and int(v['nb_read_packets']) > 110 and code3 == 0 and min(held) > 38,
            f'uneven holds {[round(t, 3) for t in shown]}, two pictures at the same time leave {v.get("nb_read_packets")} in {length:.2f} s, '
            f'a held one stays to its end {[round(d) for d in held]} dB')


def parts():
    a, code, _ = export('hevc10.mkv', 'part.mp4', '--from', 3, '--to', 5, '--rate', 60)
    v, _, length = probe(a)
    db = psnr(a, 'hevc10.mkv', 60, 96, '1920:1080')
    b, code2, _ = export('hevc10.mkv', 'end.mp4', '--to', 1.01, '--rate', 60, '--sound', -1)
    c, code3, _ = export('slides.mkv', 'inside.mp4', '--from', 1, '--to', 3)
    d, code4, _ = export('hevc10.mkv', 'middle.mp4', '--from', 2.02, '--to', 2.1, '--sound', -1)
    end, inside, middle = times(b), times(c), times(d)
    _, code5, says = export('hevc10.mkv', 'behind.mp4', '--from', 9)
    return (code == code2 == code3 == code4 == 0 and int(v['nb_read_packets']) == 120 and db > 34 and abs(length - 2) < 0.06
            and near(end, [n / 60 for n in range(61)] + [1.01]) and near(inside, [0, 2]) and near(middle, [0, 0.0217, 0.0633, 0.08])
            and code5 == 1 and says[-1].startswith('failed'),
            f'parts: {length:.2f} s with {db:.1f} dB, {len(end) - 1} pictures until 1.01 s, one held picture {inside}, cut inside of pictures {middle}')


def turned():
    """A film that was turned while recording is written as it is, with the note how to turn it. Interlaced pictures become two."""
    f, code, _ = export('turned.mp4', 'turned.mp4', '--upscale', 0)
    v, _, _ = probe(f)
    turn = [d.get('rotation') for d in v.get('side_data_list', [])]
    db = psnr(f, 'turned.mp4', 24, 24, '540:960')
    g, code2, _ = export('fields.ts', 'fields.mp4')
    w, _, _ = probe(g)
    _, code3, says = export('cover.mp3', 'sound.mp4')
    return (code == code2 == 0 and turn == [-90] and (v['width'], v['height']) == (960, 540) and db > 38 and w['avg_frame_rate'] == '50/1' and int(w['nb_read_packets']) == 300
            and code3 == 1 and 'no moving pictures' in says[-1],
            f'a turned film stays turned {turn}, {db:.1f} dB, interlaced ones have {w.get("avg_frame_rate")} pictures a second, only sound: {says[-1:]}')


def heavy():
    f, code, says = export('uhd60_hevc.mp4', 'heavy.mp4', '--rate', 120, '--quality', 18, '--to', 0.4, '--codec', 'hevc', '--smooth', 1)
    v, _, _ = probe(f)
    return code == 0 and v.get('avg_frame_rate') == '120/1', f'4K with 120 pictures and a quality of ones own: {v.get("avg_frame_rate")} {says[-1:]}'


def failures():
    bad = []
    f, code, says = export('hollow.mp4', 'hollow.mp4')
    if code != 1 or not says or not says[-1].startswith('failed') or f.exists() or Path(f'{f}.part').exists():
        bad.append(f'damaged film: {code} {says[-1:]}')
    _, code, says = export('nothing.mp4', 'nothing.mp4')
    if code != 1 or not says[-1].startswith('failed'):
        bad.append(f'missing film: {code} {says[-1:]}')
    before = (MEDIA / 'vertical.mp4').stat().st_size
    done = subprocess.run([TOOL, MEDIA / 'vertical.mp4', MEDIA / '..' / 'media' / 'VERTICAL.mp4', '--runtime', ROOT / 'dist/nvidia'], stdin=subprocess.DEVNULL, **TEXT)
    if done.returncode != 1 or (MEDIA / 'vertical.mp4').stat().st_size != before:
        bad.append(f'over itself: {done.returncode} {done.stdout[-80:]}')
    _, code, says = export('hevc10.mkv', 'nowhere/x.mp4')
    if code != 1 or not says[-1].startswith('failed'):
        bad.append(f'missing folder: {code} {says[-1:]}')
    _, code, says = export('uhd60_hevc.mp4', 'big.mp4', '--size', 2160, '--codec', 'h264', '--rate', 7)
    if code != 1:
        bad.append('a rate of 7 was accepted')
    return not bad, 'failures are told and leave nothing behind' + ''.join('\n        ' + b for b in bad)


def other_sound():
    """A sound file that the viewer has added, as it is and from the middle on."""
    f, code, _ = export('vertical.mp4', 'other sound.mp4', '--upscale', 0, '--sound-file', MEDIA / 'place.mkv')
    g, code2, _ = export('vertical.mp4', 'other sound later.mp4', '--upscale', 0, '--sound-file', MEDIA / 'place.mkv', '--from', 1)
    a, b = delay_ms(f, MEDIA / 'place.mkv'), None
    if code2 == 0:
        x, y = samples(g, 0.2, 1.2), samples(MEDIA / 'place.mkv', 1.2, 1.2)
        n = min(len(x), len(y))
        b = max(range(-480, 481), key=lambda d: sum(x[i + d] * y[i] for i in range(500, n - 500, 3))) / 8
    h, code3, _ = export('vertical.mp4', 'other sound converted.mp4', '--upscale', 0, '--sound-file', MEDIA / 'hole.mkv')
    over = [float(sound['duration']) - float(picture['duration']) for picture, sound, _ in map(probe, (f, g, h))]
    return (code == code2 == code3 == 0 and probe(f)[0]['height'] == probe(MEDIA / 'vertical.mp4')[0]['height'] and a is not None and abs(a) < 3 and abs(b) < 3
            and max(over) < 0.03, f'the sound of another file {a} ms late, {b} ms from the middle on, and ends with the film: {[round(o, 3) for o in over]} s')


def files():
    """What belongs to others stays as it is: a film with an unlucky name, a second export into the same file, an old file."""
    bad = []
    film = OUT / 'unlucky.mp4.part'
    shutil.copyfile(MEDIA / 'vertical.mp4', film)
    _, code, says = export(film, 'unlucky.mp4', '--card', 9)
    if code != 1 or film.stat().st_size != (MEDIA / 'vertical.mp4').stat().st_size:
        bad.append(f'a film called like the unfinished file: {code} {says[-1:]}')
    film.unlink(missing_ok=True)
    second = OUT / 'both (2).mp4'
    second.unlink(missing_ok=True)
    with ThreadPoolExecutor(2) as pool:
        both = list(pool.map(lambda to: export('vertical.mp4', 'both.mp4', '--upscale', 0, '--to', to), (2, 2.5)))
    if any(code for _, code, _ in both) or min(probe(both[0][0])[2], probe(second)[2]) < 1.9:
        bad.append(f'two exports into one file: {[code for _, code, _ in both]}')
    # A file that somebody makes, or writes into, while the export works.
    for name, before in (('new.mp4', None), ('changed.mp4', 'the old file'), ('told.mp4', None)):
        target, other = OUT / name, OUT / name.replace('.', ' (2).')
        for file in (target, other):
            file.unlink(missing_ok=True)
        if before:
            target.write_text(before)
        # The last one comes before the program is there, which has heard that there was none.
        early = name == 'told.mp4'
        if early:
            target.write_text('of somebody else')
        p = subprocess.Popen([TOOL, MEDIA / 'vertical.mp4', target, '--upscale', '0', '--runtime', ROOT / 'dist/nvidia', *(['--replaces', '0'] if early else [])],
                             stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True, encoding='utf-8')
        first = p.stdout.readline()
        target.write_text('of somebody else')
        says = p.stdout.read().splitlines()
        if p.wait(60) or not first.startswith('part') or target.read_text() != 'of somebody else' or f'named {other}' not in says or probe(other)[2] < 1.9:
            bad.append(f'{name} was taken: {p.returncode} {says[-2:]} {target.stat().st_size}')
    used = OUT / 'used.mp4'
    used.write_text('the old file')
    with open(used):
        done = subprocess.run([TOOL, MEDIA / 'vertical.mp4', used, '--runtime', ROOT / 'dist/nvidia'], stdin=subprocess.DEVNULL, timeout=5, **TEXT)
    if done.returncode != 1 or 'in use' not in done.stdout or used.read_text() != 'the old file':
        bad.append(f'over a file in use: {done.returncode} {done.stdout[-90:]}')
    for name in ('uhd60_hevc.mp4', 'hevc10.mkv'):
        film, target = OUT / f'locked {name}', OUT / f'locked {name}.mp4'
        shutil.copyfile(MEDIA / name, film)
        target.write_text('the old file')
        with open(film, 'rb') as f:
            f.seek(film.stat().st_size * 6 // 10)
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 200_000)        # reading there fails, like on a broken disk
            done = subprocess.run([TOOL, film, target, '--upscale', '0', '--runtime', ROOT / 'dist/nvidia'], stdin=subprocess.DEVNULL, timeout=60, **TEXT)
        if done.returncode != 1 or 'reading the film' not in done.stdout or target.read_text() != 'the old file':
            bad.append(f'{name} on a disk that fails: {done.returncode} {done.stdout[-120:]}')
        film.unlink(missing_ok=True)
    left = [p.name for name in ('unlucky', 'both', 'used', 'locked') for p in OUT.glob(f'{name}*.part')]
    return not bad and not left, f'files of others stay as they are {left or ""}' + ''.join('\n        ' + b for b in bad)


def stopping(when, name):
    """`when` is the line of the progress at which to stop, 0 for the first line of all."""
    target = OUT / f'{name} 日本語.mp4'
    target.write_text('the old file')
    p = subprocess.Popen([TOOL, MEDIA / 'uhd60_hevc.mp4', target, '--rate', '120', '--to', '3', '--runtime', ROOT / 'dist/nvidia'], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, text=True, encoding='utf-8')
    seen, begin = 0, 0
    for line in p.stdout:
        seen += line.startswith('progress')
        if seen == when and (seen or line.startswith('part')) or line.startswith('progress 999'):
            begin = time.time()
            for part in ('st', 'op\n'):
                p.stdin.write(part)
                p.stdin.flush()
                time.sleep(0.02)
            break
    threading.Thread(target=p.stdout.read, daemon=True).start()
    code = p.wait(20)
    took = time.time() - begin
    return (code == 2 and target.read_text() == 'the old file' and not Path(f'{target}.part').exists() and took < (12 if when else 1.5),
            f'{name} after {took:.1f} s with code {code}, the old file is untouched')


CHECKS = [plain, lambda: grown('h264', 1440, 60, '1440p', 120, (2560, 1440)), lambda: grown('hevc', 2160, 120, '4k120', 240, (3840, 2160)),
          lambda: grown('av1', 2160, 60, '4k av1', 120, (3840, 2160)), lambda: grown('hevc', 1440, 0, 'upright', 48, (1440, 2558)),
          between, neural, sounds, other_sound, odd, parts, turned, heavy, failures, files, lambda: stopping(3, 'stopped'), lambda: stopping(-1, 'stopped at the end'),
          lambda: stopping(0, 'stopped while starting')]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    good = True

    def run(check):
        try:
            return check()
        except Exception as e:
            return False, f'{getattr(check, "__name__", "?")}: {type(e).__name__}: {e}'
    with ThreadPoolExecutor(5) as pool:
        for ok, text in pool.map(run, CHECKS):
            print(('  ok    ' if ok else '  FAIL  ') + text, flush=True)
            good &= bool(ok)
    print('export: ' + ('passed' if good else 'FAILED'))
    return 0 if good else 1


if __name__ == '__main__':
    sys.exit(main())
