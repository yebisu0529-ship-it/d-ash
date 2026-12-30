// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* The threads of one open file that read it and decode it. */

#include <algorithm>
#include <cmath>

#include "chain.h"
#include "player.h"

extern "C" {
#include <libavcodec/packet.h>
}

namespace koma {

namespace {
constexpr double kReadAhead = 1.5, kReadAheadRemote = 20.0;     /* seconds of packets to keep */
constexpr size_t kReadAheadBytes = 400u << 20;
constexpr i64 kSameMoment = kMs / 2;            /* files round times to a millisecond at worst */
constexpr i64 kHole = 20 * kMs;                 /* a gap in the sound that is filled with silence */
constexpr i64 kOnKey = 700 * kMs;               /* so soon after a key picture going back means the one before it, while playing */
}  // namespace

void Player::demux_loop(File& f) {
    Media& media = *f.media;
    const int video = media.video_stream(), sound = f.sound ? -1 : media.audio_stream();
    const double ahead = media.info().remote ? kReadAheadRemote : kReadAhead;
    u32 epoch = 0;
    bool started = false, finished = false;
    /* The jump leads to the first picture that the file has there. */
    const auto to_key = [&](Goal& goal) {
        auto key = media.seek_key(goal.key > 0 ? goal.ns + kSameMoment * 2 : goal.ns + kSameMoment, goal.key);
        if (key && goal.key < 0 && goal.ns - *key <= (paused_ ? kSameMoment : kOnKey)) {
            if (const auto before = media.seek_key(*key - kMs, -1))
                key = before;
            else
                media.seek(*key);
        }
        if (key) goal.ns = std::max<i64>(*key, 0);
        return key.has_value();
    };

    while (!f.stop) {
        if (!started || epoch != epoch_) {
            Goal goal;
            {
                std::lock_guard lock(mutex_);
                epoch = epoch_;
                goal = goal_;
            }
            /* Sound that is heard later than the file says lies further in front there. */
            const i64 later = sound >= 0 ? std::max(i32(options_[KOMA_OPT_SOUND_DELAY]), 0) * kMs : 0;
            if (!(goal.key && to_key(goal)) && (started || goal.ns > 0)) media.seek(std::max<i64>(goal.ns - later, 0));
            goal.key = 0;
            if (started) f.subtitles->jumped();
            started = true;
            finished = false;
            f.video.clear();
            f.video.put({nullptr, epoch, true, goal}, 0);
            if (sound >= 0) {
                f.audio.clear();
                if (f.has_sound) f.audio.put({nullptr, epoch, true, goal}, 0);
            }
        }
        const bool hears = sound >= 0 && f.has_sound;
        const bool enough = (video < 0 || f.video.seconds() > ahead) && (!hears || f.audio.seconds() > ahead);
        if (finished || enough || f.video.bytes() + f.audio.bytes() > kReadAheadBytes) {
            Sleep(8);
            continue;
        }
        AVPacket* p = media.read();
        if (!p) {
            if (epoch != epoch_) continue;
            finished = f.read_out = true;
            f.video.put({nullptr, epoch}, 0);
            if (hears) f.audio.put({nullptr, epoch}, 0);
            continue;
        }
        const double seconds = media.packet_seconds(p);
        if (p->stream_index == video)
            f.video.put({p, epoch}, seconds);
        else if (hears && p->stream_index == sound)
            f.audio.put({p, epoch}, seconds);
        else {
            if (f.subtitles->has(p->stream_index)) f.subtitles->add(p);
            av_packet_free(&p);
        }
    }
}

void Player::sound_demux_loop(File& f) {
    Media& media = *f.sound;
    const double ahead = media.info().remote ? kReadAheadRemote : kReadAhead;
    u32 epoch = 0;
    bool finished = false;
    while (!f.stop) {
        if (epoch != epoch_) {
            Goal goal;
            {
                std::lock_guard lock(mutex_);
                epoch = epoch_;
                goal = goal_;
            }
            if (goal.picture || goal.key)
                while (!f.where_found(epoch, goal.ns) && !stale(f, epoch)) Sleep(1);
            if (stale(f, epoch)) continue;
            media.seek(std::max<i64>(goal.ns - i32(options_[KOMA_OPT_SOUND_DELAY]) * kMs, 0));
            goal.key = 0;
            finished = false;
            f.audio.clear();
            f.audio.put({nullptr, epoch, true, goal}, 0);
        }
        if (finished || f.audio.seconds() > ahead || f.audio.bytes() > kReadAheadBytes) {
            Sleep(8);
            continue;
        }
        AVPacket* p = media.read();
        if (p && p->stream_index != media.audio_stream()) {
            av_packet_free(&p);
        } else {
            finished = p == nullptr;
            if (finished) f.sound_read_out = true;
            f.audio.put({p, epoch}, p ? media.packet_seconds(p) : 0);
        }
    }
}

void Player::video_loop(File& f) {
    const Card& work = f.place->card;
    Effects& effects = f.place->effects;
    const Card::Use use(work);
    const Stream& stream = f.place->decoding;
    VideoDecoder decoder(*f.media, work, stream);
    GpuSpan span, span_neural;
    NeuralChain chain(work, stream);
    Image full;
    const Finally settle{[&] { cuStreamSynchronize(stream); }};
    u32 epoch = 0;
    Goal goal;
    bool searching = false;     /* for the picture that the goal means */
    const MediaInfo& info = f.media->info();

    const auto enhance = [&](SourceFrame& s) {
        const u32 strength = options_[KOMA_OPT_NEURAL];
        NeuralRendering* neural = nullptr;
        if (strength)
            neural = effects.ask(effects.neural);
        else
            effects.neural.rest(KOMA_STAGE_OFF);
        if (!neural) return chain.cut();
        /* The untouched picture stays with it, for the comparison and for switching DLSS 5 off at once. */
        if ((s.raw = f.sources.acquire(s.image->width, s.image->height, [&] { return stale(f, epoch); })))
            copy_image(*s.image, *s.raw, stream);
        try {
            span_neural.begin(stream);
            chain.run(*neural, *s.image, float(strength) / 1000.0f);
            span_neural.end(stream);
        } catch (const std::exception& e) {
            effects.neural.broke(e.what());
        }
    };

    const auto convert = [&](const DecodedPicture& d, SourceFrame& s) {
        const u32 w = d.view.width, h = d.view.height;
        u32 out_w = plain_width_, out_h = plain_height_;
        if (!out_w || !out_h) {
            const Placement at = placement(f.shape);
            out_w = at.plain_width();
            out_h = at.plain_height();
        }
        /* A picture larger than its place is reduced first: everything after costs less and nothing is lost. */
        const bool shrink = u64(w) * h > u64(out_w) * out_h && w >= out_w && h >= out_h;
        decoder_does_ = "waits for the renderer";
        SourceImage* image = f.sources.acquire(shrink ? out_w : w, shrink ? out_h : h, [&] { return stale(f, epoch); });
        if (!image) return false;
        decoder_does_ = "converts";
        span.begin(stream);
        if (shrink) {
            if (!full.is(w, h)) full = Image(w, h);
            work.yuv_to_rgba(d.view, full, d.color, stream);
            work.resize(full, *image, stream);
        } else {
            work.yuv_to_rgba(d.view, *image, d.color, stream);
        }
        span.end(stream);
        stream.wait();
        s = {image, nullptr, d.pts_ns, d.duration_ns, epoch};
        return true;
    };
    const auto deliver = [&](SourceFrame s) {
        enhance(s);
        stream.wait();
        if (const float ms = span_neural.take_ms(); ms > 0) {
            ms_neural_.add(ms);
            budget_neural_ = ms * float(info.fps.value()) / 1000.0f;
        } else {
            budget_neural_ = 0.0f;
        }
        f.sources.push(s);
    };

    const auto show = [&](const DecodedPicture& d) {
        if (std::exchange(searching, false)) f.found(epoch, d.pts_ns);
        SourceFrame s;
        if (convert(d, s)) deliver(s);
    };

    /* After a jump the first picture is the one on screen at the wanted moment, the last that starts before it, or one that
       comes later. Only the next frame tells which the first one is; durations in files are too rough to rely on. Until then
       frames are only put aside, not converted. */
    const auto emit = [&] {
        if (searching) {
            const bool later = decoder.pts_ns() > goal.ns + kSameMoment;
            if (!later || goal.after > 1) {
                goal.after -= later;
                return decoder.keep();
            }
            if (!goal.after && decoder.has_kept()) show(decoder.kept());
            decoder.forget();
        }
        show(decoder.picture());
    };

    const auto next_packet = [&] {
        decoder_does_ = "waits for the file";
        return f.video.take();
    };
    while (auto item = next_packet()) {
        if (item->flush) {
            epoch = item->epoch;
            goal = item->goal;
            searching = true;
            decoder.flush(goal.ns);
            chain.cut();
            continue;
        }
        if (item->epoch != epoch || stale(f, epoch)) {
            av_packet_free(&item->packet);
            continue;
        }
        const i64 begin = now_ns();
        decoder_does_ = "decodes";
        decoder.send(item->packet);
        const bool end = item->packet == nullptr;
        av_packet_free(&item->packet);
        i64 spent = now_ns() - begin;
        for (;;) {
            const i64 a = now_ns();
            decoder_does_ = "decodes";
            const bool more = decoder.next();
            spent += now_ns() - a;
            if (!more || stale(f, epoch)) break;
            ms_decode_.add(float(double(spent) / 1e6) + span.take_ms());
            spent = 0;
            emit();
        }
        if (end && !stale(f, epoch)) {
            if (decoder.has_kept()) show(decoder.kept());
            decoder.forget();
            if (std::exchange(searching, false)) f.found(epoch, goal.ns);
            f.sources.push({nullptr, nullptr, 0, 0, epoch});
        }
    }
}

/* Without moving pictures the cover, or black, is the film. It has no length of its own: it stays until the sound is over. */
void Player::still_loop(File& f) {
    const Card::Use use(f.place->card);
    const Stream& stream = f.place->decoding;
    const Still black{32, 18, std::vector<u8>(32 * 18 * 4, 0)};
    const Still& picture = f.cover ? *f.cover : black;
    while (auto item = f.video.take()) {
        av_packet_free(&item->packet);
        if (!item->flush) continue;
        const u32 epoch = item->epoch;
        f.found(epoch, item->goal.ns);
        SourceImage* image = f.sources.acquire(picture.width, picture.height, [&] { return stale(f, epoch); });
        if (!image) continue;
        upload_image(picture.rgba.data(), *image, stream);
        stream.wait();
        f.sources.push({image, nullptr, item->goal.ns, 0, epoch});
        f.sources.push({nullptr, nullptr, 0, 0, epoch});
    }
}

void Player::sound_loop(File& f) {
    const KomaAudioSink& sink = host_.audio;
    const Media& media = f.heard();
    const auto wanted = [&] { return SoundShape{options_[KOMA_OPT_SPEED], options_[KOMA_OPT_SOUND_EVEN] != 0}; };
    const auto make_decoder = [&] { return std::make_unique<SoundDecoder>(media, media.audio_stream(), f.sound_rate, f.sound_channels, wanted()); };
    auto decoder = make_decoder();
    u32 epoch = 0;
    i64 heard = 0;              /* media time up to which the sink has got sound */
    i64 delay = 0;              /* media time is so much later than the time in the file */
    i64 until = INT64_MAX;
    bool over = false;          /* nothing more is wanted in this epoch */
    const std::vector<float> silence(size_t(f.sound_rate / 10) * f.sound_channels, 0.0f);

    const auto frames_to = [&](i64 length_ns) { return length_ns * f.sound_rate / 1'000'000 / i64(decoder->shape().speed); };
    /* Hands samples over at the pace the sink takes them. False when something new has started. */
    const auto push = [&](const float* samples, u32 frames) {
        const i64 speed = decoder->shape().speed;
        for (u32 done = 0; done < frames && !stale(f, epoch);) {
            u32 taken = 0;
            {
                std::lock_guard lock(sink_mutex_);
                if (stale(f, epoch)) return false;
                taken = sink.push(sink.ctx, samples + size_t(done) * f.sound_channels, frames - done, heard, u32(speed));
                if (taken) f.sound_begun = true;
            }
            done += taken;
            heard += i64(taken) * speed * 1'000'000 / f.sound_rate;
            if (done < frames) Sleep(10);
        }
        return !stale(f, epoch);
    };
    const auto finish = [&] {
        over = true;
        std::lock_guard lock(sink_mutex_);
        if (stale(f, epoch)) return;
        sink.finish(sink.ctx);
        f.sound_over = true;
    };

    while (auto item = f.audio.take()) {
        if (item->flush) {
            epoch = item->epoch;
            if (wanted() != decoder->shape()) decoder = make_decoder();
            delay = i32(options_[KOMA_OPT_SOUND_DELAY]) * kMs;
            until = item->goal.until;
            over = false;
            heard = item->goal.ns;
            if (item->goal.picture)
                while (!f.where_found(epoch, heard) && !stale(f, epoch)) Sleep(1);
            decoder->flush(heard - delay);
            continue;
        }
        if (over || item->epoch != epoch || stale(f, epoch)) {
            av_packet_free(&item->packet);
            continue;
        }
        decoder->send(item->packet);
        const bool end = item->packet == nullptr;
        av_packet_free(&item->packet);
        while (auto block = over ? std::nullopt : decoder->receive()) {
            const i64 at = block->pts_ns + delay;
            /* A hole in the sound is heard as silence. Without it everything after the hole would come too early. */
            if (const i64 hole = std::min(at, until) - heard; hole > kHole) {
                i64 frames = frames_to(hole);
                while (frames > 0 && push(silence.data(), u32(std::min<i64>(frames, f.sound_rate / 10)))) frames -= f.sound_rate / 10;
            }
            heard = std::min(at, until);
            const i64 room = until == INT64_MAX ? block->frames : frames_to(until - heard);
            if (!push(block->samples, u32(std::min<i64>(block->frames, room)))) break;
            if (room <= block->frames && until != INT64_MAX) finish();
        }
        if (end && !over) finish();
    }
}

}  // namespace koma
