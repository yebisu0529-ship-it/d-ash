// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <memory>

#include "screen.h"

namespace koma::pace {

/* Thin C++ face of koma_pace.dll. docs/CONTRACT.md section 1 describes the behaviour. */

struct Cadence {
    bool smooth = false;
    u32 hold = 0;          /* vsyncs per slot when smooth */
    u32 out_mhz = 0;
};

struct Clock {
    i64 media_ns = 0;
    i64 qpc_ns = 0;
    u32 rate_permille = 1000;
    bool running = false;

    i64 at(i64 qpc) const { return media_ns + (qpc - qpc_ns) * i64(rate_permille) / 1000; }
    i64 when(i64 media) const { return qpc_ns + (media - media_ns) * 1000 / i64(rate_permille); }
};

struct Slot {
    i64 vsync = 0;
    i64 media_ns = 0;
    bool resync = false;
    bool skip = false;
};

/* What to show at a moment between two pictures of a film: one of them, or a generated one so far on the way. */
enum class Where { First, Between, Second };
struct Pick {
    Where where = Where::First;
    float step = 0.0f;
};

Cadence choose(u32 refresh_mhz, u32 src_num, u32 src_den, u32 max_out_mhz, bool smooth);
Pick locate(i64 media_ns, i64 first_pts, i64 second_pts);

class Plan {
public:
    Plan();
    ~Plan();
    void start(const Cadence& cadence, const Refresh& refresh, const Clock& clock, i64 first_media_ns, u32 lead_vsyncs);
    Slot smooth(const Refresh& refresh, const Clock& clock);
    Slot film(const Refresh& refresh, const Clock& clock, i64 pts_ns, i64 duration_ns);
    void slip(i64 vsyncs);

private:
    struct State;
    std::unique_ptr<State> state_;
};

struct Effort {
    u32 level = 0;
    u32 hold_factor = 1;
    bool operator==(const Effort&) const = default;
};

class Governor {
public:
    Governor();
    ~Governor();
    Effort update(i64 now, u32 fill_permille, u32 requested);

private:
    struct State;
    std::unique_ptr<State> state_;
};

}  // namespace koma::pace
