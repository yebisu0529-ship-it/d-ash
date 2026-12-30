// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Drives the core like a viewer would and checks what it does. Small windows, no focus, no sound.

     koma_check <group> <slot> <runtime dir> <files...>
     groups: formats, seek, sync, edges, odd (a folder instead of files), storm, leak, soak

   Exit code 1 when a check failed. tools/check.sh runs all groups side by side. */
#include <random>
#include <string>

#include "checkkit.h"

#include <psapi.h>

using namespace koma;
using namespace koma::test;

namespace {


void formats(Bench& b, const std::vector<std::string>& files) {
    for (const std::string& f : files) {
        const i64 t = now_ns();
        const bool opened = b.open(f, 0, false);
        const double first = double(now_ns() - t) / 1e6;
        CHECK(opened, "%s opens, first picture after %.0f ms", name_of(f).c_str(), first);
        if (!opened) continue;
        b.wait(12.0, [](const KomaSnapshot& s) { return s.smooth_stage != KOMA_STAGE_LOADING && s.upscale_stage != KOMA_STAGE_LOADING; });
        b.api->seek(b.core, 0);    /* the first loading can take longer than a short film */
        b.wait(3.0, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.position_ns > 0 && s.position_ns < kSecond; });
        pump(0.7);
        const KomaSnapshot a = b.now();
        const i64 begin = now_ns();
        pump(1.6);
        const KomaSnapshot z = b.now();
        const double wall = double(now_ns() - begin) / 1e9;
        const double moved = double(z.position_ns - a.position_ns) / 1e9, rate = double(z.flips - a.flips) / wall;
        CHECK(std::abs(moved - wall) < 0.06, "%s plays in real time: %.3f s in %.3f s", name_of(f).c_str(), moved, wall);
        CHECK(std::abs(rate - z.output_mhz / 1000.0) < z.output_mhz / 1000.0 * 0.04, "%s sends %.1f of %.1f pictures per second", name_of(f).c_str(),
              rate, z.output_mhz / 1000.0);
        CHECK(std::abs(double(z.av_error_ns)) < 25e6, "%s picture against sound %.1f ms", name_of(f).c_str(), double(z.av_error_ns) / 1e6);
    }
}

