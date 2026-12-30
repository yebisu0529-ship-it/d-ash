// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Checks painter.cpp without a window and without a film: against the `ass` filter of FFmpeg, which contains libass too, with
   subtitle pictures that FFmpeg has decoded, with zoomed canvases, and with damaged and hostile input.

     koma_paint                      everything, about a minute
     koma_paint <part> [<part>...]   ass, view, tracks, pictures, hostile, speed
     koma_paint fuzz <seconds> [<seed>]

   Exit code 1 when something is wrong. Scripts and pictures of the results go to build/paint-work/pictures. */
#include "painter.h"

#include <psapi.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <map>
#include <random>
#include <set>

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/opt.h>
}

namespace {

using namespace koma;
namespace fs = std::filesystem;

int checks = 0, failures = 0;
fs::path folder;
std::vector<std::string> said;      /* by the painter */

void expect(bool good, const char* format, ...) {
    va_list args;
    va_start(args, format);
    std::printf(good ? "  ok      " : "  FAILED  ");
    std::vprintf(format, args);
    std::printf("\n");
    va_end(args);
    ++checks;
    failures += !good;
    std::fflush(stdout);
}

double ms_since(i64 begun) { return double(now_ns() - begun) / 1e6; }
/* Processor time of this thread, which other programs do not lengthen. */
double worked_ms() {
    FILETIME made, ended, kernel, user;
    GetThreadTimes(GetCurrentThread(), &made, &ended, &kernel, &user);
    const auto ms = [](FILETIME t) { return double(u64(t.dwHighDateTime) << 32 | t.dwLowDateTime) / 1e4; };
    return ms(kernel) + ms(user);
}

size_t memory() {
    PROCESS_MEMORY_COUNTERS_EX m{};
    K32GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&m), sizeof m);
    return m.PrivateUsage;
}

/* ---- Pictures ---- */

struct Picture {
    u32 width = 0, height = 0;
    std::vector<u8> rgb;
};

Picture blank(u32 width, u32 height, u8 grey) { return {width, height, std::vector<u8>(size_t(width) * height * 3, grey)}; }

Picture over(const Painting& p, u32 width, u32 height, u8 grey) {
    Picture out = blank(width, height, grey);
    for (u32 y = 0; y < p.height; ++y)
        for (u32 x = 0; x < p.width; ++x) {
            const i32 to_x = p.x + i32(x), to_y = p.y + i32(y);
            if (to_x < 0 || to_y < 0 || to_x >= i32(width) || to_y >= i32(height)) continue;
            const u8* from = &p.pixels[(size_t(y) * p.width + x) * 4];
            for (int c = 0; c < 3; ++c) out.rgb[(size_t(to_y) * width + to_x) * 3 + c] = u8(from[c] + (grey * (255 - from[3]) + 127) / 255);
        }
    return out;
}

Picture part(const Picture& p, u32 x, u32 y, u32 width, u32 height) {
    Picture out = blank(width, height, 0);
    for (u32 row = 0; row < height; ++row) std::memcpy(&out.rgb[size_t(row) * width * 3], &p.rgb[(size_t(y + row) * p.width + x) * 3], size_t(width) * 3);
    return out;
}

struct Gap {
    int most = 0;
    double mean = 0, apart = 0;     /* of what is painted: the mean, and the share that differs by more than 16 */
    u32 inked = 0;
    bool small() const { return mean < 1 && most <= 8; }      /* both sides round when they blend, once for every layer */
};
Gap gap(const Picture& a, const Picture& b, u8 grey) {
    Gap g;
    if (a.width != b.width || a.height != b.height) return {255, 255, 1, 0};
    double sum = 0, apart = 0;
    for (size_t i = 0; i < a.rgb.size(); i += 3) {
        int d = 0;
        bool ink = false;
        for (int c = 0; c < 3; ++c) {
            d = std::max(d, std::abs(a.rgb[i + c] - b.rgb[i + c]));
            ink |= a.rgb[i + c] != grey || b.rgb[i + c] != grey;
        }
        g.most = std::max(g.most, d);
        g.inked += ink;
        sum += d;
        apart += d > 16;
    }
    if (g.inked) g.mean = sum / g.inked, g.apart = apart / g.inked;
    return g;
}

std::string error_text(int error) {
    char text[AV_ERROR_MAX_STRING_SIZE] = {};
    av_strerror(error, text, sizeof text);
    return text;
}
int must(int result, const char* what) {
    if (result < 0) fail("FFmpeg, %s: %s", what, error_text(result).c_str());
    return result;
}

void save(const Picture& p, const std::string& name) {
    AVCodecContext* c = avcodec_alloc_context3(avcodec_find_encoder(AV_CODEC_ID_PNG));
    c->width = int(p.width);
    c->height = int(p.height);
    c->pix_fmt = AV_PIX_FMT_RGB24;
    c->time_base = {1, 25};
    c->compression_level = 3;
    must(avcodec_open2(c, c->codec, nullptr), "PNG");
    AVFrame* f = av_frame_alloc();
    f->width = c->width;
    f->height = c->height;
    f->format = c->pix_fmt;
    must(av_frame_get_buffer(f, 0), "PNG");
    for (u32 y = 0; y < p.height; ++y) std::memcpy(f->data[0] + ptrdiff_t(y) * f->linesize[0], &p.rgb[size_t(y) * p.width * 3], size_t(p.width) * 3);
    AVPacket* packet = av_packet_alloc();
    must(avcodec_send_frame(c, f), "PNG");
    must(avcodec_receive_packet(c, packet), "PNG");
    std::ofstream(folder / (name + ".png"), std::ios::binary).write(reinterpret_cast<const char*>(packet->data), packet->size);
    av_packet_free(&packet);
    av_frame_free(&f);
    avcodec_free_context(&c);
}

/* Ours, the other one, and their difference made visible, below each other. */
void save_pair(const Picture& a, const Picture& b, const std::string& name) {
    Picture all = blank(a.width, a.height * 3, 0);
    std::copy(a.rgb.begin(), a.rgb.end(), all.rgb.begin());
    std::copy(b.rgb.begin(), b.rgb.end(), all.rgb.begin() + ptrdiff_t(a.rgb.size()));
    for (size_t i = 0; i < a.rgb.size(); ++i) all.rgb[a.rgb.size() * 2 + i] = u8(std::min(255, 8 * std::abs(a.rgb[i] - b.rgb[i])));
    save(all, name);
}

/* What FFmpeg makes of a script, on pictures of one grey. */
class Reference {
public:
    Reference(const std::string& script, u32 width, u32 height, u32 coded_width, u32 coded_height, const std::string& fonts = {}) : width_(width), height_(height) {
        static int count = 0;
        const fs::path file = folder / ("script-" + std::to_string(++count) + ".ass");
        std::ofstream(file, std::ios::binary) << script;
        graph_ = avfilter_graph_alloc();
        const std::string size = std::to_string(width) + "x" + std::to_string(height);
        must(avfilter_graph_create_filter(&in_, avfilter_get_by_name("buffer"), "in",
                                          ("video_size=" + size + ":pix_fmt=rgb24:time_base=1/1000:pixel_aspect=1/1:colorspace=gbr:range=pc").c_str(), nullptr, graph_), "buffer");
        must(avfilter_graph_create_filter(&out_, avfilter_get_by_name("buffersink"), "out", nullptr, nullptr, graph_), "buffersink");
        AVFilterContext* ass = avfilter_graph_alloc_filter(graph_, avfilter_get_by_name("ass"), "ass");
        av_opt_set(ass->priv, "filename", file.generic_string().c_str(), 0);
        if (!fonts.empty()) av_opt_set(ass->priv, "fontsdir", fonts.c_str(), 0);
        av_opt_set(ass->priv, "original_size", (std::to_string(coded_width) + "x" + std::to_string(coded_height)).c_str(), 0);
        must(avfilter_init_str(ass, nullptr), "ass filter");
        must(avfilter_link(in_, 0, ass, 0), "link");
        must(avfilter_link(ass, 0, out_, 0), "link");
        must(avfilter_graph_config(graph_, nullptr), "graph");
    }
    ~Reference() { avfilter_graph_free(&graph_); }
    Reference(const Reference&) = delete;
    Reference& operator=(const Reference&) = delete;

    Picture at(i64 ms, u8 grey) {
        AVFrame* f = av_frame_alloc();
        f->width = int(width_);
        f->height = int(height_);
        f->format = AV_PIX_FMT_RGB24;
        f->colorspace = AVCOL_SPC_RGB;
        f->color_range = AVCOL_RANGE_JPEG;
        must(av_frame_get_buffer(f, 0), "frame");
        for (u32 y = 0; y < height_; ++y) std::memset(f->data[0] + ptrdiff_t(y) * f->linesize[0], grey, size_t(width_) * 3);
        f->pts = ms;
        must(av_buffersrc_add_frame_flags(in_, f, AV_BUFFERSRC_FLAG_PUSH), "frame");
        av_frame_unref(f);
        must(av_buffersink_get_frame(out_, f), "result");
        Picture p = blank(width_, height_, 0);
        for (u32 y = 0; y < height_; ++y) std::memcpy(&p.rgb[size_t(y) * width_ * 3], f->data[0] + ptrdiff_t(y) * f->linesize[0], size_t(width_) * 3);
        av_frame_free(&f);
        return p;
    }

private:
    u32 width_, height_;
    AVFilterGraph* graph_ = nullptr;
    AVFilterContext *in_ = nullptr, *out_ = nullptr;
};

/* ---- Scripts ---- */

std::string header(int width = 1280, int height = 720, const char* more = "") {
    return "[Script Info]\nScriptType: v4.00+\nPlayResX: " + std::to_string(width) + "\nPlayResY: " + std::to_string(height) +
           "\nScaledBorderAndShadow: yes\nYCbCr Matrix: None\n" + more +
           "\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
           "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n"
           "Style: Default,Yu Gothic,48,&H00FFFFFF,&H000000FF,&H00202020,&H80000000,-1,0,0,0,100,100,0,0,1,3,2,2,40,40,30,1\n"
           "Style: Latin,Arial,44,&H0000D7FF,&H00FF8000,&H00400040,&H60000000,0,0,0,0,100,100,0,0,1,2,3,8,40,40,30,1\n"
           "Style: Fancy,Georgia,40,&H20C0FFC0,&H000000FF,&H00004000,&H40000000,-1,-1,-1,0,120,90,4,8,1,2,0,5,40,40,30,1\n"
           "Style: Struck,Times New Roman,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,-1,100,100,0,0,1,0,0,7,40,40,30,1\n"
           "Style: Box,Meiryo,36,&H00FFFFFF,&H000000FF,&H60A04000,&H80000000,0,0,0,0,100,100,0,0,3,6,3,1,40,40,30,1\n"
           "Style: Panel,Meiryo,36,&H00FFFFFF,&H000000FF,&H00000000,&H60602000,0,0,0,0,100,100,0,0,4,1,8,3,40,40,30,1\n"
           "Style: Upright,@Yu Gothic,44,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,0,9,40,40,30,1\n"
           "\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";
}
std::string clock_of(i64 ms) {
    char text[40];
    std::snprintf(text, sizeof text, "%lld:%02lld:%02lld.%02lld", ms / 3600000, ms / 60000 % 60, ms / 1000 % 60, ms / 10 % 100);
    return text;
}
std::string line(i64 from, i64 to, const std::string& style, const std::string& text, int layer = 0, const std::string& effect = "") {
    return "Dialogue: " + std::to_string(layer) + "," + clock_of(from) + "," + clock_of(to) + "," + style + ",,0,0,0," + effect + "," + text + "\n";
}

