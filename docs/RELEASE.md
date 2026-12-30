# How a release is made

`koma_kit::NAME` is the only place where the name of the program stands, and the version is that of `shell/Cargo.toml`.

```
python tools/fetch.py
python tools/build_libass.py --everyone
python tools/release.py --sources
```

That builds for every PC the program is meant for and puts into `build/release/`:

- `<name>-<version>-win64.zip`: the program, `bin/` with everything it loads, `LICENSES/`, and `はじめに読む.txt`
- `<name>-<version>-sources.zip`: the repository as it is committed, with the sources of every library in the package where the
  scripts look for them. FFmpeg and FriBidi come out of it byte for byte as they are in the package.

`release.py` refuses to pack when a file needs something that Windows 10 does not bring or a processor newer than AVX2, when
a file contains a path of the PC it was made on, when a library of NVIDIA is in it, or when a source file lacks the note about
the licence.

Both archives belong to every release on GitHub, together with the FFmpeg archive that `tools/fetch.py` names: that is where
others get it from. `tools/ffmpeg/README.md` says how it is made.

The public repository gets one commit for each update. `python tools/release.py --code "What has changed"` makes it from what is
committed here, on top of what is public, in `build/release/code/`. `git push origin main` in that folder sends it.

## What has to stay as it is

- The program does not contain NVIDIA's libraries. It fetches them from NVIDIA when the viewer has agreed to the terms, checks
  each against its hash (`kit/src/parts/table.rs`), and plays everything without them.
- It uses the network only for that and for addresses that the viewer opens. It does not look for new versions. NVIDIA's own
  runtime does: it starts `nvngx_update.exe` a dozen times when super resolution or DLSS 5 begin, and the texts say so.
- It writes only into `%APPDATA%\<name>`, `%LOCALAPPDATA%\<name>` and where the viewer wants something. The registry is touched
  only for 「動画ファイルを開く」, and that can be taken back.
- FFmpeg has no GPL parts, because their authors have not agreed that they are combined with NVIDIA's libraries.
- The name must not contain a mark of NVIDIA. The about page names the technologies, says that NVIDIA neither sponsors nor
  endorses the program, and that it was made with AI.

## What NVIDIA's licences ask for

- NVIDIA RTX SDKs License, supplement, 4: tell NVIDIA before the commercial release, https://developer.nvidia.com/sw-notification
- 7.1 (b): the about page attributes the NGX SDK and carries the mark "NVIDIA RTX™".
- 7.1 (a) and 7.2 (c): references to NVIDIA and uses of its marks need its written approval, and a sample goes there two weeks
  before; no answer within ten business days means no. The texts here name the technologies only to say what the program does,
  and use no logo.
- 4 (e): no part of the SDK may become subject to an open source licence. That is what LICENSE-NVIDIA-EXCEPTION.txt is for.
- The product-specific terms for AI products: no results of benchmarks of NVIDIA's libraries without its permission.

## Before publishing

- `tools/check.sh`, `check_export.py` and `check_shell.py` against the version in the package: `KOMA_CORE=build/everyone/core`
- `KOMA_ELSEWHERE=1` for a monitor on another chip, `KOMA_FREE_GB=6` for a small card
- a first start with an empty `APPDATA` and `LOCALAPPDATA`, from a folder with a Japanese name
