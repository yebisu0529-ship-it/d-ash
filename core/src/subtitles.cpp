// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "subtitles.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <filesystem>
#include <fstream>

#include "av.h"

namespace koma {

namespace {

constexpr i64 kUnknownLength = 3 * kSecond;
/* The pictures of an added file are decoded when they are wanted. Going back less than the first needs no new start, and going
   ahead more than the second is worth one. */
constexpr i64 kWayBack = 5 * kSecond, kWayAhead = 60 * kSecond;
/* Where nothing tells which packets stand for themselves, so much before the moment that is wanted is enough: subtitles of
   television are on screen for 255 s at most. */
constexpr i64 kRunUp = 300 * kSecond;
constexpr size_t kLargestScript = 64u << 20, kMostPackets = 400'000;

/* FFmpeg turns every kind of text subtitle into an ASS event: eight fields and then the text, separated by commas. */
std::string event_text(const char* event) {
    for (int field = 0; field < 8; ++field) {
        event = std::strchr(event, ',');
        if (!event) return {};
        ++event;
    }
    return event;
}

bool japanese(const std::string& language) { return language == "jpn" || language == "ja"; }

/* A Japanese viewer needs no lines for Japanese sound, and otherwise Japanese ones; beyond that the file decides. */
int suggest(const MediaInfo& info, int audio) {
    const auto spoken = std::find_if(info.audio.begin(), info.audio.end(), [&](const TrackInfo& t) { return t.id == audio; });
    const std::string language = spoken == info.audio.end() ? "" : spoken->language;
    if (!language.empty() && language != "und" && !japanese(language))
        for (const TrackInfo& t : info.subtitles)
            if (japanese(t.language)) return t.id;
    for (const TrackInfo& t : info.subtitles)
        if (t.preferred) return t.id;
    return -1;
}

std::string ending(const std::string& path) {
    const size_t dot = path.find_last_of('.');
    std::string out = dot == std::string::npos ? "" : path.substr(dot);
    std::transform(out.begin(), out.end(), out.begin(), [](unsigned char c) { return char(std::tolower(c)); });
    return out;
}

std::string from_page(const std::string& bytes, UINT page) {
    std::wstring wide(size_t(std::max(MultiByteToWideChar(page, 0, bytes.data(), int(bytes.size()), nullptr, 0), 0)), L'\0');
    MultiByteToWideChar(page, 0, bytes.data(), int(bytes.size()), wide.data(), int(wide.size()));
    return narrow(wide.c_str());
}

/* Text as UTF-8. Without a mark it is that already, or Japanese from an older Windows. */
std::string to_utf8(std::string bytes) {
    if (bytes.starts_with("\xEF\xBB\xBF")) return bytes.substr(3);
    if (bytes.starts_with("\xFF\xFE") || bytes.starts_with("\xFE\xFF")) {
        const bool swapped = bytes[0] == '\xFE';
        std::wstring wide;
        for (size_t i = 2; i + 1 < bytes.size(); i += 2) {
            const u8 a = u8(bytes[i]), b = u8(bytes[i + 1]);
            wide += wchar_t(swapped ? a << 8 | b : b << 8 | a);
        }
        return narrow(wide.c_str());
    }
    if (bytes.empty() || MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, bytes.data(), int(bytes.size()), nullptr, 0) > 0) return bytes;
    return from_page(bytes, 932);
}

/* What a styled track says before its events. */
std::string header_of(const AVStream* s) { return {reinterpret_cast<const char*>(s->codecpar->extradata), size_t(s->codecpar->extradata_size)}; }

/* Whether something begins to be seen with this packet of a picture subtitle. */
bool begins(AVCodecID kind, const AVPacket& p) {
    /* PGS comes in segments; the one of kind 0x16 says how many objects there are from now on. */
    return kind != AV_CODEC_ID_HDMV_PGS_SUBTITLE || (p.size > 13 && p.data[0] == 0x16 && p.data[13] > 0);
}

/* Whether the decoder needs nothing from before this packet. */
bool stands_alone(AVCodecID kind, const AVPacket& p) {
    /* In PGS that same segment says whether it only changes the picture before it, which is 0. */
    if (kind == AV_CODEC_ID_HDMV_PGS_SUBTITLE) return p.size > 10 && p.data[0] == 0x16 && p.data[10] != 0;
    return kind == AV_CODEC_ID_DVD_SUBTITLE;
}

}  // namespace