struct Case {
    const char* name;
    std::string script;
    std::vector<i64> moments;
};

std::vector<Case> cases() {
    const std::string h = header();
    return {
        {"styles", h + line(0, 5000, "Default", "普通の字幕です") + line(0, 5000, "Latin", "Plain Arial at the top") + line(0, 5000, "Fancy", "Georgia, bold, italic, underlined") +
             line(0, 5000, "Struck", "Times, struck out") + line(0, 5000, "Box", "箱の字幕") + line(0, 5000, "Panel", "板の字幕\\Nふたつめの行"), {1000}},
        {"tags", h + line(0, 5000, "Default", "{\\b0}細い{\\b1}太い{\\i1}斜め{\\i0\\u1}下線{\\s1}取消{\\r}元の{\\rLatin}Arial{\\r\\fnImpact\\fs70}Impact{\\fscx150\\fscy60}wide{\\r\\fsp12}間隔") +
             line(0, 5000, "Default", "{\\an7\\1c&H00FF00&\\3c&HFF0000&\\4c&H0000FF&\\shad6}colours {\\1a&H80&}half{\\alpha&HA0&}most"), {1000}},
        {"places", h + line(0, 5000, "Default", "{\\pos(300,200)}ここ") + line(0, 5000, "Latin", "{\\an5\\pos(640,360)}middle") + line(0, 5000, "Latin", "{\\an1\\pos(20.5,700.25)}corner") +
             line(0, 5000, "Default", "{\\an9\\pos(1260,20)}右上") + line(0, 5000, "Latin", "{\\a6}old alignment"), {1000}},
        {"movement", h + line(0, 4000, "Default", "{\\move(100,100,1100,600)}動く字") + line(0, 4000, "Latin", "{\\move(1100,100,100,600,1000,3000)}moving later"), {0, 517, 1000, 1999, 3500}},
        {"fades", h + line(0, 4000, "Default", "{\\fad(800,1200)}消える字") + line(0, 4000, "Latin", "{\\fade(255,32,224,0,500,2000,3000)}fade with seven"), {0, 200, 640, 1500, 2500, 3300, 3900}},
        {"transforms", h + line(0, 4000, "Default", "{\\t(\\fs90\\1c&H0000FF&)}大きく") + line(0, 4000, "Latin", "{\\an5\\t(500,2500,2,\\frz360\\fscx200\\bord8\\blur4)}turning and growing") +
             line(0, 4000, "Fancy", "{\\an4\\t(0,1000,\\alpha&HFF&)\\t(1000,2000,\\alpha&H00&)}blink"), {0, 400, 1000, 1700, 2600, 3900}},
        {"karaoke", h + line(0, 6000, "Default", "{\\k50}か{\\k50}ら{\\kf100}おけ{\\ko80}の{\\k0}う{\\K120}たです") + line(0, 6000, "Latin", "{\\kf200}long word {\\kt300}{\\kf100}later") +
             line(500, 6000, "Fancy", "{\\an4\\frz180\\kf300}upside down"), {0, 400, 760, 1300, 2100, 2600, 3500, 5500}},
        {"clips", h + line(0, 4000, "Default", "{\\clip(400,600,800,700)}四角く切った字幕です") + line(0, 4000, "Latin", "{\\iclip(500,0,700,200)}cut out of the middle here") +
             line(0, 4000, "Default", "{\\an5\\fs120\\clip(m 640 260 l 800 360 640 460 480 360)}菱形窓") + line(0, 4000, "Default", "{\\an4\\iclip(2,m 100 700 b 200 500 400 500 500 700)}逆の形") +
             line(0, 4000, "Latin", "{\\an6\\t(\\clip(900,300,1280,420))}opening"), {100, 2000}},
        {"drawings", h + line(0, 5000, "Default", "{\\an7\\pos(100,100)\\p1\\1c&H00FFFF&}m 0 0 l 200 0 200 100 0 100{\\p0}字と図") +
             line(0, 5000, "Default", "{\\an7\\pos(500,100)\\p1\\bord6\\shad4}m 50 0 b 100 0 100 100 50 100 b 0 100 0 0 50 0 m 50 30 b 30 30 30 70 50 70 b 70 70 70 30 50 30") +
             line(0, 5000, "Default", "{\\an7\\pos(200,400)\\p4}m 0 0 s 800 0 800 800 0 800 c") + line(0, 5000, "Default", "{\\an5\\pos(900,500)\\p2\\pbo40\\frz30\\blur3}m 0 0 l 300 40 260 300 20 240"), {1000}},
        {"rotation", h + line(0, 5000, "Default", "{\\an5\\pos(320,200)\\frz45}斜めの字") + line(0, 5000, "Latin", "{\\an5\\pos(900,200)\\frx50\\fry30}in space") +
             line(0, 5000, "Latin", "{\\an5\\pos(320,520)\\fax0.5\\fay-0.2}sheared") + line(0, 5000, "Default", "{\\pos(900,520)\\org(640,360)\\frz-20\\fry40}軸"), {1000}},
        {"borders", h + line(0, 5000, "Latin", "{\\an7\\bord10\\shad0}thick") + line(0, 5000, "Latin", "{\\an8\\xbord12\\ybord2\\xshad-8\\yshad10}uneven") + line(0, 5000, "Latin", "{\\an9\\bord6\\blur8}soft") +
             line(0, 5000, "Default", "{\\an4\\be3}ぼかし") + line(0, 5000, "Default", "{\\an5\\bord0\\shad0\\blur2}縁なし") + line(0, 5000, "Default", "{\\an6\\bord4\\3a&H80&\\1a&HFF&}縁だけ") +
             line(0, 5000, "Default", "{\\bord20\\blur30\\shad15}大きなぼかし"), {1000}},
        {"wrapping", h + line(0, 5000, "Default", "これはとても長い字幕で、 途中の空白で折り返して、 下の行の方が長くなるように、 うまく二行か三行に分けて出るはずのものです。") +
             line(0, 5000, "Default", "{\\an8\\q1}空白で折り返す 端から詰める 折り返し方 の一番です そして さらに 続く 言葉 が あります") + line(0, 5000, "Latin", "{\\an5\\q2}Never wrapped although it is far too long for the width of this picture, \\nyes \\Nreally") +
             line(0, 5000, "Default", "{\\an4\\fs30}空白のない長い日本語の字幕は折り返さずにはみ出すのがVSFilterの決まりで、作者はそれを見て自分で改行を入れているのでこのままでよい"), {1000}},
        {"upright", h + line(0, 5000, "Upright", "{\\an7\\frz-90\\pos(1200,60)}縦書きの字幕「かぎ」ー、。") + line(0, 5000, "Default", "{\\fn@Meiryo\\frz-90\\an7\\pos(500,80)}縦のABCメイリオ"), {1000}},
        {"collisions", h + line(0, 4000, "Default", "はじめの行") + line(1000, 5000, "Default", "あとから来た行") + line(1500, 2500, "Default", "三つめ") + line(0, 5000, "Latin", "top one") +
             line(500, 5000, "Latin", "top two") + line(0, 5000, "Default", "別の層", 3), {0, 500, 1000, 1500, 2600, 4500}},
        {"effects", h + line(0, 8000, "Default", "横に流れる字幕", 0, "Banner;10;0;50") + line(0, 8000, "Latin", "scrolling up\\Nline two\\Nline three", 0, "Scroll up;100;500;20;0"), {500, 3000, 6000}},
        {"right to left", h + line(0, 5000, "Latin", "{\\fnArial}שלום עולם abc مرحبا بالعالم") + line(0, 5000, "Default", "ひらがな🙂 é ﬁ"), {1000}},
        {"unscaled", [] {
             std::string s = header(640, 360);
             return s.replace(s.find("AndShadow: yes"), 14, "AndShadow: no") + line(0, 5000, "Default", "{\\bord4\\shad4\\blur2}細い縁") + line(0, 5000, "Latin", "{\\an8\\p1}m 0 0 l 90 0 90 90");
         }(), {1000}},
        {"layout size", header(640, 360, "LayoutResX: 1280\nLayoutResY: 960\n") + line(0, 5000, "Default", "{\\blur3}縦横比") + line(0, 5000, "Latin", "{\\an5\\frx40}deep"), {1000}},
        {"no size", "[Script Info]\nScriptType: v4.00+\nYCbCr Matrix: None\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment, Outline, MarginV\nStyle: Default,Arial,20,&H00FFFFFF,2,2,10\n[Events]\n"
             "Format: Layer, Start, End, Style, Text\nDialogue: 0,0:00:00.00,0:00:05.00,Default,No size of the script\n", {1000}},
        {"SSA", "[Script Info]\nScriptType: v4.00\nPlayResX: 640\nPlayResY: 480\nYCbCr Matrix: None\n[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, "
             "Shadow, Alignment, MarginL, MarginR, MarginV, AlphaLevel, Encoding\nStyle: Default,Arial,30,65535,65535,65535,-2147483640,-1,0,1,3,2,6,30,30,30,0,0\n[Events]\n"
             "Format: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:00.00,0:00:05.00,Default,,0000,0000,0000,,The older format\n", {1000}},
    };
}

/* The second call completes a first one that took too long, on a busy PC or in a checked build. */
void paint_whole(StyledTrack& track, i64 ms, const Canvas& canvas, const SubtitleTaste& taste, Painting& p) {
    for (int i = 0; i < 2; ++i) track.paint(ms * kMs, canvas, taste, p);
}
Painting paint_at(StyledTrack& track, i64 ms, const Canvas& canvas, const SubtitleTaste& taste = {}) {
    Painting p;
    paint_whole(track, ms, canvas, taste, p);
    return p;
}
Canvas plain(u32 width, u32 height) { return {width, height, 0, 0, double(width), double(height)}; }

