// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Writes a film with the effects into a new file. docs/CONTRACT.md, section 3, says how it is called and what it says. */
#include <algorithm>
#include <cmath>
#include <mutex>
#include <string>

#include "chain.h"
#include "pace.h"
#include "sources.h"
#include "vfx.h"
#include "writer.h"

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
}

using namespace koma;

namespace {

struct Order {
    std::string film, file, runtime;
    std::string sound_file;         /* the sound comes from here instead of the film */
    u32 size = 0, rate = 0;
    Smooth smooth = Smooth::High;
    Upscale upscale = Upscale::Ultra;
    float neural = 0;
    FilmWriter::Codec codec = FilmWriter::Codec::H264;
    std::optional<int> sound;       /* a track, or -1 for none */
    i64 from_ns = 0, to_ns = INT64_MAX;
    int card = -1;
    u32 quality = 0;
    bool hurry = false;
    std::optional<u64> replaces;    /* when the file was written that may be lost, 0 for none; by default the one that is there */
};

std::atomic<bool> stopped{false};
struct Stopped {};
void go_on() {
    if (stopped) throw Stopped{};
}
/* Damage in the film is told in the log and lived with. Anything else must not end in a file that looks complete. */
void go_on(const Trouble& trouble) {
    go_on();
    if (!trouble.failure.empty()) fail("%s", trouble.failure.c_str());
}

/* One line to whoever has started this. Nobody may be there any more, and that does not matter. */
void say(const char* format, ...) {
    char line[1200];
    va_list args;
    va_start(args, format);
    int n = std::vsnprintf(line, sizeof line - 1, format, args);
    va_end(args);
    n = std::clamp(n, 0, int(sizeof line) - 2);
    for (int i = 0; i < n; ++i)
        if (line[i] == '\n' || line[i] == '\r') line[i] = ' ';
    line[n++] = '\n';
    DWORD written;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), line, DWORD(n), &written, nullptr);
}

Order parse(int argc, wchar_t** argv) {
    Order o;
    std::vector<std::string> names;
    for (int i = 1; i < argc; ++i) {
        const std::string key = narrow(argv[i]);
        if (key.rfind("--", 0) != 0) {
            names.push_back(key);
            continue;
        }
        if (i + 1 >= argc) fail("%s needs a value", key.c_str());
        const std::string value = narrow(argv[++i]);
        const auto number = [&] {
            char* end = nullptr;
            const double v = std::strtod(value.c_str(), &end);
            if (end == value.c_str() || *end || !std::isfinite(v)) fail("%s is not a number: %s", key.c_str(), value.c_str());
            return v;
        };
        const auto one_of = [&](std::initializer_list<int> allowed) {
            const double v = number();
            for (const int a : allowed)
                if (v == a) return u32(a);
            fail("%s cannot be %s", key.c_str(), value.c_str());
        };
        if (key == "--size") o.size = one_of({0, 1440, 2160});
        else if (key == "--rate") o.rate = one_of({0, 60, 120});
        else if (key == "--smooth") o.smooth = static_cast<Smooth>(one_of({1, 2, 3}));
        else if (key == "--upscale") o.upscale = static_cast<Upscale>(one_of({0, 1, 2, 3}));
        else if (key == "--neural") o.neural = float(std::clamp(number(), 0.0, 1000.0) / 1000.0);
        else if (key == "--codec" && value == "h264") o.codec = FilmWriter::Codec::H264;
        else if (key == "--codec" && value == "hevc") o.codec = FilmWriter::Codec::Hevc;
        else if (key == "--codec" && value == "av1") o.codec = FilmWriter::Codec::Av1;
        else if (key == "--sound") o.sound = int(number());
        else if (key == "--sound-file") o.sound_file = value;
        else if (key == "--from") o.from_ns = i64(std::max(0.0, number()) * 1e9);
        else if (key == "--to") o.to_ns = i64(std::max(0.0, number()) * 1e9);
        else if (key == "--card") o.card = int(number());
        else if (key == "--hurry") o.hurry = one_of({0, 1}) != 0;
        else if (key == "--replaces") o.replaces = std::strtoull(value.c_str(), nullptr, 10);
        else if (key == "--quality") o.quality = u32(std::clamp(number(), 0.0, 63.0));
        else if (key == "--runtime") o.runtime = value;
        else fail("unknown option %s %s", key.c_str(), value.c_str());
    }
    if (names.size() != 2) fail("a film and a new file are needed");
    o.film = names[0];
    o.file = names[1];
    if (o.from_ns >= o.to_ns) fail("the part ends before it begins");
    return o;
}