i64 SubtitleTracks::Track::time_of(i64 stamp) const { return stamp == AV_NOPTS_VALUE ? 0 : std::llround(double(stamp) * tick) - origin_ns; }

/* Nobody looks at it: what is needed to paint it can go. */
void SubtitleTracks::Track::rest() {
    styled.reset();
    pictures.reset();
    told = 0;
}

SubtitleTracks::Track::~Track() {
    for (AVPacket*& p : packets) av_packet_free(&p);
}

AVCodecContext* SubtitleTracks::open_decoder(const AVStream* stream) {
    const AVCodec* codec = avcodec_find_decoder(stream->codecpar->codec_id);
    AVCodecContext* c = codec ? avcodec_alloc_context3(codec) : nullptr;
    if (!c) return nullptr;
    avcodec_parameters_to_context(c, stream->codecpar);
    c->pkt_timebase = stream->time_base;
    if (avcodec_open2(c, codec, nullptr) < 0) avcodec_free_context(&c);
    return c;
}

SubtitleTracks::SubtitleTracks(const Media& media, bool plain, Show show)
    : media_(media), show_(std::move(show)), selected_(suggest(media.info(), media.audio_stream())), plain_(plain) {
    for (const TrackInfo& t : media.info().subtitles) {
        const AVStream* s = media.stream(t.id);
        Track track(t);
        track.decoder.reset(open_decoder(s));
        if (!track.decoder) continue;
        track.origin_ns = media.start_ns();
        track.tick = av_q2d(s->time_base) * 1e9;
        if (t.kind == TrackInfo::Kind::Styled) track.script = header_of(s);
        tracks_.emplace(t.id, std::move(track));
    }
}

SubtitleTracks::~SubtitleTracks() = default;

bool SubtitleTracks::has(int track) const {
    std::lock_guard lock(mutex_);
    return tracks_.contains(track);
}

void SubtitleTracks::add(const AVPacket* packet) {
    std::lock_guard lock(mutex_);
    Track& track = tracks_.at(packet->stream_index);
    const bool chosen = chosen_ && packet->stream_index == selected_;
    const auto tell = chosen ? std::function<void(const SubtitleCue&)>([this](const SubtitleCue& cue) { show_(selected_, cue); }) : nullptr;
    /* Pictures take much room, so only those that are wanted are decoded. */
    if (track.info.kind != TrackInfo::Kind::Pictures)
        decode_text(track, packet, tell);
    else if (chosen)
        decode_picture(track, packet, tell);
}

void SubtitleTracks::jumped() {
    std::lock_guard lock(mutex_);
    for (auto& [id, track] : tracks_)
        if (track.pictures && track.packets.empty()) track.pictures->jumped();
}

/* Notes a cue, unless it is known from before a jump back. */
void SubtitleTracks::Track::keep(SubtitleCue cue, const std::function<void(const SubtitleCue&)>& tell) {
    const auto at = std::lower_bound(cues.begin(), cues.end(), cue);
    if (at != cues.end() && *at == cue) return;
    if (tell) tell(cue);
    cues.insert(at, std::move(cue));
}

/* The packet to begin with, so that everything is there which is on screen at a moment. */
size_t SubtitleTracks::Track::run_up(i64 media_ns) const {
    const AVCodecID kind = decoder->codec_id;
    const bool marked = kind == AV_CODEC_ID_HDMV_PGS_SUBTITLE || kind == AV_CODEC_ID_DVD_SUBTITLE;
    size_t first = 0;
    for (size_t i = 0; i < packets.size(); ++i)
        if (time_of(packets[i]->pts) <= media_ns - (marked ? 0 : kRunUp) && (!marked || stands_alone(kind, *packets[i]))) first = i;
    return first;
}

