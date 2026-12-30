# User interface

The picture is the interface. Nothing is on screen unless the pointer moves or something changed.
Many monitors are OLED, so no bright element may stay in one place for long.

The program is called `koma_kit::NAME`, `<name>` in this document, wherever a viewer sees it: in titles, sentences, folders and the
media controls. A sentence about the file of the program takes the name of the file that was started. KOMA is what it is called among
those who make it.

KOMA can do what Media Player Classic can do as a player; [MPC.md](MPC.md) lists it command by command. All of it is in the
menu that a right click opens, what one needs often has a key, and what one sets once is in the settings window. The picture
stays as empty as before.

All visible text is short, plain Japanese. Numbers use tabular figures.

## Look

- Black, white, and one accent `#3CBFA4`, used only for the played part of the seek bar and the split line.
- White text in three strengths: 92 % for values, 62 % for labels, 38 % for things that are off.
- Font: "LINE Seed JP" when installed, else "Yu Gothic UI". Icons are drawn as Direct2D paths.
- Edges: 24 px margin at 100 % scale. Everything scales with the monitor DPI.
- No boxes, borders, cards, or shadows around controls. Legibility over bright video comes from a soft
  black gradient behind the bar, not from outlines.
- Fade in 120 ms, fade out 250 ms, done by DirectComposition opacity, so a fade never redraws anything.
- Whatever stays in one place dims after 60 s without input.

## Empty window

Centered: 「動画をここにドロップ」, below it in the weaker strength 「Ctrl+O で開く」. Below that up to five recent
files as text rows: name, and 「12:03 から」 when there is a saved position. Click opens. When the last session ended with a
list of two or more films, the first row is 「前のリスト」 with 「12本」 at the right; a click brings the list back and goes on
where it was.

## Control bar

Appears on pointer movement, disappears 1.8 s after the last one, at once when the pointer leaves the window.
Stays while paused and while the pointer rests on it. In full screen the cursor hides with it.

1. Seek bar across the full width, 3 px, 6 px under the pointer. The hit area is 24 px high. Dragging seeks
   live. Hover shows the time and a small preview picture (from `thumbnail`, fetched on a worker thread; show
   the time at once and the picture when it arrives). Without previews (`KOMA_IS_REMOTE`, only sound) the time alone.
   Chapters are gaps of 2 px in the line; under the pointer the name of the chapter stands before the time. The part between
   A and B is a stronger piece of the line, from the first mark on.
2. Below, left: previous, play/pause, next, then `0:42 / 2:15`. Previous and next are missing while there is nothing to go to
   on either side; when only one of them is possible, the other one is weak, so that nothing moves.
3. Below, right: 「補間」「超解像」「DLSS 5」「比較」, export, list, speaker and volume line, menu (three dots), full screen.

In a narrow window things go in this order: the four words, the volume line, export, previous and next, list. In a low window an
open sheet can need the place of the bar, which is gone then until the sheet is closed.

The four words are switches. Off is the weak strength, on is the strong one, loading pulses slowly,
unavailable is struck through. While NVIDIA's libraries are missing, the first three and their keys open the sheet about them.
Otherwise a click moves to the next setting and a toast says what it is now:

- 補間: 切 → 軽い → 標準 → 高画質 (options 0 to 3, default 2)
- 超解像: 切 → 標準 → 強め → 高画質素材向け (0 to 3, default 1)
- DLSS 5: 切 → 弱め → 標準 → 強め (strength 0, 400, 700, 1000, default 0). Loading takes about ten seconds the
  first time.
- 比較: 切 → 左右で比べる → 元の映像 (0 to 2)

With 比較 on, a thin accent line with a small handle marks the split; drag it anywhere on the picture.
「元」 and 「処理後」 stand beside the line at the top while the bar is visible.

Under load the core can lower the level by itself. The word 補間 then shows a small dot, and the stats
panel names the level in use.

## Toast

One line at the top left, 1.2 s, same place as the file name that appears for 2 s when a file opens. A name that is too long ends
in an ellipsis; a sentence goes on in the lines below, because what to do stands at its end.

While `KOMA_IS_WAITING` lasts longer than half a second, 「読み込み中」 stands there.

## Menu

A right click anywhere on the picture or the bar, the menu key, or the three dots on the bar open a menu of Windows, dark,
with the keys of the present layout at the right. It is a real popup menu: arrows, letters, Esc and submenus work as
everywhere, it can reach beyond the window, and the film goes on. A letter that is a key of the player does in the open menu what it
does outside, when the entry is there. What is chosen has a dot or a tick. What is not possible now is grey. Its content comes from
one description that also knows the keys, and has this order:

```
開く…
フォルダーを開く…
クリップボードから開く
最近の動画 ▸           up to 20, then 履歴を消す
お気に入り ▸           この場面を登録, then the entries with their times, then 整理 ▸ (a click on one takes it out)
再生リスト
───
再生 / 一時停止        the word for what it will do
停止
前へ
次へ
移動 ▸                 時刻を指定… / 最初へ / 5秒戻る, 5秒進む / 1コマ戻る, 1コマ進む / 前後のキーフレーム / 前後の字幕 / チャプター ▸
速さ ▸                 0.25 0.5 0.75 1 1.25 1.5 2 3 4倍
くり返し ▸             しない / この動画 / リスト全体 ─ ここをAに / ここをBに / A-Bを解除 ─ 順番を混ぜる
終わったら ▸           そのまま止まる / 次の動画へ / プレーヤーを閉じる ─ 今回だけ: スリープ / 休止状態 / シャットダウン / サインアウト / 画面をロック / モニターを消す
───
映像 ▸                 補間 ▸ / 超解像 ▸ / DLSS 5 ▸ / 比較 ▸ ─ 縦横比 ▸ / 合わせ方 ▸ / 拡大と位置 ▸ / 回転と反転 ▸ ─ 色の調整… / インターレース解除 ▸ / 映像トラック ▸
音声 ▸                 the tracks / 音声ファイルを足す… ─ 出力先 ▸ / ずれ ▸ / 増幅 ▸ / 音量をそろえる / チャンネル ▸
字幕 ▸                 出さない / the tracks / 字幕ファイルを足す… ─ ずれ ▸ / 大きさ ▸ / 高さ ▸
ウィンドウ ▸           全画面 / 50 100 200 % / 画面に合わせる ─ いつも手前 ▸ / 枠を消す
───
画像を保存
画像をコピー
場面の一覧を保存…
動画に書き出す…
ファイル ▸             情報 / 場所を開く / 開き直す / ごみ箱へ… / 閉じる
───
設定…
終了
```

## Keys

Every action has a name in the program, such as `sound-later`, a Japanese name, and up to three keys. There are two
layouts. The usual one is called `<name>`; MPC has exactly the default keys of MPC-HC, and what MPC does not know lies on keys that are
free there. The settings window switches between them and changes single keys. The settings file keeps the layout and only
what differs from it. A key that the viewer has changed stays as it is when the layout is switched.
`tools/check_mpc.py` compares the table below and that of [MPC.md](MPC.md) with the program.

