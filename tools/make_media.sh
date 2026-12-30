#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
# Makes the test videos in build/media: one short film in every kind of format the player meets.
#   tools/make_media.sh <any 1080p video with sound, 30 s or longer>
# Without a video it uses FFmpeg's test pattern. Existing files stay.
cd "$(dirname "$0")/.." || exit 2
FF=$(python tools/places.py FFMPEG)/ffmpeg.exe; M=build/media; mkdir -p "$M"
fail() { echo "$1 could not be made" >&2; exit 1; }
if [ -n "$1" ]; then SOURCE=$1
else SOURCE=$M/source.mkv; [ -f "$SOURCE" ] || $FF -v error -f lavfi -i testsrc2=size=1920x1080:rate=24:duration=30 -f lavfi -i sine=frequency=220:sample_rate=48000:duration=30 -c:v libx264 -preset fast -crf 12 -pix_fmt yuv420p -c:a flac "$SOURCE" || fail "$SOURCE"; fi
# A file gets its name only when it is complete.
make() { # name, start, seconds, options...
  out=$M/$1; from=$2; long=$3; shift 3
  [ -f "$out" ] && return 0
  part=$M/making-$$-$(basename "$out")
  $FF -v error -y -ss "$from" -t "$long" -i "$SOURCE" "$@" "$part" && mv "$part" "$out" && echo "$out" && return 0
  rm -f "$part"; return 1
}
all() { for p in "$@"; do wait "$p" || fail "a test video"; done; }
BT709="-colorspace bt709 -color_primaries bt709 -color_trc bt709"
make uhd60_hevc.mp4        10 8 -vf scale=3840:2160,fps=60 -c:v libx265 -preset fast -x265-params log-level=error -crf 22 -pix_fmt yuv420p $BT709 -tag:v hvc1 -c:a aac & a=$!
make hevc10.mkv            10 8 -c:v libx265 -preset fast -x265-params log-level=error -crf 18 -pix_fmt yuv420p10le $BT709 -c:a aac & b=$!
make av1_2997.webm         10 8 -vf scale=1280:720,fps=30000/1001 -c:v libsvtav1 -preset 8 -crf 28 $BT709 -c:a libopus & c=$!
make vp9_25_silent.webm    10 6 -vf scale=854:480,fps=25 -c:v libvpx-vp9 -deadline realtime -cpu-used 6 -b:v 1M $BT709 -an & d=$!
all $a $b $c $d
make prores.mov            10 6 -vf scale=1280:720 -c:v prores_ks -profile:v 2 -pix_fmt yuv422p10le $BT709 -c:a pcm_s16le & a=$!
make vertical.mp4          10 6 -vf crop=608:1080 -c:v libx264 -preset fast -crf 18 -pix_fmt yuv420p $BT709 -c:a aac & b=$!
make h264_444.mp4          10 6 -vf scale=1280:720 -c:v libx264 -preset fast -crf 18 -pix_fmt yuv444p $BT709 -c:a aac & c=$!
make mpeg4_old.avi         10 6 -vf scale=640:360 -c:v mpeg4 -q:v 3 -c:a libmp3lame & d=$!
make rgb_ffv1.mkv          10 4 -vf scale=640:360 -c:v ffv1 -pix_fmt gbrp -c:a flac & e=$!
make bars.mp4              20 6 -vf scale=1280:536,pad=1280:720:0:92:black -c:v libx264 -preset fast -crf 14 -pix_fmt yuv420p $BT709 -c:a aac & f=$!
all $a $b $c $d $e $f
# The sound goes on two seconds longer than the picture; a hole in the sound from 2 to 4 s; pictures at 0, 5, 5.04 and
# 5.125 s only; a bare stream without a length.
make tail.mp4              10 5 -vf "scale=640:360,trim=0:3" -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -c:a aac & a=$!
make hole.mkv              10 6 -vf scale=640:360 -af "aselect='not(between(t,2,4))'" -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -c:a flac & b=$!
make slides.mkv            10 6 -vf "scale=640:360,select='eq(n,0)+eq(n,120)+eq(n,121)+eq(n,123)'" -fps_mode vfr -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -an & c=$!
make bare.h264             10 6 -vf scale=640:360 -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -an -f h264 & d=$!
# A fifth of a second of the sound is missing at 2 s; the first two pictures have the same time.
make skip.mkv              10 6 -vf scale=640:360 -af "aselect='not(between(t,2,2.2))'" -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -c:a flac & e=$!
make twice.mkv             10 2 -vf "scale=640:360,setpts='(max(N-1,0)/24+0.1)/TB'" -fps_mode passthrough -c:v mjpeg -q:v 3 -pix_fmt yuvj420p -c:a flac & f=$!
all $a $b $c $d $e $f
# The sound begins after 62 s; the sound is of a kind that nobody knows.
[ -f $M/late.mkv ] || { $FF -v error -y -f lavfi -i testsrc2=size=320x180:rate=24:duration=66 -itsoffset 62 -f lavfi -i sine=duration=4 -map 0:v -map 1:a -c:v libx264 -preset veryfast -c:a flac $M/making.mkv && mv $M/making.mkv $M/late.mkv && echo $M/late.mkv; } || fail late.mkv
[ -f $M/unknown.mkv ] || { $FF -v error -y -i $M/vertical.mp4 -c:v copy -c:a pcm_s16le $M/making.mkv && python -c "import sys, pathlib; p = pathlib.Path(sys.argv[1]); d = p.read_bytes(); assert d.count(b'A_PCM/INT/LIT') == 1; p.write_bytes(d.replace(b'A_PCM/INT/LIT', b'A_PCM/INT/XYZ'))" $M/making.mkv && mv $M/making.mkv $M/unknown.mkv && echo $M/unknown.mkv; } || fail unknown.mkv
if [ ! -f $M/subtitles.mkv ]; then
  printf '1\n00:00:00,500 --> 00:00:02,000\nひとつめの字幕\n\n2\n00:00:02,200 --> 00:00:03,500\n<i>second</i> line\n\n3\n00:00:03,000 --> 00:00:05,500\n重なる字幕\n' > $M/ja.srt
  printf '1\n00:00:01,000 --> 00:00:04,000\nEnglish subtitle\n' > $M/en.srt
  $FF -v error -y -i $M/vertical.mp4 -i $M/ja.srt -i $M/en.srt -map 0:v -map 0:a -map 1 -map 2 -c copy -c:s:0 srt -c:s:1 ass -metadata:s:s:0 language=jpn -metadata:s:s:1 language=eng $M/making.mkv && mv $M/making.mkv $M/subtitles.mkv || fail subtitles.mkv
  echo $M/subtitles.mkv