/* What FFmpeg makes of a packet, and when it is to be seen. */
struct SubtitleTracks::Decoded {
    AVSubtitle subtitle{};
    bool good = false;
    i64 start_ns = 0, end_ns = PictureTrack::kUntilNext;
    Decoded(Track& track, const AVPacket* packet) {
        int got = 0;
        good = avcodec_decode_subtitle2(track.decoder.get(), &subtitle, &got, packet) >= 0 && got;
        /* A picture of PGS can come in several packets with times of their own. The decoder knows which one counts. */
        const bool told = good && track.decoder->codec_id == AV_CODEC_ID_HDMV_PGS_SUBTITLE && subtitle.pts != AV_NOPTS_VALUE;
        const i64 pts = told ? subtitle.pts * 1000 - track.origin_ns : track.time_of(packet->pts), length = std::llround(double(packet->duration) * track.tick);
        start_ns = pts + i64(subtitle.start_display_time) * kMs;
        if (length > 0)
            end_ns = pts + length;
        else if (subtitle.end_display_time > subtitle.start_display_time && subtitle.end_display_time != UINT32_MAX)
            end_ns = pts + i64(subtitle.end_display_time) * kMs;
    }
    ~Decoded() {
        if (good) avsubtitle_free(&subtitle);
    }
    i64 known_end_ns() const { return end_ns == PictureTrack::kUntilNext ? start_ns + kUnknownLength : end_ns; }
};

void SubtitleTracks::decode_text(Track& track, const AVPacket* packet, const std::function<void(const SubtitleCue&)>& tell) {
    const Decoded d(track, packet);
    if (!d.good || !d.subtitle.num_rects) return;
    if (track.info.kind == TrackInfo::Kind::Styled) {
        /* Not by what `keep` says: two events can have the same words at the same time and lie in different places. */
        std::string event(reinterpret_cast<const char*>(packet->data), size_t(packet->size));
        if (track.read.emplace(d.start_ns, std::hash<std::string>{}(event)).second)
            track.events.push_back({std::move(event), d.start_ns, d.known_end_ns() - d.start_ns});
    }
    for (unsigned i = 0; i < d.subtitle.num_rects; ++i) {
        const char* const event = d.subtitle.rects[i]->ass;
        if (std::string text = event ? event_text(event) : ""; !text.empty()) track.keep({d.start_ns, d.known_end_ns(), std::move(text)}, tell);
    }
}

void SubtitleTracks::decode_picture(Track& track, const AVPacket* packet, const std::function<void(const SubtitleCue&)>& tell) {
    const Decoded d(track, packet);
    if (!d.good) return;
    if (!track.pictures) track.pictures = std::make_unique<PictureTrack>();
    const MediaInfo& film = media_.info();
    const bool own = track.decoder->width > 0 && track.decoder->height > 0;
    track.pictures->add(d.subtitle, own ? u32(track.decoder->width) : film.width, own ? u32(track.decoder->height) : film.height, d.start_ns, d.end_ns);
    /* The cues of an added file are known from the beginning. */
    if (d.subtitle.num_rects && track.packets.empty()) track.keep({d.start_ns, d.known_end_ns(), ""}, tell);
}

std::unique_ptr<SubtitleTracks::Loose> SubtitleTracks::read(const std::string& path, const std::function<bool()>& interrupt) {
    auto out = std::make_unique<Loose>();
    if (const std::string kind = ending(path); (kind == ".ass" || kind == ".ssa") && !is_address(path))
        read_script(path, *out);
    else
        read_tracks(path, interrupt, *out);
    if (out->tracks.empty()) fail("no subtitles in it");
    const std::string name = path.substr(path.find_last_of("\\/") + 1);
    for (auto& [id, track] : out->tracks) {
        track.info.added = true;
        track.info.title = name;
    }
    return out;
}

int SubtitleTracks::join(std::unique_ptr<Loose> tracks, int base) {
    std::lock_guard lock(mutex_);
    for (auto& [index, track] : tracks->tracks) {
        track.info.id = base + index;
        tracks_.emplace(base + index, std::move(track));
    }
    return base + tracks->tracks.begin()->first;
}