void seeking(Bench& b, const std::vector<std::string>& files) {
    std::mt19937 random(7);
    for (const std::string& f : files) {
        if (!b.open(f, 0, true)) {
            CHECK(false, "%s opens", name_of(f).c_str());
            continue;
        }
        const KomaSnapshot s = b.now();
        const i64 frame = 1'000'000'000'000 / s.source_mhz;
        double slowest = 0, total = 0;
        int wrong = 0;
        for (int i = 0; i < 6; ++i) {
            const i64 target = i64(random() % 900) * (s.duration_ns / 1000);
            const i64 t = now_ns(), got = b.seek(target);
            const double ms = double(now_ns() - t) / 1e6;
            slowest = std::max(slowest, ms);
            total += ms;
            /* The place is known without a picture, but the picture that follows tells which one is on screen. */
            const i64 after = b.step(1);
            if (std::abs(got - target) > kMs / 2 || after < target - 2 * kMs || after > target + frame + 2 * kMs) {
                ++wrong;
                std::printf("        wanted %.4f, got %.4f s, then %.4f s\n", double(target) / 1e9, double(got) / 1e9, double(after) / 1e9);
            }
        }
        CHECK(wrong == 0, "%s: 6 jumps land on the right picture, mean %.0f ms, slowest %.0f ms", name_of(f).c_str(), total / 6, slowest);
        /* A jump ends in the middle of a picture, a step at the beginning of one. */
        const i64 from = b.seek(s.duration_ns / 2 + frame / 3);
        const double sound_there = b.sound_ms();
        const i64 one = b.step(1);
        const double sound_forward = b.sound_ms();
        i64 at = one;
        bool even = one > from && one - from <= frame + 2 * kMs;
        for (int i = 0; i < 4; ++i) {
            const i64 next = b.step(1);
            even &= std::abs(next - at - frame) < 3 * kMs;
            at = next;
        }
        CHECK(even, "%s: single steps forward move one picture each", name_of(f).c_str());
        for (int i = 0; i < 4; ++i) at = b.step(-1);
        const double sound_back = b.sound_ms();
        CHECK(std::abs(sound_there) < 2 && std::abs(sound_forward) < 2 && std::abs(sound_back) < 2,
              "%s: the sound starts with the picture, %.2f ms after a jump, %.2f and %.2f ms after a step forward and back", name_of(f).c_str(), sound_there,
              sound_forward, sound_back);
        CHECK(std::abs(at - one) < 2 * kMs, "%s: as many steps back return to the same picture (%.4f, %.4f s)", name_of(f).c_str(), double(at) / 1e9,
              double(one) / 1e9);
        const auto many = [&](int way, bool disturbed) {
            for (int i = 0; i < 5; ++i) {
                b.api->step(b.core, way);
                if (disturbed) b.api->set_option(b.core, KOMA_OPT_UPSCALE, u32(i % 2));
                if (disturbed && i == 3) b.api->set_range(b.core, 0, s.duration_ns - 1);
            }
            if (disturbed) {
                b.api->set_option(b.core, KOMA_OPT_UPSCALE, 1);
                b.api->set_range(b.core, -1, -1);
            }
            b.wait(8.0, [&](const KomaSnapshot& n) { return std::abs(n.position_ns - one - (way > 0 ? 5 : 0) * frame) < 3 * kMs; });
            pump(0.15);
            return double(b.now().position_ns - one) / double(frame);
        };
        for (const bool disturbed : {false, true}) {
            const double there = many(1, disturbed), back = many(-1, disturbed);
            CHECK(std::abs(there - 5) < 0.1 && std::abs(back) < 0.1, "%s: 5 hurried steps move 5 pictures, %.2f, and back, %.2f%s", name_of(f).c_str(),
                  there, back, disturbed ? ", with settings that change in between" : "");
        }
        b.api->seek(b.core, s.duration_ns / 3);
        for (const u32 quality : {0u, 1u}) b.api->set_option(b.core, KOMA_OPT_UPSCALE, quality);
        b.wait(8.0, [&](const KomaSnapshot& n) { return std::abs(n.position_ns - s.duration_ns / 3) < 2 * kMs; });
        pump(0.6);
        CHECK(std::abs(b.now().position_ns - s.duration_ns / 3) < 2 * kMs, "%s: a setting that changes after a jump does not undo it (%.3f s)",
              name_of(f).c_str(), double(b.now().position_ns) / 1e9);
    }
}