| Action | KOMA | MPC |
|---|---|---|
| `play` | Space, K | Space |
| `stop` 止めて最初へ | | . |
| `full-screen` | F, Alt+Enter, F11 | Alt+Enter, F11 |
| `enter` full screen, or start the export while its sheet is open | Enter | |
| `escape` close what is open, else leave full screen | Esc | Esc |
| `back`, `forward` 5 s | ← → | ← → |
| `back-small`, `forward-small` 1 s | Shift+← → | |
| `back-large`, `forward-large` 30 s | Ctrl+← → | |
| `step-back`, `step-forward` | , . | Ctrl+← → |
| `key-back`, `key-forward` | Ctrl+Shift+← → | Shift+← → |
| `start`; `end` last 5 s | Home; End | Home; End |
| `go-to` | Ctrl+G | Ctrl+G |
| `louder`, `quieter`; `mute` | ↑ ↓; M | ↑ ↓; Ctrl+M |
| `boost-more`, `boost-less` | Shift+↑ ↓ | Shift+↑ ↓ |
| `slower`, `faster`; `normal-speed` | [ ], Ctrl+↓ ↑; \, Ctrl+R | Ctrl+↓ ↑; Ctrl+R |
| `smooth`, `upscale`, `neural` next setting | S, U, D | F6, F7, F8 |
| `compare` 左右で比べる; `original` while held | V; C | F9; C |
| `stats` | I | Ctrl+J, Ctrl+4 |
| `next-sound`, `previous-sound` | A, Shift+A | A, Shift+A |
| `sound-earlier`, `sound-later` 10 ms | Num− Num+ | Num− Num+ |
| `next-subtitles`, `previous-subtitles` | B, Shift+B | S, Shift+S |
| `subtitles` on and off | W | W |
| `subtitles-earlier`, `subtitles-later` 100 ms | F1 F2 | F1 F2 |
| `subtitles-smaller`, `subtitles-larger` | Ctrl+Num− Num+ | Ctrl+Num− Num+ |
| `subtitles-down`, `subtitles-up` | Ctrl+Shift+Num− Num+ | Ctrl+Shift+Num− Num+ |
| `line-back`, `line-forward` | Y, Shift+Y | Y, U |
| `previous`, `next` chapter, else film | PageUp PageDown | PageUp PageDown |
| `previous-film`, `next-film` | Ctrl+PageUp PageDown | Ctrl+PageUp PageDown |
| `repeat` この動画 and off | L | |
| `mark-a`, `mark-b` | | [ ] |
| `marks` A, then B, then off | R | |
| `open` | O, Ctrl+O | Ctrl+O, Ctrl+Q |
| `open-clipboard` | Ctrl+V | Ctrl+V |
| `add-subtitles` | Ctrl+L | Ctrl+L |
| `reopen` | F5 | Ctrl+E |
| `close-film`; `recycle` | Ctrl+W; | Ctrl+C; Delete |
| `save-picture` | Ctrl+S | Alt+I, F5 |
| `copy-picture` | Ctrl+C | |
| `export` | Ctrl+E | Ctrl+Shift+E |
| `info`; `show-in-folder` | Shift+F10; Ctrl+Shift+F10 | Shift+F10; Ctrl+Shift+F10 |
| `favorite` | Ctrl+D | Shift+Q |
| `playlist` | P, Ctrl+7 | Ctrl+7 |
| `settings` | Ctrl+comma | O |
| `window-25`; `-50`, `-100`, `-200`, `-fit`, `-fit-larger` | Alt+@ or Alt+`; Alt+1 2 3 4 5 | the same |
| `on-top`; `frame` | Ctrl+A, T; Ctrl+0 | Ctrl+A; Ctrl+0 |
| `zoom-in`, `zoom-out`, `wider`, `narrower`, `taller`, `flatter`, `view-reset` | Num 9 1 6 4 8 2 5 | the same |
| `move-*` in eight directions, `view-center` | Ctrl+Num, Ctrl+Num5 | the same |
| `turn-left`, `turn-right`; `flip`; `mirror` | Alt+Num 1, 3; 8, 2; 4, 6 | the same |
| `show-name`, `show-time` | N, Ctrl+I | N, Ctrl+I |
| `hide` 止めて最小化 | | B |
| `menu` | Menu key | Menu key |
| `quit` | Alt+X, Ctrl+Q | Alt+X |

The other actions of MPC.md have no key at first and can be given one.

A held key repeats what goes in steps: jumps, steps, volume, speed, delays, sizes, places, zoom.

`previous` goes to the beginning of the chapter when that is more than 3 s ago.

Media keys work also while another window has the focus, through `koma_kit::media_controls`. When both ways bring the same
key, it counts once.

## Mouse

| | |
|---|---|
| Click | play or pause, when the button comes up without having moved |
| Double click | full screen, as soon as the button goes down the second time. The first click acts at once, and the second one undoes it |
| Drag on the picture | moves the window; a zoomed picture moves inside it; with 比較 the split line |
| Wheel | volume; with Ctrl jumps of 5 s; with Shift zoom, and the point under the pointer stays |
| Side buttons | `previous`, `next` |
| Right button | menu |

## Playlist

`playlist` or the icon opens it at the right over the picture, 380 px wide and at most half of the window, from the top to
the bar, without a box. The shade behind it is level where something is written and fades out beside it, because names have to be
readable over a white picture too. The bar lies above that shade. The film goes on under it. It stays until it is closed;
while the export or the colours are open at the same side, it is not there. Subtitles, the title of a song, messages and
the empty window are centred in what is left beside it, and the empty window gives way when that is too little.

- First line: 「再生リスト」 as a label, 「12本 1:23:45」, and at the right three dots with a menu: ファイルを足す… /
  フォルダーを足す… / リストを開く… / リストを保存… ─ 並べ替え ▸ 名前, 場所, 日付, 長さ, 逆にする, 混ぜる ─ 見つからない動画を外す /
  全部外す ─ 前のリストを覚える (tick).
- One row of 34 px per film: name without extension, and its length at the right when it is known. The one that plays is
  strong and has the play icon before it, the others are weak; what cannot be found is struck through.
- Click selects, with Ctrl and Shift more than one. Double click or Enter plays. Delete takes out of the list, never off the
  disk. Dragging changes the order; a line shows the place. A right click offers 再生 / 次に再生 / 場所を開く / リストから外す.
- The wheel scrolls. The list scrolls to the film that plays when it opens and when the next one starts, but not while the
  pointer is over it.
- After a click into the list, arrows, Page, Home, End, Enter, Delete and Ctrl+A belong to it until a click on the picture or Esc.
  Left and right do nothing there, because a film that jumps by mistake is worse. A held Enter opens the film once.
- Files dropped on the list join it at that place. Files dropped on the picture become the list and play.

The list holds what was opened together. While the film that plays is the only one in it, `next-film` and `previous-film` go
through its folder, in the order Explorer shows names, and the list then holds that film. In every other case they go through
the list. A film that is taken out while it plays leaves its place there: before and after it goes on from that place, and it does
not come back when the list repeats. 順番を混ぜる makes a new order that plays every film once, the present one first;
`previous-film` goes back the way it came, also into the round before.

くり返し: この動画 (`KOMA_OPT_LOOP`), or リスト全体, where the first film follows the last one.

A list can come from a stranger and name films on any computer, like `\\server\share\a.mkv`. Windows signs in there as the viewer
as soon as anybody asks about such a file. So nobody asks before the film is played: it stands in the list like all others, only
without a length and never struck through, and 場所を開く is grey. A list that lies on the same computer as its films may ask, and
whatever the viewer opens, drops or finds in a folder is as always.

- The list goes by itself only to a computer that the viewer has chosen before: by playing a film from there in the list, by
  次に再生, or by opening, dropping or picking anything that lies there. No name and no address tells whom to trust: on a shared
  Wi-Fi everybody can be `nas` or `192.168.1.5`.
- It passes over all others, with the keys as well. When nothing else is left, it opens with the next one chosen, and the toast
  says for 8 s 「別のコンピューター（○○）にある動画なので、再生リストで選ぶと接続して開きます。」. The keys stay with the player, so that an
  Enter for the full screen connects to nobody.
- The newest 50 names are remembered, so that the owner of a NAS chooses it once. They belong to the history, because they say
  where films were: they go with it, and without 履歴 a choice counts until the program ends.
- Only addresses that lead to a server count in a list. FFmpeg knows others, like `cache:`, behind which can be any file. A
  stream in a file, which looks like a list, is no film when it names pieces on another computer.

A hundred thousand films do not hold the window up: nothing that happens with every picture, or with every few lengths that
become known, goes through all of them.

## At the end of a film

終わったら: 「そのまま止まる」 (the last picture stays), 「次の動画へ」 (the next one of the list, or of the folder when there is only
one), 「プレーヤーを閉じる」. A list of several films goes on by itself in every case; the choice is about its end. At first it is
「そのまま止まる」, and the last choice is kept.

What cannot be found or does not open is passed over, and with リスト全体 every film has its chance before there is an end. When the
last film does not open, its message stands for 3 s, and then the choice counts as well, if any film of the list has played.
When none has, the message stays, and nothing else happens.

The actions of Windows count once and are forgotten when KOMA closes. They start at the end of the list: 「30秒後にシャットダウンします」
with 「やめる」 stands in the place of the toast. Nothing may happen to the PC against the wish of somebody who is there, so whoever
does anything means やめる:

- Any key, also Shift, Ctrl or Alt alone, any button of the mouse and the wheel, in the player window or in that of the settings,
  and media keys. What was pressed does nothing else then.
- A menu or a dialog that is open.
- Opening another film, dropping files, another call of KOMA, choosing something in the menu, also taking the tick off the
  action, and changing 終わったら. These are done besides.

Moving the mouse alone does not count, because somebody can push the table. Of the action and 終わったら, the last thing said counts.

An action or a choice from the command line belongs to the films it came with. It counts from the moment in which one of them is
open, never for the film that played before, and not at all when none of them opens. It goes when another list begins, while an
action from the menu stays. The menu shows it as 「今回だけ: …」. Without films in the call it is for what is open.

## Going to a time

`go-to` opens a line above the bar: 「時刻」, what is typed, and in the weak strength what it means: 「→ 0:01:30.000   2,158コマ目」.
Digits, colons and a point are a time: `90` is 90 seconds, `1:30`, `1:02:03.5`. `f` or `#` before a number means that picture of the
film. Backspace, Enter, Esc. Nonsense is not taken.

