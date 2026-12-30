# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Runs the player with the real core through what a viewer does, and checks what comes of it.

  python tools/check_shell.py [name ...] [--koma <program>]      all trials take about two minutes

Each trial is a script in a small window behind all others: silent, without the focus, and with settings of its own in
build/checks/shell, where the pictures it takes stay. Needs a complete build (`tools/build.py --into build/try`) and the
films of tools/make_media.sh. Nothing is fetched from NVIDIA: `parts` has a stand-in for their servers.

Do not run it in a loop: every start of the core makes NVIDIA's NGX start its updater twelve times, and these processes stay
for some minutes, with 24 MB each.
"""
import argparse
import functools
import http.server
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
from check_export import samples
from properties import name as program_name

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT / 'build' / 'media'
OUT = ROOT / 'build' / 'checks' / 'shell'
# Without this NVIDIA's driver would keep the code it makes in the folder of the player that is used here.
GPU_CODE = ROOT / 'build' / 'checks' / 'gpu-code'
SURROUNDINGS = {**os.environ, 'CUDA_CACHE_PATH': str(GPU_CODE)}
NAME = '秘密の動画'       # must not be in any log


class Report:
    """What the step `report` has printed."""

    def __init__(self, text):
        def of(pattern, usual=''):
            found = re.search(pattern, text, re.S)
            return found[1] if found else usual
        numbers = lambda text: tuple(int(number) for number in re.findall(r'-?\d+', text))
        self.state = of(r'\n +state: (\w+)', 'None')
        self.at = int(of(r'position_ns: (-?\d+)', '0')) / 1e9
        self.length = int(of(r'duration_ns: (\d+)', '0')) / 1e9
        self.place = numbers(of(r'place: PixelRect \{(.*?)\}'))
        self.fps = int(of(r'source_mhz: (\d+)', '0')) / 1000
        self.smooth = of(r'\n +smooth: (\w+)')
        self.error = of(r'\n +error: "(.*?)"')
        self.film = re.split(r'[\\/]', of(r'\nfilm \w+\(\w+\("(.*?)"\)'))[-1]
        self.films = int(of(r'number .*? of (\d+) in the list', '0'))
        self.tracks = of(r'\ntracks FilmTaste \{ (.*?) \}')

    def __repr__(self):
        return f'{self.state} {self.film} at {self.at:.2f} of {self.length:.2f} in {self.place}, {self.fps} fps, {self.films} films, {self.tracks} {self.error}'


def between(low, value, high):
    assert low <= value <= high, f'{value:.2f} is not between {low} and {high}'


def equal(value, wanted):
    assert value == wanted, f'{value!r} is not {wanted!r}'


def chapters(folder, first, menu, typed, part):
    between(3.0, first.at, 4.2)
    between(7.5, menu.at, 8.7)
    between(1.5, typed.at, 2.6)
    # From A at about 2 s to B about 1.2 s later, and round again.
    between(1.5, part.at, 4.2)


def turned(folder, first, second):
    equal(first.place, (0, 0, 540, 960))
    equal(second.place, (0, 0, 960, 540))


def steps(folder, still, one, three, two, key, back, end, start):
    picture = 1 / 24
    equal([round((r.at - still.at) / picture) for r in (three, two)], [round((one.at - still.at) / picture) + 2, round((one.at - still.at) / picture) + 1])
    assert still.at < one.at
    equal([round(r.at, 2) for r in (key, back, end, start)], [2.0, 0.0, 7.0, 0.0])


def listed(folder, first, second, third):
    equal([r.film for r in (first, second, third)], ['plain.flac', 'chapters.mkv', 'cover.mp3'])
    equal([r.films for r in (first, second, third)], [5, 5, 5])
    lengths = re.findall(r'EXTINF:([\d.-]+)', (folder / 'playlist.m3u8').read_text('utf-8'))
    equal([round(float(length)) for length in lengths], [6, 12, 6, 6, 6])


def pictures(folder):
    equal(sorted(file.name for file in (folder / 'Pictures').iterdir())[-1], 'place 一覧.png')
    equal(len(list((folder / 'Pictures').iterdir())), 2)


def clicks_in(new):
    """Where in their second the clicks are."""
    assert new.stat().st_size > 100_000, 'there is no new film'
    return [at / 8000 % 1 for at, level in enumerate(samples(new, 0, 8)) if abs(level) > 0.2]


def with_own_sound(folder):
    clicks = clicks_in(folder / f'{NAME} 1440p 60fps.mp4')
    assert clicks and all(click < 0.05 or click > 0.95 for click in clicks), f'it does not click with every second: {clicks[:5]}'


def take_name(folder):
    """Somebody else writes a file with the name of the new film, while that one is still being made."""
    for _ in range(1200):
        if any(folder.glob('*.part')):
            return (folder / f'{NAME} 1440p 60fps.mp4').write_text('of somebody else')
        time.sleep(0.05)


def with_added_sound(folder):
    equal((folder / f'{NAME} 1440p 60fps.mp4').read_text(), 'of somebody else')
    clicks = clicks_in(folder / f'{NAME} 1440p 60fps (2).mp4')
    assert clicks and all(0.45 < click < 0.55 for click in clicks), f'it does not click between the seconds: {clicks[:5]}'


def subtitles(folder, first, second, off):
    assert 'subtitles: None' in first.tracks, first
    assert 'subtitles: Some(Track(' in second.tracks, second
    equal(off.state, 'Playing')


def dropped(folder, with_track, films):
    equal((with_track.film, with_track.state), ('place.mkv', 'Playing'))
    assert 'Some(File("layers.mks"))' in with_track.tracks, with_track
    equal((films.film, films.films), ('chapters.mkv', 2))


def closed(folder, again, gone):
    between(3.0, again.at, 6.0)
    equal((gone.state, gone.film), ('Empty', ''))
    # The film is as short as that its position counts as the start, but what was chosen for it is kept.
    assert re.search(r'^tracks \S+ \S+ 10 0 .*chapters\.mkv$', (folder / 'settings.txt').read_text('utf-8'), re.M), 'the delay is not kept'


def counted_down(folder):
    said = (folder / 'said.txt').read_text('utf-8')
    equal(re.findall(r'not in a test: Power\((\w+)\)', said), ['MonitorOff'])


def arrived(folder, without, loading, there, unwanted):
    equal((without.state, without.smooth), ('Playing', 'Unavailable'))
    equal((loading.state, loading.smooth), ('Playing', 'Unavailable'))
    # A new core has taken over where the film was, and it uses them.
    equal((there.state, there.film, there.smooth), ('Playing', 'chapters.mkv', 'Active'))
    between(loading.at + 2, there.at, loading.at + 6)
    # The program itself has loaded them, so all of them stay and work until it starts again. Another program may still use
    # them then.
    equal((unwanted.state, unwanted.smooth), ('Playing', 'Active'))
    links, log = folder / 'koma-stand-in', (folder / f'{program_name()}.log').read_text('utf-8')
    equal(links.exists(), 'are still there' in log)


def waited(folder, waiting, there):
    # All libraries are there, but the core hears nothing of them before Microsoft's runtime is there too.
    equal((waiting.state, waiting.smooth), ('Playing', 'Unavailable'))
    equal((there.state, there.film, there.smooth), ('Playing', 'chapters.mkv', 'Active'))


def options(folder, first):
    equal((first.state, first.at, first.film), ('Paused', 5.0, 'place.mkv'))
    assert '"clicks_between.wav"' in first.tracks and '"ja.srt"' in first.tracks, first


TRIALS = {
    # name: (what stands on the command line, steps, what has to come of it)
    'chapters': (['chapters.mkv'], 'ready; wait 700; do next; wait 700; report; menu 移動/チャプター/0:07  おわり; wait 500; report; key ctrl+G; '
                 'type 1.5; wait 200; capture go-to.png; key Enter; wait 500; report; do mark-a; wait 1200; do mark-b; wait 2500; report', chapters),
    'turned': (['turned.mp4'], 'ready; wait 700; report; do turn-left; wait 600; report; do mirror; wait 400; capture mirrored.png', turned),
    'cover': (['cover.mp3'], 'ready; wait 700; move 300 200; wait 300; report; capture bar.png; do info; wait 300; capture info.png',
              lambda folder, r: equal((r.state, r.length, r.place), ('Playing', 6.0, (0, 0, 960, 540)))),
    'song': (['alone/plain.flac'], 'ready; wait 700; report; capture title.png', lambda folder, r: equal((r.state, r.length, r.fps), ('Playing', 6.0, 0.0))),
    'fields': (['fields.ts'], 'ready; wait 900; report; menu 映像/インターレース解除/しない; wait 900; report', lambda folder, on, off: equal((on.fps, off.fps), (50.0, 25.0))),
    'subtitles': (['subtitles.mkv'], 'ready; wait 700; report; do next-subtitles; wait 900; report; capture drawn-by-core.png; do next-subtitles; wait 500; report', subtitles),
    'steps': (['place.mkv'], 'ready; wait 600; do play; wait 300; report; do step-forward; wait 300; report; do step-forward; do step-forward; wait 400; report; '
              'do step-back; wait 500; report; do key-forward; wait 500; report; do key-back; wait 500; report; do end; wait 400; report; do start; wait 400; report', steps),
    'loop': (['turned.mp4'], 'ready; do repeat; do end; wait 7000; report', lambda folder, r: (equal(r.state, 'Playing'), between(0, r.at, 5))),
    'follow': (['tail.mp4', 'turned.mp4'], 'ready; do end; wait 7000; report', lambda folder, r: equal((r.film, r.state), ('turned.mp4', 'Playing'))),
    'close': (['tail.mp4', '--start-at', '0:03', '--close'], 'ready; wait 60000', lambda folder: None),
    # The second film cannot be opened. That is said for 3 s, and then the program closes all the same.
    'close-after-failure': (['cover.mp3', 'hollow.mp4', '--start-at', '0:05', '--close'], 'ready; wait 60000', lambda folder: None),
    'countdown': (['tail.mp4', '--start-at', '0:03', '--monitor-off'], 'ready; wait 7000; capture countdown.png; wait 34000', counted_down),
    'view': (['place.mkv'], 'ready; wait 600; do zoom-in; do zoom-in; do zoom-in; do zoom-in; wait 300; report; do view-reset; wait 300; report; do next-fit; do colors; wait 300; '
             'capture colors.png', lambda folder, large, usual: (between(1166, large.place[2], 1168), equal(usual.place, (0, 0, 960, 540)))),
    'list': (['chapters.mkv', 'turned.mp4', 'cover.mp3', 'alone/plain.flac', 'subtitles.mkv'],
             'ready; do playlist; wait 1500; report; do next-film; ready; wait 1300; report; capture list.png; do next-film; ready; wait 1300; report', listed),
    'pictures': (['place.mkv'], 'ready; wait 600; do save-picture; wait 900; do contact-sheet; wait 5000', pictures),
    'settings': (['place.mkv'], 'ready; do settings; wait 700; capture-settings page.png', lambda folder: (folder / 'page.png').stat()),
    'reopen': (['chapters.mkv'], 'ready; wait 600; do next; wait 600; do reopen; ready; wait 800; report; do sound-later; wait 300; do close-film; wait 500; report', closed),
    'drop': (['place.mkv'], 'ready; wait 500; drop {media}/layers.mks; wait 900; report; drop {media}/chapters.mkv|{media}/turned.mp4; wait 300; ready; wait 700; report', dropped),
    'options': (['place.mkv', '--start-at', '0:05', '--pause', '--sub', 'ja.srt', '--dub', 'clicks_between.wav'], 'ready; wait 1200; report; capture paused.png', options),
    'web': (['http://place.mkv'], 'ready; wait 900; report', lambda folder, r: equal((r.film, r.state, r.length), ('place.mkv', 'Playing', 12.0))),
    'live': (['http://hls/live.m3u8'], 'ready; wait 900; report', lambda folder, r: equal((r.film, r.state, r.length), ('live.m3u8', 'Playing', 0.0))),
    'gone': (['http://nothing.mp4'], 'ready; wait 300; report', lambda folder, r: (equal(r.state, 'Failed'), equal('404' in r.error, True))),
    'export': ([f'{NAME}.mkv'], 'ready; wait 500; key ctrl+E; wait 500; key Enter; wait 500; exported; wait 200', with_own_sound),
    'dubbed': ([f'{NAME}.mkv', '--dub', f'音 {NAME}.wav'], 'ready; wait 800; key ctrl+E; wait 500; capture sheet.png; key Enter; wait 500; exported; wait 200; '
               'capture there.png', with_added_sound),
    'parts': (['chapters.mkv', '--pretend', 'no-parts'], 'ready; do repeat; wait 700; report; key S; wait 400; capture sheet.png; word 同意して入れる; wait 1200; capture loading.png; '
              'report; wait 4600; report; capture there.png; do settings; wait 500; word 映像; word 消す…; wait 200; capture-settings question.png; word 消す; wait 7000; report', arrived,
              'wait 1500'),
    'runtime': (['chapters.mkv', '--pretend', 'no-runtime'], 'ready; do repeat; key S; wait 300; word 同意して入れる; wait 5000; capture waits.png; report; word 使う; wait 300; '
                'capture not-yet.png; wait 15500; word 使う; wait 4000; report', waited),
}


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def warm_up(koma):
    """The first time NVIDIA's libraries need some ten seconds to make their code for the card, and more when two do it at once."""
    if not GPU_CODE.exists():
        settings = OUT / 'warming up' / 'settings.txt'
        settings.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([koma, '--settings', settings, MEDIA / 'place.mkv', '--script', 'ready; wait 15000'], capture_output=True, env=SURROUNDINGS)