void edges(Bench& b, const std::vector<std::string>& files) {
    CHECK(!b.open("Z:/no/such/file.mp4", 0, false) && b.now().error[0], "a missing file is refused: %s", b.now().error);
    CHECK(!b.open(files.at(0) + "/../../../core/build.py", 0, false) && b.now().error[0], "a text file is refused: %s", b.now().error);
    const std::string f = files.at(0);
    CHECK(b.open(f, 0, false), "a good file opens after that");
    const double length = double(b.now().duration_ns) / 1e9;
    CHECK(b.open(f, length - 1.2, false), "opens near the end");
    CHECK(b.wait(4.0, [](const KomaSnapshot& s) { return s.state == KOMA_ENDED; }), "reaches the end, at %.3f of %.3f s",
          double(b.now().position_ns) / 1e9, length);
    b.api->set_paused(b.core, 0);
    CHECK(b.wait(3.0, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.position_ns > 0 && s.position_ns < kSecond; }),
          "play after the end starts over");
    b.api->set_option(b.core, KOMA_OPT_LOOP, 1);
    b.api->seek(b.core, i64((length - 1.0) * 1e9));
    pump(0.6);
    CHECK(b.wait(4.0, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.position_ns > 0 && s.position_ns < kSecond; }), "repeat jumps to the start");
    b.api->set_option(b.core, KOMA_OPT_LOOP, 0);

    b.api->set_paused(b.core, 1);
    pump(0.3);
    const i64 still = b.now().position_ns;
    pump(0.5);
    CHECK(b.now().position_ns == still, "pause holds the picture");
    b.api->set_paused(b.core, 0);
    CHECK(b.wait(2.0, [&](const KomaSnapshot& s) { return s.position_ns > still + kSecond / 2; }), "play goes on after a pause");

    for (const u32 speed : {2000u, 500u, 1000u}) {
        b.api->set_option(b.core, KOMA_OPT_SPEED, speed);
        b.api->seek(b.core, kSecond / 2);
        pump(0.9);
        const i64 a = b.now().position_ns, t = now_ns();
        pump(1.0);
        const double ratio = double(b.now().position_ns - a) / double(now_ns() - t);
        CHECK(std::abs(ratio - speed / 1000.0) < 0.06 * speed / 1000.0, "speed %.1f runs at %.3f", speed / 1000.0, ratio);
    }

    /* The player works a second ahead; a changed setting must not wait for that. */
    b.api->seek(b.core, 0);
    pump(2.4);
    for (const u32 level : {0u, 2u, 1u}) {
        const i64 t = now_ns();
        b.api->set_option(b.core, KOMA_OPT_SMOOTH, level);
        const bool seen = b.wait(1.5, [&](const KomaSnapshot& s) { return s.smooth_level == level; });
        const double ms = double(now_ns() - t) / 1e6;
        CHECK(seen && ms < 600, "smooth %u shows after %.0f ms", level, ms);
        pump(0.5);
    }
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 2);

    const std::string png = f + ".png";
    CHECK(b.api->save_png(b.core, png.c_str()), "the picture can be saved");
    WIN32_FILE_ATTRIBUTE_DATA info{};
    GetFileAttributesExW(widen(png).c_str(), GetFileExInfoStandard, &info);
    CHECK(info.nFileSizeLow > 10'000, "the PNG has %lu bytes", info.nFileSizeLow);
    std::vector<uint8_t> pixels(320 * 320 * 4);
    uint32_t w = 0, h = 0;
    const i64 t = now_ns();
    const uint32_t bytes = b.api->thumbnail(b.core, 3 * kSecond, 240, pixels.data(), uint32_t(pixels.size()), &w, &h);
    u64 light = 0;
    for (uint32_t i = 0; i < bytes; ++i) light += pixels[i];
    CHECK(bytes == w * h * 4 && w == 240 && light > bytes * 64ull, "preview %ux%u in %.0f ms", w, h, double(now_ns() - t) / 1e6);
    CHECK(b.api->tracks(b.core, KOMA_TRACK_AUDIO, nullptr, 0) == 1, "the sound track is listed");
    b.api->close(b.core);
    CHECK(b.wait(2.0, [](const KomaSnapshot& s) { return s.state == KOMA_EMPTY; }), "close empties the player");

    /* A picture of this size is impossible, so nothing can be shown any more. That must not go on as sound without a picture. */
    b.open(f, 0, false);
    pump(0.3);
    b.api->resize(b.core, 20'000, 100);
    CHECK(b.wait(4.0, [](const KomaSnapshot& s) { return s.state == KOMA_FAILED; }) && b.now().error[0], "a lost monitor ends the film: %s", b.now().error);
    CHECK(b.sound.paused, "and its sound");
    CHECK(!b.open(f, 0, false), "after that no film opens any more");
}

/* Picture and sound have to be together from the first moment on, not only once everything has settled. */
void sync(Bench& b, const std::vector<std::string>& files) {
    const auto watch = [&](const char* what, double limit_ms) {
        const i64 begin = now_ns();
        double worst = 0, at = 0, total = 0;
        int n = 0;
        i64 last = -1;
        b.wait(2.0, [&](const KomaSnapshot& s) {
            if (s.state != KOMA_PLAYING || s.position_ns == last) return false;
            const double e = std::abs(double(s.av_error_ns)) / 1e6;
            if (last >= 0) {
                total += e;
                ++n;
                if (e > worst) worst = e, at = double(now_ns() - begin) / 1e9;
            }
            last = s.position_ns;
            return false;
        });
        CHECK(n > 20 && worst < limit_ms, "%s: picture against sound mean %.1f ms, worst %.1f ms after %.2f s", what, n ? total / n : 0.0, worst, at);
    };
    for (const std::string& f : files) {
        const std::string name = name_of(f);
        CHECK(b.open(f, 0, false), "%s opens", name.c_str());
        watch((name + " from the start").c_str(), 35);
        b.api->seek(b.core, 2 * kSecond);
        pump(0.05);
        watch((name + " after a jump").c_str(), 35);
        b.api->set_paused(b.core, 1);
        pump(0.7);
        b.api->set_paused(b.core, 0);
        watch((name + " after a pause").c_str(), 35);
    }
}

/* Files that do not behave. `folder` is where tools/make_media.sh has put them. */
void odd(Bench& b, const std::vector<std::string>& files) {
    const std::string folder = files.at(0) + "/";
    const auto ended = [](const KomaSnapshot& s) { return s.state == KOMA_ENDED || s.state == KOMA_FAILED; };

    /* A film whose sound goes on for two seconds after the last picture. */
    CHECK(b.open(folder + "tail.mp4", 0, false), "a film with a longer sound track opens");
    b.wait(8, [](const KomaSnapshot& s) { return s.position_ns > kSecond / 2; });
    i64 t = now_ns(), from = b.now().position_ns;
    b.wait(8, ended);
    double took = double(now_ns() - t) / 1e9, rest = 5 - double(from) / 1e9;
    CHECK(b.now().state == KOMA_ENDED && std::abs(took - rest) < 0.4, "and ends with the sound after another %.2f of %.2f s, at %.2f s", took, rest,
          double(b.now().position_ns) / 1e9);
    CHECK(b.open(folder + "tail.mp4", 3.5, false), "it opens behind the last picture and shows that one");
    b.wait(8, [](const KomaSnapshot& s) { return s.position_ns > 3600 * kMs; });
    t = now_ns(), from = b.now().position_ns;
    b.wait(8, ended);
    took = double(now_ns() - t) / 1e9, rest = 5 - double(from) / 1e9;
    CHECK(b.now().state == KOMA_ENDED && std::abs(took - rest) < 0.4, "and ends after the sound that is left there, %.2f of %.2f s", took, rest);
    b.open(folder + "tail.mp4", 3.3, false);
    b.wait(8, [](const KomaSnapshot& s) { return s.position_ns > 3900 * kMs; });
    b.api->set_paused(b.core, 1);
    pump(0.3);
    const double left = 5 - double(b.now().position_ns) / 1e9;
    t = now_ns();
    b.api->set_paused(b.core, 0);
    b.wait(4, ended);
    took = double(now_ns() - t) / 1e9;
    CHECK(took > left - 0.15 && took < left + 0.6, "a pause there leaves the rest of the sound, %.2f of %.2f s", took, left);

    /* Two seconds are missing in the middle of the sound. */
    CHECK(b.open(folder + "hole.mkv", 1.0, false), "a film with a hole in its sound opens");
    b.wait(3, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.position_ns > 1200 * kMs; });
    double worst = 0, step = 0;
    i64 before = b.now().position_ns;
    b.wait(3.8, [&](const KomaSnapshot& s) {
        worst = std::max(worst, std::abs(double(s.av_error_ns)) / 1e6);
        step = std::max(step, double(s.position_ns - before) / 1e6);
        before = s.position_ns;
        return false;
    });
    CHECK(worst < 60 && step < 250, "it plays on through the hole: at most %.1f ms off, longest step %.0f ms", worst, step);

    /* No sound for the first 62 seconds, and sound that nobody can decode. */
    for (const char* name : {"late.mkv", "unknown.mkv"}) {
        CHECK(b.open(folder + name, 0, false), "%s opens", name);
        b.wait(8, [](const KomaSnapshot& s) { return s.position_ns > 300 * kMs; });
        const i64 a = b.now().position_ns;
        t = now_ns();
        pump(1.2);
        const double moved = double(b.now().position_ns - a) / 1e9, wall = double(now_ns() - t) / 1e9;
        CHECK(b.now().state == KOMA_PLAYING && std::abs(moved - wall) < 0.08, "%s plays in real time: %.2f s in %.2f s", name, moved, wall);
    }

    /* Pictures at 0, 5.0, 5.04 and 5.125 s. */
    CHECK(b.open(folder + "slides.mkv", 0, true), "a film with long and uneven holds opens");
    CHECK(b.seek(4 * kSecond) == 4 * kSecond, "a jump into the middle of a picture stays there (%.3f s)", double(b.now().position_ns) / 1e9);
    b.api->set_paused(b.core, 0);
    b.wait(8, [](const KomaSnapshot& s) { return s.position_ns > 4100 * kMs; });
    t = now_ns(), from = b.now().position_ns;
    b.wait(8, ended);
    took = double(now_ns() - t) / 1e9, rest = 5.17 - double(from) / 1e9;
    CHECK(b.now().state == KOMA_ENDED && std::abs(took - rest) < 0.4, "and the film goes on from there, for %.2f of %.2f s", took, rest);
    b.open(folder + "slides.mkv", 2, true);
    std::vector<double> stops;
    for (const int way : {1, 1, 1, -1, -1}) stops.push_back(double(b.step(way)) / 1e9);
    CHECK(std::abs(stops[0] - 5.0) < 0.06 && std::abs(stops[1] - stops[0] - 0.042) < 0.01 && std::abs(stops[2] - stops[1] - 0.083) < 0.01 &&
              std::abs(stops[3] - stops[1]) < 0.002 && std::abs(stops[4] - stops[0]) < 0.002,
          "single steps go from picture to picture: %.3f %.3f %.3f, back %.3f %.3f", stops[0], stops[1], stops[2], stops[3], stops[4]);

    /* No length, no times. */
    CHECK(b.open(folder + "bare.h264", 0, false), "a bare stream opens");
    CHECK(b.wait(3, [](const KomaSnapshot& s) { return s.position_ns > kSecond; }), "and plays, at %.2f s", double(b.now().position_ns) / 1e9);

    CHECK(!b.open(folder + "hollow.mp4", 0, false) || (b.wait(3, ended) && b.now().state == KOMA_FAILED), "a file without any whole picture fails: %s", b.now().error);

    /* What the viewer asks for last counts, whatever is still going on. */
    b.begin(folder + "cut_off.mp4", 0, false);
    b.begin(folder + "vertical.mp4", 0, false);
    const u32 newest = b.now().file;
    b.wait(4, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.flips > 5; });
    const u32 file = b.now().file;
    CHECK(b.now().state == KOMA_PLAYING && file > newest - 1, "a good file right after a bad one plays, and the state is about call %u", file);
    b.begin(folder + "hevc10.mkv", 0, false);
    b.api->set_paused(b.core, 1);
    b.wait(4, [&](const KomaSnapshot& s) { return s.file == file + 1 && s.flips > 0; });
    pump(0.5);
    CHECK(b.now().state == KOMA_PAUSED && b.now().position_ns < 100 * kMs, "a pause while the file is opening holds");
    b.api->select_track(b.core, KOMA_TRACK_AUDIO, 77);
    pump(0.2);
    CHECK(b.now().state == KOMA_PAUSED, "a sound track that does not exist changes nothing");
}