## Chapters, A-B, favourites

- 移動 ▸ チャプター lists them with their times. A toast names the chapter one has jumped to.
- A-B: `set_range`. Setting A or B says so with the time. B before A changes places with it.
- Favourites hold a film, a moment, and the sound and the subtitles that are really there at that moment, also when nobody has
  chosen them, or that there are none. They stand in the settings file, newest first, 200 at most. `favorite` adds the
  present moment: 「お気に入りに登録しました  12:03」. One of the film that is open only jumps to its moment.

## View

- `window-50` and so on give the window the size at which the picture has that share of the film's own pixels, at most the
  work area. `window-fit` is as large as the work area allows, `window-fit-larger` the same but never smaller than now.
- 縦横比 ▸ 動画のまま / 16:9 / 4:3 / 2.35:1 / 1.85:1 / 1:1 / 9:16. 合わせ方 ▸ 全体を見せる / 画面いっぱいに（はみ出す）/ 引き伸ばす / 等倍 / 半分 / 2倍.
- Zoom goes in steps of 5 % with keys and 10 % with the wheel, from 20 % to 1000 %; `wider` and so on change the shape by 2 %;
  moving goes in steps of 2 % of the window. A picture smaller than the window stays inside it, and a larger one leaves no
  black edge inside.
- `turn-*` turn by a quarter, and a window that is not in full screen turns along. All of the view belongs to the film that is
  open and ends with it; 合わせ方 stays.