def run(name, koma, web):
    words, script, check, *later = TRIALS[name]
    folder = OUT / name
    # A library that somebody uses stays. Only links to them are here.
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True, exist_ok=True)
    if name in ('export', 'dubbed'):
        # The new film lands beside the old one.
        shutil.copy(MEDIA / 'place.mkv', folder / f'{NAME}.mkv')
        shutil.copy(MEDIA / 'clicks_between.wav', folder / f'音 {NAME}.wav')
    if name == 'dubbed':
        threading.Thread(target=take_name, args=[folder], daemon=True).start()

    def whole(word):
        file = next((file for file in (folder / word, MEDIA / word) if file.is_file()), word)
        return word.replace('http://', web) if word.startswith('http') else str(file)
    script = re.sub(r'(capture(?:-settings)?) ', lambda m: f'{m[1]} {folder.as_posix()}/', script.replace('{media}', MEDIA.as_posix()))
    text = ''
    try:
        # `later` is what the next starts do, with the same settings and no film.
        for words, script in [(map(whole, words), script), *((['--pretend', 'no-parts'], script) for script in later)]:
            command = [koma, '--settings', folder / 'settings.txt', *words, '--script', script]
            said = subprocess.run(command, capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=100, env=SURROUNDINGS)
            text += said.stdout + said.stderr
            if said.returncode:
                break
    except subprocess.TimeoutExpired:
        return name, 'it did not end'
    (folder / 'said.txt').write_text(text, 'utf-8')
    reports = [Report('\n' + part) for part in re.split(r'^(?=Some\($|None$)', text, flags=re.M) if '\nfilm ' in part]
    try:
        equal(said.returncode, 0)
        # What the player says about steps that it cannot do.
        complaint = re.search(r'^(the menu has no|no capture|no .* on screen|unknown (step|key|action)).*', text, re.MULTILINE)
        assert not complaint, complaint[0]
        check(folder, *reports)
        log = (folder / f'{program_name()}.log').read_text('utf-8')
        for word in (NAME, '.mkv', '.mp4', '.mp3', '.flac', '.wav', '.m3u8', str(MEDIA), str(Path.home()), Path.home().as_posix()):
            assert word not in log, f'the log names a film or a person: {next(line for line in log.splitlines() if word in line)}'
    except (AssertionError, TypeError, OSError) as problem:
        return name, f'{problem}\n' + '\n'.join(f'      {report}' for report in reports)
    return name, None


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument('names', nargs='*', metavar='name', help=', '.join(TRIALS))
    a.add_argument('--koma', type=Path, default=ROOT / 'build' / 'try' / f'{program_name()}.exe')
    args = a.parse_args()
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Quiet, directory=MEDIA))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    trial = functools.partial(run, koma=args.koma.resolve(), web=f'http://127.0.0.1:{server.server_port}/')
    warm_up(args.koma.resolve())
    failed = 0
    # More than two at once would fight each other for the card.
    with ThreadPoolExecutor(2) as pool:
        for name, problem in pool.map(trial, args.names or TRIALS):
            failed += problem is not None
            print(f'  {name}: ' + (f'FAIL {problem}' if problem else 'ok'), flush=True)
    print(f'{failed} FAILED' if failed else 'all passed')
    sys.exit(bool(failed))


if __name__ == '__main__':
    main()