double committed_mb() {
    PROCESS_MEMORY_COUNTERS_EX m{};
    GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&m), sizeof m);
    return double(m.PrivateUsage) / 1e6;
}

/* Opens every file over and over. The memory grows for a while, because the drivers keep what they have had, and then has
   to stay where it is. About a minute for two files; not one of the usual groups. */
void leak(Bench& b, const std::vector<std::string>& files) {
    b.api->set_option(b.core, KOMA_OPT_NEURAL, std::getenv("KOMA_NEURAL") ? 700 : 0);
    b.api->set_option(b.core, KOMA_OPT_GPU, 1);     /* a move to the other card would look like a leak of 500 MB */
    constexpr int kPart = 6;
    const int kRounds = std::max(48 / int(files.size()), 24);
    std::vector<double> memory;
    for (int round = 0; round < kRounds; ++round) {
        for (const std::string& f : files) {
            b.open(f, 0, false);
            pump(0.25);
            b.api->seek(b.core, 2 * kSecond);
            pump(0.15);
        }
        if (round == 0) b.wait(15, [](const KomaSnapshot& s) { return s.neural_stage != KOMA_STAGE_LOADING && s.upscale_stage != KOMA_STAGE_LOADING; });
        memory.push_back(committed_mb());
        std::printf("        round %2d: %.0f MB\n", round + 1, memory.back());
    }
    const auto least = [&](int from) { return *std::min_element(memory.begin() + from, memory.begin() + from + kPart); };
    const double each = (least(kRounds - kPart) - least(kRounds / 2 - kPart / 2)) / double(kRounds / 2 * files.size());
    CHECK(each < 1.0, "every opened file leaves %.2f MB behind", each);
}