- いつも手前 ▸ しない / する / 再生中だけ.
- 枠を消す takes the title bar away. The edges still change the size, and dragging the picture moves the window.
- Subtitles stay inside the visible part of the picture and keep their size when the picture is zoomed.

## Sound and subtitles

- ずれ says the new value: 「音のずれ  +50 ms」. Both kinds belong to the film and are remembered with its position. While a key is
  held only the last value counts: tell the core 200 ms after the last change.
- 増幅 ▸ 100 125 150 200 300 %. 100 % at first; the volume line does not change with it.
- 出力先 ▸ Windowsの設定に従う, then the devices. チャンネル ▸ そのまま / モノラル / 左右を入れ替える / 左だけ / 右だけ.
- When a film opens, the sound track of the preferred language plays. 字幕 最初から says whether there are subtitles: with
  「言語で決める」 those of the preferred language, 日本語 at first, and rather all lines than only the forced ones. When the sound is in
  that language already, only what the film marks as forced (`KOMA_TRACK_FORCED`), for signs, songs and other languages. That a
  film calls a track the usual one is not enough. A file beside the film with its name shows in every case, except with
  「出さない」. What one chose for a film is remembered with it and comes before all rules.
- Subtitles that the shell draws have a font, a size, a colour, an edge and a height in the settings.
- Sound files with the name of the film beside it (`.mka .m4a .aac .ac3 .flac .wav .mp3 .opus .ogg`) join its tracks. They are
  chosen by themselves only when the film has no sound.
- Files that are given together with a film are for that film. They wait until it is open, and join no other one when it does not
  open. A sound file that is added changes nothing about the subtitles, and the other way round.
- When there was no sound device and one comes, the film that had to begin without it is opened again at its place, and no other
  one: with what was found behind the address of a page, its separate sound and its headers, never with the page itself.

## Only sound

With a cover the picture is the cover. Without one: title in 24 px in the middle, artist and album below in the weak
strength; the name of the file when it has no title. Previews, the four words and everything about pictures are off: grey in the
menu, and a key or a click on a word says 「映像がありません」. The settings can still be changed, for the next film.

## Information, `info`

A sheet at the left on a shade like that of the list, as wide as what stands on it: what `details` says as rows of label and value,
in groups for the file, the picture, the sound, the subtitles and the tags. Long tags take four lines at most. It scrolls
with the wheel. Below, always on screen: 「コピー」 puts all of it, uncut, into the clipboard, and 「場所を開く」.

## Colours, `colors`

A sheet like that of the export: 明るさ コントラスト 色の濃さ 色合い ガンマ, each a line to drag with its value, a double click on a line sets
it back, and 「元に戻す」. It works at once and is kept; the menu has a tick while something is changed.

## Export, key Ctrl+E

Writes the film with the effects into a new file, through `koma_export.exe` (see `CONTRACT.md`, section 3). An icon on the
bar, an arrow that leaves a tray, does the same as the key. Weak while no film is open.

A sheet opens at the bottom right above the bar, on the soft gradient, without a box. The film goes on. Every row is a
label in the weak strength and its choices as words, the chosen one strong:

```
大きさ    元のまま 1920×1080    1440p    4K
コマ数    元のまま 24    60    120
DLSS 5    切    弱め    標準    強め
形式      H.264    HEVC    AV1
優先      ほかの作業    書き出し
                                          書き出す
```

