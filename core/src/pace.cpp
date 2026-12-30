// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "pace.h"

#include <koma_pace.h>

namespace koma::pace {

namespace {

/* A Blood function that trapped returns 0 like one that succeeded; only the trap record tells them apart. */
void check(i32 status, const char* what) {
    if (blood_last_trap_code() != 0) fail("koma_pace %s trapped: %s", what, blood_last_trap_msg());
    if (status < 0) fail("koma_pace %s refused its input (%d)", what, status);
}

pace_Display display_of(const Refresh& r) { return {r.index, r.qpc_ns, r.period_ps}; }
pace_Clock clock_of(const Clock& c) { return {c.media_ns, c.qpc_ns, c.rate_permille, c.running ? 1u : 0u}; }

Slot slot_of(const pace_Slot& s) { return {s.vsync, s.media_ns, (s.flags & 1u) != 0, (s.flags & 2u) != 0}; }

}  // namespace

Cadence choose(u32 refresh_mhz, u32 src_num, u32 src_den, u32 max_out_mhz, bool smooth) {
    pace_Cadence c{};
    check(koma_pace_cadence(refresh_mhz, src_num, src_den, max_out_mhz, smooth ? 1u : 0u, &c), "cadence");
    return {c.smooth != 0, c.hold, c.out_mhz};
}

Pick locate(i64 media_ns, i64 first_pts, i64 second_pts) {
    constexpr u32 kSnap = 40;               /* permille of the distance in which a picture of the film is close enough */
    constexpr i64 kFurthest = 150 * kMs;    /* pictures further apart are no movement but a still and what comes after it */
    if (media_ns >= second_pts) return {Where::Second};
    if (media_ns <= first_pts || second_pts - first_pts > kFurthest) return {Where::First};
    pace_Pick p{};
    check(koma_pace_locate(media_ns, first_pts, second_pts, kSnap, &p), "locate");
    return p.kind == 1 ? Pick{Where::Between, p.step} : p.kind == 2 ? Pick{Where::Second} : Pick{Where::First};
}

struct Plan::State {
    pace_Pace pace{};
};

Plan::Plan() : state_(std::make_unique<State>()) {}
Plan::~Plan() = default;

void Plan::start(const Cadence& cadence, const Refresh& refresh, const Clock& clock, i64 first_media_ns, u32 lead_vsyncs) {
    const pace_Cadence c{cadence.smooth ? 1u : 0u, cadence.hold, cadence.out_mhz, 0};
    const pace_Display d = display_of(refresh);
    const pace_Clock k = clock_of(clock);
    check(koma_pace_start(&state_->pace, &c, &d, &k, first_media_ns, lead_vsyncs), "start");
}

Slot Plan::smooth(const Refresh& refresh, const Clock& clock) {
    const pace_Display d = display_of(refresh);
    const pace_Clock k = clock_of(clock);
    pace_Slot s{};
    check(koma_pace_smooth(&state_->pace, &d, &k, &s), "smooth");
    return slot_of(s);
}

Slot Plan::film(const Refresh& refresh, const Clock& clock, i64 pts_ns, i64 duration_ns) {
    const pace_Display d = display_of(refresh);
    const pace_Clock k = clock_of(clock);
    pace_Slot s{};
    check(koma_pace_film(&state_->pace, &d, &k, pts_ns, duration_ns, &s), "film");
    return slot_of(s);
}

void Plan::slip(i64 vsyncs) { check(koma_pace_slip(&state_->pace, vsyncs), "slip"); }

struct Governor::State {
    pace_Governor governor{};
};

Governor::Governor() : state_(std::make_unique<State>()) {}
Governor::~Governor() = default;

Effort Governor::update(i64 now, u32 fill_permille, u32 requested) {
    Effort e;
    check(koma_pace_govern(&state_->governor, now, fill_permille, requested, &e.level, &e.hold_factor), "govern");
    return e;
}

}  // namespace koma::pace