void SubtitleTracks::inherit(SubtitleTracks& before) {
    std::scoped_lock lock(mutex_, before.mutex_);
    for (auto it = before.tracks_.begin(); it != before.tracks_.end();) {
        Track& track = it->second;
        if (!track.info.added) {
            ++it;
            continue;
        }
        track.rest();
        tracks_.emplace(it->first, std::move(track));
        it = before.tracks_.erase(it);
    }
}

void SubtitleTracks::read_script(const std::string& path, Loose& out) {
    std::ifstream in(std::filesystem::path(widen(path)), std::ios::binary | std::ios::ate);
    const auto size = in ? std::streamoff(in.tellg()) : 0;
    if (size <= 0 || u64(size) > kLargestScript) fail("cannot read it");
    std::string bytes(size_t(size), '\0');
    in.seekg(0);
    if (!in.read(bytes.data(), size)) fail("cannot read it");
    Track track;
    track.info.codec = "ass";
    track.info.kind = TrackInfo::Kind::Styled;
    track.script = to_utf8(std::move(bytes));
    for (StyledTrack::Line& line : StyledTrack(track.script, {}, {}).lines()) track.cues.push_back({line.start_ns, line.end_ns, std::move(line.text)});
    std::sort(track.cues.begin(), track.cues.end());
    out.tracks.emplace(0, std::move(track));
}

void SubtitleTracks::read_tracks(const std::string& path, const std::function<bool()>& interrupt, Loose& out) {
    /* The pictures of VobSub are in one file, and what they mean is in another one beside it. */
    std::string from = path;
    if (ending(path) == ".sub" && !is_address(path))
        if (const std::string index = path.substr(0, path.size() - 4) + ".idx"; std::filesystem::exists(std::filesystem::path(widen(index)))) from = index;
    AVFormatContext* format = avformat_alloc_context();
    only_from_its_computer(format, from);
    format->interrupt_callback = {[](void* ask) { return int((*static_cast<const std::function<bool()>*>(ask))()); }, const_cast<std::function<bool()>*>(&interrupt)};
    if (const int e = avformat_open_input(&format, from.c_str(), nullptr, nullptr); e < 0) fail("open: %s", av_text(e).c_str());
    const Finally close{[&] { avformat_close_input(&format); }};
    avformat_find_stream_info(format, nullptr);
    auto fonts = std::make_shared<std::vector<Font>>();
    for (const Attachment& a : fonts_in({format->streams, format->nb_streams})) fonts->push_back({a.name, {a.data, a.data + a.size}});
    for (unsigned i = 0; i < format->nb_streams; ++i) {
        const AVStream* s = format->streams[i];
        const AVCodecDescriptor* codec = avcodec_descriptor_get(s->codecpar->codec_id);
        if (s->codecpar->codec_type != AVMEDIA_TYPE_SUBTITLE || !codec) continue;
        Track track;
        track.info.language = tag(s->metadata, "language");
        track.info.forced = (s->disposition & AV_DISPOSITION_FORCED) != 0;
        track.info.codec = avcodec_get_name(s->codecpar->codec_id);
        track.info.kind = kind_of(*codec);
        track.decoder.reset(open_decoder(s));
        if (!track.decoder) continue;
        if (track.info.kind == TrackInfo::Kind::Styled) {
            track.script = header_of(s);
            track.fonts = fonts;
        }
        track.tick = av_q2d(s->time_base) * 1e9;
        out.tracks.emplace(int(i), std::move(track));
    }
    AVPacket* packet = av_packet_alloc();
    const Finally tidy{[&] { av_packet_free(&packet); }};
    for (size_t n = 0; n < kMostPackets && av_read_frame(format, packet) >= 0; ++n, av_packet_unref(packet)) {
        const auto t = out.tracks.find(packet->stream_index);
        if (t == out.tracks.end()) continue;
        Track& track = t->second;
        if (track.info.kind != TrackInfo::Kind::Pictures) {
            decode_text(track, packet, {});
            continue;
        }
        const i64 at = track.time_of(packet->pts);
        if (begins(track.decoder->codec_id, *packet)) track.cues.push_back({at, at + kUnknownLength, ""});
        track.packets.push_back(av_packet_clone(packet));
    }
    if (interrupt()) fail("nobody waits for it any more");
    for (auto& [index, track] : out.tracks) std::sort(track.cues.begin(), track.cues.end());
}

