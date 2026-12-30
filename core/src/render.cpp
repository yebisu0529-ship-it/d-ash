// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* The thread that makes finished pictures of decoded ones: in between, enlarged, cut, with subtitles, and in time. */

#include <algorithm>
#include <cmath>
#include <numeric>

#include "player.h"

namespace koma {

namespace {
/* How far ahead pictures are finished: soon after a start, and later. Other work can keep a card for half a second. */
constexpr i64 kAheadFirst = 300 * kMs, kAheadLater = 1000 * kMs;
constexpr i64 kRemake = 200 * kMs;              /* a changed setting shows after this time */
constexpr i64 kAstray = 2;                      /* a slip of more refreshes than this makes a new plan */
/* On a card with other work it can take a tenth of a second until it is our turn, and the turn lasts as long as there is
   work waiting. So many pictures are handed over without waiting for the first of them, and once enough are finished the
   renderer rests until a whole batch is due. */
constexpr size_t kUnderway = 16, kBurst = 24;
constexpr i64 kStartPatience = 600 * kMs;       /* a film waits this long for an effect that is just starting */
constexpr size_t kPast = 160;                   /* pictures kept to go back to, in case their times are no use */
constexpr i64 kLongestGap = 4'000'000;          /* refreshes */
/* Subtitles are painted once for a picture of the film, and again after this time while it stays. */
constexpr i64 kTextStep = 40 * kMs;
constexpr u32 kSmallestForVsr = 96;             /* pixels a side */

/* Laying subtitles over finished pictures. Everything happens on the stream of the renderer. */
class Lettering {
public:
    Lettering(SubtitleTracks& tracks, const Card& card, const Stream& stream) : tracks_(tracks), card_(card), stream_(stream) {}

