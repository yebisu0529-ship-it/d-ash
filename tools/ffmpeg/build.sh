#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
# Builds FFmpeg for D-ash: every decoder, format and protocol of its own, and of encoders, writers and filters only those that
# the program uses. Runs in a container of Debian 13, which tools/ffmpeg/build.py starts. /work/sources has the archives.
set -eu
T=x86_64-w64-mingw32ucrt; P=/opt/$T; J=$(nproc); [ "$J" -gt 12 ] && J=12
export DEBIAN_FRONTEND=noninteractive SOURCE_DATE_EPOCH=1767225600
apt-get update -qq
apt-get install -y -qq --no-install-recommends gcc libc6-dev gcc-mingw-w64-ucrt64 g++-mingw-w64-ucrt64 make nasm clang meson ninja-build cmake pkgconf ca-certificates > /dev/null
# Of the compiler's own libraries only the static ones, so that no DLL of theirs is needed.
find /usr/$T/lib /usr/lib/gcc/$T -name 'lib*pthread*.dll.a' -delete -o -name 'libstdc++.dll.a' -delete
mkdir -p /build "$P" && cd /build
for a in /work/sources/*.tar.gz; do n=$(basename "$a" .tar.gz); mkdir "$n" && tar -xzf "$a" -C "$n" --strip-components=1; done
export PKG_CONFIG_LIBDIR=$P/lib/pkgconfig CFLAGS='-O2 -ffunction-sections -fdata-sections'; export CXXFLAGS="$CFLAGS"

cat > cross.txt <<END
[binaries]
c = '$T-gcc'
cpp = '$T-g++'
ar = '$T-gcc-ar'
strip = '$T-strip'
windres = '$T-windres'
pkg-config = 'pkg-config'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
END
cat > cross.cmake <<END
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER $T-gcc)
set(CMAKE_CXX_COMPILER $T-g++)
set(CMAKE_RC_COMPILER $T-windres)
set(CMAKE_FIND_ROOT_PATH $P)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
END

echo '== zlib'
make -s -C zlib-* -f win32/Makefile.gcc -j"$J" PREFIX=$T- libz.a
make -s -C zlib-* -f win32/Makefile.gcc PREFIX=$T- BINARY_PATH=$P/bin INCLUDE_PATH=$P/include LIBRARY_PATH=$P/lib install
echo '== nv-codec-headers'
make -s -C nv-codec-headers-* PREFIX=$P install
echo '== dav1d'
meson setup dav1d-b dav1d-* --cross-file cross.txt --prefix=$P --libdir=lib --buildtype=release --default-library=static -Denable_tools=false -Denable_tests=false > /dev/null
ninja -C dav1d-b -j"$J" install > /dev/null
echo '== libxml2'
cmake -S libxml2-* -B xml2-b -G Ninja -DCMAKE_TOOLCHAIN_FILE=/build/cross.cmake -DCMAKE_INSTALL_PREFIX=$P -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
  -DLIBXML2_WITH_ICONV=OFF -DLIBXML2_WITH_LZMA=OFF -DLIBXML2_WITH_ZLIB=OFF -DLIBXML2_WITH_PYTHON=OFF -DLIBXML2_WITH_PROGRAMS=OFF -DLIBXML2_WITH_TESTS=OFF > /dev/null
ninja -C xml2-b -j"$J" install > /dev/null
echo '== libaribcaption'
cmake -S libaribcaption-* -B arib-b -G Ninja -DCMAKE_TOOLCHAIN_FILE=/build/cross.cmake -DCMAKE_INSTALL_PREFIX=$P -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
  -DARIBCC_BUILD_TESTS=OFF -DARIBCC_SHARED_LIBRARY=OFF -DARIBCC_USE_EMBEDDED_FREETYPE=OFF > /dev/null
ninja -C arib-b -j"$J" install > /dev/null

echo '== FFmpeg'
cd ffmpeg-*
./configure --prefix=/ffmpeg --arch=x86_64 --target-os=mingw32 --enable-cross-compile --cross-prefix=$T- --pkg-config=pkg-config --pkg-config-flags=--static \
  --extra-version=d-ash --enable-shared --disable-static --disable-debug --disable-doc --disable-programs --disable-avdevice --disable-autodetect \
  --enable-w32threads --enable-schannel --enable-zlib --enable-libdav1d --enable-libxml2 --enable-libaribcaption \
  --enable-ffnvcodec --enable-cuvid --enable-nvdec --enable-nvenc --enable-cuda-llvm \
  --disable-encoders --enable-encoder=aac,h264_nvenc,hevc_nvenc,av1_nvenc --disable-muxers --enable-muxer=mov,mp4 \
  --disable-filters --enable-filter=buffer,buffersink,abuffer,abuffersink,format,aformat,null,anull,scale,aresample,bwdif,bwdif_cuda,atempo,dynaudnorm \
  --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib -static-libgcc -static-libstdc++ -Wl,-Bstatic" --extra-libs=-lstdc++ || { tail -n 40 ffbuild/config.log; exit 1; }
make -s -j"$J"
make -s install
sed -n 's/^#define FFMPEG_CONFIGURATION //p' config.h > /ffmpeg/configuration.txt
cp ffbuild/config.log /work/config.log
sh /work/finish.sh
