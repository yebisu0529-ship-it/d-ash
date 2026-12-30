// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Runs the processing chain without a window and prints how long the GPU works on each step.

     koma_bench <file> [--card N] [--smooth 0..3] [--upscale 0..3] [--hz 120] [--size WxH] [--seconds S]
                [--start S] [--priority 0|1] [--dump out.rgba]
*/
#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>

#include "media.h"
#include "vfx.h"

extern "C" {
#include <libavcodec/packet.h>
}

using namespace koma;

namespace {

struct Args {
    std::string file, dump;
    int card = -1;
    u32 smooth = 2, upscale = 1, width = 2560, height = 1440;
    double hz = 120.0, seconds = 4.0, start = 0.0;
    bool priority = true;
};

struct Tally {
    std::vector<float> ms;
    void add(float x) { ms.push_back(x); }
    void print(const char* name) {
        if (ms.empty()) return;
        std::sort(ms.begin(), ms.end());
        double sum = 0;
        for (float x : ms) sum += x;
        std::printf("  %-10s n %5zu  mean %6.3f  p50 %6.3f  p99 %6.3f  max %6.3f ms\n", name, ms.size(), sum / double(ms.size()),
                    ms[ms.size() / 2], ms[ms.size() * 99 / 100], ms.back());
    }
};

void print_line(void*, i32 level, const char* line) { std::printf("[%d] %s\n", level, line); }

int run(const Args& a) {
    send_log_to(nullptr, print_line);
    const i64 t0 = now_ns();
    KOMA_CUDA(cuInit(0));
    const auto loads = card_loads();
    int pick = a.card;
    for (const auto& l : loads) {
        std::printf("card %d %s: busy %.0f %%, free %.1f GB\n", l.ordinal, l.name.c_str(), l.busy * 100, double(l.free_bytes) / 1e9);
        if (a.card < 0 && (pick < 0 || l.busy < loads[size_t(pick)].busy)) pick = l.ordinal;
    }
    if (a.priority) std::printf("GPU priority: %s\n", raise_gpu_priority(UINT64_MAX));
    Card card(pick);
    const Card::Use use(card);
    const i64 t1 = now_ns();
    Media media({a.file}, [] { return false; });
    Stream work(card), convert(card);
    VideoDecoder decoder(media, card, convert);
    const i64 t2 = now_ns();
    char path[MAX_PATH];
    GetModuleFileNameA(nullptr, path, MAX_PATH);
    VfxLibrary vfx(std::string(path).substr(0, std::string(path).find_last_of("\\/")) + "\\..\\..\\dist\\nvidia");
    const MediaInfo& info = media.info();
    std::printf("%ux%u %.3f fps %s %s, %.1f s, card ready %.0f ms, file open %.0f ms\n", info.width, info.height, info.fps.value(),
                info.codec.c_str(), info.color.c_str(), double(info.duration_ns) / 1e9, double(t1 - t0) / 1e6, double(t2 - t1) / 1e6);

    const double k = std::min(double(a.width) / info.shape.width, double(a.height) / info.shape.height);
    const u32 out_w = u32(std::lround(info.shape.width * k)), out_h = u32(std::lround(info.shape.height * k));
    Image first(info.width, info.height), second(info.width, info.height), between(info.width, info.height), shown(out_w, out_h);
    std::unique_ptr<FrameGeneration> fg;
    std::unique_ptr<SuperResolution> sr;
    i64 t = now_ns();
    if (a.smooth) fg = std::make_unique<FrameGeneration>(vfx, card, work);
    const i64 t_fg = now_ns() - t;
    t = now_ns();
    const bool enlarge = out_w >= info.width && out_h >= info.height && (out_w > info.width || out_h > info.height);
    if (a.upscale && enlarge) sr = std::make_unique<SuperResolution>(vfx, card, work);
    std::printf("shown at %ux%u, load: smooth %.0f ms, upscale %.0f ms\n", out_w, out_h, double(t_fg) / 1e6, double(now_ns() - t) / 1e6);

    if (a.start > 0) media.seek(i64(a.start * 1e9));
    Tally decode, conversion, smooth, upscale, whole;
    GpuSpan s_smooth, s_up, s_conv;
    bool draining = false;
    auto next = [&](Image& into) -> std::optional<DecodedPicture> {
        const i64 begin = now_ns();
        for (;;) {
            if (decoder.next()) {
                const std::optional<DecodedPicture> p = decoder.picture();
                if (p->pts_ns < i64(a.start * 1e9)) continue;
                decode.add(float(double(now_ns() - begin) / 1e6));
                s_conv.begin(convert);
                card.yuv_to_rgba(p->view, into, p->color, convert);
                s_conv.end(convert);
                convert.wait();
                conversion.add(s_conv.take_ms());
                return p;
            }
            if (draining) return std::nullopt;
            AVPacket* packet = media.read();
            if (!packet) draining = true;
            if (!packet || packet->stream_index == media.video_stream()) decoder.send(packet);
            av_packet_free(&packet);
        }
    };

    auto p0 = next(first), p1 = next(second);
    if (!p0 || !p1) fail("no pictures");
    const i64 begin = now_ns(), origin = p0->pts_ns;
    const double step = a.smooth ? 1e9 / a.hz : 1e9 / info.fps.value();
    int count = 0;
    double covered = 0;
    for (; now_ns() - begin < i64(a.seconds * 1e9); ++count) {
        const i64 due = origin + i64(count * step + 0.5);
        bool more = true;
        while (more && due >= p1->pts_ns) {
            std::swap(first, second);
            p0 = p1;
            p1 = next(second);
            more = p1.has_value();
        }
        if (!more) break;
        covered = double(due - origin) / 1e9;
        const i64 a0 = now_ns();
        const Image* source = &first;
        const float at = float(double(due - p0->pts_ns) / double(p1->pts_ns - p0->pts_ns));
        if (fg && at > 0.02f && at < 0.98f) {
            s_smooth.begin(work);
            fg->run(first, second, at, between, Smooth(a.smooth));
            s_smooth.end(work);
            source = &between;
        } else if (at >= 0.98f) {
            source = &second;
        }
        s_up.begin(work);
        if (sr)
            sr->run(*source, shown, Upscale(a.upscale));
        else
            card.resize(*source, shown, work);
        s_up.end(work);
        work.wait();
        if (const float ms = s_smooth.take_ms(); ms > 0) smooth.add(ms);
        upscale.add(s_up.take_ms());
        whole.add(float(double(now_ns() - a0) / 1e6));
    }
    const double wall = double(now_ns() - begin) / 1e9;
    std::printf("%d pictures for %.2f s of video in %.2f s: %.1f times real time, decoding on the %s\n", count, covered, wall, covered / wall,
                decoder.on_gpu() ? "GPU" : "CPU");
    decode.print("decode");
    conversion.print("to RGB");
    smooth.print("smooth");
    upscale.print(sr ? "upscale" : "resize");
    whole.print("whole");
    if (!a.dump.empty()) {
        std::vector<char> px(size_t(shown.width) * shown.height * 4);
        CUDA_MEMCPY2D c{};
        c.srcMemoryType = CU_MEMORYTYPE_DEVICE;
        c.srcDevice = shown.data;
        c.srcPitch = shown.pitch;
        c.dstMemoryType = CU_MEMORYTYPE_HOST;
        c.dstHost = px.data();
        c.dstPitch = size_t(shown.width) * 4;
        c.WidthInBytes = size_t(shown.width) * 4;
        c.Height = shown.height;
        KOMA_CUDA(cuMemcpy2D(&c));
        std::ofstream(widen(a.dump), std::ios::binary).write(px.data(), std::streamsize(px.size()));
        std::printf("dumped %ux%u\n", shown.width, shown.height);
    }
    return 0;
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    SetConsoleOutputCP(CP_UTF8);
    Args a;
    for (int i = 1; i < argc; ++i) {
        const std::string key = narrow(argv[i]);
        const auto value = [&] { return ++i < argc ? narrow(argv[i]) : std::string("0"); };
        if (key == "--card") a.card = std::stoi(value());
        else if (key == "--smooth") a.smooth = u32(std::stoi(value()));
        else if (key == "--upscale") a.upscale = u32(std::stoi(value()));
        else if (key == "--hz") a.hz = std::stod(value());
        else if (key == "--seconds") a.seconds = std::stod(value());
        else if (key == "--start") a.start = std::stod(value());
        else if (key == "--priority") a.priority = value() != "0";
        else if (key == "--dump") a.dump = value();
        else if (key == "--size") std::sscanf(value().c_str(), "%ux%u", &a.width, &a.height);
        else a.file = key;
    }
    try {
        return run(a);
    } catch (const std::exception& e) {
        std::printf("failed: %s\n", e.what());
        return 1;
    }
}