    /* Gets ready for a moment. True when something else is to be seen than before. */
    bool set(i64 media_ns, const Placement& at, const SubtitleTaste& taste) {
        const RECT v = at.visible();
        const Canvas canvas{u32(v.right - v.left), u32(v.bottom - v.top), double(at.x - v.left), double(at.y - v.top), double(at.width), double(at.height)};
        if (!canvas.width || !canvas.height || !tracks_.paint(media_ns, canvas, taste, painting_)) return false;
        if (!painting_.width) return true;
        if (image_.width < painting_.width || image_.height < painting_.height) {
            stream_.wait();
            image_ = Image(std::max(image_.width, painting_.width), std::max(image_.height, painting_.height));
        }
        upload_image(painting_.pixels.data(), image_.part(0, 0, painting_.width, painting_.height), stream_);
        return true;
    }
    /* The picture with what was painted on it, or the picture itself. */
    const Image& on(const Image& picture, const Cut& cut, const Placement& at, Image& own) {
        if (!painting_.width) return picture;
        if (!own.is(picture.width, picture.height)) {
            stream_.wait();
            own = Image(picture.width, picture.height);
        }
        copy_image(picture, own, stream_);
        const RECT v = at.visible();
        card_.lay_over(image_.part(0, 0, painting_.width, painting_.height), own, i32(painting_.x + v.left - cut.place.left),
                       i32(painting_.y + v.top - cut.place.top), at.turn, stream_);
        return own;
    }

private:
    SubtitleTracks& tracks_;
    const Card& card_;
    const Stream& stream_;
    Painting painting_;
    Image image_;
};

}  // namespace

void Player::render_loop(File& f) {
    const Card& work = f.place->card;
    const Card::Use use(work);
    const Stream& stream = f.place->stream;
    Effects& effects = f.place->effects;
    const MediaInfo& info = f.media->info();
    Image between, shown, plain, grown, lettered, lettered_plain;
    Lettering letters(*f.subtitles, work, stream);

    /* Pictures on their way through the card. */
    struct Underway {
        GpuSpan smooth, upscale, output;
        GpuMark done;
    };
    std::array<Underway, kUnderway> underway;
    size_t turn = 0;

    pace::Plan plan;
    pace::Governor governor;
    pace::Cadence cadence;
    pace::Effort effort{options_[KOMA_OPT_SMOOTH], 1};
    i64 governed = 0;

    std::deque<SourceFrame> held;       /* the front is in the newest picture */
    std::deque<SourceFrame> past;       /* before it, as long as pictures of them wait to be shown */
    u32 epoch = 0;
    bool planned = false, file_end = false, over = false, front_used = false;
    i64 start = 0;                      /* where the film goes on after a jump, which can be in the middle of a picture */
    i64 until = INT64_MAX;              /* and where it ends */
    i64 last_vsync = 0, last_media = 0, slips = 0, born = 0;
    u32 run = 0;
    i64 ahead = kAheadFirst;
    Picture* picture = nullptr;

    const auto set_limit = [&] {
        const u32 pictures = u32(u64(cadence.out_mhz) * u64(ahead / kMs) / 1'000'000) + 1;
        ring_limit_ = std::clamp<u32>(pictures, 5, u32(ring_->capacity()) - 4);
    };

    /* What `shown` and `plain` hold, to skip work for a repeated picture. */
    struct Made {
        const Image* from = nullptr;
        i64 pts = -1;
        Upscale quality = Upscale::Off;
        bool operator==(const Made&) const = default;
    } shown_made, plain_made;

    /* What decides how a picture looks and when it is due. */
    struct Look {
        u32 smooth = 0, max_hz = 0, upscale = 0;
        Placement at;
        bool neural = false, compare = false;
        SubtitleTaste taste;
        i64 text_delay = 0;
        bool operator==(const Look&) const = default;
    } look;
    const auto look_now = [&] {
        Look l{options_[KOMA_OPT_SMOOTH], options_[KOMA_OPT_SMOOTH_MAX_HZ], options_[KOMA_OPT_UPSCALE], look.at};
        l.neural = options_[KOMA_OPT_NEURAL] != 0;
        l.compare = options_[KOMA_OPT_COMPARE] != 0;
        l.taste = {std::clamp(options_[KOMA_OPT_SUBTITLE_SIZE].load(), 250u, 4000u), std::min(options_[KOMA_OPT_SUBTITLE_RAISE].load(), 900u)};
        l.text_delay = i32(options_[KOMA_OPT_SUBTITLE_DELAY]) * kMs;
        /* While somebody drags the window or zooms, the pictures there are have to do. */
        if (const i64 since = resize_at_; !l.at.width || since == 0 || now_ns() - since > kResizeRest) l.at = placement(f.shape);
        return l;
    };
    /* True when it is another one than before. */
    const auto take_look = [&] {
        const Look wanted = look_now();
        if (wanted == look) return false;
        if (!(wanted.at == look.at)) {
            plain_width_ = wanted.at.plain_width();
            plain_height_ = wanted.at.plain_height();
            shown_made = plain_made = {};
        }
        look = wanted;
        return true;
    };

    /* A frame as it is wanted now: DLSS 5 keeps the untouched picture along. */
    const auto image_of = [&](const SourceFrame& s) -> const Image& { return look.neural || !s.raw ? *s.image : *s.raw; };

    const auto let_go = [&](std::deque<SourceFrame>& frames) {
        f.sources.recycle(frames.front(), stream);
        frames.pop_front();
    };
    const auto drop_front = [&] {
        past.push_back(held.front());
        held.pop_front();
        if (past.size() > kPast) let_go(past);
    };
    const Finally leave{[&] {
        ring_->finish(work, stream);
        if (picture) ring_->recycle(picture);
        for (const auto* frames : {&held, &past})
            for (const SourceFrame& s : *frames) f.sources.recycle(s);
    }};
    /* Goes back to a moment shortly after the picture on screen, so that a change shows at once and not a second later. */
    const auto rewind = [&] {
        const auto last = ring_->cut(epoch, std::max<size_t>(2, cadence.out_mhz * kRemake / kSecond / 1000));
        if (!last) return;
        last_media = last->media_ns;
        last_vsync = last->vsync + slips - last->slips;
        while (!past.empty() && (held.empty() || held.front().pts_ns > last_media)) {
            held.push_front(past.back());
            past.pop_back();
        }
        ahead = kAheadFirst;
    };
    /* A new size: the card may still work with the old image. */
    const auto renew = [&](Image& image, u32 width, u32 height) {
        if (image.is(width, height)) return false;
        stream.wait();
        image = Image(width, height);
        return true;
    };

    /* Super resolution keeps the shape of a picture. For another one it makes it large enough, and the rest is plain scaling. */
    const auto enlarge = [&](SuperResolution& vsr, const Image& in, const Image& out, Upscale quality) {
        const double kx = double(out.width) / in.width, ky = double(out.height) / in.height;
        if (std::abs(kx / ky - 1) < 0.01) return vsr.run(in, out, quality);
        const double k = std::min(std::max(kx, ky), 4.0);
        renew(grown, u32(std::lround(in.width * k)), u32(std::lround(in.height * k)));
        vsr.run(in, grown, quality);
        work.resize(grown, out, stream);
    };
    /* Makes the picture for the window and hands it over. `front` is the frame of the film it belongs to. */
    const auto deliver = [&](Picture* p, Underway& job, const Image& source, i64 source_pts, bool generated, const SourceFrame& front) {
        const Placement& at = look.at;
        const Cut c = cut(at, source.width, source.height);
        const Image piece = source.part(c.x, c.y, c.width, c.height);
        const auto quality = static_cast<Upscale>(look.upscale);
        const bool larger = c.out_width >= c.width && c.out_height >= c.height && u64(std::max(c.out_width, c.out_height)) * 100 >= u64(std::max(c.width, c.height)) * 102;
        const bool enlarges = larger && c.out_width <= c.width * 4 && c.out_height <= c.height * 4 && std::min(c.width, c.height) >= kSmallestForVsr;
        SuperResolution* upscale = nullptr;
        if (quality == Upscale::Off || !enlarges)
            effects.upscale.rest(quality == Upscale::Off ? KOMA_STAGE_OFF : KOMA_STAGE_IDLE);
        else
            upscale = effects.ask(effects.upscale);

        const Image* result = &piece;
        if (!piece.is(c.out_width, c.out_height)) {
            if (renew(shown, c.out_width, c.out_height)) shown_made = {};
            const Made want{&source, source_pts, upscale ? quality : Upscale::Off};
            if (generated || !(shown_made == want)) {
                renderer_does_ = "upscales";
                job.upscale.begin(stream);
                try {
                    if (upscale) enlarge(*upscale, piece, shown, quality);
                } catch (const std::exception& e) {
                    effects.upscale.broke(e.what());
                    upscale = nullptr;
                }
                if (!upscale) work.resize(piece, shown, stream);
                job.upscale.end(stream);
                shown_made = generated ? Made{} : want;
            }
            result = &shown;
        }
        const Image* original = nullptr;
        if (look.compare) {
            if (renew(plain, c.out_width, c.out_height)) plain_made = {};
            const Image* raw = front.raw ? front.raw : front.image;
            const Made want{raw, front.pts_ns};
            if (!(plain_made == want)) {
                work.resize(raw->part(c.x, c.y, c.width, c.height), plain, stream);
                plain_made = want;
            }
            original = &letters.on(plain, c, at, lettered_plain);
        }
        const Image& finished = letters.on(*result, c, at, lettered);
        p->film = f.shape;
        p->made_for = at;
        p->part = c.part;
        p->place = c.place;
        renderer_does_ = "hands over";
        job.output.begin(stream);
        ring_->submit(p, work, finished, original, stream);
        job.output.end(stream);
        job.done.set(stream);
    };
    /* While a picture stays, its subtitles can change: the next moment at which they do, or -1. */
    bool unseen = false;        /* they have, but that picture came too late to be shown */
    const auto next_text = [&](const SourceFrame& frame, i64 from) -> i64 {
        const i64 end = std::min(until, held.size() > 1 ? held[1].pts_ns : frame.pts_ns + frame.duration_ns);
        for (i64 t = from + kTextStep; t < end - kTextStep / 2; t += kTextStep)
            if (letters.set(t - look.text_delay, look.at, look.taste) || std::exchange(unseen, false)) return t;
        return -1;
    };

    while (!f.stop) {
        if (epoch != epoch_) {
            while (!held.empty()) let_go(held);
            while (!past.empty()) let_go(past);
            {
                std::lock_guard lock(mutex_);
                epoch = epoch_;
                start = goal_.picture ? 0 : goal_.ns;
                until = goal_.until;
            }
            planned = file_end = over = front_used = false;
            shown_made = plain_made = {};
        }
        const auto give_up = [&] { return stale(f, epoch); };

        const auto fetch = [&](size_t count) {
            while (held.size() < count && !file_end) {
                SourceFrame s;
                if (!f.sources.pop(s, give_up)) return false;
                if (s.epoch != epoch)
                    f.sources.recycle(s);
                else if (s.image)
                    held.push_back(s);
                else
                    file_end = true;
            }
            return true;
        };
        if (over && f.moves()) {
            SourceFrame s;
            if (f.sources.pop(s, give_up)) f.sources.recycle(s);
            continue;
        }

        const u32 limit = ring_limit_;
        renderer_does_ = "has enough";
        if (!picture && !(picture = ring_->acquire(limit, std::min<size_t>(kBurst, limit / 5), give_up))) continue;
        if (over) {
            /* The only picture is made anew when something about it has changed, or when super resolution has started. */
            const bool ready = look.upscale && effects.upscale.stage() == KOMA_STAGE_LOADING && effects.ask(effects.upscale);
            if (held.empty() || !(take_look() || ready)) {
                Sleep(20);
                continue;
            }
            shown_made = {};
            Underway& job = underway[turn++ % underway.size()];
            job.done.wait();
            picture->epoch = epoch;
            picture->still = true;
            deliver(std::exchange(picture, nullptr), job, *held[0].image, held[0].pts_ns, false, held[0]);
            continue;
        }
        renderer_does_ = "waits for the decoder";
        if (!fetch(planned ? 2 : 1)) continue;
        renderer_does_ = "works";

        const bool changed = take_look();
        const bool moved = (replan_.exchange(false) || changed) && planned;
        if (moved) {
            /* Another quality of frame generation takes a moment to load. The queued pictures bridge it. */
            if (FrameGeneration* g = look.smooth && f.moves() && !held.empty() ? effects.ask(effects.smooth) : nullptr) try {
                g->prepare(held.front().image->width, held.front().image->height, static_cast<Smooth>(look.smooth));
            } catch (const std::exception& e) {
                effects.smooth.broke(e.what());
            }
            rewind();
        }
        while (past.size() > 1 && past[1].pts_ns <= position_ns_) let_go(past);

        /* ---- how much work to ask for */
        const Refresh refresh = screen_->refresh();
        const u32 speed = options_[KOMA_OPT_SPEED];
        if (const i64 now = now_ns(); now - governed > 50 * kMs) {
            governed = now;
            const u32 fill = rolling_ ? u32(ring_->ready() * 1000 / std::max(limit, 1u)) : 1000;
            const pace::Effort next = governor.update(now, fill, options_[KOMA_OPT_SMOOTH]);
            if (next != effort) log(Level::Info, "smooth level %u, hold x%u", next.level, next.hold_factor);
            effort = next;
            if (fill > 900 && ahead < kAheadLater && f.place->roomy) {
                ahead = std::min(ahead * 5 / 4, kAheadLater);
                set_limit();
            }
        }
        u64 num = u64(info.fps.num) * speed, den = u64(info.fps.den) * 1000;
        const u64 common = std::gcd(num, den);
        for (num /= common, den /= common; num > UINT32_MAX || den > UINT32_MAX; num >>= 1) den >>= 1;
        const u32 max_mhz = options_[KOMA_OPT_SMOOTH_MAX_HZ] * 1000;
        const bool smooth = effort.level > 0 && f.moves();
        pace::Cadence wish = pace::choose(refresh.mhz, u32(num), u32(den), max_mhz / effort.hold_factor, smooth);
        FrameGeneration* generate = nullptr;
        if (wish.smooth) {
            generate = effects.ask(effects.smooth);
            if (!generate) wish = pace::choose(refresh.mhz, u32(num), u32(den), max_mhz, false);
        } else {
            effects.smooth.rest(options_[KOMA_OPT_SMOOTH] ? KOMA_STAGE_IDLE : KOMA_STAGE_OFF);
        }

        /* The first picture goes out at once. The next ones wait a moment for frame generation, so that the film
           starts the way it goes on. */
        if (!planned) born = now_ns();
        if (planned && !generate && !rolling_ && effects.smooth.stage() == KOMA_STAGE_LOADING && now_ns() - born < kStartPatience) {
            Sleep(4);
            continue;
        }

        /* ---- the plan */
        const bool rolling = rolling_;      /* in this order: see Phase::Sync in present.cpp */
        run = run_;
        bool astray = false;
        if (const i64 slipped = slip_total_ - slips) {
            if (planned) plan.slip(slipped);
            last_vsync += slipped;
            slips += slipped;
            astray = std::abs(slipped) > kAstray;
        }
        pace::Clock clock = read_clock();
        clock.rate_permille = speed;
        clock.running &= rolling;
        const bool first = !planned;
        if (first || moved || astray || wish.smooth != cadence.smooth || wish.hold != cadence.hold) {
            cadence = wish;
            const i64 begin = held.empty() ? start : std::max(held.front().pts_ns, start);
            if (!clock.running) {
                clock.qpc_ns = first ? now_ns() : refresh.time_of(last_vsync);
                clock.media_ns = first ? begin : last_media;
            }
            i64 from = clock.media_ns;
            if (first)
                from = begin;
            else if (cadence.smooth && clock.running)       /* what will be heard when the next picture is due */
                from = clock.at(refresh.time_of(std::max(last_vsync + cadence.hold, refresh.at_or_after(now_ns()) + 3)));
            else if (cadence.smooth)
                from = last_media + i64(cadence.hold) * refresh.period_ps / 1000 * speed / 1000;
            else if (held.size() > 1)
                from = held[1].pts_ns;
            pace::Clock basis = clock;
            if (!first && !clock.running) basis.running = true;
            plan.start(cadence, refresh, basis, from, 1);
            planned = true;
            set_limit();
        }

        Underway& job = underway[turn++ % underway.size()];
        renderer_does_ = "waits for the card";
        job.done.wait();
        renderer_does_ = "works";
        if (const float smoothing = job.smooth.take_ms(), upscale = job.upscale.take_ms(), output = job.output.take_ms(); output > 0) {
            if (smoothing > 0) ms_smooth_.add(smoothing);
            if (upscale > 0) ms_upscale_.add(upscale);
            ms_output_.add(output);
            budget_.add((smoothing + upscale + output) * float(cadence.out_mhz) / 1e6f + budget_neural_);
        }

        pace::Slot slot;
        const Image* source = nullptr;
        i64 source_pts = 0;
        bool generated = false, lettering_done = false;
        /* There is no use in a picture whose moment is over; the next one in time brings the film back in step. */
        const auto over_time = [&] { return rolling && refresh.time_of(slot.vsync) < now_ns(); };
        if (cadence.smooth) {
            slot = plan.smooth(refresh, clock);
            bool lost = false;
            while (held.size() > 1 && slot.media_ns >= held[1].pts_ns) {
                drop_front();
                if (!fetch(2)) {
                    lost = true;
                    break;
                }
            }
            if (lost) continue;
            if (over_time() && slot.media_ns < until) {
                ++skipped_;
                continue;
            }
            const bool behind = !first && held.size() == 1 && file_end && slot.media_ns >= held[0].pts_ns + held[0].duration_ns;
            if (held.empty() || slot.media_ns >= until || behind) {
                over = true;
            } else {
                const SourceFrame& a = held[0];
                const Image& front = image_of(a);
                source = &front;
                source_pts = a.pts_ns;
                if (held.size() > 1) {
                    const SourceFrame& b = held[1];
                    const pace::Pick pick = pace::locate(slot.media_ns, a.pts_ns, b.pts_ns);
                    if (pick.where == pace::Where::Second) {
                        source = &image_of(b);
                        source_pts = b.pts_ns;
                    } else if (pick.where == pace::Where::Between && generate && front.is(b.image->width, b.image->height)) {
                        renew(between, front.width, front.height);
                        renderer_does_ = "generates";
                        job.smooth.begin(stream);
                        try {
                            generate->run(front, image_of(b), pick.step, between, static_cast<Smooth>(effort.level));
                            source = &between;
                            source_pts = slot.media_ns;
                            generated = true;
                        } catch (const std::exception& e) {
                            effects.smooth.broke(e.what());
                        }
                        job.smooth.end(stream);
                    }
                }
            }
        } else {
            i64 due = -1;       /* the present picture once more, with other subtitles */
            if (front_used) {
                due = held.empty() ? -1 : next_text(held[0], std::max(last_media, held[0].pts_ns));
                lettering_done = due >= 0;
                if (due < 0 && held.size() < 2)
                    over = true;
                else if (due < 0)
                    drop_front();
            }
            if (!over && held.empty()) over = true;
            if (!over && due < 0) due = std::max(held[0].pts_ns, start);
            if (due >= until) over = true;
            if (!over) {
                const SourceFrame& a = held[0];
                front_used = true;
                slot = plan.film(refresh, clock, due, std::max<i64>(a.pts_ns + a.duration_ns - due, 0));
                if (slot.skip || over_time() || (!first && slot.vsync <= last_vsync)) {
                    ++skipped_;
                    last_media = std::max(last_media, due);
                    unseen = lettering_done;
                    continue;
                }
                source = &image_of(a);
                source_pts = a.pts_ns;
            }
        }
        if (cadence.smooth) front_used = true;

        picture->epoch = epoch;
        picture->slips = slips;
        picture->run = run;
        picture->out_mhz = cadence.out_mhz;
        picture->hold = cadence.smooth ? cadence.hold : 0;
        picture->level = cadence.smooth ? effort.level : 0;
        picture->period_ps = refresh.period_ps;
        if (over) {
            /* Not a picture but the moment when the last one has been shown long enough. */
            const i64 end = held.empty() ? last_media : held.back().pts_ns + held.back().duration_ns;
            picture->media_ns = std::max(last_media, std::min(end, until));
            const i64 rest = (picture->media_ns - last_media) * 1000 / i64(speed);
            picture->gap = u32(std::clamp<i64>(rest * 1000 / refresh.period_ps, 1, kLongestGap));
            picture->vsync = last_vsync + picture->gap;
            ring_->submit_end(std::exchange(picture, nullptr));
            continue;
        }
        picture->media_ns = slot.media_ns;
        picture->began_ns = source_pts;
        picture->vsync = slot.vsync;
        picture->gap = first ? 1 : u32(std::clamp<i64>(slot.vsync - last_vsync, 1, kLongestGap));
        last_vsync = slot.vsync;
        last_media = slot.media_ns;
        if (!lettering_done) {
            /* The frames in between are painted for the frame of the film they start from. */
            const i64 began = generated ? held[0].pts_ns : source_pts, stay = std::max<i64>(slot.media_ns - began, 0);
            letters.set(began + (stay < kTextStep * 3 / 2 ? 0 : stay / kTextStep * kTextStep) - look.text_delay, look.at, look.taste);
        }
        deliver(std::exchange(picture, nullptr), job, *source, source_pts, generated, held[0]);
    }
}

}  // namespace koma