- It starts with what is on screen: 1440p when 超解像 is on and the film is smaller than that, 60 when 補間 is on and the
  film has less, DLSS 5 as it is. 形式 is H.264 at first and then the one used last.
- 優先 says who comes first on the card while other programs compute on it: 「ほかの作業」 (`--hurry 0`), or
  「書き出し」 (`--hurry 1`), which was up to four times as fast in tests and slows everything else down.
- Choices that make no sense are left out: sizes and rates that are not above those of the film. H.264 is struck through
  when the picture gets wider or higher than 4096, and so are larger sizes, more pictures and DLSS 5 where the PC cannot make them.
  While NVIDIA's libraries are missing, a click on one of those opens the sheet about them.
- 「書き出す」 or Enter, in both layouts, opens the save dialog of Windows in the folder of the film with a name like
  `kyoto 1440p 60fps.mp4`, with `DLSS5` when that is on, or with the format when nothing else differs. When the dialog asks
  whether a file is to be replaced, that means the file of this moment: one that comes or changes later stays. Esc or a click on
  the picture closes the sheet; the bar goes on working. Subtitles at the bottom move up above it.
- The new film has the sound that is heard, also when it is from a file that was added. When nobody knows which file that
  is, 「足した音声は書き出せないので、動画の音声で書き出します。」 stands beside 「書き出す」.
- A film read over the network and a file with only sound cannot be exported.

While it works, 「書き出し 42 %  残り 1:20」 stands at the top right whenever the bar is visible, and for 3 s after the
start, with 「準備中」 until the first picture. A click on it, or the key, opens the sheet, which now shows the same line and
「やめる」. One export at a time.

At the end a toast says 「書き出しました  kyoto 1440p 60fps.mp4」 for 4 s; a click on it shows the file in the file
manager. Both mean the file as it is called now: when somebody has taken its name meanwhile, that is
`kyoto 1440p 60fps (2).mp4`. A failure is one sentence in the same place for 8 s. Closing the window leaves the export running until it is
done.

## Pictures

- `save-picture` writes the picture on screen as PNG into `Pictures\<name>`, `copy-picture` puts it into the clipboard.
- `contact-sheet` asks for a name and writes one picture with 4 × 5 scenes at equal distances, each with its time, and above
  them the name, size, length, shape and format of the film. Scenes are 480 px wide. It takes `thumbnail`, on a worker thread, and says
  how far it is in the toast.

## NVIDIA's libraries

They are not in the package. Everything plays without them, only 補間, 超解像 and DLSS 5 are struck through. Nobody but the viewer has
them loaded: the sheet 「補間、超解像、DLSS 5を使うには」 says in three lines what they are for, that they come from NVIDIA's own servers,
and that films play without them, then how much is loaded, how much they take on the disk, and has a link to each of NVIDIA's texts.
Below that: 「同意して入れる」 and 「あとで」. For the viewer they are 「NVIDIAの部品」, and what comes from the network is a 「ダウンロード」.

- It comes by itself once, and never in front of a film that somebody watches: in the empty window, when the film is closed, or when
  the last film has been over for 2 s. After that the struck-through words, their keys, an entry in the menu that is only there as long
  as something is missing, and the settings open it. A level of the three that is chosen in the menu opens it as well and is kept
  for later.
- In an empty window it stands in the middle, over a film at the right above the bar. 「同意して入れる」 and 「あとで」 are always in
  sight: a sheet that is too high for the window is scrolled with the wheel above them.
- While they are being loaded the film goes on, and films can be opened. The sheet shows a line, 「311 / 622 MB」 and 「やめる」. When it is
  closed, 「NVIDIAの部品  311 / 622 MB」 stands at the top right as long as the bar is there, below the line of an export, and
  always in an empty window. A click on it brings the sheet back.
- A failure says in one sentence what to do, in the sheet or as a toast. The button is 「同意してもう一度」 then, and what is there already
  is not loaded again.
- When all of them are there a new core takes the place of the present one, and the film goes on where it was: with its tracks, its
  range from A to B, the view, the speed, and standing still if it did. A toast says that they are there. It promises none of the
  three, because the card may not offer all of them.
- The settings say 「入っています」, 「まだありません」 or how far it is. 「消す…」 asks first. Then the core ends, they are deleted, and a new
  core goes on with the film. All of them go or none: as long as somebody uses one of them, all of them stay and work. The program
  itself uses them until it ends, once it has loaded them, so they go when it starts the next time, unless another window or an
  export uses them then; the settings say 「次に開いた時に消えます」 and can take it back. A folder `nvidia` that lies beside the core
  belongs to the program. It cannot be removed there, and such a wish about others does not touch it.
