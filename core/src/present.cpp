// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* The thread that puts finished pictures on the monitor at the planned refresh. */

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>

#include "player.h"

namespace koma {

namespace {

/* A flip on its way to the monitor. */
struct Flight {
    u32 id = 0;
    i64 vsync = 0;       /* planned, in the plan's own count */
    i64 slips = 0;       /* slip already contained in the plan */
    i64 expect = 0;      /* refresh of the monitor it was sent for */
    i64 media_ns = 0;
    bool starts = false; /* first after a start or a seek: its delay is no fault */
    bool again = false;  /* the picture before it once more */
    i64 sent_ns = 0;     /* when it was queued */
    i64 likely_ns = 0;   /* when the queue said it would appear, 0 if unknown */
};

/* Set KOMA_TRACE to a file name to get a line for every flip that is sent and every one that was seen on the monitor. */
class Trace {
public:
    Trace() {
        if (const char* path = std::getenv("KOMA_TRACE")) file_ = std::fopen(path, "w");
        if (file_) std::fputs("what,at_ms,id,again,expect,seen,shown_ms,ready,av_ms,media_ms,planned,slips,total,new_run\n", file_);
    }
    ~Trace() {
        if (file_) std::fclose(file_);
    }
    void sent(const Flight& f, i64 shown_ns, size_t ready, i64 av, i64 total) { add("sent", f, f.expect, shown_ns, ready, av, total); }
    void seen(const Flight& f, i64 vsync, i64 shown_ns, size_t ready, i64 av, i64 total) { add("seen", f, vsync, shown_ns, ready, av, total); }

private:
    void add(const char* what, const Flight& f, i64 vsync, i64 shown_ns, size_t ready, i64 av, i64 total) {
        if (file_)
            std::fprintf(file_, "%s,%.3f,%u,%d,%lld,%lld,%.3f,%zu,%.3f,%.3f,%lld,%lld,%lld,%d\n", what, double(now_ns()) / 1e6, f.id, f.again, f.expect,
                         vsync, double(shown_ns) / 1e6, ready, double(av) / 1e6, double(f.media_ns) / 1e6, f.vsync, f.slips, total, f.starts);
    }
    std::FILE* file_ = nullptr;
};

/* Refreshes between sending the first flip of a run and seeing it, with the detour through Windows' composition. */
constexpr i64 kFirstLead = 2;
/* Playing starts with this much finished. */
constexpr i64 kReserve = 150 * kMs;
/* A composed window reaches the monitor one or two refreshes earlier or later without anything being wrong. */
constexpr i64 kJitter = 2;
/* A delay nobody can see is not counted as late. */
constexpr i64 kVisible = 5 * kMs;

enum class Phase {
    Idle,    /* no file */
    Prime,   /* waiting for the first picture of a new position */
    Armed,   /* it is on screen; waiting for enough pictures, or paused */
    Sync,    /* the clock was started; waiting for the moment of the next picture */
    Roll,    /* playing */
    Tail,    /* the pictures are over, the sound is not */
    Done     /* the film is over */
};

}  // namespace

void Player::present_loop() {
    const RealtimeThread realtime(L"Playback");
    const PreciseTimer timer;
    const HANDLE complete = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    std::deque<Flight> flights;
    Trace trace;
    Phase phase = Phase::Idle;
    u32 epoch = 0;
    Picture* next = nullptr;
    i64 last_vsync = 0;             /* of the newest flip, in monitor numbers */
    double drift = 0;               /* smoothed distance between plan and prediction, in refreshes */
    i64 bias_ns = 0;                /* what the monitor showed minus what the queue predicted */
    i64 phase_since = now_ns();
    i64 fed = 0;                    /* when the last picture came */
    i64 run_slips = 0;              /* what was known when playing started; only what came on top is a delay */
    u64 eased = 0;                  /* `flips_` when the hold of a picture was changed last, which happens once for each */

    const auto enter = [&](Phase p) {
        phase = p;
        phase_since = fed = now_ns();
        rolling_ = p == Phase::Roll;
    };
    const auto draw = [&](Picture* p) {
        if (!p || !p->view) return screen_->draw({});
        ring_->before_read(p);
        screen_->draw(drawing(*p));
        ring_->after_read(p);
    };
    /* Only the epoch that is still going on says where the film is. */
    const auto publish = [&](i64 position_ns, const Picture* shown) {
        std::lock_guard lock(mutex_);
        if (epoch != epoch_) return;
        position_ns_ = std::min(position_ns, goal_.until);
        if (!shown) return;
        shown_epoch_ = epoch;
        began_ns_ = shown->began_ns;
        ++flips_;
    };
    /* Shows `next` and keeps it as the picture on screen. */
    const auto send = [&](Picture* p, i64 expect, bool starts, bool again, i64 likely_ns) {
        draw(p);
        const u32 id = screen_->present();
        if (flights.size() > 64) flights.pop_front();
        const Flight f{id, p->vsync, p->slips, expect, p->media_ns, starts, again, now_ns(), likely_ns};
        if (id) flights.push_back(f);
        if (expect) {
            const i64 shown = screen_->refresh().time_of(expect);
            trace.sent(f, shown, ring_->ready(), read_clock().at(shown) - p->media_ns, slip_total_);
        }
    };
    const auto show = [&](i64 expect, bool starts, i64 likely_ns = 0) {
        Picture* p = std::exchange(next, nullptr);
        send(p, expect, starts, false, likely_ns);
        if (!screen_->reports_alive()) {
            const pace::Clock clock = read_clock();
            if (clock.running && expect) av_error_ns_ = clock.at(screen_->refresh().time_of(expect)) - p->media_ns;
        }
        publish(p->media_ns, p);
        output_mhz_ = p->out_mhz;
        hold_ = p->hold;
        level_ = p->level;
        if (Picture* const old = std::exchange(shown_, p)) ring_->recycle(old);
        redraw_ = false;
    };
    const auto repaint = [&] {
        screen_->wait_place(present_wake_, 50);
        draw(shown_);
        screen_->present();
        redraw_ = false;
    };
    /* Everything sent and planned appears so many refreshes later than thought. */
    const auto shift = [&](i64 refreshes) {
        last_vsync += refreshes;
        slip_total_ += refreshes;
        for (Flight& f : flights) f.expect += refreshes;
    };
    const auto observe = [&] {
        const auto seen = screen_->poll();
        if (!seen) return;
        while (!flights.empty() && i32(flights.front().id - seen->present_id) < 0) flights.pop_front();
        if (flights.empty() || flights.front().id != seen->present_id) return;
        const Flight f = flights.front();
        flights.pop_front();
        if (!screen_->keeps_time()) {
            /* The delay of Windows' composition is in it as well, so this is only something to look at. */
            const i64 shown = screen_->refresh().time_of(seen->vsync);
            if (phase == Phase::Roll && !f.starts) trace.seen(f, seen->vsync, shown, ring_->ready(), read_clock().at(shown) - f.media_ns, slip_total_);
            return;
        }
        if (f.likely_ns) bias_ns += (screen_->refresh().time_of(seen->vsync) - f.likely_ns - bias_ns) / (bias_ns ? 8 : 1);
        if (phase == Phase::Roll && f.expect) {
            const i64 missed = seen->vsync - f.expect;
            shift(missed);
            if (missed * screen_->refresh().period_ps >= kVisible * 1000 && !f.starts && !f.again) ++late_;
        }
        if (phase == Phase::Roll && !f.starts && !f.again) {
            const pace::Clock clock = read_clock();
            const i64 shown = screen_->refresh().time_of(seen->vsync);
            if (clock.running) av_error_ns_ = clock.at(shown) - f.media_ns;
            trace.seen(f, seen->vsync, shown, ring_->ready(), av_error_ns_, slip_total_);
        }
    };
    /* Without reports from the monitor the queue itself tells the time: it was full, so this place became free when
       the flip `kQueue` before the coming one appeared. Windows can add a constant delay behind the queue; the rare
       reports that do arrive tell how much. */
    const auto predict = [&] { return now_ns() + i64(Screen::kQueue) * screen_->refresh().period_ps / 1000; };
    const auto correct = [&](i64 likely_ns) {
        const Refresh r = screen_->refresh();
        drift += (double(likely_ns + bias_ns - r.time_of(last_vsync)) * 1000.0 / double(r.period_ps) - drift) * 0.1;
        if (std::abs(drift) >= 1.5) shift(std::llround(std::exchange(drift, 0.0)));
    };
    const auto wait_wake = [&](DWORD ms) {
        const HANDLE h[] = {present_wake_, ring_->ready_event()};
        WaitForMultipleObjects(2, h, FALSE, ms);
    };

    const auto outdated = [&](const Picture* p) { return i32(p->epoch - epoch_) < 0; };
    /* The hold of the picture before it, in refreshes of the monitor as it is now. */
    const auto gap_now = [&](const Picture* p) {
        const i64 period = screen_->refresh().period_ps;
        const bool other = std::abs(p->period_ps - period) > period / 100;
        return other ? std::max<i64>(1, (p->gap * p->period_ps + period / 2) / period) : i64(p->gap);
    };
    /* The film goes on although the picture stays, until `next` comes. */
    const auto move_on = [&](i64 qpc_ns) {
        const pace::Clock clock = read_clock();
        if (clock.running && next->media_ns > position_ns_) publish(std::clamp<i64>(clock.at(qpc_ns), position_ns_, next->media_ns), nullptr);
    };
    /* Waits for a moment. False when something happened first, or when it is so far away that the position has to go on. */
    const auto wait_until = [&](i64 qpc_ns) {
        if (qpc_ns - now_ns() < 40 * kMs) return timer.wait_until(qpc_ns, present_wake_);
        move_on(now_ns());
        timer.wait_until(now_ns() + 25 * kMs, present_wake_);
        return false;
    };
    /* Goes back to the picture that stands still. The sound stops with it. */
    const auto halt = [&](Phase p) {
        stop_clock();
        enter(p);
    };

    while (!quit_) {
        observe();
        serve_shots();
        if (const Screen::Change change = screen_->take_change(); change != Screen::Change::None) {
            /* Find the place in time again. What is ready was planned with other refreshes, when their rate is another one. */
            flights.clear();
            if (change == Screen::Change::Rate) replan_ = true;
            if (phase == Phase::Roll) enter(Phase::Sync);
        }
        if (epoch != epoch_) {
            epoch = epoch_;
            flights.clear();
            bool open = false;
            {
                std::lock_guard lock(mutex_);
                open = file_ != nullptr;
            }
            enter(open ? Phase::Prime : Phase::Idle);
            if (!open) redraw_ = true;
        }
        const bool moving = phase == Phase::Sync || phase == Phase::Roll || phase == Phase::Tail;
        if (broken_ && phase != Phase::Idle && phase != Phase::Done) halt(Phase::Done);
        if (paused_ && moving) halt(Phase::Armed);
        if (paused_ && resized_ && now_ns() - resize_at_ > kResizeRest) {
            /* The picture that stands still is made again for its new place. */
            resized_ = false;
            post({Command::Refresh});
        }
        if (Picture* const again = ring_->take_still(epoch)) {
            if (Picture* const old = std::exchange(shown_, again)) ring_->recycle(old);
            redraw_ = true;
        }

        if (next && outdated(next)) ring_->recycle(std::exchange(next, nullptr));
        while (!next && (next = ring_->take()) && outdated(next)) ring_->recycle(std::exchange(next, nullptr));
        if (next && next->epoch != epoch) continue;     /* newer than this round: begin it again */
        if (next && !next->end && !ring_->complete(next)) {
            if (phase == Phase::Roll && now_ns() - fed > 300 * kMs) {
                fed = now_ns();
                log(Level::Warning, "a picture is not finished for 300 ms; the decoder %s, the renderer %s", decoder_does_.load(), renderer_does_.load());
            }
            ring_->wait_complete(next, complete);
            const HANDLE h[] = {present_wake_, complete};
            WaitForMultipleObjects(2, h, FALSE, 100);
            continue;
        }
        if (next) {
            next->gap = u32(gap_now(next));
            next->period_ps = screen_->refresh().period_ps;
        }

        switch (phase) {
            case Phase::Idle: {
                if (redraw_) {
                    if (Picture* const old = std::exchange(shown_, nullptr)) ring_->recycle(old);
                    repaint();
                }
                wait_wake(500);
                break;
            }
            case Phase::Prime: {
                if (next && next->end) {
                    enter(Phase::Done);
                } else if (next) {
                    screen_->wait_place(present_wake_, 50);
                    show(0, true);
                    enter(Phase::Armed);
                } else {
                    if (redraw_) repaint();
                    wait_wake(100);
                }
                break;
            }
            case Phase::Armed: {
                if (redraw_) repaint();
                const size_t have = ring_->ready() + (next ? 1 : 0);
                const size_t reserve = std::max<size_t>(3, std::min<size_t>(ring_limit_ / 2, output_mhz_ * kReserve / kSecond / 1000));
                bool enough = have >= reserve || (next && next->end) || ring_->over(epoch);
                if (waiting_)
                    waiting_ = !(enough && has_stock());
                else
                    enough |= now_ns() - phase_since > 700 * kMs;
                enough &= !waiting_;
                if (paused_ || !enough || !next) {
                    if (paused_) phase_since = now_ns();
                    wait_wake(!paused_ ? 20 : resized_ ? 50 : 500);
                    break;
                }
                start_clock(position_ns_, epoch);
                enter(Phase::Sync);
                break;
            }
            case Phase::Sync: {
                if (!next) {
                    wait_wake(20);
                    break;
                }
                pace::Clock clock = read_clock();
                if (!clock.running) {
                    /* Behind the end of the sound there is none to wait for. If it comes late, `read_clock` takes it up. */
                    const bool silent = sound_left() == Sound::Over;
                    if (silent || now_ns() - phase_since > 800 * kMs) {
                        if (!silent) log(Level::Warning, "no sound clock yet, playing on the system clock");
                        std::lock_guard lock(clock_mutex_);
                        if (epoch == epoch_) clock_ = {position_ns_, now_ns(), options_[KOMA_OPT_SPEED].load(), true};
                    } else {
                        timer.wait_until(now_ns() + 2 * kMs, present_wake_);
                    }
                    break;
                }
                const Refresh r = screen_->refresh();
                const i64 target = std::max(r.at_or_after(clock.when(next->media_ns) - r.period_ps / 2000),
                                            r.at_or_after(now_ns()) + kFirstLead - 1);
                if (!wait_until(r.time_of(target - kFirstLead) + r.period_ps / 4000)) break;
                if (next->end) {
                    enter(Phase::Tail);
                    break;
                }
                screen_->wait_place(present_wake_, 50);
                last_vsync = target;
                drift = 0;
                flights.clear();
                /* The pictures were planned before anybody knew when playing would start. The renderer trusts the clock only
                   while `rolling_` is set, and by then it has to know how far that plan is off. */
                run_slips = slip_total_ = target - next->vsync + next->slips;
                ++run_;
                enter(Phase::Roll);
                show(target, true);
                break;
            }
            case Phase::Roll: {
                if (!next) {
                    wait_wake(100);
                    if (remote_ && now_ns() - fed > 300 * kMs) {
                        /* The network is slower than the film. It goes on when there is something to go on with. */
                        waiting_ = true;
                        halt(Phase::Armed);
                        break;
                    }
                    if (now_ns() - fed > 300 * kMs) {
                        fed = now_ns();
                        log(Level::Warning, "no picture for 300 ms; the decoder %s, the renderer %s", decoder_does_.load(), renderer_does_.load());
                    }
                    break;
                }
                fed = now_ns();
                const Refresh r = screen_->refresh();
                if (next->end) {
                    if (wait_until(r.time_of(last_vsync + next->gap))) enter(Phase::Tail);
                    break;
                }
                const i64 begin = now_ns();
                const bool paced = screen_->keeps_time();
                /* Where a flip appears that is sent now and does not have to wait for another one. */
                const auto soonest = [&] { return screen_->refresh().at_or_after(now_ns()) + kFirstLead - 1; };
                const auto catch_up = [&] {
                    const i64 missed = soonest() - last_vsync - i64(next->gap);
                    if (missed <= 0) return;
                    shift(missed);
                    if (!paced && missed * r.period_ps >= kVisible * 1000) ++late_;
                };
                if (paced) {
                    if (!screen_->wait_place(present_wake_, 100)) break;
                    /* When the queue has run dry, the picture on the monitor has stayed there by itself. */
                    const i64 stayed = std::clamp<i64>(soonest() - 1 - last_vsync, 0, i64(next->gap) - 1);
                    last_vsync += stayed;
                    next->gap -= u32(stayed);
                    catch_up();
                }
                /* After a stall the pictures whose time has passed are left out, so that the film is in step with the sound again. */
                const auto late_by = [&](const Picture* p) { return slip_total_ - (p->run == run_ ? p->slips : run_slips); };
                for (const Picture* after; (after = ring_->peek(epoch)) && late_by(after) >= gap_now(after);) {
                    slip_total_ -= gap_now(after);
                    Picture* const late = std::exchange(next, ring_->take());
                    next->gap = late->gap;
                    next->period_ps = late->period_ps;
                    ring_->recycle(late);
                    ++skipped_;
                }
                /* What is left is made up for by showing the next pictures a little shorter, or longer when they are early. */
                if (const i64 late = late_by(next); eased != flips_ && std::abs(late) > kJitter) {
                    const i64 most = std::max<i64>(next->gap / 3, late > 0 ? 0 : 1);
                    const i64 change = std::clamp<i64>(-late, next->gap < 6 ? 0 : -most, most);
                    next->gap = u32(i64(next->gap) + change);
                    slip_total_ += change;
                }
                eased = flips_;
                if (!paced) {
                    if (!wait_until(r.time_of(last_vsync + next->gap - kFirstLead) + r.period_ps / 4000) || !screen_->wait_place(present_wake_, 100)) break;
                    catch_up();
                    last_vsync += next->gap;
                    show(last_vsync, false);
                    break;
                }
                /* Every refresh gets a flip, and a picture that stays longer is sent again. So the queue never runs dry, and no
                   single wake-up has to be on time. */
                const bool waited = now_ns() - begin > 100'000;
                const i64 likely = waited ? predict() : 0;
                ++last_vsync;
                if (screen_->reports_alive())
                    drift = 0;
                else if (likely)
                    correct(likely);
                if (next->gap > 1) {
                    --next->gap;
                    send(shown_, last_vsync, false, true, likely);
                    move_on(r.time_of(last_vsync));
                } else {
                    show(last_vsync, false, likely);
                }
                break;
            }
            case Phase::Tail: {
                /* The last picture stays until nothing is heard any more. A sink that never says so does not hold it for ever. */
                const Sound sound = sound_left();
                if (sound == Sound::Heard) fed = now_ns();
                /* Without sound this is the last look at the clock: pictures that came too late have left the position behind. */
                if (const pace::Clock clock = read_clock(); clock.running)
                    publish(std::max<i64>(position_ns_, std::min(clock.at(now_ns()), length_ > 0 ? length_.load() : INT64_MAX)), nullptr);
                if (sound == Sound::Over || (sound == Sound::Unclear && !remote_ && now_ns() - fed > kSecond)) {
                    enter(Phase::Done);
                    break;
                }
                if (redraw_) repaint();
                wait_wake(20);
                break;
            }
            case Phase::Done: {
                if (next) ring_->recycle(std::exchange(next, nullptr));
                bool ended = false, again = false;
                i64 from = 0;
                {
                    /* With the epoch still the same, or somebody has jumped away from the end in the meantime. */
                    std::lock_guard lock(mutex_);
                    if (epoch == epoch_ && (state_ == KOMA_PLAYING || state_ == KOMA_PAUSED)) {
                        const bool part = goal_.until != INT64_MAX || (range_from_ >= 0 && range_to_ < 0);
                        if (part) from = std::max<i64>(range_from_, 0);
                        const bool live = file_ && file_->media->info().live;       /* there is no way back */
                        again = (part || options_[KOMA_OPT_LOOP]) && flips_ > 0 && !live;
                        ended = !again;
                        if (ended) {
                            state_ = flips_ > 0 ? KOMA_ENDED : KOMA_FAILED;
                            if (flips_ == 0) error_ = "no picture could be decoded";
                            ++serial_;
                        }
                    }
                }
                if (ended) {
                    stop_clock();
                    notify(flips_ > 0 ? KOMA_EV_STATE | KOMA_EV_ENDED : KOMA_EV_STATE);
                }
                if (again) {
                    Command c{Command::Seek};
                    c.value = from;
                    c.epoch = epoch;
                    post(std::move(c));
                }
                if (redraw_) repaint();
                wait_wake(500);
                break;
            }
        }
    }
    stop_clock();
    if (next) ring_->recycle(next);
    CloseHandle(complete);
}

}  // namespace koma
