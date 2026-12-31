<p align="center"><img src="docs/icon.svg" width="96" alt=""></p>

# D-ash

NVIDIAのDLSS 5、超解像、フレーム生成を、動画を再生しながらかけるWindows用のプレーヤーです。GeForce RTXを積んだPCで動きます。

コード、アイコン、文章はすべてAI（Claude）に書かせて作りました。

> D-ash is a video player for Windows that applies NVIDIA DLSS 5, RTX Video Super Resolution and frame generation while it plays. The interface is in Japanese. The code, the icon and the texts were all made with AI (Claude).

https://github.com/user-attachments/assets/c89817b4-49dd-4e46-9b73-f738ac659516

34秒の比較動画です。そのままの映像と、超解像、フレーム生成、DLSS 5をかけた映像を見比べられます。後半は、D-ashで再生しながら切り替えているところです。
元の映像は自分の短編「京都 ― からくりの都」で、これもAIを使って作りました。

![D-ashで動画を再生しているところ。画面の下に、補間、超解像、DLSS 5、比較の切り替えが並ぶ](docs/images/player.jpg)

**[ダウンロード](https://github.com/yebisu0529-ship-it/d-ash/releases/latest)** ・ [はじめ方](#はじめ方) ・ [できること](#できること) ・ [キー](#よく使うキー) ・ [困ったとき](#困ったとき) ・ [ソースから作る](#ソースから作る)

## 必要なもの

| | |
|---|---|
| Windows | 11、または10（22H2）。64ビット版 |
| GPU | NVIDIA GeForce RTX 20以降。ノートPCでも使えます。GPUのメモリは8 GB以上をおすすめします |
| ドライバー | 580以降 |
| CPU | AVX2に対応したもの（2013年ごろから後のほとんどのCPU） |

| 機能 | 動くカード |
|---|---|
| 再生、書き出し、超解像 | RTX 20以降 |
| 補間（フレーム生成） | RTX 40以降 |
| DLSS 5 | RTX 50（[NVIDIAの対応表](https://www.nvidia.com/ja-jp/geforce/technologies/dlss/)、2026年12月） |

使えない機能は名前に線が引かれ、ほかはそのまま使えます。CUDAなどを別に入れる必要はありません。

## はじめ方

1. [Releases](https://github.com/yebisu0529-ship-it/d-ash/releases/latest) から `D-ash-…-win64.zip` を取り、中身を全部、好きな場所に取り出します。
2. `D-ash.exe` を開きます。「WindowsによってPCが保護されました」と出たら、「詳細情報」を押してから「実行」を押します。
   個人が作った署名のないソフトなので、最初だけ出ます。
3. 最初に一度だけ、NVIDIAの部品（約620 MB）を入れるか聞かれます。同意すると、NVIDIAから直接届きます。
   「あとで」を選んでも動画は再生できます。DLSS 5、超解像、補間だけが使えません。
   MicrosoftのVisual C++ランタイムが入っていないPCでは、それも入れるように案内が出ます。
   超解像は、初めて使うときだけ準備に30秒ほどかかります。その間も動画は見られます。
4. 動画、フォルダー、再生リストをウィンドウに落とします。

**右クリック**のメニューに、すべての機能といまのキーがあります。設定は **Ctrl+,** です。

## できること

- **映像をきれいにする**: 24コマの映画を毎秒60〜120コマに補間、小さい動画の超解像、DLSS 5。左右に分けて元の絵と比べられます。
- **書き出す**: 補間、超解像、DLSS 5をかけた映像を、新しいMP4にします（Ctrl+E）。大きさ、コマ数、形式を選べます。
- **開く**: 動画、音楽、フォルダー、再生リスト（m3u8、mpcpl、pls、asx、wpl、xspf、cue）、ネットのアドレス、クリップボード。
  `yt-dlp.exe` を `D-ash.exe` の隣に置くと、動画サイトのページも開けます。
- **字幕**: 動画の中の字幕、同じ名前の字幕ファイル、あとから足す字幕。飾りの付いたASSと、Blu-rayやDVDの画像の字幕も出ます。
- **くり返しと移動**: 1本、リスト全体、A-B。チャプター、コマ番号、キーフレーム、字幕への移動。前に見ていた場所から続きを再生します。
- **見え方**: 拡大、位置、縦横比、回転、反転、明るさや色の調整、インターレース解除。
- **音**: 出力先、ずれ、300 %までの増幅、音量をそろえる、別の音声ファイルを足す。
- **そのほか**: 場面の保存とコピー、場面の一覧、お気に入り、再生が終わったら閉じる・スリープ・シャットダウン、キーの変更。

プレーヤーとしての機能は Media Player Classic に合わせてあります。どの機能がどこにあるかは [docs/MPC.md](docs/MPC.md) にあります。

![左右に分けて比べているところ。左が元のまま、右がDLSS 5をかけた絵](docs/images/compare.jpg)

画面の映像は、自分の短編「5:59」です。これもAIを使って作りました。

## よく使うキー

設定の「キー」で並べ方を「MPC」にすると、Media Player Classicと同じキーになります。1つずつ変えることもできます。

| | D-ash | MPC |
|---|---|---|
| 再生と一時停止 / 全画面 | Space / F | Space / Alt+Enter |
| 5秒移動、1コマずつ | ← →、`,` `.` | ← →、Ctrl+← → |
| 時刻を指定して移動 | Ctrl+G | Ctrl+G |
| 前と次のチャプター、なければ動画 | PageUp PageDown | PageUp PageDown |
| ここをAに、Bに、解除（A-Bのくり返し） | R を押すたび | `[` と `]` |
| 再生リスト | P | Ctrl+7 |
| 音声 / 字幕の切り替え | A / B | A / S |
| 補間 / 超解像 / DLSS 5 | S / U / D | F6 / F7 / F8 |
| 左右で比べる、元の絵（押している間） | V、C | F9、C |
| 動画に書き出す | Ctrl+E | Ctrl+Shift+E |
| 数値の表示 | I | Ctrl+J |

全部のキーは [docs/UI.md](docs/UI.md) の「Keys」にあります。コマンドでの指定は `D-ash.exe --help` で出ます。

## 知っておいてほしいこと

- RTX 50と同じ世代のカードを積んだPC 1台でしか試していません。動いた、動かなかったという報告を [Issues](https://github.com/yebisu0529-ship-it/d-ash/issues) で歓迎します。
- HDRでの出力、DRMで保護された動画、DVDとブルーレイの円盤には対応していません。HDRの動画はSDRに変換して見せます。
- ネットにつなぐのは、次のときだけです。使用状況を集めたり、D-ashの新しい版を確かめに行ったりはしません。
  - NVIDIAの部品を入れるとき。NVIDIAのサーバーと、NVIDIAがGitHubで公開しているファイルから取ります。
  - ネットのアドレスを開いたとき。再生リストの中に書かれているアドレスも同じです。
  - 超解像かDLSS 5を使うとき。NVIDIAの更新確認（`nvngx_update.exe`）が十数個動きます。DLSSを使うゲームと同じNVIDIAのプログラムで、数分で自分から終わります。

## 困ったとき

- **「スマート アプリ コントロール」に止められる**: Windowsのこの設定がオンだと、署名のないソフトは開けません。
- **「NVIDIAのドライバーが古い」と出る**: [NVIDIAのページ](https://www.nvidia.com/ja-jp/drivers/)から新しいドライバーを入れます。
- **カクカクする**: 補間を「軽い」に、DLSS 5を「切」にします。間に合わないときは自動でも画質を下げます。数値は I キーで見られます。
- **報告するとき**: `%APPDATA%\D-ash\D-ash.log` を付けてもらえると助かります。動画の名前と、Windowsのユーザー名は書かれません。
- **やめるとき**: 「動画ファイルをD-ashで開く」の登録をした場合は設定で解除し、フォルダーと `%APPDATA%\D-ash`、`%LOCALAPPDATA%\D-ash` を捨てます。

## ソースから作る

| 場所 | 言語 | 役割 |
|---|---|---|
| `core/` | C++20 と CUDA | 読み込み、解読、GPUの処理、飾りのある字幕、画面への送り出し。考え方は [docs/CORE.md](docs/CORE.md) |
| `pace/` | [Blood](https://github.com/anomalyco/blood) | どの絵をどのリフレッシュで見せるかの計算 |
| `shell/` | Rust | ウィンドウ、メニュー、操作、音、ふつうの字幕、設定 |
| `kit/` | Rust | 再生リスト、Windowsとのやり取り、動画サイト、NVIDIAの部品の取り込み |

互いの取り決めは [docs/CONTRACT.md](docs/CONTRACT.md) にあります。コードの中での名前は、開発中に使っていた `koma` のままです。

必要なもの: LLVM、CUDA Toolkit 13.3、Visual Studio の C++ ツール、Windows SDK、Rust、Blood、Python、Git for Windows。
`python tools/places.py` で、見つかった場所が出ます。違う場所にあるときは、リポジトリの一番上に `places.local` を作って
`BLOOD = C:\…\blood\bin` のように書きます。

```
python tools/fetch.py                     FFmpeg、NVIDIAのファイル、字幕の部品のソースを取る（初回だけ、約900 MB）
python tools/build_libass.py              字幕の部品をソースから作る（初回だけ）
python tools/build.py                     このPCのCPUとGPUに合わせて作り、dist/ に置く
python tools/build.py --test              Blood と Rust のテストも走らせる
```

どのPCでも動く版は、`python tools/build_libass.py --everyone` のあと `python tools/release.py` で作れます。

```
sh tools/make_media.sh <動画>              検査用の動画を作る（初回だけ）
sh tools/check.sh                         中核の検査。2枚目のモニターの隅に小さな窓が出る
python tools/check_export.py              書き出しの検査。窓は出ない
python tools/check_mpc.py                 docs/MPC.md の機能とキーが実際のプログラムと同じかの検査
python tools/check_shell.py               本物の中核で操作の流れを試す検査
```

調べるときに使える環境変数: `KOMA_TRACE=<ファイル>` は送り出した1枚ごとの記録を残し、`python tools/trace.py <ファイル>` で要約できます。
`KOMA_ELSEWHERE=1` はモニターが別のGPUにつながったPC（多くのノートPC）として、`KOMA_FREE_GB=6` はGPUのメモリの残りが少ないPCとして動かします。

## ライセンス

[GPL-3.0-or-later](LICENSE) です。加えて、NVIDIAのライブラリと組み合わせて配ることを[認めています](LICENSE-NVIDIA-EXCEPTION.txt)。無保証です。

使っている部品: FFmpeg（LGPL）、libass（ISC）、FreeType、FriBidi（LGPL）、HarfBuzz（MIT）、Rustの `windows`（MIT / Apache-2.0）ほか。
すべての許諾は配布物の `LICENSES` フォルダーに、プログラムと部品のソースは各リリースの `…-sources.zip` にあります。

DLSS 5、RTX Video Super Resolution、フレーム生成はNVIDIAの技術です。NVIDIAはこのソフトを後援も推奨もしていません。NVIDIA、GeForce、RTX、DLSSはNVIDIA Corporationの商標です。DLSS 5、超解像、フレーム生成のライブラリは、このリポジトリにも配布物にも入っていません。それらを呼び出すためのNGX SDKの小さな部品だけが、NVIDIAの許諾のもとで `koma_core.dll` と `koma_export.exe` に組み込まれています。
