// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

/* What the programs that check the core share: a player in a small window, and a way to say what is right. */

#include <string>

#include "testkit.h"

namespace koma::test {

inline int failures = 0;

#define CHECK(condition, ...)                       \
    do {                                            \
        const bool good_ = (condition);             \
        if (!good_) ++failures;                     \
        std::printf(good_ ? "  ok    " : "  FAIL  "); \
        std::printf(__VA_ARGS__);                   \
        std::printf("\n");                          \
    } while (0)

struct Bench {
    const KomaApi* api = koma_get_api(KOMA_ABI_VERSION);
    FakeSound sound;
    HWND window = nullptr;
    KomaCore* core = nullptr;
    u32 w = 480, h = 270;
    struct Cue {
        int track;
        double start, end;
        std::string text;
    };
    std::mutex cue_mutex;
    std::vector<Cue> cues;      /* what the core has said about subtitles */

    Bench(u32 slot, const char* runtime) {
        sound.drift = 80;
        sound.jitter_ms = 1.5;
        window = open_window(1, w, h, false, slot);
        KomaHost host = make_host(window, &sound, runtime);
        host.ctx = this;
        host.subtitle = [](void* self, int32_t track, int64_t start, int64_t end, const char* text) {
            Bench& b = *static_cast<Bench*>(self);
            std::lock_guard lock(b.cue_mutex);
            b.cues.push_back({track, double(start) / 1e9, double(end) / 1e9, text});
        };
        core = api->create(&host);
        if (!core) std::exit(1);
    }
    ~Bench() { api->destroy(core); }

    KomaSnapshot now() const {
        KomaSnapshot s{};
        api->snapshot(core, &s);
        return s;
    }
    template <class F>
    bool wait(double seconds, F&& ready) const {
        const i64 end = now_ns() + i64(seconds * 1e9);
        while (now_ns() < end) {
            if (ready(now())) return true;
            pump(0.004);
        }
        return ready(now());
    }
    void begin(const std::string& file, double start, bool paused, const char* sound = nullptr) {
        const KomaSource source{file.c_str(), sound, nullptr, i64(start * 1e9), paused};
        api->open(core, &source);
    }
    bool open(const std::string& file, double start, bool paused) {
        const u32 serial = now().serial;
        begin(file, start, paused);
        wait(2.0, [&](const KomaSnapshot& s) { return s.serial != serial; });
        return wait(6.0, [](const KomaSnapshot& s) { return s.state == KOMA_FAILED || (s.state != KOMA_OPENING && s.flips > 0); }) &&
               now().state != KOMA_FAILED;
    }
    /* Does something while paused and returns the position of the picture that comes up, or -1. On a busy PC that can take a
       while. */
    template <class F>
    i64 next_picture(F&& act) {
        const u64 flips = now().flips;
        act();
        return wait(8.0, [&](const KomaSnapshot& s) { return s.flips > flips; }) ? now().position_ns : -1;
    }
    i64 seek(i64 target) {
        return next_picture([&] { api->seek(core, target); });
    }
    i64 step(int way) {
        return next_picture([&] { api->step(core, way); });
    }
    /* How far the sound that would be heard first is from the picture on screen. Nothing where the film has none. */
    double sound_ms() {
        const auto begun = [&](const KomaSnapshot&) {
            std::lock_guard lock(sound.m);
            return sound.started;
        };
        if (!api->tracks(core, KOMA_TRACK_AUDIO, nullptr, 0) || !wait(2.0, begun)) return 0;
        std::lock_guard lock(sound.m);
        return double(sound.first_pts - now().position_ns) / 1e6;
    }
};

inline std::string name_of(const std::string& path) { return path.substr(path.find_last_of("\\/") + 1); }

}  // namespace koma::test