std::wstring full_path(const std::string& path) {
    wchar_t full[32768] = {};
    GetFullPathNameW(widen(path).c_str(), DWORD(std::size(full)), full, nullptr);
    return full;
}

using About = BY_HANDLE_FILE_INFORMATION;
std::optional<About> about(const std::wstring& path) {
    const HANDLE h = CreateFileW(path.c_str(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
    if (h == INVALID_HANDLE_VALUE) return std::nullopt;
    About out{};
    const bool good = GetFileInformationByHandle(h, &out);
    CloseHandle(h);
    return good ? std::optional(out) : std::nullopt;
}

/* Two names can mean the same file, so the disk is asked. */
bool same_file(const std::optional<About>& a, const std::optional<About>& b) {
    return a && b && a->dwVolumeSerialNumber == b->dwVolumeSerialNumber && a->nFileIndexHigh == b->nFileIndexHigh && a->nFileIndexLow == b->nFileIndexLow;
}

/* When a file was written last, in the ticks of Windows; 0 when there is none. */
u64 written(const std::wstring& path) {
    const auto file = about(path);
    return file ? (u64(file->ftLastWriteTime.dwHighDateTime) << 32) | file->ftLastWriteTime.dwLowDateTime : 0;
}

/* `film.mp4` becomes `film (2).mp4`. */
std::wstring numbered(const std::wstring& file, int n) {
    const size_t dot = file.find_last_of(L"./\\");
    const size_t at = dot != std::wstring::npos && file[dot] == L'.' ? dot : file.size();
    return file.substr(0, at) + L" (" + std::to_wstring(n) + L")" + file.substr(at);
}

/* As long as the film is not being written, a stop ends the program on the spot: starting the effects takes seconds and
   cannot be interrupted. */
struct Beginning {
    std::mutex mutex;
    std::wstring draft;             /* the empty file that waits for the film */
    bool over = false;

    void stop() {
        std::lock_guard lock(mutex);
        if (over) return;
        if (!draft.empty()) DeleteFileW(draft.c_str());
        TerminateProcess(GetCurrentProcess(), 2);
    }
    void end() {
        std::lock_guard lock(mutex);
        go_on();
        over = true;
    }
} beginning;

/* The new file while it is being written, under a name that was free. It goes away again unless it is finished. */
class Draft {
public:
    Draft(const std::wstring& file, std::optional<u64> replaces) : file_(file), may_go_(replaces ? *replaces : written(file)) {
        std::lock_guard lock(beginning.mutex);
        if (agreed()) {
            /* It must be replaceable, and better to know that now than after an hour. */
            const HANDLE old = CreateFileW(file.c_str(), DELETE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, 0, nullptr);
            if (old != INVALID_HANDLE_VALUE)
                CloseHandle(old);
            else if (GetLastError() == ERROR_SHARING_VIOLATION)
                fail("the file is in use, so it cannot be replaced: %s", narrow(file.c_str()).c_str());
        }
        HANDLE own = INVALID_HANDLE_VALUE;
        for (int n = 0; own == INVALID_HANDLE_VALUE; ++n) {
            path_ = file + (n ? L"." + std::to_wstring(n) : L"") + L".part";
            own = CreateFileW(path_.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
            if (const DWORD e = GetLastError(); own == INVALID_HANDLE_VALUE && (e != ERROR_FILE_EXISTS || n == 99))
                fail("the new file cannot be written (%lu): %s", e, narrow(path_.c_str()).c_str());
        }
        CloseHandle(own);
        beginning.draft = path_;
        say("part %s", path().c_str());
    }
    ~Draft() {
        if (!finished_) DeleteFileW(path_.c_str());
    }
    Draft(const Draft&) = delete;
    Draft& operator=(const Draft&) = delete;
    std::string path() const { return narrow(path_.c_str()); }

    /* Gives it its name and returns that. When somebody else has taken the name, the film gets a free one beside it. */
    std::wstring finish() {
        finished_ = true;           /* the work is done, so it stays in any case */
        std::wstring name = file_;
        for (int tries = 0, number = 1;;) {
            const bool replace = name == file_ && agreed();
            if (MoveFileExW(path_.c_str(), name.c_str(), replace ? MOVEFILE_REPLACE_EXISTING : 0)) break;
            const DWORD e = GetLastError();
            if (!replace && (e == ERROR_ALREADY_EXISTS || e == ERROR_FILE_EXISTS) && number < 999) {
                name = numbered(file_, ++number);
                continue;
            }
            /* Others, like a virus scanner, can keep a file for a moment. */
            if (++tries > 20) fail("the finished file could not get its name (%lu) and is now called %s", e, path().c_str());
            Sleep(100);
        }
        if (name != file_) say("named %s", narrow(name.c_str()).c_str());
        return name;
    }

private:
    /* Whoever wanted the film has agreed to lose the file that was there then, and no other one. */
    bool agreed() const { return may_go_ && written(file_) == may_go_; }

    const std::wstring file_;
    const u64 may_go_;
    std::wstring path_;
    bool finished_ = false;
};

int least_busy_card(int needs) {
    int best = 0;
    float least = 1e9f;
    for (const CardLoad& c : card_loads()) {
        const float score = c.busy + (c.free_bytes < 8'000'000'000ull ? 10.0f : 0.0f) + (c.generation < needs ? 20.0f : 0.0f);
        if (score < least) least = score, best = c.ordinal;
    }
    return best;
}

/* Films with 1000/1001 rates get such a rate again: then generated pictures fall on the same moments between the real ones
   over and over, and now and then a real one comes through. */
Rational output_rate(u32 wish, Rational source) {
    if (wish == 0) return source;
    return source.den == 1001 ? Rational{wish * 1000, 1001} : Rational{wish, 1};
}

/* Brings the sound of the film to the writer, always a little ahead of the pictures. */
class SoundFeed {
public:
    /* Sound from another file ends with the film. */
    SoundFeed(const Order& order, i64 film_ns, FilmWriter& writer)
        : order_(order), writer_(writer), to_ns_(order.sound_file.empty() ? order.to_ns : std::min(order.to_ns, film_ns)) {
        if (order.sound == -1) return;
        const bool own = order.sound_file.empty();
        media_ = std::make_unique<Media>(own ? Origin{order.film} : Origin{order.sound_file, "", -1, 0, true}, [] { return stopped.load(); });
        track_ = order.sound.value_or(media_->audio_stream());
        if (track_ < 0) {
            media_.reset();
            return;
        }
        const auto& tracks = media_->info().audio;
        if (std::none_of(tracks.begin(), tracks.end(), [&](const TrackInfo& t) { return t.id == track_; })) fail("the film has no sound track %d", track_);
        AVStream* s = media_->stream(track_);
        media_->only(track_);
        if (s->codecpar->codec_id == AV_CODEC_ID_AAC) {
            writer.copy_sound(s);
        } else {
            rate_ = u32(std::clamp(s->codecpar->sample_rate, 8000, 96000));
            channels_ = u32(std::clamp(s->codecpar->ch_layout.nb_channels, 1, 6));
            decoder_ = std::make_unique<SoundDecoder>(*media_, track_, rate_, channels_, SoundShape{});
            decoder_->flush(order.from_ns);
            writer.encode_sound(rate_, channels_);
            say("note the sound is converted from %s to aac", avcodec_get_name(s->codecpar->codec_id));
        }
        if (order.from_ns > 0) media_->seek(order.from_ns);
        done_ns_ = order.from_ns;
    }

    /* Everything up to this time of the film. */
    void until(i64 time_ns) {
        while (media_ && done_ns_ < std::min(time_ns, to_ns_)) {
            AVPacket* p = media_->read();
            go_on(media_->trouble());
            if (!p) {
                if (decoder_) {
                    decoder_->send(nullptr);
                    convert();
                }
                media_.reset();
                return;
            }
            if (p->stream_index != track_) {
                av_packet_free(&p);
                continue;
            }
            if (decoder_) {
                decoder_->send(p);
                av_packet_free(&p);
                convert();
                continue;
            }
            const AVRational unit = media_->stream(track_)->time_base;
            const i64 at = p->pts == AV_NOPTS_VALUE ? done_ns_ : av_rescale_q(p->pts, unit, AVRational{1, 1'000'000'000}) - media_->start_ns();
            done_ns_ = std::max(done_ns_, at);
            /* Sound from before the first picture is only wanted when the film itself begins with it. */
            if ((order_.from_ns > 0 && at < order_.from_ns) || at >= to_ns_) {
                av_packet_free(&p);
                continue;
            }
            writer_.sound(p, media_->start_ns() + order_.from_ns);
        }
    }

private:
    /* Where a moment of the film lies in the new track. */
    i64 place(i64 time_ns) const { return time_ns == INT64_MAX ? INT64_MAX : av_rescale(time_ns - order_.from_ns, rate_, kSecond); }
    void convert() {
        while (auto block = decoder_->receive()) {
            /* The new track has no holes, so holes of the old one become silence. Where the old one goes back, that part is
               left out. Less than a hundredth of a second is only a matter of rounding. */
            const i64 off = place(std::min(block->pts_ns, to_ns_)) - frames_;
            if (off > rate_ / 100) {
                const std::vector<float> silence(size_t(rate_) * channels_, 0.0f);
                for (i64 hole = off; hole > 0; hole -= rate_) give(silence.data(), std::min<i64>(hole, rate_));
            }
            const i64 skip = off < -i64(rate_ / 100) ? std::min<i64>(-off, block->frames) : 0;
            give(block->samples + size_t(skip) * channels_, block->frames - skip);
            done_ns_ = std::max(done_ns_, block->pts_ns);
        }
        go_on(decoder_->trouble());
    }
    /* Nothing behind the end. */
    void give(const float* samples, i64 frames) {
        go_on();
        const i64 n = std::min(frames, place(to_ns_) - frames_);
        if (n <= 0) return;
        writer_.sound(samples, u32(n));
        frames_ += n;
    }

    const Order& order_;
    FilmWriter& writer_;
    const i64 to_ns_;
    std::unique_ptr<Media> media_;
    std::unique_ptr<SoundDecoder> decoder_;
    int track_ = -1;
    u32 rate_ = 0, channels_ = 0;
    i64 frames_ = 0;            /* given to the encoder */
    i64 done_ns_ = 0;
};

/* Decodes on a thread of its own and hands pictures over in order, with DLSS 5 where it is wanted. */
class Pictures {
public:
    Pictures(const Order& order, Media& media, const Card& card)
        : order_(order), card_(card), stream_(card),
          neural_(order.neural > 0 ? std::make_unique<NeuralRendering>(order.runtime, card, stream_) : nullptr) {
        worker_.start(L"koma decode", [this, &media] { run(media); }, [this](const char* e) {
            error_ = e;
            broken_ = true;
            queue_.wake();
        });
    }
    ~Pictures() {
        over_ = true;
        queue_.wake();
        worker_.join();
        const Card::Use use(card_);
        cuStreamSynchronize(stream_);
        queue_.release();
    }
    /* Nothing at the end. */
    std::optional<SourceFrame> next() {
        SourceFrame s;
        const bool got = queue_.pop(s, [this] { return broken_.load(); });
        go_on();
        if (!got) fail("%s", error_.c_str());
        if (s.image) return s;
        end_ns_ = s.pts_ns;
        return std::nullopt;
    }
    /* Then: when the last picture is over. */
    i64 end_ns() const { return end_ns_; }
    void give_back(const SourceFrame& s, CUstream reader) { queue_.recycle(s, reader); }

private:
    void run(Media& media) {
        const Card::Use use(card_);
        VideoDecoder decoder(media, card_, stream_);
        NeuralChain chain(card_, stream_);
        const auto give_up = [this] { return over_ || stopped; };
        if (order_.from_ns > 0) media.seek(order_.from_ns);
        decoder.flush(order_.from_ns);
        i64 end_ns = order_.from_ns;
        const auto hand_over = [&](const DecodedPicture& d) {
            SourceImage* image = queue_.acquire(d.view.width, d.view.height, give_up);
            if (!image) return;
            card_.yuv_to_rgba(d.view, *image, d.color, stream_);
            if (neural_) chain.run(*neural_, *image, order_.neural);
            stream_.wait();
            queue_.push({image, nullptr, d.pts_ns, d.duration_ns, 0});
            end_ns = d.pts_ns + d.duration_ns;
            if (end_ns <= order_.from_ns) end_ns = order_.from_ns + d.duration_ns;
        };
        /* A part begins with the picture that is on screen at its first moment and can have begun long before. Only the
           next one tells which that is. */
        bool begun = false;
        for (bool end = false; !end && !give_up();) {
            AVPacket* p = media.read();
            if (p && p->stream_index != media.video_stream()) {
                av_packet_free(&p);
                continue;
            }
            end = p == nullptr;
            decoder.send(p);
            av_packet_free(&p);
            while (!give_up() && decoder.next()) {
                if (!begun && decoder.pts_ns() <= order_.from_ns + kMs / 2) {
                    decoder.keep();
                    continue;
                }
                if (!std::exchange(begun, true) && decoder.has_kept()) hand_over(decoder.kept());
                decoder.forget();
                if (decoder.pts_ns() >= order_.to_ns) {
                    end_ns = order_.to_ns;
                    end = true;
                    break;
                }
                hand_over(decoder.picture());
            }
            if (!give_up())
                for (const Trouble* t : {&media.trouble(), &decoder.trouble()}) go_on(*t);
        }
        if (decoder.has_kept()) hand_over(decoder.kept());
        /* In any case, because somebody waits for it. */
        queue_.push({nullptr, nullptr, std::min(end_ns, order_.to_ns), 0, 0});
    }

    const Order& order_;
    const Card& card_;
    const Stream stream_;
    const std::unique_ptr<NeuralRendering> neural_;
    SourceQueue queue_{20};
    std::atomic<bool> over_{false}, broken_{false};
    std::string error_;
    i64 end_ns_ = 0;
    Worker worker_;
};

/* Tells how far the work is, about four times a second. */
class Progress {
public:
    explicit Progress(i64 length_ns) : length_ns_(length_ns) {}
    void at(i64 film_ns) {
        ++pictures_;
        const i64 now = now_ns();
        if (!begin_) begin_ = last_ = now;
        if (now - last_ < 250 * kMs) return;
        const double done = length_ns_ > 0 ? std::clamp(double(film_ns) / double(length_ns_), 0.0, 1.0) : 0.0;
        const double seconds = double(now - begin_) / 1e9, rate = double(pictures_ - before_) / (double(now - last_) / 1e9);
        smooth_ = smooth_ == 0 ? rate : smooth_ + (rate - smooth_) * 0.2;
        const double left = done > 0.002 && seconds > 1 ? seconds * (1 - done) / done : -1;
        say("progress %d %.1f %.0f", int(done * 1000), smooth_, left);
        last_ = now;
        before_ = pictures_;
    }

private:
    const i64 length_ns_;
    i64 begin_ = 0, last_ = 0;
    u64 pictures_ = 0, before_ = 0;
    double smooth_ = 0;
};

void work(const Order& order, const std::string& part) {
    const Card card(order.card >= 0 ? order.card : least_busy_card(order.neural > 0 ? kCanNeural : order.rate ? kCanSmooth : 0));
    const Card::Use use(card);
    Media media({order.film}, [] { return stopped.load(); });
    const MediaInfo& info = media.info();
    if (media.video_stream() < 0) fail("there are no moving pictures in it");
    if (info.duration_ns > 0 && order.from_ns >= info.duration_ns) fail("the part begins behind the end of the film");
    const VfxLibrary library(order.runtime);

    /* Square pixels, both sides even, never smaller than the film. */
    const u32 low = std::min(info.shape.width, info.shape.height);
    const double grow = order.size > low ? double(order.size) / low : 1.0;
    const u32 width = u32(std::lround(info.shape.width * grow / 2)) * 2, height = u32(std::lround(info.shape.height * grow / 2)) * 2;
    if (order.codec == FilmWriter::Codec::H264 && std::max(width, height) > 4096) fail("H.264 ends at 4096 pixels, this would be %ux%u", width, height);
    const Rational rate = output_rate(order.rate, info.fps);

    /* The effects start one after the other, because NVIDIA's runtime starts them all. */
    const Stream stream(card);
    std::unique_ptr<FrameGeneration> between;
    std::unique_ptr<SuperResolution> sharpen;
    if (order.rate) between = std::make_unique<FrameGeneration>(library, card, stream);
    if (order.upscale != Upscale::Off && grow > 1.02) sharpen = std::make_unique<SuperResolution>(library, card, stream);
    if (sharpen && grow > 4) say("note super resolution ends at four times the size, the rest is scaled");
    Pictures pictures(order, media, card);

    FilmWriter writer(part, card, width, height, rate, order.codec, order.quality, [] { return stopped.load(); });
    SoundFeed sound(order, info.duration_ns > 0 ? info.duration_ns : INT64_MAX, writer);
    beginning.end();
    writer.turn(info.shape.turn);
    writer.begin();

    const i64 begin = order.from_ns, end = std::min(order.to_ns, info.duration_ns > 0 ? info.duration_ns : INT64_MAX);
    Progress progress(end == INT64_MAX ? 0 : end - begin);
    Image made, large, final;
    const Finally settle{[&] { cuStreamSynchronize(stream); }};     /* before any of the above goes away */
    const auto renew = [&](Image& image, u32 w, u32 h) {
        if (image.is(w, h)) return;
        stream.wait();
        image = Image(w, h);
    };
    const auto write = [&](const Image& picture, i64 at_ns, i64 duration_ns) {
        go_on();
        const Image* p = &picture;
        if (sharpen) {
            const u32 w = std::min(width, p->width * 4), h = std::min(height, p->height * 4);
            renew(large, w, h);
            sharpen->run(*p, large, order.upscale);
            p = &large;
        }
        if (!p->is(width, height)) {
            renew(final, width, height);
            card.resize(*p, final, stream);
            p = &final;
        }
        writer.picture(*p, at_ns, duration_ns, stream);
        progress.at(at_ns);
        sound.until(begin + at_ns + kSecond);
    };

    std::optional<SourceFrame> a = pictures.next(), b = a ? pictures.next() : std::nullopt;
    if (!a) fail("no picture could be decoded");
    if (!between) {
        /* Every picture of the film as it is, only in order. Many files round times to a millisecond; where that is all
           that parts them from an even rate, they get the even times. */
        constexpr i64 kLeast = 100'000;
        const i64 unit = i64(info.fps.den) * kSecond;
        const auto due = [&](i64 pts_ns) {
            const i64 at = std::max<i64>(pts_ns - begin, 0), even = av_rescale(av_rescale(at, info.fps.num, unit), unit, info.fps.num);
            return std::abs(even - at) <= kMs ? even : at;
        };
        for (i64 at = due(a->pts_ns); a;) {
            const i64 next = std::max(due(b ? b->pts_ns : pictures.end_ns()), at + kLeast);
            write(*a->image, at, next - at);
            pictures.give_back(*a, stream);
            at = next;
            a = b;
            if (b) b = pictures.next();
        }
    } else {
        const auto due = [&](i64 n) { return av_rescale(n, i64(rate.den) * kSecond, rate.num); };
        for (i64 n = 0;; ++n) {
            const i64 at = due(n), t = begin + at;
            while (b && t >= b->pts_ns) {
                pictures.give_back(*a, stream);
                a = b;
                b = pictures.next();
            }
            if (!b && t >= pictures.end_ns()) break;
            const Image* p = a->image;
            if (b) {
                const pace::Pick pick = pace::locate(t, a->pts_ns, b->pts_ns);
                if (pick.where == pace::Where::Second) p = b->image;
                if (pick.where == pace::Where::Between && a->image->is(b->image->width, b->image->height)) {
                    renew(made, a->image->width, a->image->height);
                    between->run(*a->image, *b->image, pick.step, made, order.smooth);
                    p = &made;
                }
            }
            /* The last picture ends with the film, or where the part ends. */
            const i64 next = due(n + 1), end_ns = b ? next : std::min(next, pictures.end_ns() - begin);
            write(*p, at, std::max<i64>(end_ns - at, 100'000));
        }
        pictures.give_back(*a, stream);
    }
    sound.until(order.sound_file.empty() ? INT64_MAX : pictures.end_ns());
    say("progress 999 0 -1");
    writer.finish();
}

BOOL WINAPI on_console(DWORD) {
    stopped = true;
    Sleep(5000);
    return TRUE;
}

int run(int argc, wchar_t** argv) {
    send_log_to(nullptr, [](void*, i32 level, const char* line) {
        if (level < 2) say("note %s", line);
    });
    SetConsoleCtrlHandler(on_console, TRUE);
    std::thread([] {
        std::string heard;
        char text[64];
        for (DWORD n = 0; ReadFile(GetStdHandle(STD_INPUT_HANDLE), text, sizeof text, &n, nullptr) && n > 0;) {
            heard.append(text, n);
            if (heard.find("stop") == std::string::npos) continue;
            stopped = true;
            beginning.stop();
        }
    }).detach();

    try {
        Order order = parse(argc, argv);
        const std::wstring film = full_path(order.film), file = full_path(order.file);
        if (same_file(about(film), about(file))) fail("the new file would replace the film");
        if (order.runtime.empty()) {
            wchar_t self[MAX_PATH] = {};
            GetModuleFileNameW(nullptr, self, MAX_PATH);
            const std::string exe = narrow(self);
            order.runtime = exe.substr(0, exe.find_last_of("\\/")) + "\\nvidia";
        } else {
            order.runtime = narrow(full_path(order.runtime).c_str());
        }
        keep_gpu_code();
        KOMA_CUDA(cuInit(0));
        if (order.hurry) {
            int cards = 0;
            size_t most = 0;
            KOMA_CUDA(cuDeviceGetCount(&cards));
            for (int i = 0; i < cards; ++i)
                if (size_t bytes = 0; cuDeviceTotalMem(&bytes, i) == CUDA_SUCCESS) most = std::max(most, bytes);
            raise_gpu_priority(most);
        }
        Draft draft(file, order.replaces);
        work(order, draft.path());
        go_on();
        const auto made = about(draft.finish());
        say("done %llu", made ? (u64(made->nFileSizeHigh) << 32) | made->nFileSizeLow : 0);
        return 0;
    } catch (const Stopped&) {
        return 2;
    } catch (const std::exception& e) {
        if (stopped) return 2;      /* an interrupted read or write ends in some error of FFmpeg */
        say("failed %s", e.what());
        return 1;
    }
}

/* Starts super resolution once and ends: see `Effects::compile_elsewhere`. */
int prepare(int card_number, const std::string& runtime) {
    try {
        KOMA_CUDA(cuInit(0));
        const Card card(card_number);
        const Stream stream(card);
        const VfxLibrary library(runtime);
        const SuperResolution once(library, card, stream);
        return 0;
    } catch (const std::exception& e) {
        say("failed %s", e.what());
        return 1;
    }
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
    const bool prepares = argc == 4 && !std::wcscmp(argv[1], L"--prepare");
    const int code = prepares ? prepare(_wtoi(argv[2]), narrow(argv[3])) : run(argc, argv);
    /* Everything is written and closed. The usual way out would pull the ground from under the thread that listens. */
    TerminateProcess(GetCurrentProcess(), UINT(code));
    return code;
}
