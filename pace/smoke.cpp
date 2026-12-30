// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
// Plays ten simulated minutes of a 24 fps film on a 360 Hz monitor through koma_pace.dll, once as film
// and once smooth. The sound clock runs 150 ppm fast and every reading of it is off by up to 3 ms.

#include "out/koma_pace.h"

#include <algorithm>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

static_assert(sizeof(pace_Cadence) == 16 && offsetof(pace_Cadence, out_mhz) == 8);
static_assert(sizeof(pace_Display) == 24 && offsetof(pace_Display, qpc_ns) == 8 && offsetof(pace_Display, period_ps) == 16);
static_assert(sizeof(pace_Clock) == 24 && offsetof(pace_Clock, rate_permille) == 16 && offsetof(pace_Clock, running) == 20);
static_assert(sizeof(pace_Slot) == 24 && offsetof(pace_Slot, gap) == 16 && offsetof(pace_Slot, flags) == 20);
static_assert(sizeof(pace_Pick) == 8 && offsetof(pace_Pick, step) == 4);

namespace {

constexpr int64_t kSecond = 1'000'000'000;
constexpr int64_t kFilmSeconds = 600;
constexpr int64_t kRefresh = 360;
constexpr int64_t kFps = 24;
constexpr double kDrift = 150e-6;
constexpr int64_t kJitterNs = 3'000'000;
constexpr int64_t kQpcStart = 4'000'000'000'000'000;   // the PC has been on for 46 days
constexpr int64_t kVsyncStart = 1'441'000'000;
constexpr int64_t kPlannedAhead = 12;                  // vsyncs
constexpr int64_t kSettledNs = 8 * kSecond;

int failures = 0;

void expect(bool ok, const char* what) {
    if (ok) return;
    ++failures;
    std::printf("FAILED: %s\n", what);
}

uint64_t random_bits() {
    static uint64_t state = 24;
    uint64_t z = (state += 0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9;
    z = (z ^ (z >> 27)) * 0x94d049bb133111eb;
    return z ^ (z >> 31);
}

int64_t random_up_to(int64_t limit) { return int64_t(random_bits() % uint64_t(limit)); }

// Nanoseconds since the start, for a vsync counted from the start.
int64_t vsync_time(int64_t vsync) { return vsync * kSecond / kRefresh; }

// The media time that is really audible at a moment.
double heard_ns(int64_t time_ns) { return double(time_ns) * (1.0 + kDrift); }

struct Moment {
    pace_Display display;
    pace_Clock clock;
};

Moment observe(int64_t time_ns) {
    const int64_t vsync = time_ns * kRefresh / kSecond;
    const int64_t jitter = random_up_to(2 * kJitterNs + 1) - kJitterNs;
    return {{kVsyncStart + vsync, kQpcStart + vsync_time(vsync), 1'000'000'000'000 / kRefresh},
            {int64_t(heard_ns(time_ns)) + jitter, kQpcStart + time_ns, 1000, 1}};
}

struct Mode {
    const char* name;
    bool smooth;
    int64_t slots_per_second;
    int64_t usual_hold;
};

int64_t pts(int64_t frame) { return frame * kSecond / kFps; }

int32_t next_slot(const Mode& mode, pace_Pace& pace, const Moment& now, int64_t frame, pace_Slot& slot) {
    if (mode.smooth) return koma_pace_smooth(&pace, &now.display, &now.clock, &slot);
    return koma_pace_film(&pace, &now.display, &now.clock, pts(frame), pts(frame + 1) - pts(frame), &slot);
}

void play(const Mode& mode) {
    pace_Cadence cadence{};
    expect(koma_pace_cadence(kRefresh * 1000, kFps, 1, 120'000, mode.smooth, &cadence) == 0, "cadence");
    expect(cadence.hold == (mode.smooth ? 3u : 0u), "the hold of the contract's example");

    constexpr int64_t kFirstFrame = 2;
    pace_Pace started{};
    const Moment begin = observe(0);
    expect(koma_pace_start(&started, &cadence, &begin.display, &begin.clock, pts(kFirstFrame), 6) == 0, "start");

    const int64_t slots = kFilmSeconds * mode.slots_per_second;
    std::vector<Moment> moments;
    moments.reserve(size_t(slots));
    pace_Pace pace = started;
    pace_Slot slot{};
    int64_t shown = 0, irregular = 0, pairs = 0, flagged = 0, refused = 0;
    double worst_ns = 0, worst_settled_ns = 0;
    bool was_irregular = false;
    for (int64_t i = 0; i < slots; ++i) {
        const int64_t planned_at = i == 0 ? 0 : std::max<int64_t>(0, vsync_time(slot.vsync - kVsyncStart - kPlannedAhead)) + random_up_to(kSecond / kRefresh);
        moments.push_back(observe(planned_at));
        refused += next_slot(mode, pace, moments.back(), kFirstFrame + i, slot) != 0;
        flagged += slot.flags != 0;
        const int64_t time_ns = vsync_time(slot.vsync - kVsyncStart);
        const double error_ns = std::abs(double(slot.media_ns) - heard_ns(time_ns));
        worst_ns = std::max(worst_ns, error_ns);
        if (time_ns > kSettledNs) worst_settled_ns = std::max(worst_settled_ns, error_ns);
        const bool is_irregular = slot.gap != mode.usual_hold;
        irregular += is_irregular;
        pairs += is_irregular && was_irregular;
        was_irregular = is_irregular;
        ++shown;
    }

    // The same calls again without the simulation around them.
    const int64_t last_vsync = slot.vsync;
    std::vector<double> per_call_ns;
    for (int round = 0; round < 31; ++round) {
        pace = started;
        const auto from = std::chrono::steady_clock::now();
        for (int64_t i = 0; i < slots; ++i) refused += next_slot(mode, pace, moments[size_t(i)], kFirstFrame + i, slot) != 0;
        const std::chrono::duration<double, std::nano> took = std::chrono::steady_clock::now() - from;
        per_call_ns.push_back(took.count() / double(slots));
        expect(slot.vsync == last_vsync, "the timed calls plan the same film");
    }
    double mean = 0;
    for (double ns : per_call_ns) mean += ns / double(per_call_ns.size());
    const auto [fastest, slowest] = std::minmax_element(per_call_ns.begin(), per_call_ns.end());

    std::printf("%-6s %6lld slots  largest A/V error %.3f ms (%.3f ms after the first 8 s)  irregular holds %lld, two in a row %lld  "
                "mean %.1f ns per call (31 rounds, %.1f to %.1f)\n",
                mode.name, (long long)shown, worst_ns / 1e6, worst_settled_ns / 1e6, (long long)irregular, (long long)pairs, mean, *fastest, *slowest);

    expect(refused == 0, "no call is refused");
    expect(flagged == 0, "no slot is skipped or resynchronised");
    expect(pairs == 0, "no two irregular holds in a row");
    const double vsync_ns = double(kSecond) / kRefresh;
    if (mode.smooth) {
        expect(irregular == 0, "every smooth slot keeps its hold");
        expect(worst_settled_ns <= 2e6, "smooth playback stays within 2 ms of the sound");
    } else {
        // Nothing but the drift may change a hold: 90 ms in ten minutes, 32.4 vsyncs.
        const double needed = double(kFilmSeconds * kSecond) * kDrift / vsync_ns;
        std::printf("       the drift alone needs %.1f irregular holds\n", needed);
        expect(std::abs(double(irregular) - needed) <= 2, "only the drift changes holds");
        expect(worst_settled_ns <= 0.75 * vsync_ns + 2e6, "a film stays within 0.75 vsync and 2 ms of the sound");
    }
}

template <class T>
bool same(const T& a, const T& b) { return std::memcmp(&a, &b, sizeof(T)) == 0; }

void refuse_bad_calls() {
    const Moment now = observe(0);
    pace_Cadence cadence{1, 3, 120'000, 0};
    pace_Pace pace{};
    pace_Slot slot{7, 7, 7, 7};
    pace_Pick pick{7, 7.0f};
    pace_Governor governor{};
    uint32_t level = 7, hold_factor = 7;
    expect(koma_pace_cadence(360'000, 24, 1, 120'000, 1, nullptr) == -1, "null cadence");
    expect(koma_pace_start(nullptr, &cadence, &now.display, &now.clock, 0, 0) == -1, "null pace");
    expect(koma_pace_start(&pace, nullptr, &now.display, &now.clock, 0, 0) == -1, "null cadence in start");
    expect(koma_pace_start(&pace, &cadence, nullptr, &now.clock, 0, 0) == -1, "null display");
    expect(koma_pace_start(&pace, &cadence, &now.display, nullptr, 0, 0) == -1, "null clock");
    expect(koma_pace_smooth(&pace, &now.display, &now.clock, nullptr) == -1, "null slot");
    expect(koma_pace_film(&pace, &now.display, nullptr, 0, 0, &slot) == -1, "null clock in film");
    expect(koma_pace_slip(nullptr, 1) == -1, "null pace in slip");
    expect(koma_pace_locate(0, 0, 1, 0, nullptr) == -1, "null pick");
    expect(koma_pace_govern(&governor, 0, 0, 3, &level, nullptr) == -1, "null hold factor");
    expect(koma_pace_smooth(&pace, &now.display, &now.clock, &slot) == -2, "a pace that was never started");
    expect(koma_pace_locate(0, 1, 1, 0, &pick) == -1, "an empty pair");
    expect(koma_pace_govern(&governor, 0, 0, 4, &level, &hold_factor) == -1, "a level above 3");
    expect(same(pace, pace_Pace{}) && same(slot, pace_Slot{7, 7, 7, 7}) && same(pick, pace_Pick{7, 7.0f}), "refused calls write nothing");
    expect(same(governor, pace_Governor{}) && level == 7 && hold_factor == 7, "a refused govern writes nothing");
}

void slip_both_ways() {
    const Moment now = observe(0);
    const pace_Cadence cadence{1, 3, 120'000, 0};
    pace_Pace pace{};
    pace_Slot slot{};
    expect(koma_pace_start(&pace, &cadence, &now.display, &now.clock, pts(2), 6) == 0, "start");
    expect(koma_pace_smooth(&pace, &now.display, &now.clock, &slot) == 0, "first slot");
    for (const int64_t vsyncs : {int64_t(5), int64_t(-2), int64_t(-17)}) {
        const int64_t moved = slot.vsync + vsyncs;
        expect(koma_pace_slip(&pace, vsyncs) == 0, "slip");
        expect(koma_pace_smooth(&pace, &now.display, &now.clock, &slot) == 0, "slot after a slip");
        expect(slot.vsync == moved + 3 && slot.gap == 3, "the next slot follows the moved one");
    }
    const pace_Pace before = pace;
    expect(koma_pace_slip(&pace, 1'000'000'001) == -1 && koma_pace_slip(&pace, INT64_MIN) == -1, "a slip beyond a billion");
    expect(std::memcmp(&pace, &before, sizeof pace) == 0, "a refused slip writes nothing");
}

void govern_once() {
    pace_Governor governor{};
    uint32_t level = 0, hold_factor = 0;
    int64_t now_ns = kQpcStart;
    for (int call = 0; call < 3; ++call) expect(koma_pace_govern(&governor, now_ns += kSecond, 100, 3, &level, &hold_factor) == 0, "govern");
    expect(level == 2 && hold_factor == 1, "three empty readings take one rung");
}

}  // namespace

int main() {
    refuse_bad_calls();
    slip_both_ways();
    govern_once();
    play({"film", false, kFps, 15});
    play({"smooth", true, 120, 3});
    expect(blood_last_trap_code() == 0, "nothing trapped");
    std::printf(failures == 0 ? "smoke test passed\n" : "smoke test: %d failures\n", failures);
    return failures == 0 ? 0 : 1;
}