fi
[ -f $M/long.sup ] || { python tools/make_subtitles.py $M && echo "$M/karaoke.ass, layers.ass, long.sup"; } || fail "subtitles of their own"
# ---- For koma_features. `film` makes a video from FFmpeg's own sources: name, then everything for FFmpeg.
film() {
  out=$M/$1; shift
  [ -f "$out" ] && return 0
  part=$M/making-$$-$(basename "$out")
  $FF -v error -y "$@" "$part" && mv "$part" "$out" && echo "$out" && return 0
  rm -f "$part"; return 1
}
# In `place` the colour of every pixel tells where it is: red grows to the right, green downwards. A click a second is heard.
PLACE="color=black:size=960x540:rate=24,format=gbrp,geq=r='255*X/(W-1)':g='255*Y/(H-1)':b=128,format=yuv444p"
CLICKS="aevalsrc='if(lt(mod(t,1),0.002),0.8,0)':sample_rate=48000"
HALVES="aevalsrc='if(lt(mod(t+0.5,1),0.002),0.8,0)':sample_rate=48000"
X264="-c:v libx264 -preset fast -crf 8 -g 48 -pix_fmt yuv420p $BT709"
film place.mkv -f lavfi -i "$PLACE" -f lavfi -i "$CLICKS" -t 12 -vf scale=out_color_matrix=bt709:out_range=tv $X264 -c:a flac & a=$!
film clicks_between.wav -f lavfi -i "$HALVES" -t 12 -c:a pcm_s16le & b=$!
mkdir -p $M/alone
film alone/plain.flac -f lavfi -i "$CLICKS" -t 6 -metadata title=Clicks -metadata artist=KOMA -c:a flac & c=$!
film cover.png -f lavfi -i "$PLACE" -frames:v 1 -pix_fmt rgb24 & d=$!
all $a $b $c $d
film cover.mp3 -i $M/alone/plain.flac -i $M/cover.png -map 0:a -map 1:v -c:a libmp3lame -b:a 192k -c:v mjpeg -q:v 2 -id3v2_version 3 -metadata title=Clicks -disposition:v attached_pic & a=$!
film turned.mp4 -display_rotation:v:0 -90 -i $M/place.mkv -t 6 -c:v copy -c:a aac & b=$!
if [ ! -f $M/chapters.mkv ]; then
  printf ';FFMETADATA1\ntitle=Chapters\ncomment=a comment of its own\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=3000\ntitle=はじまり\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=3000\nEND=7500\ntitle=Middle\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=7500\nEND=12000\ntitle=おわり\n' > $M/chapters.txt