void storm(Bench& b, const std::vector<std::string>& files) {
    std::mt19937 random(3);
    for (int i = 0; i < 8; ++i) {
        b.begin(files[random() % files.size()], 0, false);
        pump(0.02 + 0.03 * double(random() % 5));
    }
    CHECK(b.open(files.at(0), 0, false), "eight files opened in a hurry, the last one plays");
    b.wait(6.0, [](const KomaSnapshot& s) { return s.smooth_stage != KOMA_STAGE_LOADING; });
    for (int i = 0; i < 25; ++i) {
        b.api->seek(b.core, i64(random() % 5000) * kMs);
        pump(0.015);
    }
    CHECK(b.wait(3.0, [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.ready_frames > 2; }), "25 jumps in a row are survived");
    for (int i = 0; i < 24; ++i) {
        const u32 w = 320 + random() % 240, h = 180 + random() % 140;
        SetWindowPos(b.window, nullptr, 0, 0, int(w), int(h), SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER);
        b.api->resize(b.core, w, h);
        pump(0.03);
    }
    SetWindowPos(b.window, nullptr, 0, 0, 480, 270, SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER);
    b.api->resize(b.core, 480, 270);
    pump(0.6);
    CHECK(b.now().state == KOMA_PLAYING && b.now().shown_width == 480, "24 window sizes in a row are survived, picture %ux%u", b.now().shown_width,
          b.now().shown_height);
    const u32 options[][2] = {{KOMA_OPT_SMOOTH, 0}, {KOMA_OPT_COMPARE, 1}, {KOMA_OPT_SMOOTH, 3},   {KOMA_OPT_COMPARE_AT, 200}, {KOMA_OPT_UPSCALE, 0},
                              {KOMA_OPT_COMPARE, 2}, {KOMA_OPT_SMOOTH, 1}, {KOMA_OPT_COMPARE, 0}, {KOMA_OPT_UPSCALE, 2},      {KOMA_OPT_SMOOTH_MAX_HZ, 60},
                              {KOMA_OPT_SMOOTH, 2},  {KOMA_OPT_SMOOTH_MAX_HZ, 120}, {KOMA_OPT_UPSCALE, 1}};
    b.api->seek(b.core, 0);
    for (const auto& o : options) {
        b.api->set_option(b.core, o[0], o[1]);
        pump(0.12);
    }
    b.api->seek(b.core, 0);
    b.wait(6.0, [](const KomaSnapshot& s) { return s.smooth_stage != KOMA_STAGE_LOADING; });
    pump(1.2);
    const KomaSnapshot s = b.now();
    CHECK(s.state == KOMA_PLAYING && std::abs(double(s.av_error_ns)) < 25e6, "13 changed settings later it still plays, sound within %.1f ms",
          double(s.av_error_ns) / 1e6);
}

