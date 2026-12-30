// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* What a file says about itself, and what it brings along: its cover and its fonts. */

#include <algorithm>
#include <filesystem>
#include <fstream>

#include "av.h"
#include "media.h"

extern "C" {
#include <libavutil/channel_layout.h>
#include <libavutil/imgutils.h>
#include <libavutil/pixdesc.h>
#include <libswscale/swscale.h>
}

namespace koma {

namespace {

constexpr size_t kLargestCover = 64u << 20;     /* bytes of a file */
constexpr int kWidestCover = 8192;

std::string one_line(std::string text) {
    std::replace_if(text.begin(), text.end(), [](char c) { return c == '\t' || c == '\n' || c == '\r'; }, ' ');
    return text;
}

struct Sheet {
    std::string text;
    void add(const std::string& group, const char* name, const std::string& value) {
        if (!value.empty()) text += group + '\t' + name + '\t' + one_line(value) + '\n';
    }
    void number(const std::string& group, const char* name, i64 value) {
        if (value > 0) add(group, name, std::to_string(value));
    }
};

std::string short_number(double v) {
    char text[32];
    std::snprintf(text, sizeof text, "%.3f", v);
    std::string out = text;
    while (out.back() == '0') out.pop_back();
    if (out.back() == '.') out.pop_back();
    return out;
}

/* Some muxers write the rate of a track only as a tag. */
i64 bitrate(const AVStream* s) { return s->codecpar->bit_rate > 0 ? s->codecpar->bit_rate : std::atoll(tag(s->metadata, "BPS").c_str()); }

AVCodecID kind_of_picture(const std::vector<u8>& data) {
    const auto begins = [&](std::string_view with, size_t at = 0) {
        return data.size() >= at + with.size() && std::equal(with.begin(), with.end(), data.begin() + i64(at), [](char a, u8 b) { return u8(a) == b; });
    };
    if (begins("\xFF\xD8")) return AV_CODEC_ID_MJPEG;
    if (begins("\x89PNG")) return AV_CODEC_ID_PNG;
    if (begins("RIFF") && begins("WEBP", 8)) return AV_CODEC_ID_WEBP;
    return AV_CODEC_ID_NONE;
}

std::optional<Still> decode_still(AVCodecID kind, const AVPacket* packet) {
    const AVCodec* codec = avcodec_find_decoder(kind);
    if (!codec) return std::nullopt;
    const std::unique_ptr<AVCodecContext, AvFree> context(avcodec_alloc_context3(codec));
    const std::unique_ptr<AVFrame, AvFree> frame(av_frame_alloc());
    context->max_pixels = i64(kWidestCover) * kWidestCover;
    if (avcodec_open2(context.get(), codec, nullptr) < 0 || avcodec_send_packet(context.get(), packet) < 0) return std::nullopt;
    avcodec_send_packet(context.get(), nullptr);
    if (avcodec_receive_frame(context.get(), frame.get()) < 0 || frame->width <= 0 || frame->height <= 0) return std::nullopt;
    Still out{u32(frame->width), u32(frame->height)};
    out.rgba.resize(size_t(out.width) * out.height * 4);
    const std::unique_ptr<SwsContext, AvFree> convert(sws_getContext(frame->width, frame->height, static_cast<AVPixelFormat>(frame->format), frame->width,
                                                                    frame->height, AV_PIX_FMT_RGBA, SWS_BICUBIC | SWS_ACCURATE_RND | SWS_FULL_CHR_H_INT, nullptr, nullptr, nullptr));
    if (!convert) return std::nullopt;
    u8* rows[] = {out.rgba.data()};
    const int lines[] = {frame->width * 4};
    sws_scale(convert.get(), frame->data, frame->linesize, 0, frame->height, rows, lines);
    /* What is transparent lies on black. */
    for (size_t i = 0; i < out.rgba.size(); i += 4)
        if (const u32 a = out.rgba[i + 3]; a < 255) {
            for (size_t c = 0; c < 3; ++c) out.rgba[i + c] = u8(out.rgba[i + c] * a / 255);
            out.rgba[i + 3] = 255;
        }
    return out;
}

std::optional<Still> load_still(const std::filesystem::path& file) {
    std::error_code error;
    const auto size = std::filesystem::file_size(file, error);
    if (error || size == 0 || size > kLargestCover) return std::nullopt;
    std::vector<u8> data(size);
    std::ifstream in(file, std::ios::binary);
    if (!in.read(reinterpret_cast<char*>(data.data()), std::streamsize(size))) return std::nullopt;
    const AVCodecID kind = kind_of_picture(data);
    AVPacket* packet = av_packet_alloc();
    std::optional<Still> out;
    if (kind != AV_CODEC_ID_NONE && av_new_packet(packet, int(size)) >= 0) {
        std::copy(data.begin(), data.end(), packet->data);
        out = decode_still(kind, packet);
    }
    av_packet_free(&packet);
    return out;
}

}  // namespace

std::optional<Still> Media::cover() const {
    if (cover_ >= 0) {
        const AVStream* s = streams_[size_t(cover_)];
        if (auto still = decode_still(s->codecpar->codec_id, &s->attached_pic)) return still;
    }
    if (info_.remote) return std::nullopt;
    const std::filesystem::path film = widen(path_);
    for (const std::wstring& name : {film.stem().wstring(), std::wstring(L"cover"), std::wstring(L"folder"), std::wstring(L"front")})
        for (const wchar_t* extension : {L".jpg", L".jpeg", L".png"})
            if (auto still = load_still(film.parent_path() / (name + extension))) return still;
    return std::nullopt;
}

std::vector<Attachment> fonts_in(std::span<AVStream* const> streams) {
    std::vector<Attachment> out;
    for (const AVStream* s : streams) {
        const AVCodecParameters* p = s->codecpar;
        if (p->codec_type != AVMEDIA_TYPE_ATTACHMENT || p->extradata_size <= 0) continue;
        std::string name = tag(s->metadata, "filename"), end = name.size() > 4 ? name.substr(name.size() - 4) : "";
        std::transform(end.begin(), end.end(), end.begin(), [](unsigned char c) { return char(std::tolower(c)); });
        const std::string type = tag(s->metadata, "mimetype");
        const bool font = p->codec_id == AV_CODEC_ID_TTF || p->codec_id == AV_CODEC_ID_OTF || type.find("font") != std::string::npos || end == ".ttf" ||
                          end == ".otf" || end == ".ttc";
        if (font) out.push_back({std::move(name), p->extradata, size_t(p->extradata_size)});
    }
    return out;
}

std::string Media::details() const {
    Sheet sheet;
    sheet.add("file", "container", format_->iformat->long_name ? format_->iformat->long_name : format_->iformat->name);
    if (format_->pb) sheet.number("file", "bytes", avio_size(format_->pb));
    sheet.number("file", "duration_ns", info_.duration_ns);
    sheet.number("file", "bitrate", format_->bit_rate);

    const auto common = [&](const std::string& group, const AVStream* s) {
        const AVCodecParameters* p = s->codecpar;
        sheet.add(group, "codec", avcodec_get_name(p->codec_id));
        const char* profile = avcodec_profile_name(p->codec_id, p->profile);
        sheet.add(group, "profile", profile ? profile : "");
    };
    const auto names = [&](const std::string& group, const TrackInfo& t) {
        if (t.language != "und") sheet.add(group, "language", t.language);
        sheet.add(group, "title", t.title);
    };
    int n = 0;
    for (const TrackInfo& t : info_.video) {
        const std::string group = "video#" + std::to_string(++n);
        const AVStream* s = stream(t.id);
        const AVCodecParameters* p = s->codecpar;
        common(group, s);
        sheet.number(group, "width", p->width);
        sheet.number(group, "height", p->height);
        const AVRational sar = av_guess_sample_aspect_ratio(format_, stream(t.id), nullptr);
        if (sar.num > 0 && sar.den > 0 && sar.num != sar.den) {
            AVRational shape{};
            av_reduce(&shape.num, &shape.den, i64(p->width) * sar.num, i64(p->height) * sar.den, 1 << 16);
            sheet.add(group, "shape", std::to_string(shape.num) + ":" + std::to_string(shape.den));
        }
        const AVRational rate = av_guess_frame_rate(format_, stream(t.id), nullptr);
        if (rate.num > 0 && rate.den > 0) sheet.add(group, "rate", short_number(av_q2d(rate)));
        sheet.number(group, "bitrate", bitrate(s));
        const char* pixels = av_get_pix_fmt_name(static_cast<AVPixelFormat>(p->format));
        sheet.add(group, "pixels", pixels ? pixels : "");
        std::string color;
        for (const char* name : {p->color_space == AVCOL_SPC_UNSPECIFIED ? nullptr : av_color_space_name(p->color_space),
                                 p->color_trc == AVCOL_TRC_UNSPECIFIED ? nullptr : av_color_transfer_name(p->color_trc)})
            if (name && color != name) color += (color.empty() ? "" : " ") + std::string(name);
        sheet.add(group, "color", color);
        if (t.id == video_) sheet.number(group, "turn", info_.shape.turn.quarters * 90);
        if (p->field_order > AV_FIELD_PROGRESSIVE) sheet.add(group, "interlaced", "1");
        names(group, t);
    }
    n = 0;
    for (const TrackInfo& t : info_.audio) {
        const std::string group = "audio#" + std::to_string(++n);
        const AVStream* s = stream(t.id);
        common(group, s);
        char layout[64] = {};
        if (s->codecpar->ch_layout.nb_channels > 0) av_channel_layout_describe(&s->codecpar->ch_layout, layout, sizeof layout);
        sheet.add(group, "channels", layout);
        sheet.number(group, "sample_rate", s->codecpar->sample_rate);
        sheet.number(group, "bitrate", bitrate(s));
        names(group, t);
    }
    n = 0;
    for (const TrackInfo& t : info_.subtitles) {
        const std::string group = "subtitle#" + std::to_string(++n);
        sheet.add(group, "codec", t.codec);
        names(group, t);
    }
    const AVDictionaryEntry* e = nullptr;
    while ((e = av_dict_iterate(format_->metadata, e))) sheet.add("tag", one_line(e->key).c_str(), e->value);
    return std::move(sheet.text);
}

}  // namespace koma
