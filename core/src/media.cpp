// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "media.h"

#include <algorithm>
#include <cmath>
#include <set>

#include "av.h"

extern "C" {
#include <libavutil/display.h>
#include <libavutil/pixdesc.h>
}

namespace koma {

namespace {
constexpr i64 kRounding = kMs / 2;      /* many files count in milliseconds */
}  // namespace

/* ---------------------------------------------------------------- packets */

void PacketQueue::put(Item item, double seconds) {
    std::lock_guard lock(mutex_);
    if (closed_) {
        av_packet_free(&item.packet);
        return;
    }
    const size_t bytes = item.packet ? size_t(item.packet->size) : 0;
    seconds_ += seconds;
    bytes_ += bytes;
    items_.push_back({item, seconds, bytes});
    ready_.notify_one();
}

std::optional<PacketQueue::Item> PacketQueue::take() {
    std::unique_lock lock(mutex_);
    ready_.wait(lock, [&] { return closed_ || !items_.empty(); });
    if (closed_) return std::nullopt;
    const Entry e = items_.front();
    items_.pop_front();
    seconds_ = items_.empty() ? 0.0 : seconds_ - e.seconds;
    bytes_ -= e.bytes;
    return e.item;
}

void PacketQueue::clear() {
    std::lock_guard lock(mutex_);
    for (Entry& e : items_) av_packet_free(&e.item.packet);
    items_.clear();
    seconds_ = 0;
    bytes_ = 0;
}

void PacketQueue::close() {
    {
        std::lock_guard lock(mutex_);
        closed_ = true;
    }
    clear();
    ready_.notify_all();
}

void PacketQueue::reopen() {
    std::lock_guard lock(mutex_);
    closed_ = false;
}

double PacketQueue::seconds() const {
    std::lock_guard lock(mutex_);
    return seconds_;
}

size_t PacketQueue::bytes() const {
    std::lock_guard lock(mutex_);
    return bytes_;
}

/* ---------------------------------------------------------------- file */

void Trouble::add(const char* what, int error) {
    if (error == AVERROR_INVALIDDATA)
        ++damaged;
    else if (failure.empty())
        failure = std::string(what) + ": " + av_text(error);
    if (error != AVERROR_INVALIDDATA || damaged <= 10) log(Level::Warning, "%s: %s", what, av_text(error).c_str());
}

TrackInfo::Kind kind_of(const AVCodecDescriptor& d) {
    if (d.id == AV_CODEC_ID_ASS || d.id == AV_CODEC_ID_SSA) return TrackInfo::Kind::Styled;
    return d.props & AV_CODEC_PROP_BITMAP_SUB ? TrackInfo::Kind::Pictures : TrackInfo::Kind::Text;
}

bool is_address(const std::string& path) {
    const size_t colon = path.find("://");
    if (colon == std::string::npos || colon < 2) return false;
    return path.compare(0, colon, "file") != 0 && std::all_of(path.begin(), path.begin() + i64(colon), [](unsigned char c) { return std::isalnum(c) || c == '+'; });
}

std::string other_computer(std::string_view name) {
    const auto slash = [](char c) { return c == '/' || c == '\\'; };
    const auto starts = [&](std::string_view with) { return name.size() >= with.size() && !_strnicmp(name.data(), with.data(), with.size()); };
    /* The next part of the name, without the slashes around it. */
    const auto part = [&] {
        while (!name.empty() && slash(name.front())) name.remove_prefix(1);
        const size_t end = std::min(name.size(), name.find_first_of("/\\"));
        const std::string_view found = name.substr(0, end);
        name.remove_prefix(end);
        return found;
    };
    for (bool more = true; more;) {
        more = false;
        for (const std::string_view way : {"file:", "crypto:", "crypto+"})
            if (starts(way)) name.remove_prefix(way.size()), more = true;
    }
    if (is_address(std::string(name))) return {};
    if (name.find("??") != std::string_view::npos) return "?";
    if (name.size() < 2 || !slash(name[0]) || !slash(name[1])) return {};
    const auto drive = [](std::string_view text) { return text.size() == 2 && (text[1] == ':' || text[1] == '|'); };
    std::string_view first = part();
    if (drive(first)) return {};
    if (first == "?" || first == ".") {
        const std::string_view next = part();
        if (drive(next)) return {};
        if (_strnicmp(next.data(), "UNC", next.size()) || next.size() != 3) return "?";     /* there are more ways than one can name */
        first = part();
    }
    std::string out(first);
    for (char& c : out) c = char(std::tolower(static_cast<unsigned char>(c)));
    return out;
}

void only_from_its_computer(AVFormatContext* format, const std::string& file) {
    static const auto usual = format->io_open;
    format->opaque = const_cast<std::string*>(&file);
    format->io_open = [](AVFormatContext* s, AVIOContext** out, const char* name, int flags, AVDictionary** options) {
        const std::string& own = *static_cast<const std::string*>(s->opaque);
        if (const std::string there = own == name ? "" : other_computer(name); !there.empty() && (there == "?" || there != other_computer(own))) {
            log(Level::Warning, "the file names another one on another computer, which is left alone");
            return AVERROR(EACCES);
        }
        return usual(s, out, name, flags, options);
    };
}

namespace {

/* How a file wants its pictures turned. Anything between the eight ways comes to the nearest one. */
Turn turn_in(const AVCodecParameters* p) {
    const AVPacketSideData* side = av_packet_side_data_get(p->coded_side_data, p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (!side || side->size < 9 * sizeof(i32)) return {};
    const auto* m = reinterpret_cast<const i32*>(side->data);
    const double scale = std::max({std::abs(double(m[0])), std::abs(double(m[1])), std::abs(double(m[3])), std::abs(double(m[4])), 1.0});
    Turn best;
    double best_match = -1;
    for (const bool swapped : {false, true})
        for (u32 quarters = 0; quarters < 4; ++quarters) {
            const Turn t{quarters, swapped};
            double zero[2] = {0, 0}, right[2] = {1, 0}, below[2] = {0, 1};
            for (double* c : {zero, right, below}) t.apply(c[0], c[1]);
            const double match = ((right[0] - zero[0]) * m[0] + (right[1] - zero[1]) * m[1] + (below[0] - zero[0]) * m[3] + (below[1] - zero[1]) * m[4]) / scale;
            if (match > best_match + 1e-6) best = t, best_match = match;
        }
    return best;
}

bool interlaced(const AVCodecParameters* p) {
    return p->field_order == AV_FIELD_TT || p->field_order == AV_FIELD_BB || p->field_order == AV_FIELD_TB || p->field_order == AV_FIELD_BT;
}

}  // namespace

Media::Media(const Origin& origin, std::function<bool()> interrupt) : interrupt_(std::move(interrupt)), path_(origin.path) {
    open(origin);
    try {
        list_tracks();
        if (origin.video >= 0 && std::any_of(info_.video.begin(), info_.video.end(), [&](const TrackInfo& t) { return t.id == origin.video; })) video_ = origin.video;
        if (origin.only_sound) video_ = -1;
        if (video_ < 0 && audio_ < 0) fail(origin.only_sound ? "no sound in it" : "neither pictures nor sound in it");
        start_ns_ = format_->start_time == AV_NOPTS_VALUE ? 0 : to_ns(format_->start_time, AVRational{1, AV_TIME_BASE});
        if (format_->duration > 0) info_.duration_ns = to_ns(format_->duration, AVRational{1, AV_TIME_BASE});
        info_.live = info_.remote && !info_.duration_ns;
        if (info_.live) start_ns_ += first_time();
        for (unsigned i = 0; i < format_->nb_chapters; ++i) {
            const AVChapter* c = format_->chapters[i];
            info_.chapters.push_back({std::max<i64>(0, to_ns(c->start, c->time_base) - start_ns_), tag(c->metadata, "title")});
        }
        std::stable_sort(info_.chapters.begin(), info_.chapters.end(), [](const Chapter& a, const Chapter& b) { return a.start_ns < b.start_ns; });
        info_.fps = {25, 1};
        if (video_ >= 0) describe_video(origin);
        select_audio(audio_);
    } catch (...) {
        forget();
        avformat_close_input(&format_);
        throw;
    }
}

void Media::open(const Origin& origin) {
    info_.remote = is_address(origin.path);
    AVDictionary* options = nullptr;
    if (info_.remote) {
        /* Names that a protocol does not know do no harm. */
        for (const auto& [name, value] : {std::pair{"reconnect", "1"}, {"reconnect_streamed", "1"}, {"reconnect_on_network_error", "1"}, {"reconnect_delay_max", "5"}, {"rw_timeout", "20000000"}})
            av_dict_set(&options, name, value, 0);
        /* A header goes along to wherever a server leads. FFmpeg takes care of cookies when it gets them apart. */
        constexpr std::string_view kCookie = "Set-Cookie: ", kEnd = "\r\n";
        std::string headers, cookies;
        for (std::string_view rest = origin.headers; !rest.empty();) {
            const std::string_view line = rest.substr(0, rest.find(kEnd));
            rest.remove_prefix(std::min(rest.size(), line.size() + kEnd.size()));
            if (line.starts_with(kCookie))
                cookies.append(line.substr(kCookie.size())) += '\n';
            else
                headers.append(line) += kEnd;
        }
        if (!headers.empty()) av_dict_set(&options, "headers", headers.c_str(), 0);
        if (!cookies.empty()) av_dict_set(&options, "cookies", cookies.c_str(), 0);
    }
    format_ = avformat_alloc_context();
    format_->interrupt_callback = {[](void* self) { return int(static_cast<Media*>(self)->interrupt_()); }, this};
    only_from_its_computer(format_, path_);
    const int e = avformat_open_input(&format_, origin.path.c_str(), nullptr, &options);
    av_dict_free(&options);
    if (e < 0) fail("open: %s", av_text(e).c_str());
    if (const int found = avformat_find_stream_info(format_, nullptr); found < 0) {
        avformat_close_input(&format_);
        fail("read: %s", av_text(found).c_str());
    }
    streams_.assign(format_->streams, format_->streams + format_->nb_streams);
}

void Media::list_tracks() {
    for (size_t i = 0; i < streams_.size(); ++i) {
        const AVStream* s = streams_[i];
        const AVCodecDescriptor* codec = avcodec_descriptor_get(s->codecpar->codec_id);
        TrackInfo t{int(i), tag(s->metadata, "language"), tag(s->metadata, "title"), avcodec_get_name(s->codecpar->codec_id),
                    (s->disposition & (AV_DISPOSITION_DEFAULT | AV_DISPOSITION_FORCED)) != 0};
        switch (s->codecpar->codec_type) {
            case AVMEDIA_TYPE_VIDEO:
                if (s->disposition & AV_DISPOSITION_ATTACHED_PIC) {
                    if (cover_ < 0) cover_ = int(i);
                } else {
                    info_.video.push_back(std::move(t));
                }
                break;
            case AVMEDIA_TYPE_AUDIO: info_.audio.push_back(std::move(t)); break;
            case AVMEDIA_TYPE_SUBTITLE:
                if (!codec || !(codec->props & (AV_CODEC_PROP_TEXT_SUB | AV_CODEC_PROP_BITMAP_SUB))) break;
                t.kind = kind_of(*codec);
                t.forced = (s->disposition & AV_DISPOSITION_FORCED) != 0;
                info_.subtitles.push_back(std::move(t));
                break;
            default: break;
        }
    }
    /* What the file calls the usual one, and else the largest: recordings of television carry a small one for telephones. */
    const auto rank = [&](const TrackInfo& t) {
        const AVStream* s = stream(t.id);
        return std::pair{(s->disposition & AV_DISPOSITION_DEFAULT) != 0, i64(s->codecpar->width) * s->codecpar->height};
    };
    const auto best = std::max_element(info_.video.begin(), info_.video.end(), [&](const TrackInfo& a, const TrackInfo& b) { return rank(a) < rank(b); });
    video_ = best == info_.video.end() ? -1 : best->id;
    audio_ = std::max(av_find_best_stream(format_, AVMEDIA_TYPE_AUDIO, -1, video_, nullptr, 0), -1);
}

void Media::describe_video(const Origin& origin) {
    AVStream* v = streams_[size_t(video_)];
    const AVCodecParameters* p = v->codecpar;
    info_.width = u32(p->width);
    info_.height = u32(p->height);
    info_.shape = {info_.width, info_.height, turn_in(p)};
    const AVRational sar = av_guess_sample_aspect_ratio(format_, v, nullptr);
    if (sar.num > 0 && sar.den > 0 && sar.num != sar.den) info_.shape.width = u32(std::lround(double(info_.width) * sar.num / sar.den));
    /* Files without a steady rate can claim any number here. */
    for (const AVRational r : {av_guess_frame_rate(format_, v, nullptr), v->avg_frame_rate, v->r_frame_rate})
        if (r.num > 0 && r.den > 0 && av_q2d(r) >= 1.0 && av_q2d(r) <= 480.0) {
            info_.fps = {u32(r.num), u32(r.den)};
            break;
        }
    using Fields = MediaInfo::Fields;
    info_.fields = origin.deinterlace == 2 ? Fields::All : origin.deinterlace == 1 && interlaced(p) ? Fields::Marked : Fields::Whole;
    if (info_.fields != Fields::Whole) info_.fps.num *= 2;
    info_.codec = avcodec_get_name(p->codec_id);
    info_.bt709 = p->color_space == AVCOL_SPC_UNSPECIFIED ? info_.height >= 720 : p->color_space != AVCOL_SPC_BT470BG && p->color_space != AVCOL_SPC_SMPTE170M;
    const char* space = av_color_space_name(p->color_space);
    const char* transfer = av_color_transfer_name(p->color_trc);
    const bool hdr = p->color_trc == AVCOL_TRC_SMPTE2084 || p->color_trc == AVCOL_TRC_ARIB_STD_B67;
    info_.color = hdr ? std::string("HDR ") + (transfer ? transfer : "") : (space ? space : "unknown");
}

/* Tracks that nobody looks at or listens to need not be read. Over a network they would even be fetched. */
void Media::select_audio(int id) {
    audio_ = id;
    for (const auto* tracks : {&info_.video, &info_.audio})
        for (const TrackInfo& t : *tracks) stream(t.id)->discard = t.id == video_ || t.id == audio_ ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
}

Media::~Media() {
    forget();
    avformat_close_input(&format_);
}

AVStream* Media::stream(int id) const { return streams_.at(size_t(id)); }

AVPacket* Media::read() {
    if (!ahead_.empty()) {
        AVPacket* p = ahead_.front();
        ahead_.pop_front();
        return p;
    }
    AVPacket* p = av_packet_alloc();
    for (;;) {
        int e = av_read_frame(format_, p);
        if (e == AVERROR(EAGAIN)) continue;
        if (e >= 0) return p;
        /* To some formats a disk that fails looks like the end of the file. */
        if (e == AVERROR_EOF && format_->pb && format_->pb->error < 0) e = format_->pb->error;
        if (e != AVERROR_EOF && e != AVERROR_EXIT) trouble_.add("reading the film", e);
        av_packet_free(&p);
        return nullptr;
    }
}

void Media::forget() {
    for (AVPacket*& p : ahead_) av_packet_free(&p);
    ahead_.clear();
}

void Media::jump(i64 target_ns) {
    forget();
    const int clock = clock_stream();
    const i64 ts = av_rescale_q(target_ns + start_ns_, AVRational{1, 1'000'000'000}, streams_[size_t(clock)]->time_base);
    if (avformat_seek_file(format_, clock, INT64_MIN, ts, ts, 0) >= 0) return;
    if (const int e = av_seek_frame(format_, clock, ts, AVSEEK_FLAG_BACKWARD); e < 0) log(Level::Warning, "seek: %s", av_text(e).c_str());
}

std::optional<i64> Media::find_key() {
    constexpr int kFar = 900;       /* pictures; whoever has no key picture in so many does not say which they are */
    std::deque<AVPacket*> seen;
    int pictures = 0;
    while (pictures < kFar) {
        AVPacket* p = read();
        if (!p) break;
        seen.push_back(p);
        if (p->stream_index != video_) continue;
        ++pictures;
        if (!(p->flags & AV_PKT_FLAG_KEY)) continue;
        /* Nobody can decode the pictures before it. */
        std::erase_if(seen, [&](AVPacket* s) {
            const bool useless = s != p && s->stream_index == video_;
            if (useless) av_packet_free(&s);
            return useless;
        });
        ahead_ = std::move(seen);
        return time_of(p);
    }
    ahead_ = std::move(seen);
    return std::nullopt;
}

/* A stream that goes on begins with what is sent now. FFmpeg can count from the oldest piece that the server still has. */
i64 Media::first_time() {
    constexpr size_t kFar = 500;
    i64 first = INT64_MAX;
    std::set<int> missing{video_, audio_};
    missing.erase(-1);
    std::deque<AVPacket*> seen;
    while (!missing.empty() && seen.size() < kFar) {
        AVPacket* p = read();
        if (!p) break;
        seen.push_back(p);
        if (missing.erase(p->stream_index)) first = std::min(first, time_of(p));
    }
    ahead_ = std::move(seen);
    return first == INT64_MAX ? 0 : first;
}

/* Files with an index lead to the right picture at once. Recordings like .ts only find the moment, in the middle between two
   key pictures, and then the search begins again a little earlier. */
void Media::seek(i64 target_ns) {
    if (info_.live) return;
    jump(target_ns);
    if (video_ < 0 || streams_[size_t(video_)]->discard == AVDISCARD_ALL) return;
    for (i64 back = 0, step = kSecond;; step *= 2) {
        const auto key = find_key();
        if (!key ? !ahead_.empty() : *key <= target_ns + kRounding) return;
        back += step;
        if (back >= target_ns) return jump_to_start();
        jump(target_ns - back);
    }
}

/* The moment 0 is that of the first picture, which was sent a little earlier, and some formats go by that. */
void Media::jump_to_start() {
    forget();
    const int clock = clock_stream();
    const AVRational ns{1, 1'000'000'000}, unit = streams_[size_t(clock)]->time_base;
    if (avformat_seek_file(format_, clock, INT64_MIN, av_rescale_q(start_ns_ - 10 * kSecond, ns, unit), av_rescale_q(start_ns_, ns, unit), 0) < 0) jump(0);
}

std::optional<i64> Media::seek_key(i64 from_ns, int direction) {
    if (info_.live || video_ < 0) return std::nullopt;
    if (direction < 0) {
        if (from_ns < 0) return std::nullopt;
        seek(from_ns);
        auto key = find_key();
        if (!key || *key > from_ns + kRounding) return std::nullopt;
        /* A file without an index can lead to any key picture before the moment. The last one is wanted. */
        while (AVPacket* p = read()) {
            const bool picture = p->stream_index == video_, whole = p->flags & AV_PKT_FLAG_KEY;
            const i64 at = picture ? time_of(p) : 0;
            av_packet_free(&p);
            if (picture && whole && at <= from_ns + kRounding) key = at;
            if (picture && at > from_ns + (whole ? kRounding : kSecond)) break;
        }
        seek(*key);
        return key;
    }
    forget();
    const i64 ts = av_rescale_q(from_ns + start_ns_, AVRational{1, 1'000'000'000}, streams_[size_t(video_)]->time_base);
    if (av_seek_frame(format_, video_, ts, 0) < 0) return std::nullopt;
    const auto key = find_key();
    return key && *key >= from_ns ? key : std::nullopt;
}

void Media::only(int id) {
    for (AVStream* s : streams_) s->discard = s->index == id ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
}

i64 Media::time_of(const AVPacket* packet) const {
    const i64 ts = packet->pts == AV_NOPTS_VALUE ? packet->dts : packet->pts;
    return ts == AV_NOPTS_VALUE ? 0 : to_ns(ts, format_->streams[packet->stream_index]->time_base) - start_ns_;
}

double Media::packet_seconds(const AVPacket* packet) const {
    const AVStream* s = format_->streams[packet->stream_index];
    if (packet->duration > 0) return double(packet->duration) * av_q2d(s->time_base);
    return packet->stream_index == video_ ? 1.0 / info_.fps.value() : 0.02;
}

}  // namespace koma