- NVIDIA's libraries need Microsoft's C++ runtime, which a fresh Windows does not have. Where it is missing, the sheet says so and has
  a link to it from the beginning, 「あと1つ」. When the libraries are there and the runtime is not, the sheet has nothing but that
  link, 「使う」 and 「あとで」, and the three words stay struck through until 「使う」 finds it. The viewer installs it; the program
  does not.
- The core and the export hear of the folder only when all of them are in it and the runtime is there. NVIDIA's code crashes when
  it finds some of its libraries and others not.

Something else is a card or a driver that does not offer one of the three although the libraries are there: frame generation needs a
card of the 40 series, and DLSS 5 decides for itself. The word is struck through as well, but a click on it, its key and the menu
say in one sentence that this card or its driver cannot do it, and change nothing. Who has just switched it on hears that by itself
as soon as the core knows. DLSS 5 is switched off again then, because every try takes ten seconds and more.

## A PC that cannot play

When the core cannot start, the window says in one sentence what the PC lacks and what to do: an NVIDIA card, a newer driver, a newer
card, or a processor with AVX2. For the first two a click opens NVIDIA's page with the drivers, because somebody without any driver
looks like somebody without a card. The menu has only 設定… and 終了 then, and nothing that needs a film does anything.

## Settings window

A window of its own, 860 × 620 at 100 %, black, with the same type and drawn with the same means: a column of pages at the
left, rows of label and choices as words at the right, as on the export sheet. It belongs to the player window, stays above it, also in full
screen, and the film goes on. Every change acts at once and is kept; there is no OK. The last row of each page is
「このページを元に戻す」. Esc closes it. Numbers are 「− 5 秒 +」. Languages, fonts and devices are too many for a row: the present one stands
there, and a click opens a menu with all of them.

| Page | Rows |
|---|---|
| 再生 | 開いたら: すぐ再生 / 止めておく ・ 前の続きから: する / しない ・ 終わったら ・ 小さい移動, ふつうの移動, 大きい移動 (秒), each with its key ・ 速さの刻み: 決まった段階 / 10 % / 25 % ・ ほかのファイル: 同じ窓で開く / 新しい窓で開く ・ 履歴: 残す / 残さない ・ 前のリストを覚える |
| 映像 | 補間, 超解像, DLSS 5 ・ 毎秒のコマ数の上限: 60 / 120 / 180 / 240 ・ 処理するカード: 自動 / 画面のカード / もう1枚 ・ インターレース解除 ・ 合わせ方 ・ NVIDIAの部品, see there |
| 音声 | 出力先 ・ 増幅 ・ 音量をそろえる ・ チャンネル ・ 左右のバランス ・ 先に選ぶ言語: 動画のまま / 日本語 / 英語 / … ・ 同じ名前の音声ファイル: 足す / 足さない |
| 字幕 | 最初から: 言語で決める / いつも出す / 出さない ・ 先に選ぶ言語 ・ 書体 ・ 大きさ ・ 高さ ・ 文字の色 ・ 縁の太さ ・ 飾りのある字幕（ASS）: 作者の見た目 / この設定 ・ with a sample line below |
| 画面 | いつも手前 ・ 開いたら全画面に ・ 全画面にするモニター: 今の / 1 / 2 ・ 窓の大きさ: 動画の形に合わせる / 変えない ・ 操作バー: 動かした時だけ / いつも ・ 画面の文字: 出す / 出さない |
| キー | 並べ方: `<name>` / MPC, then all actions in groups with their keys. A click on a key and the next key pressed replaces it, Backspace takes it away, 「＋」 adds one. When another action had that key, it loses it, and a line says so. A key that the action has already changes nothing |
| Windows | メディアキー: 使う / 使わない ・ 動画ファイル: 登録する, which also opens the settings of Windows, where the usual program is chosen, or 登録を消す and Windowsの設定を開く ・ 動画サイト: whether yt-dlp was found, or where it belongs |
| このソフトについて | the icon, `<name>` and the version ・ 作り方: 「このソフトは、AI（Claude）に書かせて作りました。」 ・ ソースコード: the address, which opens in the browser ・ ライセンス: GPL-3.0-or-later, and 全文を開く for the folder `LICENSES` beside the program ・ NVIDIAの技術: the words that NVIDIA's licence asks for, as plain text and without a logo |

## Command line

`<name>.exe [options] [file, folder, list or address ...]`. Options work with `--` and with `/`, as in MPC:

| | |
|---|---|
| `--play`, `--pause` | begin playing (usual), or stand still |
| `--full-screen` (`/fullscreen`), `--minimized`, `--monitor <n>`, `--size <w>x<h>` | |
| `--start <ms>`, `--start-at <hh:mm:ss>` (`/startpos`) | |
| `--sub <file>`, `--dub <file>` | |
| `--add` | put the files behind the list of the open window |
| `--new` | a window of its own, whatever the settings say |
| `--close`, `--next`, `--sleep`, `--hibernate`, `--shutdown`, `--sign-out`, `--lock`, `--monitor-off` | after the end of the films of this call (`/standby`, `/logoff`, `/monitoroff`, `/playnext`) |
| `--settings <file>`, `--demo`, `--pretend <what>`, `--ui-shot`, `--script`, `--actions`, `--help` | for trying things, see [`../shell/README.md`](../shell/README.md) |

By default all files open in the window that is there. Explorer starts one program per file when several are opened at once;
what arrives within half a second becomes one list, in the order Explorer shows names. The time counts from the arrival, also when
the window is still opening. Files that arrive in the moment in which the window closes open a new one.

## Behaviour

- Dropping a file, `<name>.exe <file>`, and the file dialog open a file. Several files, a folder, or a list become the playlist.
- An address: when `web_video::is_media` says so, or without yt-dlp, the core opens it. Otherwise `resolve` finds the film first, and
  「読み込み中」 stands in the place of the toast. Esc gives up. When a page does not open because yt-dlp is missing, the message says
  where to put it.
- The film on a page goes by its title in the list, the history, the favourites and the information, not by its address.
- `.srt` and `.vtt` are read by the shell; `.ass .ssa .sup .idx .sub .smi .mks` are given to the core. Of the two files of a DVD the one with
  the index counts. A file in which nothing can be read leaves the film alone: 「この字幕ファイルは読めませんでした」. A file that lies
  beside the film and is opened together with it is there once, and whoever adds it again sees or hears it.
- What the viewer asks for is answered in order: a film that ends or a slow disk never undoes something newer.
- The log never says which film, folder, list or address it is about, and not who sits at the PC either, because people attach
  it to reports that everybody can read: whatever anybody writes there, the folder of their profile becomes `%USERPROFILE%`.
- Remember per file: position (unless within 5 s of the start or 10 s of the end), tracks, delays, for the last 500 files.
  That is noted before the film goes, whichever way it goes: the next one, closing it, the bin, the end of the program.
  Remember overall: volume, mute, window size and place, everything on the settings pages. Folder `%APPDATA%\<name>`. The last list lies there as
  `playlist.m3u8`, and it is gone when a film was opened alone after it.
- The program was called KOMA first. When `%APPDATA%\<name>` is not there and `%APPDATA%\KOMA` is, the settings and the last list
  are copied before anything is read, in one step, so that programs that start at the same moment do not disturb each other. The old
  folder stays as it is.
- Without 履歴 nothing about files is written, also not on which computers they were, and what was written is deleted when it is
  switched off, the last list as well. It is
  not even read then. Favourites are the exception: the viewer has made them, so they stay, and so do the titles of their pages.
- Several windows keep each other's memories: each one writes only what has changed in it since it has read or written the
  file. The settings and the last list are written in one step that no other window can interrupt, and what all windows together have
  chosen decides: when 履歴 is switched off in one of them, the others forget as well. What could not be written is tried
  again after 2 s, and with every later change.
- 停止 goes to the beginning and stands still; `play` starts from there.
- The window opens at the video's aspect ratio, at most 80 % of the monitor's work area. No window of the program opens larger
  than the work area, also not on a monitor of 1366 × 768 at 125 % or 1920 × 1080 at 150 %, and one that comes back to its place
  has a title bar that can be seen and held.
- The monitor stays awake only while a video plays, the PC also while only sound plays.
- In full screen the window lies above everything else on its monitor, also above windows that are always on top, such as
  another task bar. That ends when another window on the same monitor becomes active, and begins again when KOMA
  does. Work on the other monitor changes nothing.
- A failure to open says in one sentence what happened and what to do, in the middle of the window. In a list the next film
  follows after 3 s, unless all of them failed.
- `recycle` asks 「○○をごみ箱に入れますか」 in the place of the toast, with 「入れる」 and 「やめる」; Enter and Delete do nothing there, so that a
  held key cannot answer. Without an answer the question goes away after 20 s. The film closes first and leaves the list, and the one
  behind it follows. On a drive without a bin the file stays, and the toast says 「このドライブにはごみ箱がないので、移せませんでした。」.