bool same(const Painting& a, const Painting& b) { return a.width == b.width && a.height == b.height && (!a.width || (a.x == b.x && a.y == b.y)) && a.pixels == b.pixels; }

/* Where the painting has something to see. */
RECT ink(const Painting& p) {
    RECT r{LONG_MAX, LONG_MAX, LONG_MIN, LONG_MIN};
    for (u32 y = 0; y < p.height; ++y)
        for (u32 x = 0; x < p.width; ++x)
            if (p.pixels[(size_t(y) * p.width + x) * 4 + 3] > 24) {
                r.left = std::min(r.left, LONG(p.x + i32(x)));
                r.right = std::max(r.right, LONG(p.x + i32(x) + 1));
                r.top = std::min(r.top, LONG(p.y + i32(y)));
                r.bottom = std::max(r.bottom, LONG(p.y + i32(y) + 1));
            }
    return r;
}

/* ---- The same scripts by FFmpeg ---- */

Gap against(const Case& c, u32 width, u32 height, u32 coded_width, u32 coded_height, const std::string& name) {
    StyledTrack track(c.script, {}, {coded_width, coded_height, true});
    Reference reference(c.script, width, height, coded_width, coded_height);
    Gap worst;
    Painting p;
    for (const i64 ms : c.moments)
        for (const u8 grey : {u8(0), u8(255)}) {
            paint_whole(track, ms, plain(width, height), {}, p);
            const Picture ours = over(p, width, height, grey), theirs = reference.at(ms, grey);
            const Gap g = gap(ours, theirs, grey);
            if (ms == c.moments[c.moments.size() / 2] && grey) save_pair(ours, theirs, name);
            worst.most = std::max(worst.most, g.most);
            worst.mean = std::max(worst.mean, g.mean);
            worst.apart = std::max(worst.apart, g.apart);
            worst.inked = std::max(worst.inked, g.inked);
        }
    return worst;
}

void check_ass() {
    std::printf("the same as FFmpeg's libass\n");
    for (const Case& c : cases())
        for (const u32 height : {720u, 1440u}) {
            const u32 width = height * 16 / 9;
            const Gap g = against(c, width, height, 1280, 720, std::string(c.name) + "-" + std::to_string(height));
            expect(g.small() && g.inked > 500, "%-14s %4ux%-4u  mean %.3f, most %d, far apart %.4f %%, %u pixels", c.name, width, height, g.mean, g.most, g.apart * 100, g.inked);
        }
    Case dvd = cases()[0];
    Gap g = against(dvd, 1280, 720, 720, 480, "anamorphic");
    expect(g.small() && g.inked > 500, "%-14s %4ux%-4u  mean %.3f, most %d", "720x480 at 16:9", 1280, 720, g.mean, g.most);
    /* A phone's film, turned by a quarter, has the coded size 1920x1080 and is seen as 1080x1920. */
    dvd.script = header(1080, 1920) + line(0, 5000, "Default", "{\\fs90}縦の動画") + line(0, 5000, "Latin", "{\\an5\\frx40\\blur3\\fs120}upright");
    StyledTrack turned(dvd.script, {}, {1920, 1080, true});
    Reference reference(dvd.script, 720, 1280, 1080, 1920);
    g = gap(over(paint_at(turned, 1000, plain(720, 1280)), 720, 1280, 255), reference.at(1000, 255), 255);
    expect(g.small() && g.inked > 500, "%-14s %4ux%-4u  mean %.3f, most %d", "turned film", 720, 1280, g.mean, g.most);
}

/* ---- Canvas, taste, colours ---- */

void check_view() {
    std::printf("zoom, taste, colours\n");
    const std::string signs = header() + line(0, 5000, "Default", "{\\an5\\pos(640,360)\\blur2}看板") + line(0, 5000, "Latin", "{\\pos(420,300)\\frz20}sign") +
                              line(0, 5000, "Default", "{\\an7\\pos(500,420)\\p1\\bord3}m 0 0 l 200 0 200 60 0 60") + line(0, 5000, "Default", "{\\an5\\pos(760,300)\\clip(700,250,800,330)}切る");
    const std::string speech = header() + line(0, 5000, "Default", "下の台詞です\\N二行あります") + line(0, 5000, "Latin", "at the top");
    const StyledTrack::Film film{1280, 720, true};

    /* The film is 2560x1440 large, and 1280x720 of it are in the picture. */
    for (const auto& [x, y] : {std::pair{640, 360}, std::pair{900, 500}, std::pair{0, 0}, std::pair{1280, 720}}) {
        const Canvas zoomed{1280, 720, -double(x), -double(y), 2560, 1440};
        StyledTrack track(signs, {}, film);
        Reference reference(signs, 2560, 1440, 1280, 720);
        const Picture ours = over(paint_at(track, 1000, zoomed), 1280, 720, 128), theirs = part(reference.at(1000, 128), u32(x), u32(y), 1280, 720);
        const Gap g = gap(ours, theirs, 128);
        if (x == 640) save_pair(ours, theirs, "zoomed-signs");
        expect(g.small(), "signs stay in the film, cut at %d,%d: mean %.3f, most %d", x, y, g.mean, g.most);
    }
    {
        StyledTrack a(speech, {}, film), b(speech, {}, film);
        const Painting zoomed = paint_at(a, 1000, {1280, 720, -640, -360, 2560, 1440}), whole = paint_at(b, 1000, plain(1280, 720));
        expect(same(zoomed, whole) && whole.width, "dialogue stays in the visible part and keeps its size");
    }
    {
        /* A 21:9 film that fills a 16:9 window: its sides are outside. */
        StyledTrack a(speech, {}, {2560, 1072, true}), b(speech, {}, {2560, 1072, true});
        const Painting filled = paint_at(a, 1000, {2560, 1440, -440, 0, 3440, 1440}), fitted = paint_at(b, 1000, plain(2560, 1072));
        const RECT f = ink(filled), g = ink(fitted);
        save(over(filled, 2560, 1440, 90), "filled-dialogue");
        expect(std::abs((f.right - f.left) - (g.right - g.left)) <= 2 && std::abs((1440 - f.bottom) - (1072 - g.bottom)) <= 2 && f.left >= 0 && f.right <= 2560,
               "a filled window: lines as wide as before (%ld and %ld), %ld and %ld above the edge", f.right - f.left, g.right - g.left, 1440 - f.bottom, 1072 - g.bottom);
    }
    {
        /* Black bars that belong to the canvas. */
        StyledTrack a(signs + speech.substr(speech.find("Dialogue")), {}, film), b(signs + speech.substr(speech.find("Dialogue")), {}, film);
        Painting barred = paint_at(a, 1000, {1280, 1000, 0, 140, 1280, 720}), whole = paint_at(b, 1000, plain(1280, 720));
        barred.y -= 140;
        expect(same(barred, whole), "a film with black bars around it");
    }

    const std::string both = header() + line(0, 5000, "Default", "下の台詞です") + line(0, 5000, "Latin", "{\\an5\\pos(640,300)}a sign");
    StyledTrack track(both, {}, film);
    const Canvas canvas = plain(1920, 1080);
    const auto split = [&](const SubtitleTaste& taste) {
        /* Above and below the middle of the picture. */
        const Painting p = paint_at(track, 1000, canvas, taste);
        Painting top = p, bottom = p;
        for (u32 y = 0; y < p.height; ++y)
            for (u32 x = 0; x < p.width * 4; ++x) (p.y + i32(y) < 560 ? bottom : top).pixels[size_t(y) * p.width * 4 + x] = 0;
        save(over(p, 1920, 1080, 90), "taste-" + std::to_string(taste.size) + "-" + std::to_string(taste.raise));
        return std::pair{ink(top), ink(bottom)};
    };
    const auto [sign, words] = split({});
    const auto [sign_large, words_large] = split({1300, 0});
    const auto [sign_high, words_high] = split({1000, 200});
    const auto wide = [](const RECT& r) { return double(r.right - r.left); };
    expect(std::abs(wide(words_large) / wide(words) - 1.3) < .02 && std::abs(words_large.bottom - words.bottom) < 20, "size 1300: dialogue is %.3f as wide", wide(words_large) / wide(words));
    expect(std::abs(words.bottom - words_high.bottom - 216) <= 2, "raise 200: dialogue stands %ld pixels higher, 216 wanted", words.bottom - words_high.bottom);
    expect(EqualRect(&sign, &sign_large) && EqualRect(&sign, &sign_high), "signs do not follow the taste");

    /* The numbers are those of BT.601 and BT.709. */
    const auto color = [&](const char* matrix, bool bt709, const char* bgr) {
        const std::string h = header();
        std::string s = h + line(0, 5000, "Default", "{\\an7\\pos(100,100)\\bord0\\shad0\\p1\\1c&H" + std::string(bgr) + "&}m 0 0 l 100 0 100 100 0 100");
        const size_t at = s.find("YCbCr Matrix: None\n");
        s.replace(at, 19, matrix ? "YCbCr Matrix: " + std::string(matrix) + "\n" : "");
        StyledTrack t(s, {}, {1280, 720, bt709});
        const Painting p = paint_at(t, 1000, plain(1280, 720));
        const u8* c = &p.pixels[(size_t(150 - p.y) * p.width + size_t(150 - p.x)) * 4];
        return std::array<int, 3>{c[0], c[1], c[2]};
    };
    const auto close = [](std::array<int, 3> a, std::array<int, 3> b) {
        return std::abs(a[0] - b[0]) <= 1 && std::abs(a[1] - b[1]) <= 1 && std::abs(a[2] - b[2]) <= 1;
    };
    const auto wanted = [](std::array<double, 3> c) {
        const double y = .299 * c[0] + .587 * c[1] + .114 * c[2], cb = (c[2] - y) / 1.772, cr = (c[0] - y) / 1.402;
        const double out[] = {y + 1.5748 * cr, y - .1873 * cb - .4681 * cr, y + 1.8556 * cb};
        return std::array<int, 3>{int(std::lround(std::clamp(out[0], 0.0, 255.0))), int(std::lround(std::clamp(out[1], 0.0, 255.0))), int(std::lround(std::clamp(out[2], 0.0, 255.0)))};
    };
    const auto a = color(nullptr, true, "3050C8"), b = wanted({200, 80, 48});
    expect(close(a, b), "an old script on a BT.709 film: %d %d %d, wanted %d %d %d", a[0], a[1], a[2], b[0], b[1], b[2]);
    expect(close(color("TV.601", true, "3050C8"), b), "the same when it names TV.601");
    expect(close(color("TV.709", true, "3050C8"), {200, 80, 48}) && close(color("None", true, "3050C8"), {200, 80, 48}) && close(color(nullptr, false, "3050C8"), {200, 80, 48}),
           "colours stay for TV.709, None, and a BT.601 film");
}

