#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
# Checks the core in small windows on the second monitor, about three minutes.
# Never more than two players that are timed run side by side: three of them would fight each other for the card.
# Needs the test videos of tools/make_media.sh in build/media and the NVIDIA files of tools/fetch.py in dist/nvidia.
cd "$(dirname "$0")/.." || exit 2
M=build/media; R=dist/nvidia; C=${KOMA_CORE:-build/core}; E=$C/koma_check.exe; F=$C/koma_features.exe; L=build/checks; mkdir -p "$L"
bad=0
round() { for p in "$@"; do wait "$p" || bad=1; done; }

$E formats 0 $R $M/uhd60_hevc.mp4 $M/hevc10.mkv $M/av1_2997.webm $M/vp9_25_silent.webm > $L/formats1.log 2>&1 & a=$!
$E formats 1 $R $M/prores.mov $M/vertical.mp4 $M/h264_444.mp4 > $L/formats2.log 2>&1 & b=$!
round $a $b
# Without NVIDIA's files a film still has to play, only without the effects.
$E sync 0 $R $M/hevc10.mkv $M/av1_2997.webm > $L/sync.log 2>&1 & a=$!
$E formats 1 build/checks $M/vertical.mp4 $M/hevc10.mkv > $L/bare.log 2>&1 & b=$!
round $a $b
$E seek 0 $R $M/hevc10.mkv $M/av1_2997.webm $M/vertical.mp4 $M/fields.ts $M/dense.ts > $L/seek.log 2>&1 & a=$!
$E edges 1 $R $M/vertical.mp4 > $L/edges.log 2>&1 & b=$!
$E odd 2 $R $M > $L/odd.log 2>&1 & d=$!
$E storm 3 $R $M/hevc10.mkv $M/vertical.mp4 $M/uhd60_hevc.mp4 > $L/storm.log 2>&1 & c=$!
round $a $b $c $d
$F view 0 $R $M > $L/view.log 2>&1 & a=$!
$F sound 1 $R $M > $L/sound.log 2>&1 & b=$!
$F still 2 $R $M > $L/still.log 2>&1 & c=$!
$F parts 3 $R $M > $L/parts.log 2>&1 & d=$!
round $a $b $c $d
$F text 0 $R $M > $L/text.log 2>&1 & a=$!
python tools/check_remote.py $C > $L/remote.log 2>&1 & b=$!
# It compares with what only a full FFmpeg can do.
mkdir -p $C/paint && cp -u $C/koma_paint.exe $C/koma_pace.dll $C/fribidi.dll $C/paint/
for l in avcodec avfilter avformat avutil swresample swscale; do cp -u "$(python tools/places.py FFMPEG)"/$l-[0-9]*.dll $C/paint/; done
$C/paint/koma_paint.exe > $L/paint.log 2>&1 & c=$!
round $a $b $c
python tools/check_pictures.py $C > $L/pictures.log 2>&1 || bad=1

(cd $L && grep -E "^  FAIL|passed|FAILED" formats1.log formats2.log sync.log bare.log seek.log edges.log odd.log storm.log view.log sound.log still.log parts.log text.log \
  remote.log paint.log pictures.log)
[ $bad = 0 ] && echo "all checks passed" || echo "some checks failed, see $L"
exit $bad
