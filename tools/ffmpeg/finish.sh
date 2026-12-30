#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
# The end of build.sh: brings out what was built, and sees that it needs nothing but Windows.
set -eu
rm -rf /work/out && mkdir -p /work/out/licences
cp -r /ffmpeg/bin /ffmpeg/include /ffmpeg/configuration.txt /work/out/
cp /usr/share/doc/mingw-w64-common/copyright /work/out/licences/MinGW-w64.txt
cp /usr/share/doc/gcc-mingw-w64-ucrt64/copyright /work/out/licences/GCC-runtime.txt
for f in /work/out/bin/*.dll; do x86_64-w64-mingw32ucrt-objdump -p "$f"; done | sed -n 's/.*DLL Name: //p' | sort -u > /tmp/needed
if grep -viE '^(api-ms-win-crt-|(av|sw)[a-z]+-[0-9]+\.dll|(kernel32|bcrypt|ncrypt|crypt32|secur32|ws2_32|ole32|d2d1|dwrite|user32|advapi32|shell32)\.dll)' /tmp/needed; then
  echo 'the DLLs need more than Windows has'
  exit 1
fi
ls -la /work/out/bin /work/out/licences
