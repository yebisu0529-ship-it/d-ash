// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Plays a file in a window that never takes the focus, with a simulated sound device, and reports how the
   pictures reached the monitor.

     koma_play <file> [--monitor N] [--size WxH | --full | --size WxH --away] [--seconds S] [--start S] [--smooth 0..3]
               [--upscale 0..3] [--gpu 0..2] [--hz N] [--compare 0..2] [--silent] [--drift PPM]
               [--jitter MS] [--neural 0..1000] [--seeks N] [--pause] [--loop] [--shot out.png] [--runtime DIR]
               [--view ZOOM:X:Y:TURN:MIRROR:FIT] [--subtitles FILE] [--swap S]

   With --swap it goes from full screen into a small window and back every so many seconds. */
#include "testkit.h"

using namespace koma;

using namespace koma::test;

int wmain(int argc, wchar_t** argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    SetConsoleOutputCP(CP_UTF8);
    std::string file, shot, runtime, subtitles;
    KomaView view{};
    u32 monitor = 1, w = 960, h = 540, smooth = 2, upscale = 1, gpu = 0, hz = 120, compare = 0, seeks = 0, neural = 0, slot = 0;
    double seconds = 8, start = 0, swap = 0;
    bool full = false, away = false, silent = false, pause = false, loop = false;
    FakeSound sound;
    for (int i = 1; i < argc; ++i) {
        const std::string key = narrow(argv[i]);
        const auto value = [&] { return ++i < argc ? narrow(argv[i]) : std::string("0"); };
        const auto number = [&] { return std::stod(value()); };
        if (key == "--monitor") monitor = u32(number());
        else if (key == "--size") std::sscanf(value().c_str(), "%ux%u", &w, &h);
        else if (key == "--full") full = true;
        else if (key == "--away") away = true;
        else if (key == "--seconds") seconds = number();
        else if (key == "--start") start = number();
        else if (key == "--smooth") smooth = u32(number());
        else if (key == "--upscale") upscale = u32(number());
        else if (key == "--gpu") gpu = u32(number());
        else if (key == "--hz") hz = u32(number());
        else if (key == "--compare") compare = u32(number());
        else if (key == "--neural") neural = u32(number());
        else if (key == "--slot") slot = u32(number());
        else if (key == "--silent") silent = true;
        else if (key == "--pause") pause = true;
        else if (key == "--loop") loop = true;
        else if (key == "--drift") sound.drift = number();
        else if (key == "--jitter") sound.jitter_ms = number();
        else if (key == "--seeks") seeks = u32(number());
        else if (key == "--shot") shot = value();
        else if (key == "--runtime") runtime = value();
        else if (key == "--subtitles") subtitles = value();
        else if (key == "--swap") swap = number();
        else if (key == "--view") std::sscanf(value().c_str(), "%u:%d:%d:%u:%u:%u", &view.zoom, &view.off_x, &view.off_y, &view.turn, &view.mirror, &view.fit);
        else file = key;
    }
    const HWND window = open_window(monitor, w, h, full, slot, away);
    const KomaHost host = make_host(window, silent ? nullptr : &sound, runtime.empty() ? nullptr : runtime.c_str());
    const KomaApi* api = koma_get_api(KOMA_ABI_VERSION);
    const i64 t0 = now_ns();
    KomaCore* core = api->create(&host);
    if (!core) return 1;
    std::printf("core ready after %.0f ms\n", double(now_ns() - t0) / 1e6);
    api->set_option(core, KOMA_OPT_SMOOTH, smooth);
    api->set_option(core, KOMA_OPT_UPSCALE, upscale);
    api->set_option(core, KOMA_OPT_SMOOTH_MAX_HZ, hz);
    api->set_option(core, KOMA_OPT_COMPARE, compare);
    api->set_option(core, KOMA_OPT_GPU, gpu);
    api->set_option(core, KOMA_OPT_NEURAL, neural);
    api->set_option(core, KOMA_OPT_LOOP, loop);
    api->set_view(core, &view);
    const i64 t1 = now_ns();
    const KomaSource source{file.c_str(), nullptr, nullptr, i64(start * 1e9), pause};
    api->open(core, &source);

    KomaSnapshot s{};
    while (api->snapshot(core, &s), s.flips == 0 && s.state != KOMA_FAILED && now_ns() - t1 < 15 * kSecond) pump(0.002);
    std::printf("first picture after %.0f ms, state %d %s\n", double(now_ns() - t1) / 1e6, s.state, s.error);
    if (s.state == KOMA_FAILED) return 1;
    if (!subtitles.empty()) {
        const int id = api->add_tracks(core, KOMA_TRACK_SUBTITLE, subtitles.c_str());
        std::printf("subtitles: track %d\n", id);
        api->select_track(core, KOMA_TRACK_SUBTITLE, id);
    }

    /* Effects load in the background; measure once the requested ones run. */
    const i64 t2 = now_ns();
    const auto loading = [&] {
        api->snapshot(core, &s);
        return s.smooth_stage == KOMA_STAGE_LOADING || s.upscale_stage == KOMA_STAGE_LOADING || s.neural_stage == KOMA_STAGE_LOADING;
    };
    pump(0.3);
    while (loading() && now_ns() - t2 < 15 * kSecond) pump(0.05);
    std::printf("effects settled after %.0f ms\n", double(now_ns() - t2) / 1e6);
    if (!pause) pump(1.0);

    KomaSnapshot a{};
    api->snapshot(core, &a);
    const double cpu0 = cpu_seconds();
    const i64 begin = now_ns();
    double worst = 0, sum = 0;
    int samples = 0;
    u32 lowest = 1000;
    int swaps = 0;
    const auto change_size = [&] {
        const RECT m = monitors[std::min<size_t>(monitor, monitors.size() - 1)];
        const bool small = ++swaps % 2;
        const int across = small ? 960 : m.right - m.left, down = small ? 540 : m.bottom - m.top;
        SetWindowPos(window, nullptr, small ? m.right - across - 12 : m.left, small ? m.bottom - down - 72 : m.top, across, down, SWP_NOZORDER | SWP_NOACTIVATE);
        api->resize(core, u32(across), u32(down));
    };
    for (u32 k = 0; k <= seeks; ++k) {
        const i64 end = begin + i64(seconds * 1e9 * (k + 1) / (seeks + 1));
        while (now_ns() < end) {
            pump(0.02);
            if (swap > 0 && double(now_ns() - begin) / 1e9 > swap * (swaps + 1)) change_size();
            api->snapshot(core, &s);
            if (s.state == KOMA_ENDED) break;
            const double e = double(s.av_error_ns) / 1e6;
            worst = std::max(worst, std::abs(e));
            sum += std::abs(e);
            ++samples;
            lowest = std::min(lowest, s.ready_frames);
        }
        if (k < seeks) {
            const i64 target = s.duration_ns * i64(k * 7 % 10) / 10, ts = now_ns();
            const u64 flips = s.flips;
            api->seek(core, target);
            while (api->snapshot(core, &s), s.flips == flips && now_ns() - ts < 5 * kSecond) pump(0.001);
            std::printf("seek to %.1f s: picture after %.0f ms\n", double(target) / 1e9, double(now_ns() - ts) / 1e6);
            worst = sum = 0;
            samples = 0;
        }
    }
    const double wall = double(now_ns() - begin) / 1e9;
    api->snapshot(core, &s);
    std::printf("%.3f fps %ux%u -> %.3f Hz on a %.3f Hz monitor, hold %u, picture %ux%u, level %u\n", s.source_mhz / 1000.0, s.video_width,
                s.video_height, s.output_mhz / 1000.0, s.refresh_mhz / 1000.0, s.hold_vsyncs, s.shown_width, s.shown_height, s.smooth_level);
    std::printf("work on %s, monitor on %s\n", s.work_gpu, s.display_gpu);
    std::printf("in %.1f s: %llu flips (%.2f per second), %llu late, %llu skipped, queue at least %u of %u\n", wall, s.flips - a.flips,
                double(s.flips - a.flips) / wall, s.late_flips - a.late_flips, s.skipped_frames - a.skipped_frames, lowest, s.ready_capacity);
    std::printf("picture against sound: mean %.2f ms, worst %.2f ms\n", samples ? sum / samples : 0.0, worst);
    std::printf("per picture: decode %.2f, DLSS 5 %.2f, smooth %.2f, upscale %.2f, output %.2f ms; GPU share %.0f %%, CPU %.1f %% of one core\n",
                s.ms_decode, s.ms_neural, s.ms_smooth, s.ms_upscale, s.ms_output, s.gpu_budget * 100, (cpu_seconds() - cpu0) / wall * 100);
    if (!shot.empty()) std::printf("picture saved: %d\n", api->save_png(core, shot.c_str()));
    std::printf("sound: started %d, paused %d, from %.3f to %.3f s, now at %.3f s\n", sound.started, sound.paused, double(sound.first_pts) / 1e9,
                double(sound.last_pts) / 1e9, double(sound.first_pts + sound.position(now_ns())) / 1e9);
    const i64 t3 = now_ns();
    api->destroy(core);
    std::printf("closed in %.0f ms\n", double(now_ns() - t3) / 1e6);
    return 0;
}