std::vector<TrackInfo> SubtitleTracks::tracks() const {
    std::lock_guard lock(mutex_);
    std::vector<TrackInfo> out;
    for (const auto& [id, track] : tracks_) out.push_back(track.info);
    return out;
}

void SubtitleTracks::select(int track) {
    std::lock_guard lock(mutex_);
    take(track);
}

/* With the lock. */
void SubtitleTracks::take(int track) {
    chosen_ = true;
    if (const auto old = tracks_.find(selected_); old != tracks_.end() && selected_ != track) old->second.rest();
    painted_ = nullptr;
    selected_ = track;
    if (const auto t = tracks_.find(track); t != tracks_.end())
        for (const SubtitleCue& cue : t->second.cues) show_(track, cue);
}

int SubtitleTracks::selected() const {
    std::lock_guard lock(mutex_);
    return selected_;
}

std::optional<int> SubtitleTracks::choice() const {
    std::lock_guard lock(mutex_);
    return chosen_ ? std::optional(selected_) : std::nullopt;
}

void SubtitleTracks::set_plain(bool plain) {
    std::lock_guard lock(mutex_);
    plain_ = plain;
    if (chosen_) take(selected_);
}

std::unique_ptr<StyledTrack> SubtitleTracks::styled(const Track& track) const {
    std::vector<StyledTrack::Font> fonts;
    if (track.fonts)
        for (const Font& f : *track.fonts) fonts.push_back({f.name, f.bytes.data(), f.bytes.size()});
    for (const Attachment& a : media_.fonts()) fonts.push_back({a.name, a.data, a.size});
    const MediaInfo& film = media_.info();
    return std::make_unique<StyledTrack>(track.script, fonts, StyledTrack::Film{film.width, film.height, film.bt709});
}

DrawnTrack* SubtitleTracks::painter_of(Track& track, i64 media_ns) {
    if (track.info.kind == TrackInfo::Kind::Styled) {
        if (!track.styled) {
            track.styled = styled(track);
            track.told = 0;
        }
        for (; track.told < track.events.size(); ++track.told) {
            const Event& e = track.events[track.told];
            track.styled->add(e.text, e.start_ns, e.duration_ns);
        }
        return track.styled.get();
    }
    if (!track.packets.empty()) {
        if (!track.pictures || media_ns < track.reached_ns - kWayBack || media_ns > track.reached_ns + kWayAhead) {
            avcodec_flush_buffers(track.decoder.get());
            track.pictures = std::make_unique<PictureTrack>();
            track.next = track.run_up(media_ns - kWayBack);
            track.reached_ns = media_ns;
        }
        for (; track.next < track.packets.size() && track.time_of(track.packets[track.next]->pts) <= media_ns + kSecond; ++track.next)
            decode_picture(track, track.packets[track.next], {});
        track.reached_ns = std::max(track.reached_ns, media_ns);
    }
    return track.pictures.get();
}

bool SubtitleTracks::paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) {
    std::lock_guard lock(mutex_);
    const auto t = chosen_ ? tracks_.find(selected_) : tracks_.end();
    DrawnTrack* painter = nullptr;
    try {
        if (t != tracks_.end() && draws(t->second.info)) painter = painter_of(t->second, media_ns);
        if (painter && painter == painted_) return painter->paint(media_ns, canvas, taste, out);
        const bool something = out.width > 0;
        out = {};
        painted_ = painter;
        if (painter) painter->paint(media_ns, canvas, taste, out);
        return something || out.width > 0;
    } catch (const std::exception& e) {
        /* The film is worth more than its subtitles. */
        log(Level::Error, "subtitles: %s", e.what());
        t->second.info.kind = TrackInfo::Kind::Text;
        painted_ = nullptr;
        out = {};
        return true;
    }
}

}  // namespace koma
