// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

/* What both test programs share: a window that never takes the focus, and a sound device that makes no sound. */

#include <algorithm>
#include <cmath>
#include <cstring>
#include <mutex>
#include <vector>

#include "koma_core.h"
#include "util.h"

extern "C" const KomaApi* koma_get_api(uint32_t version);

namespace koma::test {

/* Behaves like a sound card: takes samples into a queue, plays them against its own slightly wrong clock. */
struct FakeSound {
    std::mutex m;
    bool paused = true, started = false, finished = false;
    double drift = 0, jitter_ms = 0;
    i64 first_pts = 0, last_pts = 0;      /* media time at the front and the back of the queue */
    i64 since = 0;                        /* when playing last (re)started */
    i64 played = 0;                       /* media time played before that */
    u32 rate = 1000;
    u32 seed = 1;
    bool listening = false;               /* notes where the samples are loud: media time and level */
    std::vector<std::pair<i64, float>> loud;

    i64 position(i64 now) const {
        return paused || !started ? played : played + i64(double(now - since) * (1.0 + drift * 1e-6) * rate / 1000);
    }
    static FakeSound& of(void* p) { return *static_cast<FakeSound*>(p); }
};

inline int32_t snd_configure(void*, uint32_t* rate, uint32_t* channels) { *rate = 48000, *channels = 2; return 1; }
inline uint32_t snd_push(void* p, const float* samples, uint32_t frames, int64_t pts, uint32_t rate) {
    FakeSound& s = FakeSound::of(p);
    std::lock_guard lock(s.m);
    if (!s.started) {
        s.started = true;
        s.first_pts = s.last_pts = pts;
        s.played = 0;
        s.since = now_ns() + 25 * kMs;    /* the way through the mixer */
        s.rate = rate;
    }
    if (s.last_pts - (s.first_pts + std::max<i64>(0, s.position(now_ns()))) > 1500 * kMs) return 0;
    s.last_pts = pts + i64(frames) * kSecond / 48000 * rate / 1000;
    for (uint32_t i = 0; s.listening && i < frames; ++i)
        if (std::abs(samples[i * 2]) > 0.2f) s.loud.emplace_back(pts + i64(i) * kSecond / 48000 * rate / 1000, samples[i * 2]);
    return frames;
}
inline void snd_finish(void* p) { FakeSound::of(p).finished = true; }
inline void snd_flush(void* p) {
    FakeSound& s = FakeSound::of(p);
    std::lock_guard lock(s.m);
    s.started = s.finished = false;
    s.played = 0;
}
inline void snd_pause(void* p, int32_t paused) {
    FakeSound& s = FakeSound::of(p);
    std::lock_guard lock(s.m);
    if (s.paused == (paused != 0)) return;
    const i64 now = now_ns();
    if (paused) s.played = std::max<i64>(0, s.position(now));
    s.paused = paused != 0;
    s.since = now + 25 * kMs;
}
inline int32_t snd_clock(void* p, int64_t* media, int64_t* qpc) {
    FakeSound& s = FakeSound::of(p);
    std::lock_guard lock(s.m);
    const i64 now = now_ns();
    if (s.paused || !s.started || now < s.since) return 0;
    const i64 at = s.first_pts + s.position(now);
    if (at > s.last_pts) return 0;
    s.seed = s.seed * 1664525 + 1013904223;
    const double wobble = (double(s.seed >> 8) / double(1 << 24) * 2 - 1) * s.jitter_ms * 1e6;
    *media = at + i64(wobble);
    *qpc = now;
    return 1;
}

inline std::vector<RECT> monitors;
inline BOOL CALLBACK add_monitor(HMONITOR h, HDC, LPRECT, LPARAM) {
    MONITORINFO i{};
    i.cbSize = sizeof i;
    GetMonitorInfoW(h, &i);
    monitors.insert(i.dwFlags & MONITORINFOF_PRIMARY ? monitors.begin() : monitors.end(), i.rcMonitor);
    return TRUE;
}

inline LRESULT CALLBACK window_proc(HWND w, UINT m, WPARAM a, LPARAM b) {
    if (m == WM_ERASEBKGND) return 1;
    if (m == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    return DefWindowProcW(w, m, a, b);
}

inline double cpu_seconds() {
    FILETIME c, e, k, u;
    GetProcessTimes(GetCurrentProcess(), &c, &e, &k, &u);
    const auto n = [](FILETIME f) { return double((u64(f.dwHighDateTime) << 32) | f.dwLowDateTime) * 1e-7; };
    return n(k) + n(u);
}

inline void pump(double seconds) {
    const i64 end = now_ns() + i64(seconds * 1e9);
    MSG msg;
    while (now_ns() < end) {
        MsgWaitForMultipleObjects(0, nullptr, FALSE, 5, QS_ALLINPUT);
        while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
    }
}

/* `slot` puts several small windows side by side. */
/* `away` puts it where no monitor is: for sizes that would cover the screen, when only the work matters. */
inline HWND open_window(u32 monitor, u32& w, u32& h, bool full, u32 slot, bool away = false) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    EnumDisplayMonitors(nullptr, nullptr, add_monitor, 0);
    const RECT m = monitors[std::min<size_t>(monitor, monitors.size() - 1)];
    if (full) w = u32(m.right - m.left), h = u32(m.bottom - m.top);
    const WNDCLASSW wc{0, window_proc, 0, 0, GetModuleHandleW(nullptr), nullptr, nullptr, nullptr, nullptr, L"koma_test"};
    RegisterClassW(&wc);
    const HWND window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, L"koma_test", L"koma test", WS_POPUP,
                                        away ? 30000 : full ? m.left : m.right - LONG(w + 12) * LONG(slot + 1), full ? m.top : m.bottom - LONG(h) - 72, int(w),
                                        int(h), nullptr, nullptr, wc.hInstance, nullptr);
    ShowWindow(window, SW_SHOWNOACTIVATE);
    return window;
}

inline KomaHost make_host(HWND window, FakeSound* sound, const char* runtime) {
    KomaHost host{};
    host.hwnd = window;
    host.runtime_dir = runtime;
    if (sound) host.audio = {sound, snd_configure, snd_push, snd_finish, snd_flush, snd_pause, snd_clock};
    host.log = [](void*, int32_t level, const char* line) { std::printf("[%d] %s\n", level, line); };
    return host;
}

}  // namespace koma::test
