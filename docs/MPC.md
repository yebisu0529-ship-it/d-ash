# MPC と D-ash

Media Player Classic（MPC-HC）を再生プレーヤーとして使うときにできることが、D-ash ではどこにあるかの表です。左の列は
MPC-HC のコマンド全部（`AppSettings.cpp` の一覧、2026年12月）で、どれも「ある」か「入れない」に決めてあります。
`tools/check_mpc.py` が、「ある」と書いたものに操作の名前が付いていて、キーの配列「MPC」が MPC の標準キーと同じかを確かめます。

キーは MPC-HC の標準です。設定で配列「MPC」を選ぶと、このまま使えます。D-ash の配列での場所は [UI.md](UI.md) にあります。

## ファイル

| MPC | 標準キー | D-ash | 操作の名前 |
|---|---|---|---|
| Quick Open / Open File | Ctrl+Q、Ctrl+O | ある | `open` |
| Open File の URL 欄 | Ctrl+O | クリップボードのファイルやURLを開く | `open-clipboard`（Ctrl+V） |
| Open Directory | | ある | `open-folder` |
| Open DVD/BD、Open Device | Ctrl+D、Ctrl+V | 入れない（試せる装置がない） | |
| Reopen File | Ctrl+E | ある | `reopen` |
| Delete File（ごみ箱へ） | Delete | ある。確かめてから | `recycle` |
| Save a Copy | | 入れない（エクスプローラーでできる） | |
| Save Image / Save Image (auto) | Alt+I、F5 | ある | `save-picture` |
| Save Thumbnails | | ある | `contact-sheet` |
| Load Subtitle | Ctrl+L | ある | `add-subtitles` |
| Load Dub（別の音声ファイル） | | ある | `add-sound` |
| Save Subtitle | Ctrl+S | 入れない（再生の機能ではない） | |
| Download Subtitles | D | 入れない（ファイル名などを外のサイトに送るため） | |
| Close | Ctrl+C | ある | `close-film` |
| Properties | Shift+F10 | ある | `info` |
| Open File Location | Ctrl+Shift+F10 | ある | `show-in-folder` |
| Recent Files / History | | ある | `history` |
| Exit | Alt+X | ある | `quit` |

## 再生

| MPC | 標準キー | D-ash | 操作の名前 |
|---|---|---|---|
| Play/Pause | Space | ある | `play` |
| Stop | . | ある | `stop` |
| Frame-step / Frame-step back | Ctrl+→、Ctrl+← | ある | `step-forward`、`step-back` |
| Go To | Ctrl+G | ある | `go-to` |
| Increase / Decrease / Reset Rate | Ctrl+↑、Ctrl+↓、Ctrl+R | ある | `faster`、`slower`、`normal-speed` |
| Audio Delay +10 / -10 ms | テンキー + - | ある | `sound-later`、`sound-earlier` |
| Jump（小） | | ある | `back-small`、`forward-small` |
| Jump（中） | ← → | ある | `back`、`forward` |
| Jump（大） | Ctrl+ホイール | ある | `back-large`、`forward-large` |
| Jump（キーフレーム） | Shift+← → | ある | `key-back`、`key-forward` |
| Jump to Beginning | Home | ある | `start` |
| Repeat Forever / File / Playlist | | ある | `repeat` |
| A-B Repeat、Mark A、Mark B | [ ] | ある | `mark-a`、`mark-b`、`clear-marks` |
| Next / Previous（チャプター、なければファイル） | PageDown、PageUp | ある | `next`、`previous` |
| Next / Previous File | Ctrl+PageDown、Ctrl+PageUp | ある | `next-film`、`previous-film` |
| Shuffle | | ある | `shuffle` |
| After Playback（何もしない、次、終了、スリープ、休止、シャットダウン、ログオフ、ロック、モニターを消す） | | ある | `after-film` |

## 表示