/* ---- Events, moments, fonts ---- */

std::vector<u8> read_file(const fs::path& path) {
    std::ifstream f(path, std::ios::binary);
    return {std::istreambuf_iterator<char>(f), {}};
}

/* The same TrueType font under another name. */
std::vector<u8> renamed(const std::vector<u8>& font, const std::string& family) {
    const auto get = [&](size_t at, int bytes) {
        u32 v = 0;
        for (int i = 0; i < bytes; ++i) v = v << 8 | font.at(at + i);
        return v;
    };
    std::vector<u8> name;
    const auto put = [](std::vector<u8>& to, u32 v, int bytes) {
        for (int i = bytes - 1; i >= 0; --i) to.push_back(u8(v >> 8 * i));
    };
    const std::pair<int, std::string> names[] = {{1, family}, {2, "Regular"}, {4, family}, {6, "KomaAttached"}};
    std::string text;
    put(name, 0, 2), put(name, 4, 2), put(name, 6 + 4 * 12, 2);
    for (const auto& [id, s] : names) {
        for (const u32 v : {3u, 1u, 0x409u, u32(id), u32(s.size() * 2), u32(text.size() * 2)}) put(name, v, 2);
        text += s;
    }
    for (const char c : text) put(name, u8(c), 2);

    std::vector<u8> out(font.begin(), font.begin() + 12), body;
    const u32 tables = get(4, 2);
    for (u32 i = 0; i < tables; ++i) {
        const size_t record = 12 + 16 * i;
        std::vector<u8> table(font.begin() + get(record + 8, 4), font.begin() + get(record + 8, 4) + get(record + 12, 4));
        if (!std::memcmp(&font[record], "name", 4)) table = name;
        out.insert(out.end(), font.begin() + ptrdiff_t(record), font.begin() + ptrdiff_t(record) + 8);
        put(out, u32(12 + 16 * tables + body.size()), 4);
        put(out, u32(table.size()), 4);
        body.insert(body.end(), table.begin(), table.end());
        body.resize((body.size() + 3) / 4 * 4);
    }
    out.insert(out.end(), body.begin(), body.end());
    return out;
}

/* As scripts keep fonts. */
std::string written_out(const std::vector<u8>& data) {
    std::string out;
    for (size_t i = 0; i < data.size(); i += 3) {
        const size_t n = std::min<size_t>(3, data.size() - i);
        const u32 v = data[i] << 16 | (n > 1 ? data[i + 1] : 0) << 8 | (n > 2 ? data[i + 2] : 0);
        for (size_t k = 0; k <= n; ++k) out += char(33 + (v >> (18 - 6 * k) & 63));
        if (i / 3 % 20 == 19) out += '\n';
    }
    return out + "\n";
}

std::string packet(int number, const std::string& style, const std::string& text, int layer = 0) {
    return std::to_string(number) + "," + std::to_string(layer) + "," + style + ",,0,0,0,," + text;
}