/* Does anything at any moment for a while. Every few seconds it asks for something simple and expects to get it.
   KOMA_SOAK is how many seconds, the slot of the window also decides what happens. */
void soak(Bench& b, const std::vector<std::string>& files, u32 seed) {
    const char* const wish = std::getenv("KOMA_SOAK");
    const i64 end = now_ns() + i64((wish ? std::atof(wish) : 40.0) * 1e9);
    std::mt19937 random(seed * 7919 + 17);
    const auto any = [&](u32 n) { return u32(random() % n); };
    const std::string folder = files.at(0).substr(0, files.at(0).find_last_of("\\/") + 1);
    int done = 0, asked = 0;
    u32 opened = 0;
    std::string last;
    double first = 0;
    while (now_ns() < end) {
        for (int i = 0; i < 24; ++i, ++done) {
            switch (any(20)) {
                case 0:
                    b.begin(files[any(u32(files.size()))], any(3) ? 0 : any(7000) / 1000.0, any(4) == 0);
                    ++opened;
                    break;
                case 1:
                case 2: b.api->seek(b.core, i64(any(9000)) * kMs); break;
                case 3: b.api->set_paused(b.core, int32_t(any(2))); break;
                case 4: b.api->step(b.core, any(2) ? 1 : -1); break;
                case 5: b.api->set_option(b.core, KOMA_OPT_SMOOTH, any(4)); break;
                case 6: b.api->set_option(b.core, KOMA_OPT_UPSCALE, any(4)); break;
                case 7: b.api->set_option(b.core, KOMA_OPT_COMPARE, any(3)); break;
                case 8: b.api->set_option(b.core, KOMA_OPT_NEURAL, any(3) ? 0 : 700); break;
                case 9: b.api->set_option(b.core, KOMA_OPT_SPEED, 500 + 250 * any(7)); break;
                case 10: {
                    const u32 w = 200 + any(400), h = 120 + any(260);
                    SetWindowPos(b.window, nullptr, 0, 0, int(w), int(h), SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER);
                    b.api->resize(b.core, w, h);
                    break;
                }
                case 11: b.api->select_track(b.core, 1 + int32_t(any(3)), any(3) ? int32_t(any(4)) : int32_t(1000 * (1 + any(3)))); break;
                case 12: {
                    const KomaView v{any(4), any(3) ? 0 : 1 + any(20), 1 + any(20), any(2) ? 0 : 100 + any(9000), int32_t(any(20'000)) - 10'000, int32_t(any(20'000)) - 10'000, any(4), any(4)};
                    b.api->set_view(b.core, &v);
                    break;
                }
                case 13: {
                    const KomaColors c{int32_t(any(2000)) - 1000, int32_t(any(2000)) - 1000, 0, int32_t(any(3600)) - 1800, 0};
                    b.api->set_colors(b.core, &c);
                    break;
                }
                case 14: b.api->set_range(b.core, any(3) ? i64(any(4000)) * kMs : -1, any(3) ? i64(any(6000)) * kMs : -1); break;
                case 15: b.api->skip_key(b.core, any(2) ? 1 : -1); break;
                case 16: b.api->add_tracks(b.core, any(2) ? KOMA_TRACK_AUDIO : KOMA_TRACK_SUBTITLE, (folder + (any(2) ? "clicks_between.wav" : "ja.srt")).c_str()); break;
                case 17: b.api->set_option(b.core, KOMA_OPT_SOUND_DELAY, any(1000) - 500); break;
                case 18: b.api->set_option(b.core, any(2) ? KOMA_OPT_SOUND_EVEN : KOMA_OPT_DEINTERLACE, any(2)); break;
                default:
                    if (any(5) == 0) b.api->close(b.core);
                    else {
                        std::vector<uint8_t> pixels(320 * 640 * 4);
                        uint32_t w = 0, h = 0;
                        b.api->thumbnail(b.core, i64(any(9000)) * kMs, 320, pixels.data(), uint32_t(pixels.size()), &w, &h);
                    }
            }
            pump(0.001 * any(90));
        }
        const KomaView usual{};
        const KomaColors none{};
        b.api->set_view(b.core, &usual);
        b.api->set_colors(b.core, &none);
        for (const auto& o : {std::pair{KOMA_OPT_SOUND_DELAY, 0u}, {KOMA_OPT_SOUND_EVEN, 0u}, {KOMA_OPT_DEINTERLACE, 1u}, {KOMA_OPT_SMOOTH, 2u}, {KOMA_OPT_UPSCALE, 1u}, {KOMA_OPT_COMPARE, 0u}, {KOMA_OPT_NEURAL, 0u}, {KOMA_OPT_SPEED, 1000u}, {KOMA_OPT_LOOP, 1u}})
            b.api->set_option(b.core, u32(o.first), o.second);
        /* A film with one picture in five seconds may stand still for as long. */
        do last = files[any(u32(files.size()))];
        while (last.find("slides") != std::string::npos);
        b.begin(last, 0, false);
        ++opened;
        ++asked;
        const i64 t = now_ns();
        const bool plays = b.wait(12.0, [&](const KomaSnapshot& s) {
            return s.file == opened && s.state == KOMA_PLAYING && s.position_ns > 700 * kMs && s.position_ns < 5 * kSecond;
        });
        if (!plays) {
            const KomaSnapshot s = b.now();
            CHECK(false, "after %d operations %s does not play: state %d, file %u of %u, at %.2f s, %llu flips, %s", done, name_of(last).c_str(), s.state,
                  s.file, opened, double(s.position_ns) / 1e9, s.flips, s.error);
            return;
        }
        /* A pause at any moment stops both, and the sound does not come back by itself. */
        b.api->seek(b.core, i64(any(4000)) * kMs);
        pump(0.001 * any(120));
        b.api->set_paused(b.core, 1);
        b.wait(8.0, [&](const KomaSnapshot&) { return b.sound.paused; });
        if (b.wait(0.12, [&](const KomaSnapshot& s) { return !b.sound.paused || s.state != KOMA_PAUSED; })) {
            CHECK(false, "after %d operations a pause does not hold: state %d, sound paused %d", done, b.now().state, b.sound.paused);
            return;
        }
        b.api->set_paused(b.core, 0);
        if (asked == 5) first = committed_mb();
        if (now_ns() - t > 5 * kSecond) std::printf("        slow: %s needed %.1f s\n", name_of(last).c_str(), double(now_ns() - t) / 1e9);
    }
    CHECK(true, "%d random operations, %d times it played again when asked, memory %.0f MB after five of them, %.0f MB at the end", done, asked, first, committed_mb());
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    SetConsoleOutputCP(CP_UTF8);
    if (argc < 5) return 2;
    const std::string group = narrow(argv[1]), runtime = narrow(argv[3]);
    std::vector<std::string> files;
    for (int i = 4; i < argc; ++i) files.push_back(narrow(argv[i]));
    {
        Bench b(u32(std::stoi(narrow(argv[2]))), runtime.c_str());
        if (group == "formats") formats(b, files);
        if (group == "sync") sync(b, files);
        if (group == "odd") odd(b, files);
        if (group == "seek") seeking(b, files);
        if (group == "edges") edges(b, files);
        if (group == "storm") storm(b, files);
        if (group == "leak") leak(b, files);
        if (group == "soak") soak(b, files, u32(std::stoi(narrow(argv[2]))));
    }
    std::printf("%s: %s\n", group.c_str(), failures ? "FAILED" : "passed");
    return failures ? 1 : 0;
}
