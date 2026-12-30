# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Checks that KOMA has what docs/MPC.md and docs/UI.md promise.

  python tools/check_mpc.py [koma.exe]   the newest one that cargo has built, when none is named

- Every action named in MPC.md exists in the program, and what it calls 「ある」 has an action.
- In the layout "MPC" the actions of a line have exactly the default keys of MPC-HC that stand in that line. A key in
  brackets behind the action says where KOMA has it instead.
- No other action lies on a default key of MPC-HC.
- The table of keys in UI.md is that of the program, in both layouts.
"""
import re
import subprocess
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
BUILT = ROOT / 'shell' / 'target' / 'x86_64-pc-windows-msvc'
KEY_NAMES = {'←': 'Left', '→': 'Right', '↑': 'Up', '↓': 'Down', '−': '-', 'comma': ',', 'Apps': 'Menu'}
MOVES = {'left': 4, 'right': 6, 'up': 8, 'down': 2, 'up-left': 7, 'up-right': 9, 'down-left': 1, 'down-right': 3}
# 「ある」 without an action: kinds of files, settings, and the command line.
ELSEWHERE = 'Audio Renderer', '設定: ', 'コマンドライン', '音だけ', '飾りの', 'スマホ', '動画サイト'

problems = []


def program():
    """The name of every action, and its keys in the layouts KOMA and MPC."""
    built = [koma for koma in (BUILT / kind / 'koma.exe' for kind in ('release', 'debug')) if koma.exists()]
    koma = Path(sys.argv[1]) if len(sys.argv) > 1 else max(built, key=lambda koma: koma.stat().st_mtime)
    said = subprocess.run([koma, '--actions'], capture_output=True, text=True, encoding='utf-8', check=True).stdout
    table = {}
    for name, label, *layouts in (line.split('\t') for line in said.splitlines()):
        if not label:
            problems.append(f'{name} has no Japanese name')
        # The key between the left Shift and Z is another backslash, and only some keyboards have it.
        table[name] = [set(keys.split()) - {'Oem102'} for keys in layouts]
    print(f'{koma}: {len(table)} actions')
    return table


def rows(document, columns):
    """The rows of every table with these first cells in its title."""
    ours = False
    for line in (ROOT / 'docs' / document).read_text('utf-8').splitlines():
        cells = [cell.strip() for cell in line.strip().strip('|').split('|')] if line.startswith('|') else []
        if cells[:len(columns)] == columns:
            ours = True
        elif not cells:
            ours = False
        elif ours and not set(cells[0]) <= {'-', ':'}:
            yield cells


def keys(text):
    """`Ctrl+↓ ↑, U` as [['Ctrl+Down', 'Ctrl+Up'], ['U']]: ways to press something, and in each of them one key per
    action. What is held counts until the next comma, and before a digit always."""
    text = re.sub(r'(\d)〜(\d)', lambda m: ' '.join(str(digit) for digit in range(int(m[1]), int(m[2]) + 1)), text)
    text = re.sub(r'\S+ or ', '', text.replace('Menu key', 'Menu')).replace('テンキー', 'Num').replace('、', ', ')
    ways, held, pad, begun = [[]], '', '', False
    for word in text.split():
        ends = len(word) > 1 and word.endswith(',')
        modifiers, number_pad, key = re.fullmatch(r'((?:(?:Ctrl|Shift|Alt)\+)*)(Num)?(.*)', word[:-1] if ends else word).groups()
        if modifiers or number_pad:
            held, pad = modifiers or (held if begun else ''), number_pad or ''
        elif not key.isdigit() and not begun:
            held = pad = ''
        elif not key.isdigit() and len(key) > 1:
            pad = ''
        # `Num + -`: what stands alone is held for everything up to the comma.
        begun = not ends
        if key:
            ways[-1].append(held + pad + KEY_NAMES.get(key, key))
        elif number_pad and (ends or word == text.split()[-1]):
            ways[-1].extend(f'{held}Num{digit}' for digit in range(1, 10))
        if ends:
            ways.append([])
    return [way for way in ways if way]


def names(text):
    """`window-25`〜`window-200` and `move-left` など8方向 are written out."""
    listed = re.findall(r'`([a-z0-9-]+)`', text)
    listed += ['window-50', 'window-100'] if '`window-25`〜`window-200`' in text else []
    return listed + ([f'move-{way}' for way in MOVES if way != 'left'] if '8方向' in text else [])


def check_mpc(table):
    of_mpc, promised = {}, {}
    lines = list(rows('MPC.md', ['MPC', '標準キー']))
    for mpc, standard, koma, action in lines:
        if 'マウス' in mpc:
            continue
        there = koma.startswith('ある')
        for name in set(names(action) + ([] if there else names(koma))) - set(table):
            problems.append(f'MPC.md, {mpc}: the program has no action {name}')
        known = [name for name in names(action) if name in table]
        if there and not known and not mpc.startswith(ELSEWHERE):
            problems.append(f'MPC.md, {mpc}: no action is named')
        default = {key for way in keys(re.sub(r'\S*ホイール|右クリック|など', '', standard)) for key in way}
        of_mpc.update({key: mpc for key in default})
        instead = re.search(r'（((?:Ctrl|Shift|Alt)\+.*?)）', action)
        wanted = {key for way in keys(instead[1]) for key in way} if instead else default
        for name in known:
            promised.setdefault(name, set()).update(wanted)
        have = set().union(*(table[name][1] for name in known))
        if known and wanted - have:
            problems.append(f'MPC.md, {mpc}: {" ".join(sorted(wanted - have))} does nothing in the layout MPC')
        if known and wanted and have - wanted:
            problems.append(f'MPC.md, {mpc}: the program also has {" ".join(sorted(have - wanted))}')
    for name, (_, layout) in table.items():
        for key in layout & set(of_mpc) - promised.get(name, set()):
            problems.append(f'{key} is {name} in the layout MPC, but in MPC it is {of_mpc[key]}')
    print(f'MPC.md: {len(lines)} lines, {len(promised)} actions, {len(of_mpc)} default keys')


def check_ui(table):
    seen = set()
    for action, *layouts in rows('UI.md', ['Action', 'KOMA', 'MPC']):
        if layouts[1] == 'the same':
            layouts[1] = layouts[0]
        groups = [re.findall(r'`([a-z0-9*-]+)`', group) for group in action.split(';')]
        # `window-25`; `-50`: the beginning is that of the first one.
        first = groups[0][0].split('-')[0]
        groups = [[first + name if name.startswith('-') else name for name in group] for group in groups]
        for layout, text in enumerate(layouts):
            held = ''
            for group, part in zip(groups, text.split(';') + [''] * len(groups)):
                # `Alt+Num 1, 3; 8, 2`: what is held goes on behind the semicolon.
                part = f'{held} {part}' if re.match(r'\s*\d', part) else part
                held = re.findall(r'(?:(?:Ctrl|Shift|Alt)\+)*(?:Num)?(?=\s*\d)', part)[0] if re.search(r'\d', part) else held
                ways = keys(part)
                if 'move-*' in group:
                    expected = {f'move-{way}': {f'Ctrl+Num{digit}'} for way, digit in MOVES.items()} | {'view-center': {'Ctrl+Num5'}}
                elif all(len(way) == len(group) for way in ways):
                    expected = {name: {way[index] for way in ways} for index, name in enumerate(group)}
                else:
                    flat = [key for way in ways for key in way]
                    expected = {name: {flat[index]} for index, name in enumerate(group)} if len(flat) == len(group) else {name: set(flat) for name in group}
                for name, wanted in expected.items():
                    seen.add(name)
                    have = table.get(name, [set(), set()])[layout]
                    if have != wanted:
                        where = ('KOMA', 'MPC')[layout]
                        problems.append(f'UI.md, {name} in the layout {where}: {" ".join(sorted(wanted)) or "nothing"}, but the program has {" ".join(sorted(have)) or "nothing"}')
    for name in sorted(set(table) - seen):
        if any(table[name]):
            problems.append(f'UI.md does not name {name}, which has {" ".join(sorted(set().union(*table[name])))}')
    print(f'UI.md: {len(seen)} actions with keys')


def main():
    table = program()
    check_mpc(table)
    check_ui(table)
    for problem in problems:
        print('*', problem)
    print('failed' if problems else 'everything is as it is written')
    sys.exit(bool(problems))


if __name__ == '__main__':
    main()
