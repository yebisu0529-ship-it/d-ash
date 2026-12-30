# FFmpeg for the package

`build.py` makes the FFmpeg that is in the package: every decoder, file format and protocol that FFmpeg has itself, and of encoders,
writers and filters only those that the player uses. So there is little in it that the player does not need, all sources fit into
one small archive, and nothing in it is under the GPL.

| Part | Version | Licence |
|---|---|---|
| FFmpeg | release branch 9.1, commit 8cae55430e | LGPL-2.1-or-later |
| dav1d | commit 5d63875 | BSD-2-Clause |
| libaribcaption | commit f1fb3be | MIT |
| libxml2 | commit 83ef3a4 | MIT |
| zlib | commit 3a4e515 | Zlib |
| nv-codec-headers | 13.0, commit ced4f8e | MIT |

It runs `build.sh` in a container of Debian 13 with its MinGW-w64 compiler, so it needs Docker, on Windows in WSL:

```
python tools/ffmpeg/build.py [--wsl <distribution>]
```

`tools/fetch.py` takes the finished one from the releases, so nobody has to do this who does not want to change FFmpeg.