fi
film chapters.mkv -i $M/place.mkv -i $M/chapters.txt -i $M/vp9_25_silent.webm -map_metadata 1 -map_chapters 1 -map 0:v -map 0:a -map 2:v -disposition:v:0 default -disposition:v:1 0 -c copy & c=$!
film forced.mkv -i $M/subtitles.mkv -map 0 -c copy -disposition:s:0 default -disposition:s:1 forced || fail forced.mkv
FONT="-attach $M/komaxx.ttf -metadata:s:t mimetype=application/x-truetype-font -metadata:s:t filename=komaxx.ttf"
film layers.mkv -i $M/place.mkv -i $M/layers.ass $FONT -map 0:v -map 0:a -map 1 -c copy || fail layers.mkv
film layers.mks -i $M/layers.ass $FONT -map 0 -c copy -f matroska || fail layers.mks
# A key picture every quarter of a second, once with an index and once without.
film dense.mkv -t 6 -i $M/place.mkv -an -c:v libx264 -preset fast -crf 12 -g 6 -keyint_min 6 -sc_threshold 0 -bf 2 -pix_fmt yuv420p $BT709 || fail dense.mkv
film dense.ts -i $M/dense.mkv -c copy || fail dense.ts
if [ ! -f $M/hls/place.m3u8 ]; then
  mkdir -p $M/hls && $FF -v error -y -i $M/place.mkv -c:v copy -c:a aac -b:a 192k -hls_time 2 -hls_list_size 0 -hls_segment_filename "$M/hls/place%02d.ts" $M/hls/making.m3u8 &&
    grep -v ENDLIST $M/hls/making.m3u8 > $M/hls/live.m3u8 && mv $M/hls/making.m3u8 $M/hls/place.m3u8 && echo $M/hls/place.m3u8 || fail hls
fi
# 25 pictures a second of two fields each, 50 moments: a bar walks 8 pixels with every field.
film fields.ts -f lavfi -i "color=black:size=720x576:rate=50,geq=lum='if(between(mod(X-8*N,720),0,39),235,16)':cb=128:cr=128" -f lavfi -i "$CLICKS" -t 6 -vf "tinterlace=interleave_top,setfield=tff" -c:v mpeg2video -flags +ilme+ildct -b:v 12M -g 12 -c:a mp2 -b:a 256k & d=$!
all $a $b $c $d
# Damaged: the index at the end is missing, and the index is there but most of the pictures are not.
[ -f $M/cut_off.mp4 ] || { head -c 300000 $M/vertical.mp4 > $M/cut_off.mp4 && echo $M/cut_off.mp4; } || fail cut_off.mp4
if [ ! -f $M/hollow.mp4 ]; then
  $FF -v error -y -i $M/vertical.mp4 -c copy -movflags +faststart $M/making.mp4 && head -c 12000 $M/making.mp4 > $M/hollow.mp4 && rm $M/making.mp4 && echo $M/hollow.mp4 || fail hollow.mp4
fi
echo "test videos are in $M"