| MPC | 標準キー | D-ash | 操作の名前 |
|---|---|---|---|
| Hide Menu / 枠 | Ctrl+0 | ある（枠を消す） | `frame` |
| Seek bar、Controls、Status の表示 | Ctrl+1、2、5 | バーは動かした時だけ出る。設定で「いつも出す」 | |
| Information | Ctrl+3 | `info` と同じ | |
| Statistics、Renderer Stats | Ctrl+4、Ctrl+J | ある | `stats` |
| Playlist | Ctrl+7 | ある | `playlist` |
| Subresync、Capture、Navigation | Ctrl+6、8、9 | 入れない（編集とチューナー） | |
| Presets Minimal / Compact / Normal / Custom | 1、2、3、4 | 入れない（D-ash はいつも Minimal の見た目） | |
| Fullscreen、Fullscreen Secondary | Alt+Enter、F11 | ある | `full-screen` |
| Zoom 25 / 50 / 100 / 200 / Auto Fit / Larger | Alt+`、Alt+1〜5 | ある | `window-25`〜`window-200`、`window-fit`、`window-fit-larger` |
| Zoom + / - | | ある | `window-larger`、`window-smaller` |
| Next Aspect Ratio | | ある | `next-shape` |
| Video Frame Half / Normal / Double / Stretch / Inside / Outside | | ある | `next-fit` |
| Video Frame Zoom 1 / 2 | | `zoom-in`、`zoom-out` で同じことができる | |
| Always On Top | Ctrl+A | ある | `on-top` |
| PnS Reset、Size、Width、Height | テンキー 5、9 1、6 4、8 2 | ある | `view-reset`、`zoom-in`、`zoom-out`、`wider`、`narrower`、`taller`、`flatter` |
| PnS Move、Center | Ctrl+テンキー | ある | `move-left` など8方向、`view-center` |
| PnS Rotate Z | Alt+テンキー 1、3 | 90度ずつ回す | `turn-left`、`turn-right` |
| PnS Rotate X / Y（斜めの回転） | Alt+テンキー 8、2、4、6 | 左右と上下の反転にする | `mirror`、`flip` |
| Brightness / Contrast / Hue / Saturation、Reset、Color Controls | | ある | `colors` |
| Pre/Post-Resize Shaders | Ctrl+P、Ctrl+Alt+P | 入れない（超解像・補間・DLSS 5 がその場所にある） | |
| Options | O | ある | `settings` |
| Display Current Time | Ctrl+I | ある | `show-time` |
| Show Filename | N | ある | `show-name` |
| VSync、Frame Time Correction、Tearing Test、D3D Fullscreen、Vsync Offset、Reset Stats | V など | 入れない（D-ash はいつもリフレッシュに合わせて出す） | |

## 音と字幕

| MPC | 標準キー | D-ash | 操作の名前 |
|---|---|---|---|
| Volume Up / Down / Mute | ↑、↓、Ctrl+M | ある | `louder`、`quieter`、`mute` |
| Volume Boost +/-/Min/Max | | ある | `boost-more`、`boost-less` |
| Normalize、Regain Volume | | 音量をそろえる | `even-sound` |
| Custom Channel Mapping | | モノラル、左右の入れ替え、片方だけ | `channels` |
| Audio Renderer（出力先） | | ある | 設定とメニュー |
| Next / Previous Audio | A、Shift+A | ある | `next-sound`、`previous-sound` |
| Next / Previous Subtitle | S、Shift+S | ある | `next-subtitles`、`previous-subtitles` |
| Subtitles On/Off | W | ある | `subtitles` |
| Previous / Next Subtitle Line | Y、U | ある | `line-back`、`line-forward` |
| Subtitle Delay | F1、F2 | ある | `subtitles-earlier`、`subtitles-later` |
| Subtitle Position | Ctrl+Shift+テンキー + - | ある | `subtitles-up`、`subtitles-down` |
| Subtitle Size | Ctrl+テンキー + - | ある | `subtitles-larger`、`subtitles-smaller` |
| Override Styles | | ASS の見た目を「作者」か「自分の設定」に | 設定 |
| Subtitles Shift Down / Up（Subresync）、Autocopy | Alt+PageDown、PageUp | 入れない | |

## そのほか

| MPC | 標準キー | D-ash | 操作の名前 |
|---|---|---|---|
| Quick Add Favorite、Organize Favorites | Shift+Q | ある | `favorite`、メニュー |
| Boss Key | B | ある（止めて最小化） | `hide` |
| Player Menu | Apps、右クリック | ある | `menu` |
| Filters Menu | | 入れない（DirectShow を使わない） | |
| DVD のメニューと操作、Tuner Scan | | 入れない | |
| EDL Editor | | 入れない（編集の機能） | |
| 設定: 位置の記憶、履歴、最後のリスト、同じ窓で開く、関連付け、キーの割り当て、メディアキー、移動の幅、速さの刻み、優先する言語 | | ある | 設定 |
| コマンドラインの指定（/play、/fullscreen、/start、/sub、/dub、/add、/new、/monitor、/close など） | | ある。`--` でも `/` でも | |
| 音だけのファイル（mp3、flac など）とカバーの絵 | | ある | |
| 飾りの付いた字幕（ASS）と絵の字幕（PGS、VobSub） | | ある | |
| スマホ動画などの回転の記録、インターレース解除 | | ある | |
| 動画サイトのURL（yt-dlp があるとき）、HTTP・HLS | | ある | |

## 設定の画面だけにある機能

コマンドになっていないものは、上の表に出てきません。おもなものと D-ash での扱いです。

| MPC の設定 | D-ash |
|---|---|
| Web Interface（スマホなどのブラウザーから操作する） | 入れない。外から操作できる入口を開けておくことになる |
| タスクバーのボタン（再生ボタンと進み具合） | 入れていない |
| Tray icon（通知領域に置く） | 入れていない |
| Fullscreen: コマ数に合わせてモニターの周波数を変える | いらない。360 Hz のままで 24、30、60、120 コマを割り切れる |
| Fullscreen: 終わったら全画面をやめる | 入れていない。最後の絵のまま止まる |
| Mouse: ボタンとホイールの割り当て | 決まっている（[UI.md](UI.md) の「Mouse」） |
| Playback: 字幕と音声を探すフォルダー | 動画と同じフォルダーだけ |
| Shaders、Internal / External Filters、Logo | 入れない |
| Update check | 入れない |