void check_tracks() {
    std::printf("events, moments, fonts\n");
    const Canvas canvas = plain(1280, 720);
    const StyledTrack::Film film{1280, 720, true};
    {
        const std::string script = header() + line(1000, 3000, "Default", "はじめ") + line(2000, 4000, "Default", "つぎ") + line(6000, 7000, "Default", "{\\an5}おわり") +
                                   line(8000, 9000, "Default", "{\\fad(300,300)}薄く");
        StyledTrack t(script, {}, film);
        Painting p;
        expect(t.paint(0, canvas, {}, p) && !p.width, "the first call answers, also with nothing to see");
        expect(!t.paint(500 * kMs, canvas, {}, p), "nothing after nothing is no change");
        expect(t.paint(1000 * kMs, canvas, {}, p) && p.width, "a line begins at its first moment");
        const Painting before = p;
        expect(!t.paint(1500 * kMs, canvas, {}, p) && !t.paint(1999 * kMs, canvas, {}, p) && same(before, p), "no change while it stands, and the painting stays");
        p = {};
        expect(t.paint(1600 * kMs, canvas, {}, p) && same(before, p) && !t.paint(1600 * kMs, canvas, {}, p), "who has thrown the painting away gets it again");
        expect(t.paint(2000 * kMs, canvas, {}, p) && t.paint(3000 * kMs, canvas, {}, p) && t.paint(4000 * kMs, canvas, {}, p) && !p.width, "it ends before its last moment");
        expect(t.paint(1200 * kMs, canvas, {}, p) && same(before, p), "the same picture after a jump back");
        expect(t.paint(1200 * kMs, plain(1920, 1080), {}, p) && t.paint(1200 * kMs, plain(1920, 1080), {1200, 0}, p) && !t.paint(1200 * kMs, plain(1920, 1080), {1200, 0}, p),
               "canvas and taste change it, but only once");
        expect(!t.paint(5000 * kMs, canvas, {}, p) || !p.width, "between the lines there is nothing");
        t.paint(8100 * kMs, canvas, {}, p);
        expect(t.paint(8200 * kMs, canvas, {}, p) && t.paint(8500 * kMs, canvas, {}, p) && !t.paint(8600 * kMs, canvas, {}, p) && t.paint(8900 * kMs, canvas, {}, p), "a fade moves only while it fades");
        t.paint(6500 * kMs, canvas, {}, p);
        expect(!t.paint(6500 * kMs + 999'999, canvas, {}, p) && t.paint(-kSecond, canvas, {}, p) && !p.width && !t.paint(INT64_MIN, canvas, {}, p) && !t.paint(INT64_MAX, canvas, {}, p), "moments far outside");
        expect(!t.paint(1500 * kMs, {}, {}, p) && !p.width, "a canvas without size");
        const auto lines = t.lines();
        expect(lines.size() == 4 && lines[1].start_ns == 2 * kSecond && lines[1].end_ns == 4 * kSecond && lines[3].text == "{\\fad(300,300)}薄く", "all lines in their order");
    }
    {
        const std::string script = header() + line(0, 5000, "Default", "{\\an5\\clip(m 400 300 l 900 300 640 420)}形で切った看板") + line(0, 5000, "Panel", "板の字幕") + line(0, 5000, "Default", "{\\an7\\fad(200,0)}横");
        StyledTrack t(script, {}, film);
        Painting p;
        t.paint(1000 * kMs, canvas, {}, p);
        expect(!t.paint(1040 * kMs, canvas, {}, p), "masks that libass makes anew each time are no change");
    }
    {
        /* Lines that overlap in time take the places they had when they began, however one comes to a moment. */
        std::string script = header();
        std::mt19937 random(7);
        for (int i = 0; i < 40; ++i) {
            const i64 from = i * 700 + random() % 6 * 100;
            script += line(from, from + 600 + random() % 16 * 100, random() % 3 ? "Default" : "Latin", (random() % 4 ? "" : "{\\fad(100,100)}") + std::string("行 ") + std::to_string(i));
        }
        std::vector<i64> moments;
        for (i64 ms = 0; ms < 29000; ms += 125) moments.push_back(ms);
        StyledTrack ordered(script, {}, film), mixed(script, {}, film);
        std::map<i64, Painting> wanted;
        Painting p;
        for (i64 ns = 0; ns < 29000 * kMs; ns += kSecond / 24) ordered.paint(ns, canvas, {}, p);
        for (const i64 ms : moments) {
            ordered.paint(ms * kMs, canvas, {}, p);
            wanted[ms] = p;
        }
        std::shuffle(moments.begin(), moments.end(), random);
        int other = 0;
        Painting q;
        for (const i64 ms : moments) {
            mixed.paint(ms * kMs, canvas, {}, q);
            other += !same(q, wanted[ms]);
        }
        expect(!other, "%zu moments in any order: %d differ from playing through", moments.size(), other);
    }
    {
        const std::string head = header();
        StyledTrack one(head + line(0, 5000, "Default", "いち") + line(1000, 5000, "Latin", "two"), {}, film), two(head, {}, film);
        Painting p, q;
        expect(two.paint(0, canvas, {}, q) && !q.width, "a header without events");
        two.add(packet(1, "Latin", "two"), kSecond, 4 * kSecond);
        two.add(packet(0, "Default", "いち"), 0, 5 * kSecond);
        one.paint(2 * kSecond, canvas, {}, p), two.paint(2 * kSecond, canvas, {}, q);
        expect(p.width && same(p, q), "events one by one paint the same as the whole script");
        two.add(packet(0, "Default", "いち"), 0, 5 * kSecond), two.add(packet(1, "Latin", "two"), kSecond, 4 * kSecond);
        expect(!two.paint(2 * kSecond, canvas, {}, q) && two.lines().size() == 2, "the same events again change nothing");
        one.add(packet(0, "Default", "いち"), 0, 5 * kSecond);
        expect(one.lines().size() == 2, "nor does one that stands in the script already");
        one.add(packet(0, "Default", "{\\an5}もうひとつ"), 0, 5 * kSecond);
        expect(one.lines().size() == 3 && one.paint(2 * kSecond, canvas, {}, p), "a new one with a number that is taken is a new one");
        two.add(packet(2, "Default", "{\\pos(200,200)}同じ"), 0, 5 * kSecond), two.add(packet(3, "Default", "{\\pos(200,200)}同じ"), 0, 5 * kSecond);
        expect(two.lines().size() == 4, "a line that stands twice in the script is painted twice");
        for (const char* broken : {"", ",", "0", "0,0", "a,b,c,d,e", "0,0,Default,,0,0,0,"}) two.add(broken, 0, kSecond);
        two.add(packet(9, "Default", "zu spät"), INT64_MAX, INT64_MAX), two.add(packet(10, "Default", "zu früh"), INT64_MIN, INT64_MAX), two.add(packet(11, "Default", "rückwärts"), kSecond, -kSecond);
        expect(two.lines().size() <= 8, "broken events");
    }
    {
        const auto throws = [&](std::string_view script) {
            try {
                StyledTrack t(script, {}, film);
                return false;
            } catch (const Error&) {
                return true;
            }
        };
        const std::vector<u8> png = read_file(folder / "styles-720.png");
        expect(throws("1\n00:00:01,000 --> 00:00:02,000\nSubRip\n") && throws("<html></html>") && throws("\x89PNG\r\n\x1a\n") && throws({"\xff\xfe[\0S\0c\0", 9}), "what is no script is refused");
        const std::string events = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n" + line(0, 5000, "Default", "words");
        for (const auto& [what, script] : {std::pair<const char*, std::string>{"only events", events}, {"events without a format", "[Events]\n" + line(0, 5000, "Default", "words")},
                                           {"a style that is missing", header() + line(0, 5000, "Nowhere", "words")}, {"zeros at the end", header() + line(0, 5000, "Default", "words") + std::string(9, '\0')},
                                           {"a mark at the beginning", "\xef\xbb\xbf" + header() + line(0, 5000, "Default", "words")},
                                           {"a script of size 0", header(0, 0) + line(0, 5000, "Default", "words")}, {"a script of negative size", header(-5, 720) + line(0, 5000, "Default", "words")}}) {
            StyledTrack t(script, {}, film);
            expect(paint_at(t, 1000, canvas).width > 20, "%s", what);
        }
        StyledTrack t("", {}, film);
        t.add(packet(0, "Default", "words"), 0, kSecond);
        expect(paint_at(t, 500, canvas).width > 20, "events of a file with an empty header");
        StyledTrack many(header(), {}, film);
        const double begun = worked_ms();
        for (int i = 0; i < 100'000; ++i) many.add(packet(i, "Default", "{\\an5}行 " + std::to_string(i)), i * kSecond, kSecond);
        const double took = worked_ms() - begun;
        expect(took < 1500 && many.lines().size() == 100'000 && paint_at(many, 99'999'500, canvas).width > 20, "a hundred thousand events in %.0f ms", took);
    }
    {
        const std::vector<u8> font = renamed(read_file("C:/Windows/Fonts/impact.ttf"), "KOMA Attached");
        const fs::path fonts = folder / "fonts";
        fs::create_directories(fonts);
        std::ofstream(fonts / "attached.ttf", std::ios::binary).write(reinterpret_cast<const char*>(font.data()), std::streamsize(font.size()));
        std::string script = header() + line(0, 5000, "Latin", "{\\an5\\fnKOMA Attached\\fs90}From the film");
        StyledTrack with(script, {{"attached.ttf", font.data(), font.size()}}, film), without(script, {}, film);
        Reference reference(script, 1280, 720, 1280, 720, fonts.generic_string());
        const Painting p = paint_at(with, 1000, canvas);
        const Picture ours = over(p, 1280, 720, 128), theirs = reference.at(1000, 128);
        const Gap g = gap(ours, theirs, 128);
        save_pair(ours, theirs, "attached-font");
        expect(g.small() && g.inked > 500, "a font of the film: mean %.3f, most %d", g.mean, g.most);
        expect(!same(p, paint_at(without, 1000, canvas)), "and without it the line looks different");
        script.insert(script.find("[Events]"), "[Fonts]\nfontname: attached.ttf\n" + written_out(font) + "\n");
        StyledTrack inside(script, {}, film);
        expect(same(p, paint_at(inside, 1000, canvas)), "the same font inside the script");
    }
    {
        /* No font at all has the last sign. */
        const size_t before = said.size();
        StyledTrack t(header() + line(0, 5000, "Latin", "{\\fnNo Such Family}迷子の書体と漢字 {\\fnArial}混ざった日本語 {\\fn@No Such Family}縦 \xef\x80\x80"), {}, film);
        StyledTrack usual(header() + line(0, 5000, "Latin", "{\\fnYu Gothic}迷子の書体と漢字 {\\fnArial}混ざった{\\fnYu Gothic}日本語"), {}, film);
        const Painting p = paint_at(t, 1000, canvas), q = paint_at(usual, 1000, canvas);
        save(over(p, 1280, 720, 90), "lost-fonts");
        expect(ink(p).right - ink(p).left > ink(q).right - ink(q).left, "missing families and signs are painted with another font");
        expect(std::any_of(said.begin() + ptrdiff_t(before), said.end(), [](const std::string& s) { return s.find("YuGothic") != s.npos; }), "and that is Yu Gothic");
    }
    {
        const std::vector<u8> font = renamed(read_file("C:/Windows/Fonts/impact.ttf"), "KOMA Attached");
        const std::string script = header() + line(0, 5000, "Default", "開いて閉じる{\\fnKOMA Attached}font{\\fnNone}none") + line(0, 5000, "Latin", "{\\blur9\\clip(m 0 0 l 1280 0 1280 720)}clip");
        const auto open_and_close = [&](int times) {
            for (int i = 0; i < times; ++i) {
                StyledTrack a(script, {{"attached.ttf", font.data(), font.size()}}, film), b(script, {{"attached.ttf", font.data(), font.size()}}, film);
                paint_at(a, 1000, canvas), paint_at(a, 1040, plain(640, 360));
            }
        };
        open_and_close(20);
        const size_t before = memory();
        const DWORD objects = GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        open_and_close(150);
        /* The heap swings by some 8 MB by itself. A track that stayed would be far more than that, 300 times. */
        const double grown = (double(memory()) - double(before)) / (1 << 20);
        const DWORD now = GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        expect(grown < 16 && now <= objects + 5, "300 tracks opened and closed: %.1f MB more, %lu GDI objects instead of %lu", grown, now, objects);
    }
}

/* ---- Subtitle pictures ---- */

/* Numbers of colours. */
struct Sprite {
    u32 width = 0, height = 0;
    std::vector<u8> index;
};
/* Letters as thick strokes: 0 nothing, 1 the edge, 2 the inside. */
Sprite words(u32 width, u32 height) {
    Sprite s{width, height, std::vector<u8>(size_t(width) * height)};
    for (u32 y = 0; y < height; ++y)
        for (u32 x = 0; x < width; ++x) {
            const u32 in = x % 40, edge = std::min({in, 30 - std::min(in, 30u), y, height - 1 - y});
            s.index[size_t(y) * width + x] = in >= 30 || (in > 10 && in < 20 && y > height / 3 && y < height / 2) ? 0 : edge < 3 ? 1 : 2;
        }
    return s;
}

/* A stream like that of a disc: display sets with a composition, windows, a palette and run-length coded objects. */
class Pgs {
public:
    struct Object {
        const Sprite* sprite;
        u32 x, y;
    };
    Pgs() {
        c_ = avcodec_alloc_context3(avcodec_find_decoder(AV_CODEC_ID_HDMV_PGS_SUBTITLE));
        must(avcodec_open2(c_, c_->codec, nullptr), "PGS");
    }
    ~Pgs() { avcodec_free_context(&c_); }
    Pgs(const Pgs&) = delete;
    Pgs& operator=(const Pgs&) = delete;

    void show(PictureTrack& to, i64 ns, const std::vector<Object>& objects, u32 width = 1920, u32 height = 1080) {
        std::vector<u8> out;
        std::vector<u8> s;
        const auto put = [&](u32 v, int bytes) {
            for (int i = bytes - 1; i >= 0; --i) s.push_back(u8(v >> 8 * i));
        };
        const auto segment = [&](u8 type) {
            out.insert(out.end(), {type, u8(s.size() >> 8), u8(s.size())});
            out.insert(out.end(), s.begin(), s.end());
            s.clear();
        };
        put(width, 2), put(height, 2), put(0x10, 1), put(++count_, 2), put(objects.empty() ? 0 : 0x80, 1), put(0, 2), put(u32(objects.size()), 1);
        for (size_t i = 0; i < objects.size(); ++i) put(u32(i), 2), put(u32(i), 1), put(0, 1), put(objects[i].x, 2), put(objects[i].y, 2);
        segment(0x16);
        put(u32(objects.size()), 1);
        for (size_t i = 0; i < objects.size(); ++i) put(u32(i), 1), put(objects[i].x, 2), put(objects[i].y, 2), put(objects[i].sprite->width, 2), put(objects[i].sprite->height, 2);
        segment(0x17);
        if (!objects.empty()) {
            put(0, 2);
            put(1, 1), put(16, 1), put(128, 1), put(128, 1), put(255, 1);      /* black */
            put(2, 1), put(235, 1), put(128, 1), put(128, 1), put(255, 1);     /* white */
            put(0, 1), put(235, 1), put(128, 1), put(128, 1), put(0, 1);       /* clear, but white underneath */
            segment(0x14);
        }
        for (size_t i = 0; i < objects.size(); ++i) {
            const Sprite& p = *objects[i].sprite;
            std::vector<u8> runs;
            for (u32 y = 0; y < p.height; ++y) {
                for (u32 x = 0; x < p.width;) {
                    const u8 v = p.index[size_t(y) * p.width + x];
                    u32 n = 1;
                    while (x + n < p.width && n < 16383 && p.index[size_t(y) * p.width + x + n] == v) ++n;
                    if (n < 64) runs.insert(runs.end(), {0, u8((v ? 0x80 : 0) | n)});
                    else runs.insert(runs.end(), {0, u8((v ? 0xC0 : 0x40) | n >> 8), u8(n)});
                    if (v) runs.push_back(v);
                    x += n;
                }
                runs.insert(runs.end(), {0, 0});
            }
            put(u32(i), 2), put(0, 1), put(0xC0, 1), put(u32(runs.size() + 4), 3), put(p.width, 2), put(p.height, 2);
            s.insert(s.end(), runs.begin(), runs.end());
            segment(0x15);
        }
        segment(0x80);

        AVPacket* packet = av_packet_alloc();
        must(av_new_packet(packet, int(out.size())), "packet");
        std::memcpy(packet->data, out.data(), out.size());
        packet->pts = ns / kMs;
        AVSubtitle subtitle{};
        int got = 0;
        must(avcodec_decode_subtitle2(c_, &subtitle, &got, packet), "PGS");
        if (!got) fail("the PGS decoder gives nothing");
        rects = subtitle.num_rects;
        to.add(subtitle, u32(c_->width), u32(c_->height), ns, PictureTrack::kUntilNext);
        avsubtitle_free(&subtitle);
        av_packet_free(&packet);
    }
    u32 rects = 0;

private:
    AVCodecContext* c_ = nullptr;
    u32 count_ = 0;
};

/* Encodes the sprite with FFmpeg and decodes it again. */
void through_codec(AVCodecID id, const Sprite& sprite, u32 x, u32 y, u32 width, u32 height, PictureTrack& to, i64 from, i64 end) {
    AVCodecContext* c = avcodec_alloc_context3(avcodec_find_encoder(id));
    c->width = int(width);
    c->height = int(height);
    c->time_base = {1, 1000};
    must(avcodec_open2(c, c->codec, nullptr), "subtitle encoder");
    AVSubtitleRect rect{};
    std::vector<u8> pixels = sprite.index;
    u32 palette[256] = {0x00FFFFFF, 0xFF000000, 0xFFFFFFFF, 0xFF808080};
    rect.type = SUBTITLE_BITMAP;
    rect.x = int(x), rect.y = int(y), rect.w = int(sprite.width), rect.h = int(sprite.height);
    rect.nb_colors = 4;
    rect.data[0] = pixels.data();
    rect.data[1] = reinterpret_cast<u8*>(palette);
    rect.linesize[0] = rect.w;
    AVSubtitleRect* rects[] = {&rect};
    AVSubtitle subtitle{};
    subtitle.num_rects = 1;
    subtitle.rects = rects;
    subtitle.end_display_time = u32((end - from) / kMs);
    std::vector<u8> data(1 << 20);
    const int size = must(avcodec_encode_subtitle(c, data.data(), int(data.size()), &subtitle), "encoding a subtitle");

    AVCodecContext* d = avcodec_alloc_context3(avcodec_find_decoder(id));
    d->width = int(width);
    d->height = int(height);
    d->pkt_timebase = {1, 1000};
    if (c->extradata_size) {
        d->extradata = static_cast<u8*>(av_mallocz(size_t(c->extradata_size) + AV_INPUT_BUFFER_PADDING_SIZE));
        std::memcpy(d->extradata, c->extradata, size_t(c->extradata_size));
        d->extradata_size = c->extradata_size;
    }
    must(avcodec_open2(d, d->codec, nullptr), "subtitle decoder");
    AVPacket* packet = av_packet_alloc();
    must(av_new_packet(packet, size), "packet");
    std::memcpy(packet->data, data.data(), size_t(size));
    packet->pts = from / kMs;
    AVSubtitle decoded{};
    int got = 0;
    must(avcodec_decode_subtitle2(d, &decoded, &got, packet), "decoding a subtitle");
    if (!got || !decoded.num_rects) fail("the subtitle decoder gives nothing");
    to.add(decoded, u32(d->width), u32(d->height), from, end);
    avsubtitle_free(&decoded);
    av_packet_free(&packet);
    avcodec_free_context(&c);
    avcodec_free_context(&d);
}

Painting paint_at(PictureTrack& track, i64 ns, const Canvas& canvas, const SubtitleTaste& taste = {}) {
    Painting p;
    track.paint(ns, canvas, taste, p);
    return p;
}

/* How far the painting is from the sprite at a place, at its own size. */
int far_from(const Painting& p, const Sprite& s, u32 x, u32 y) {
    int most = 0;
    for (u32 row = 0; row < s.height; ++row)
        for (u32 column = 0; column < s.width; ++column) {
            const i32 at_x = i32(x + column) - p.x, at_y = i32(y + row) - p.y;
            const bool in = at_x >= 0 && at_y >= 0 && at_x < i32(p.width) && at_y < i32(p.height);
            const u8 none[4] = {}, *got = in ? &p.pixels[(size_t(at_y) * p.width + size_t(at_x)) * 4] : none;
            const u8 v = s.index[size_t(row) * s.width + column];
            const int want[4] = {v == 2 ? 255 : 0, v == 2 ? 255 : 0, v == 2 ? 255 : 0, v ? 255 : 0};
            for (int c = 0; c < 4; ++c) most = std::max(most, std::abs(got[c] - want[c]));
        }
    return most;
}

void check_pictures() {
    std::printf("subtitle pictures\n");
    const Canvas hd = plain(1920, 1080);
    const Sprite dialogue = words(600, 60), sign = words(200, 40);
    const auto wide = [](const RECT& r) { return r.right - r.left; };
    {
        PictureTrack t;
        Pgs disc;
        disc.show(t, 10 * kSecond, {{&dialogue, 660, 960}, {&sign, 300, 100}});
        expect(disc.rects == 2, "PGS: two objects are decoded");
        disc.show(t, 12 * kSecond, {});
        disc.show(t, 14 * kSecond, {{&sign, 860, 980}});
        Painting p;
        expect(t.paint(0, hd, {}, p) && !p.width && !t.paint(5 * kSecond, hd, {}, p), "nothing before the first one");
        const bool new_one = t.paint(10 * kSecond, hd, {}, p);
        const int off_speech = far_from(p, dialogue, 660, 960), off_sign = far_from(p, sign, 300, 100);
        expect(new_one && off_speech <= 2 && off_sign <= 2, "at its own size every pixel is right: %d and %d apart", off_speech, off_sign);
        save(over(p, 1920, 1080, 90), "pgs");
        expect(!t.paint(11 * kSecond, hd, {}, p) && t.paint(12 * kSecond, hd, {}, p) && !p.width && !t.paint(13 * kSecond, hd, {}, p), "it stays until the empty one");
        expect(t.paint(99 * kSecond, hd, {}, p) && p.width, "the last one stays");
        const Painting last = p;
        disc.show(t, 14 * kSecond, {{&sign, 860, 980}});
        expect(!t.paint(98 * kSecond, hd, {}, p) && same(last, p), "the same one again changes nothing");
        p = {};
        expect(t.paint(98 * kSecond, hd, {}, p) && same(last, p), "who has thrown the painting away gets it again");
        t.jumped();
        disc.show(t, 200 * kSecond, {{&sign, 860, 980}});
        expect(t.paint(150 * kSecond, hd, {}, p) && !p.width, "after a jump it is not carried over what was not read");
        expect(t.paint(98 * kSecond, hd, {}, p) && p.width && paint_at(t, 99 * kSecond, hd).width && !paint_at(t, 99 * kSecond + kMs, hd).width, "but still shown as far as it was seen");
        t.jumped();
        disc.show(t, 14 * kSecond, {{&sign, 860, 980}}), disc.show(t, 16 * kSecond, {});
        t.paint(15 * kSecond, hd, {}, p);
        expect(p.width && t.paint(17 * kSecond, hd, {}, p) && !p.width, "and right again when it is read again");
        for (int i = 0; i < 1000; ++i) disc.show(t, (300 + i) * kSecond, {{&sign, 100, 100}});
        expect(t.paint(1299 * kSecond, hd, {}, p) && p.width && !t.paint(1100 * kSecond, hd, {}, p), "another one that looks the same is no change");
        expect(t.paint(500 * kSecond, hd, {}, p) && !p.width, "only the newest are kept");
    }
    {
        PictureTrack t;
        Pgs disc;
        disc.show(t, 0, {{&sign, 300, 200}}, 1280, 720);
        disc.show(t, kSecond, {{&sign, 300, 200}}, 1920, 1080);
        Painting p;
        t.paint(0, hd, {}, p);
        expect(t.paint(kSecond, hd, {}, p) && far_from(p, sign, 300, 200) <= 2, "the same pixels at the same place of another canvas are somewhere else");
    }
    {
        PictureTrack t;
        Pgs disc;
        disc.show(t, 0, {{&dialogue, 660, 960}});
        const Painting p = paint_at(t, 0, plain(3840, 2160));
        int dark = 0;
        for (size_t i = 0; i < p.pixels.size(); i += 4) dark = std::max({dark, p.pixels[i] - p.pixels[i + 3], p.pixels[i + 1] - p.pixels[i], p.pixels[i] - p.pixels[i + 2]});
        const RECT r = ink(p);
        save(over(p, 3840, 2160, 90), "pgs-double");
        expect(!dark && std::abs(r.left - 1320) <= 1 && std::abs(wide(r) - 1180) <= 2 && std::abs(r.bottom - 2040) <= 1, "twice as large: %ld to %ld, down to %ld, no colour is stronger than alpha", r.left, r.right, r.bottom);

        /* All white: whatever is half clear at the edges must still be white. */
        PictureTrack white;
        const Sprite block{100, 40, std::vector<u8>(4000, 2)};
        disc.show(white, 0, {{&block, 910, 900}, {&block, 910, 940}});
        const Painting q = paint_at(white, 0, plain(2560, 1440));
        int off = 0, seam = 255;
        for (size_t i = 0; i < q.pixels.size(); i += 4) off = std::max(off, std::abs(q.pixels[i] - q.pixels[i + 3]));
        for (i32 y = 1210; y < 1300; ++y) seam = std::min(seam, int(q.pixels[(size_t(y - q.y) * q.width + size_t(1280 - q.x)) * 4 + 3]));
        expect(off <= 2 && seam == 255, "no dark edges (%d) and no seam between two that touch (%d)", off, seam);
    }
    {
        /* A film whose black bars were cut off, with the subtitles of the disc. */
        PictureTrack t;
        Pgs disc;
        disc.show(t, 0, {{&dialogue, 660, 960}, {&sign, 860, 60}});
        const Painting p = paint_at(t, 0, plain(1920, 800));
        const RECT r = ink(p);
        save(over(p, 1920, 800, 90), "pgs-cut-film");
        expect(r.top >= 0 && r.bottom <= 800 && r.bottom > 740 && wide(r) == 590, "outside the film they move inside: %ld to %ld of 800", r.top, r.bottom);
        /* The same film fills a 16:9 window. */
        const Painting f = paint_at(t, 0, {1920, 1080, -336, 0, 2592, 1080});
        const RECT s = ink(f);
        save(over(f, 1920, 1080, 90), "pgs-filled");
        expect(s.bottom <= 1080 && s.bottom > 1000 && std::abs(wide(s) - 590) <= 2, "and keep their size when the film is zoomed: %ld wide, down to %ld", wide(s), s.bottom);
    }
    {
        PictureTrack t;
        Pgs disc;
        disc.show(t, 0, {{&dialogue, 660, 960}});
        const RECT r = ink(paint_at(t, 0, hd)), large = ink(paint_at(t, 0, hd, {1500, 0})), high = ink(paint_at(t, 0, hd, {1000, 300})), huge = ink(paint_at(t, 0, hd, {4000, 900}));
        expect(std::abs(wide(large) - wide(r) * 3 / 2) <= 2 && std::abs(large.bottom - r.bottom) <= 1 && std::abs(large.left + large.right - r.left - r.right) <= 2, "size 1500 grows upwards: %ld wide", wide(large));
        expect(r.bottom - high.bottom == 324, "raise 300: %ld pixels, 324 wanted", r.bottom - high.bottom);
        expect(huge.left >= 0 && huge.right <= 1920 && huge.top >= 0 && huge.bottom <= 1080, "the largest and highest is still inside: %ld %ld %ld %ld", huge.left, huge.top, huge.right, huge.bottom);
        const RECT z = ink(paint_at(t, 0, {1920, 1080, -960, -540, 3840, 2160}));
        expect(z.bottom == r.bottom && wide(z) == wide(r), "dialogue stays when the film is zoomed");
    }
    {
        PictureTrack t;
        Pgs disc;
        disc.show(t, 0, {{&sign, 860, 400}});
        const RECT z = ink(paint_at(t, 0, {1920, 1080, -960, -540, 3840, 2160})), out = ink(paint_at(t, 0, {1920, 1080, 0, -1080, 3840, 2160}));
        expect(std::abs(z.left - 760) <= 1 && std::abs(z.top - 260) <= 1 && std::abs(wide(z) - 380) <= 2, "a sign stays in the film: at %ld,%ld", z.left, z.top);
        expect(out.left >= 0 && out.top >= 0 && out.right <= 1920 && out.bottom <= 1080, "and moves inside when it would be lost");
    }
    for (const AVCodecID id : {AV_CODEC_ID_DVD_SUBTITLE, AV_CODEC_ID_DVB_SUBTITLE}) {
        PictureTrack t;
        const char* name = avcodec_get_name(id);
        const Sprite s = words(400, 40);
        through_codec(id, s, 160, 420, 720, 480, t, kSecond, 3 * kSecond);
        Painting p;
        t.paint(kSecond, plain(720, 480), {}, p);
        save(over(p, 720, 480, 90), name);
        const int off = far_from(p, s, 160, 420);
        expect(off <= 20, "%s at its own size: %d apart", name, off);
        const RECT wide_film = ink(paint_at(t, kSecond, plain(1280, 720)));
        expect(std::abs(wide_film.left - 160 * 16 / 9) <= 2 && std::abs(wide_film.right - 550 * 16 / 9) <= 2 && std::abs(wide_film.bottom - 690) <= 2, "%s follows the 16:9 film: %ld to %ld, down to %ld", name, wide_film.left, wide_film.right, wide_film.bottom);
        expect(t.paint(3 * kSecond, hd, {}, p) && !p.width, "%s ends at its time", name);
    }
    {
        AVSubtitle odd{};
        AVSubtitleRect rects[4]{};
        AVSubtitleRect* list[] = {&rects[0], &rects[1], &rects[2], &rects[3]};
        u8 pixels[64];
        std::memset(pixels, 200, sizeof pixels);
        u32 palette[256];
        std::memset(palette, 255, sizeof palette);
        for (AVSubtitleRect& r : rects) {
            r.type = SUBTITLE_BITMAP;
            r.w = r.h = r.linesize[0] = 8;
            r.nb_colors = 256;
            r.data[0] = pixels;
            r.data[1] = reinterpret_cast<u8*>(palette);
        }
        rects[0].x = INT_MIN, rects[0].y = INT_MAX;
        rects[1].w = -1;
        rects[2].data[1] = nullptr;
        rects[3].nb_colors = 4;
        odd.num_rects = 4;
        odd.rects = list;
        PictureTrack t;
        t.add(odd, 0, 0, INT64_MIN, INT64_MAX), t.add(odd, UINT32_MAX, UINT32_MAX, 0, 0), t.add(odd, 1, 1, INT64_MAX, INT64_MIN);
        for (const i64 ns : {INT64_MIN, i64(-1), i64(0), INT64_MAX})
            for (const Canvas& c : {hd, Canvas{}, Canvas{1, 1, -5000, -5000, 9000, 9000}, Canvas{1920, 1080, 5000, 5000, 100, 100}}) paint_at(t, ns, c, {4000, 900});
        expect(true, "rectangles without sense");
    }
}

/* ---- Damaged and hostile input ---- */

std::string times(const std::string& s, size_t n) {
    std::string out;
    out.reserve(s.size() * n);
    for (size_t i = 0; i < n; ++i) out += s;
    return out;
}

void check_hostile() {
    std::printf("hostile input: no call may take long (processor time), and memory stays in bounds\n");
    const std::string h = header();
    const auto numbered = [](size_t n, const auto& text) {
        std::string out;
        for (size_t i = 0; i < n; ++i) out += text(i);
        return out;
    };
    const std::pair<const char*, std::string> scripts[] = {
        {"a million open brackets", h + line(0, 9000, "Default", times("{", 1'000'000))},
        {"open brackets in a drawing", h + line(0, 9000, "Default", "{\\p1}" + times("{", 1'000'000))},
        {"nested transforms", h + line(0, 9000, "Default", "{" + times("\\t(", 700'000) + "}a")},
        {"a line of a million letters", h + line(0, 9000, "Default", times("長い a", 200'000))},
        {"5000 families", h + line(0, 9000, "Default", numbered(5000, [](size_t i) { return "{\\fnFamily " + std::to_string(i) + "}a"; }))},
        {"signs that no font has", h + line(0, 9000, "Default", numbered(6000, [](size_t i) { return std::string{char(0xEE), char(0x80 + i / 64 % 64), char(0x80 + i % 64)}; }))},
        {"huge letters with blur", h + line(0, 9000, "Default", numbered(300, [](size_t i) { return "{\\fs" + std::to_string(3000 + 10 * i) + "\\bord100\\blur100\\1c&H" + std::to_string(i) + "&}字"; }))},
        {"40000 lines at once", h + numbered(40'000, [](size_t i) { return line(0, 9000, "Default", "行" + std::to_string(i)); })},
        {"20000 moving signs", h + numbered(20'000, [](size_t i) { return line(0, 9000, "Default", "{\\move(0,0," + std::to_string(i % 1280) + ",700)\\blur5\\bord8\\t(\\frz" + std::to_string(i) + ")}看板"); })},
        {"a drawing of 200000 points", h + line(0, 9000, "Default", "{\\p1\\bord20\\blur20}m 0 0" + numbered(200'000, [](size_t i) { return " l " + std::to_string(i * 7919 % 1280) + " " + std::to_string(i * 104729 % 720); }))},
        {"a gigantic drawing", h + line(0, 9000, "Default", "{\\p1\\fscx100000\\fscy100000\\bord1000}m 0 0 l 9999999 0 9999999 9999999 0 9999999")},
        {"3000 vector clips", h + numbered(3000, [](size_t i) { return line(0, 9000, "Default", "{\\an5\\fs300\\clip(m 0 0 l " + std::to_string(i % 1280) + " 0 1280 720 0 720)}切る"); })},
        {"300000 styles", h.substr(0, h.find("[Events]")) + times("Style: x\n", 300'000) + h.substr(h.find("[Events]")) + numbered(100'000, [](size_t i) { return line(i * 10, i * 10 + 10, "none", "a"); })},
        {"numbers that are too large", header(2147483647, 2147483647) + line(0, 9000, "Default", "{\\fs1e300\\bord1e300\\pos(1e300,-1e300)\\frx1e300\\fscx1e99}a{\\r\\fs9999999}b") + line(0, 9000, "Default", "{\\fscx0\\fscy0}c") +
             "Dialogue: 2147483647,99999999:99:99.99,-9:0:0.0,Default,,2147483647,-2147483648,2147483647,,d\n"},
        {"tiny script size", header(1, 1) + line(0, 9000, "Default", "{\\blur100\\bord100\\shad100}字幕")},
    };
    for (const auto& [name, script] : scripts) {
        const size_t before = memory();
        size_t most = before;
        double begun = worked_ms();
        StyledTrack t(script, {}, {1280, 720, true});
        const double load = worked_ms() - begun;
        double worst = 0, all = 0;
        Painting p;
        const i64 start = now_ns();
        /* As the player would ask, with the time that passes in between. */
        for (int i = 0; i < 40 && now_ns() - start < 4 * kSecond; ++i) {
            begun = worked_ms();
            t.paint(i * kSecond / 24, plain(1920, 1080), {}, p);
            const double took = worked_ms() - begun;
            worst = std::max(worst, took);
            all += took;
            most = std::max(most, memory());
        }
        const double grown = double(most - before) / (1 << 20);
        expect(worst < 2000 && load < 3000 && grown < 2500, "%-28s loaded in %4.0f ms, worst call %4.0f ms, all %5.0f ms, %4.0f MB", name, load, worst, all, grown);
    }
    {
        const size_t before = said.size();
        StyledTrack t(h + numbered(3000, [](size_t i) { return line(i * 10, i * 10 + 10, "none " + std::to_string(i), "{\\fnNone " + std::to_string(i) + "\\rnone}a"); }), {}, {1280, 720, true});
        Painting p;
        for (int i = 0; i < 300; ++i) t.paint(i * 10 * kMs, plain(640, 360), {}, p);
        expect(said.size() - before <= 25, "a script full of errors says %zu things", said.size() - before);
    }
    const Canvas canvas = plain(1920, 1080);
    {
        /* What was left out of one picture must not be missing in the others. */
        const std::string script = h + line(0, 9000, "Default", "{\\blur3\\bord6}ゆとり") + line(0, 9000, "Latin", "{\\an5\\fs200\\blur1}room") + line(0, 9000, "Default", "{\\an7\\p1}m 0 0 l 90 0 90 90");
        const Painting whole = [&] {
            Painting p;
            StyledTrack(script, {}, {1280, 720, true}).paint(kSecond, canvas, {}, p);
            return p;
        }();
        int less = 0, wrong = 0;
        for (const PaintingLimits& l : {PaintingLimits{kSecond, 0}, {kSecond, 3000}, {kSecond, 30'000}, {kSecond, 100'000}, {kSecond, 300'000}, {0, i64(1) << 30}}) {
            StyledTrack t(script, {}, {1280, 720, true});
            Painting p;
            painting_limits = l;
            t.paint(kSecond, canvas, {}, p);
            less += !same(p, whole);
            painting_limits = {};
            t.paint(kSecond, canvas, {}, p);
            wrong += !same(p, whole);
        }
        expect(less == 6 && !wrong, "after a picture without enough room or time the next one is whole: %d and %d of 6 lack something", less, wrong);
    }
    {
        /* One long piece of work, which is over before the painter is asked whether it may go on. */
        const std::string script = h + line(0, 2000, "Default", "{\\an5\\p1\\bord0\\blur100\\t(\\fscx200)}m 0 0 l 1200 0 1200 700 0 700") + line(2000, 9000, "Default", "静かな行");
        StyledTrack first(script, {}, {1280, 720, true}), t(script, {}, {1280, 720, true});
        const Canvas large = plain(3840, 2160);
        paint_at(first, 900, large);
        const double begun = worked_ms();
        paint_at(first, 1000, large);
        const double usual = worked_ms() - begun;
        painting_limits.work_ns = i64(usual * .5 * kMs);
        Painting p;
        t.paint(900 * kMs, large, {}, p), t.paint(1000 * kMs, large, {}, p), t.paint(1100 * kMs, large, {}, p);
        t.paint(3000 * kMs, large, {}, p);
        const bool rested = !p.width;
        Sleep(DWORD(usual * 12) + 100);
        painting_limits = {};
        t.paint(4000 * kMs, large, {}, p);
        expect(usual > 60 && rested && p.width, "a line that is due while slow subtitles rest (%.0f ms each) comes after that", usual);
    }
}

/* Changes a script at random places. */
void fuzz(double seconds, u32 seed) {
    std::printf("random damage for %.0f s, seed %u\n", seconds, seed);
    std::mt19937 random(seed);
    const auto below = [&](size_t n) { return n ? size_t(random()) % n : 0; };
    const std::vector<Case> all = cases();
    const std::vector<u8> font = renamed(read_file("C:/Windows/Fonts/impact.ttf"), "KOMA Attached");
    const char* pieces[] = {"{", "}", "\\", "(", ")", "\\t(", "\\clip(", "\\p1", "\\p0", "\\k99", "\\fs", "\\N", ",", "-", "999999999", "1e9", "0", "&H", "\\r", "\\fn@", "\\org(", "\\be200", "\\blur99", "\\bord300", "m 0 0 l ",
                            " b 1 2 3 4 5 6", "\xE3\x81\x82", "\xF0\x9F\x99\x82", "\xE2\x80\x8F", "\xFF", "\xD8\xA7", "\n", "Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,", "Style: ", "[Events]\n", "[Fonts]\nfontname: a\n", "Banner;1;", "\\frz", "\\fscx", "\\move("};
    const i64 end = now_ns() + i64(seconds * 1e9);
    u32 runs = 0, painted = 0, refused = 0;
    double slowest = 0;
    while (now_ns() < end) {
        std::string script = all[below(all.size())].script;
        if (!below(3))
            for (size_t at = 0; (at = script.find("Yu Gothic", at)) != script.npos;) script.replace(at, 9, "KOMA Attached");
        for (size_t n = 1 + below(12); n; --n) {
            const size_t at = below(script.size());
            switch (below(6)) {
                case 0: script[at] = char(random()); break;
                case 1: script.erase(at, below(40)); break;
                case 2: script.insert(at, pieces[below(std::size(pieces))]); break;
                case 3: script.insert(at, script.substr(below(script.size()), below(200))); break;
                case 4: script.replace(at, std::min<size_t>(1, script.size() - at), std::to_string(int(random()))); break;
                default: script.insert(at, times(pieces[below(std::size(pieces))], below(30)));
            }
            if (script.empty()) script = "[";
        }
        std::vector<u8> broken = font;
        for (size_t n = below(20); n; --n) broken[below(3) ? below(2000) : below(broken.size())] = u8(random());
        if (!below(8)) broken.resize(below(broken.size()));
        try {
            const size_t cut = below(4) ? script.size() : script.find("[Events]");
            StyledTrack t(script.substr(0, cut), {{"broken.ttf", broken.data(), broken.size()}}, {u32(below(3000)), u32(below(3000)), !below(2)});
            for (size_t at = cut; at < script.size() && at != script.npos;) {
                const size_t next = std::min(script.find('\n', at), script.size());
                t.add(script.substr(at, next - at), i64(below(5000)) * kMs, i64(below(5000)) * kMs);
                at = next + 1;
            }
            Painting p;
            for (int i = 0; i < 6; ++i) {
                const double w = double(1 + below(3000)), h = double(1 + below(2000));
                const Canvas c = below(2) ? plain(u32(w), u32(h)) : Canvas{u32(w), u32(h), double(below(4000)) - 3000, double(below(4000)) - 3000, double(below(6000)), double(below(6000))};
                const double begun = worked_ms();
                painting_limits = below(3) ? PaintingLimits{} : PaintingLimits{i64(below(20)) * kMs, i64(below(2 << 20))};
                t.paint(i64(below(6000)) * kMs, c, {u32(250 + below(3750)), u32(below(900))}, p);
                slowest = std::max(slowest, worked_ms() - begun);
                painted += p.width > 0;
                if (p.pixels.size() != size_t(p.width) * p.height * 4 || p.x < 0 || p.y < 0 || p.x + i64(p.width) > i64(c.width) || p.y + i64(p.height) > i64(c.height)) {
                    if (p.width) expect(false, "seed %u, run %u: a painting beyond its canvas", seed, runs);
                }
            }
            t.lines();
        } catch (const Error&) {
            ++refused;
        }
        ++runs;
    }
    painting_limits = {};
    expect(true, "%u damaged scripts, %u paintings, %u refused, slowest call %.0f ms of processor time", runs, painted, refused, slowest);
}

/* ---- Speed ---- */

/* As in the opening of a series: every syllable in four layers that glow, grow and move. */
std::string heavy_karaoke() {
    std::string out = header(1920, 1080);
    const std::string syllables[] = {"き", "み", "と", "み", "た", "ほ", "し", "ぞ", "ら", "の", "し", "た", "で", "う", "た", "を", "う", "た", "お", "う"};
    for (int row = 0; row < 2; ++row)
        for (int i = 0; i < 20; ++i) {
            const int x = 100 + i * 86, y = row ? 1000 : 120, on = 300 + i * 220;
            const std::string at = "\\pos(" + std::to_string(x) + "," + std::to_string(y) + ")", s = std::to_string(on), e = std::to_string(on + 400);
            out += line(0, 6000, "Default", "{\\an5" + at + "\\fs80\\bord8\\blur12\\3c&HFF8000&\\1a&HFF&\\fad(300,300)\\t(" + s + "," + e + ",\\bord14\\blur20)}" + syllables[i], 0);
            out += line(0, 6000, "Default", "{\\an5" + at + "\\fs80\\bord4\\blur3\\3c&H000000&\\fad(300,300)\\t(" + s + "," + e + ",\\fscx140\\fscy140)}" + syllables[i], 1);
            out += line(0, 6000, "Default", "{\\an5" + at + "\\fs80\\bord0\\shad0\\fad(300,300)\\t(" + s + "," + e + ",\\fscx140\\fscy140\\frz20\\1c&H00FFFF&)}" + syllables[i], 2);
            out += line(on, on + 900, "Default", "{\\an5\\move(" + std::to_string(x) + "," + std::to_string(y) + "," + std::to_string(x + 60) + "," + std::to_string(y - 60) + ")\\fs40\\bord0\\blur4\\fad(0,600)\\p1}m 20 0 l 25 15 40 20 25 25 20 40 15 25 0 20 15 15", 3);
        }
    return out;
}

void check_speed() {
    std::printf("milliseconds per call\n");
    std::string talk = header();
    for (int i = 0; i < 60; ++i) talk += line(i * 100, i * 100 + 100, i % 2 ? "Default" : "Box", "ふつうの会話の" + std::to_string(i) + "行めです、\\Nいつも二行ぐらいあります。");
    const std::string still = header() + line(0, 6000, "Default", "ふつうの会話です、\\Nいつも二行ぐらいあります。"), faded = header() + line(0, 6000, "Default", "{\\fad(200,200)}ふつうの会話です、\\Nいつも二行ぐらいあります。");
    struct Kind {
        const char* name;
        std::string script;
        double limit;
        i64 step;
    };
    const Kind kinds[] = {{"a new line in every call", talk, 12, 100 * kMs}, {"a line that stands", still, .01, kSecond / 60}, {"a line with fades that stands", faded, 1, kSecond / 60}, {"heavy karaoke", heavy_karaoke(), 60, kSecond / 24}};
    for (const Kind& k : kinds)
        for (const u32 height : {1440u, 2160u}) {
            StyledTrack t(k.script, {}, {1920, 1080, true});
            const Canvas canvas = plain(height * 16 / 9, height);
            Painting p;
            i64 begun = now_ns();
            t.paint(300 * kMs, canvas, {}, p);
            const double first = ms_since(begun);
            std::vector<double> took;
            size_t bytes = 0;
            for (int round = 0; round < 2; ++round)
                for (i64 ns = 300 * kMs + k.step; ns < 5700 * kMs; ns += k.step) {
                    begun = now_ns();
                    const bool changed = t.paint(ns, canvas, {}, p);
                    took.push_back(ms_since(begun));
                    bytes += changed ? p.pixels.size() : 0;
                }
            if (k.limit > 20 && height == 1440) t.paint(2000 * kMs, canvas, {}, p), save(over(p, canvas.width, canvas.height, 40), "karaoke");
            std::sort(took.begin(), took.end());
            double sum = 0;
            for (const double d : took) sum += d;
            expect(sum / double(took.size()) < k.limit, "%-30s %ux%u  mean %.4f, median %.4f, 99 %% below %.3f, most %.2f; first call %.1f; %.1f MB a call", k.name, canvas.width, height, sum / double(took.size()), took[took.size() / 2],
                   took[took.size() * 99 / 100], took.back(), first, double(bytes) / double(took.size()) / 1e6);
        }
    /* Two lines of a disc, another one in every call. */
    PictureTrack t;
    Pgs disc;
    for (u32 i = 0; i < 50; ++i) {
        const Sprite s = words(1000 + i, 140);
        disc.show(t, i * kSecond, {{&s, 460 - i / 2, 900}});
    }
    for (const u32 height : {1440u, 2160u}) {
        const Canvas canvas = plain(height * 16 / 9, height);
        Painting p;
        std::vector<double> took;
        for (i64 i = 0; i < 100; ++i) {
            const i64 begun = now_ns();
            t.paint(i % 50 * kSecond, canvas, {}, p);
            took.push_back(ms_since(begun));
        }
        i64 begun = now_ns();
        for (int i = 0; i < 1000; ++i) t.paint(49 * kSecond + i, canvas, {}, p);
        const double still_ms = ms_since(begun) / 1000;
        std::sort(took.begin(), took.end());
        expect(took[50] < 30 && still_ms < .01, "%-30s %ux%u  median %.2f, most %.2f; unchanged %.5f", "a new subtitle picture", canvas.width, height, took[50], took.back(), still_ms);
    }
}

}  // namespace

int main(int argc, char** argv) {
    SetConsoleOutputCP(CP_UTF8);
    av_log_set_level(AV_LOG_ERROR);
    send_log_to(nullptr, [](void*, i32, const char* text) { said.push_back(text); });
    wchar_t exe[MAX_PATH] = {};
    GetModuleFileNameW(nullptr, exe, MAX_PATH);
    fs::path root = exe;
    while (root.has_relative_path() && !fs::exists(root / "core" / "src")) root = root.parent_path();
    folder = root / "build" / "paint-work" / "pictures";
    fs::create_directories(folder);

    const std::vector<std::string> wanted(argv + 1, argv + argc);
    const auto asked = [&](const char* part) { return wanted.empty() || std::find(wanted.begin(), wanted.end(), part) != wanted.end(); };
    try {
        if (!wanted.empty() && wanted[0] == "fuzz") {
            SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
            fuzz(wanted.size() > 1 ? std::stod(wanted[1]) : 10, wanted.size() > 2 ? u32(std::stoul(wanted[2])) : 1);
        } else {
            if (asked("ass")) check_ass();
            if (asked("view")) check_view();
            if (asked("tracks")) check_tracks();
            if (asked("pictures")) check_pictures();
            if (asked("hostile")) check_hostile(), fuzz(5, 1);
            if (asked("speed")) check_speed();
        }
    } catch (const std::exception& e) {
        expect(false, "%s", e.what());
    }
    std::printf("%d checks, %d failed\n", checks, failures);
    return failures ? 1 : 0;
}
