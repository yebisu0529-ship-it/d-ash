#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
# Checks, tests and builds koma_pace.dll into out/, then plays ten simulated minutes through it.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

blood=$(python ../tools/places.py BLOOD); llvm=$(python ../tools/places.py LLVM)
export PATH="$(cygpath "$blood"):$(cygpath "$llvm"):$PATH"
mkdir -p out
export KOMA_CLANG="$llvm/clang.exe" BLOOD_CC="$(cygpath -m "$PWD")/out/cc.exe"
"$KOMA_CLANG" -O1 -Wall -D_CRT_SECURE_NO_WARNINGS cc.c -o out/cc.exe
# Somebody may be working on this PC while it builds.
export BLOOD_JOBS=4 BLOOD_THREADS=4

blood check
# lint exits with 0 whatever it finds.
findings=$(blood lint ./*.blood)
echo "$findings"
[[ $findings == "ok: 0 lint findings" ]] || exit 1
# A remembered verdict is not a test run.
BLOOD_NO_VERDICT_CACHE=1 blood test --release --slowest 3

blood build pace --release --emit cdylib --emit-header out/koma_pace.h -o out/koma_pace.dll
clang-cl.exe -nologo -std:c++20 -O2 -EHsc -W4 -WX smoke.cpp out/koma_pace.lib -Fo:out/ -Fe:out/smoke.exe
./out/smoke.exe
