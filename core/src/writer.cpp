// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "writer.h"

#include <algorithm>

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_cuda.h>
#include <libavutil/opt.h>
}

namespace koma {

namespace {

/* Every usual picture rate has whole numbers in this unit. */
constexpr AVRational kTime{1, 240'000};
constexpr AVRational kNs{1, 1'000'000'000};
/* Pictures in the making before the first of them has to be ready. On a card with other work a turn lasts as long as there is
   work waiting, and 32 pictures get done two to four times as fast as 6. */
constexpr size_t kUnderway = 32;
constexpr i64 kMostBits = 800'000'000;          /* a second; HEVC refuses to start with more */

void check(int e, const char* what) {
    if (e >= 0) return;
    char text[AV_ERROR_MAX_STRING_SIZE] = {};
    av_strerror(e, text, sizeof text);
    fail("%s: %s", what, text);
}

const char* encoder_name(FilmWriter::Codec codec) {
    switch (codec) {
        case FilmWriter::Codec::Hevc: return "hevc_nvenc";
        case FilmWriter::Codec::Av1: return "av1_nvenc";
        default: return "h264_nvenc";
    }
}

/* Below these numbers files grow quickly while a VMAF of 99.5 against a nearly lossless file hardly rises. */
u32 usual_quality(FilmWriter::Codec codec) { return codec == FilmWriter::Codec::H264 ? 24 : codec == FilmWriter::Codec::Hevc ? 26 : 33; }

}  // namespace

FilmWriter::FilmWriter(const std::string& path, const Card& card, u32 width, u32 height, Rational rate, Codec codec, u32 quality,
                       std::function<bool()> interrupt)
    : card_(card), deep_(codec != Codec::H264), interrupt_(std::move(interrupt)) {
    const AVCodec* encoder = avcodec_find_encoder_by_name(encoder_name(codec));
    if (!encoder) fail("this FFmpeg has no %s", encoder_name(codec));
    check(avformat_alloc_output_context2(&format_, nullptr, "mp4", path.c_str()), "new file");
    format_->interrupt_callback = {[](void* self) { return int(static_cast<FilmWriter*>(self)->interrupt_()); }, this};
    packet_ = av_packet_alloc();

    device_.reset(av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_CUDA));
    static_cast<AVCUDADeviceContext*>(reinterpret_cast<AVHWDeviceContext*>(device_->data)->hwctx)->cuda_ctx = card.context();
    check(av_hwdevice_ctx_init(device_.get()), "encoder device");
    frames_.reset(av_hwframe_ctx_alloc(device_.get()));
    auto* frames = reinterpret_cast<AVHWFramesContext*>(frames_->data);
    frames->format = AV_PIX_FMT_CUDA;
    frames->sw_format = deep_ ? AV_PIX_FMT_P010 : AV_PIX_FMT_NV12;
    frames->width = int(width);
    frames->height = int(height);
    check(av_hwframe_ctx_init(frames_.get()), "encoder pictures");

    video_.reset(avcodec_alloc_context3(encoder));
    AVCodecContext& v = *video_;
    v.width = int(width);
    v.height = int(height);
    v.pix_fmt = AV_PIX_FMT_CUDA;
    v.hw_frames_ctx = av_buffer_ref(frames_.get());
    v.time_base = kTime;
    v.framerate = {int(rate.num), int(rate.den)};
    v.sample_aspect_ratio = {1, 1};
    v.color_primaries = AVCOL_PRI_BT709;
    v.color_trc = AVCOL_TRC_BT709;
    v.colorspace = AVCOL_SPC_BT709;
    v.color_range = AVCOL_RANGE_MPEG;
    v.chroma_sample_location = AVCHROMA_LOC_LEFT;
    v.gop_size = std::max(1, int(rate.value() * 2 + 0.5));
    v.max_b_frames = 3;
    v.flags |= AV_CODEC_FLAG_GLOBAL_HEADER | AV_CODEC_FLAG_FRAME_DURATION;
    AVDictionary* options = nullptr;
    const auto set = [&](const char* key, const char* value) { av_dict_set(&options, key, value, 0); };
    /* Constant quality, and time to look for the best way to spend the bits. */
    set("preset", "p6");
    set("tune", "hq");
    set("rc", "vbr");
    set("cq", std::to_string(quality ? quality : usual_quality(codec)).c_str());
    set("b", "0");
    /* Without a limit of ours the driver has one of its own, which can be far too low. */
    const i64 most = std::min(kMostBits, i64(double(width) * height * rate.value() * (quality ? 2.0 : codec == Codec::H264 ? 0.35 : 0.22)));
    set("maxrate", std::to_string(most).c_str());
    set("bufsize", std::to_string(most * 2).c_str());
    set("multipass", "fullres");
    set("rc-lookahead", "32");
    set("spatial-aq", "1");
    set("temporal-aq", "1");
    set("b_ref_mode", "middle");
    if (codec == Codec::H264) set("profile", "high");
    if (codec == Codec::Hevc) set("profile", "main10");
    const int e = avcodec_open2(&v, encoder, &options);
    av_dict_free(&options);
    if (e == AVERROR(ENOSYS)) fail("this card cannot write %s", avcodec_get_name(encoder->id));
    check(e, "encoder");

    AVStream* s = avformat_new_stream(format_, nullptr);
    check(avcodec_parameters_from_context(s->codecpar, &v), "picture track");
    if (codec == Codec::Hevc) s->codecpar->codec_tag = MKTAG('h', 'v', 'c', '1');      /* what Apple's players want to see */
    s->time_base = kTime;
    s->avg_frame_rate = v.framerate;
}

FilmWriter::~FilmWriter() {
    waiting_.clear();
    av_packet_free(&packet_);
    if (format_) {
        avio_closep(&format_->pb);
        avformat_free_context(format_);
    }
}

void FilmWriter::turn(Turn turn) {
    if (turn == Turn{}) return;
    AVCodecParameters* p = format_->streams[0]->codecpar;
    AVPacketSideData* side = av_packet_side_data_new(&p->coded_side_data, &p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX, 9 * sizeof(i32), 0);
    if (!side) fail("out of memory");
    /* Fixed point numbers: where a step right and a step down lead, and how far everything has to move to be in the picture. */
    const PixelTurn t = pixel_turn(turn, u32(p->width), u32(p->height));
    const i32 one = 1 << 16;
    const i32 matrix[9] = {t.xx * one, t.yx * one, 0, t.xy * one, t.yy * one, 0, (t.xx + t.xy < 0 ? t.x0 + 1 : 0) * one, (t.yx + t.yy < 0 ? t.y0 + 1 : 0) * one, 1 << 30};
    std::copy_n(reinterpret_cast<const u8*>(matrix), sizeof matrix, side->data);
}

void FilmWriter::copy_sound(const AVStream* from) {
    AVStream* s = avformat_new_stream(format_, nullptr);
    check(avcodec_parameters_copy(s->codecpar, from->codecpar), "sound track");
    s->codecpar->codec_tag = 0;
    s->time_base = from->time_base;
    sound_unit_ = {u32(from->time_base.num), u32(from->time_base.den)};
    sound_track_ = s->index;
}

void FilmWriter::encode_sound(u32 rate, u32 channels) {
    const AVCodec* encoder = avcodec_find_encoder(AV_CODEC_ID_AAC);
    audio_.reset(avcodec_alloc_context3(encoder));
    AVCodecContext& a = *audio_;
    a.sample_rate = int(rate);
    a.sample_fmt = AV_SAMPLE_FMT_FLTP;
    av_channel_layout_default(&a.ch_layout, int(channels));
    a.bit_rate = i64(channels) * 160'000;
    a.time_base = {1, int(rate)};
    a.flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    check(avcodec_open2(&a, encoder, nullptr), "sound encoder");
    AVStream* s = avformat_new_stream(format_, nullptr);
    check(avcodec_parameters_from_context(s->codecpar, &a), "sound track");
    s->time_base = a.time_base;
    sound_track_ = s->index;
    samples_.reset(av_frame_alloc());
    samples_->nb_samples = a.frame_size;
    samples_->format = a.sample_fmt;
    check(av_channel_layout_copy(&samples_->ch_layout, &a.ch_layout), "sound channels");
    check(av_frame_get_buffer(samples_.get(), 0), "sound memory");
}

void FilmWriter::begin() {
    check(avio_open2(&format_->pb, format_->url, AVIO_FLAG_WRITE, &format_->interrupt_callback, nullptr), "new file");
    AVDictionary* options = nullptr;
    av_dict_set(&options, "movflags", "+faststart", 0);     /* so that it can be watched while it is downloaded */
    const int e = avformat_write_header(format_, &options);
    av_dict_free(&options);
    check(e, "new file");
}

void FilmWriter::picture(const Image& image, i64 pts_ns, i64 duration_ns, CUstream stream) {
    auto w = std::make_unique<Waiting>();
    w->frame.reset(av_frame_alloc());
    AVFrame& f = *w->frame;
    check(av_hwframe_get_buffer(frames_.get(), &f, 0), "encoder picture");
    card_.rgba_to_yuv(image, CUdeviceptr(f.data[0]), size_t(f.linesize[0]), CUdeviceptr(f.data[1]), size_t(f.linesize[1]), deep_, stream);
    f.pts = av_rescale_q(pts_ns, kNs, kTime);
    f.duration = std::max<i64>(1, av_rescale_q(pts_ns + duration_ns, kNs, kTime) - f.pts);
    f.color_primaries = AVCOL_PRI_BT709;
    f.color_trc = AVCOL_TRC_BT709;
    f.colorspace = AVCOL_SPC_BT709;
    f.color_range = AVCOL_RANGE_MPEG;
    w->made.set(stream);
    cuStreamQuery(stream);
    waiting_.push_back(std::move(w));
    while (waiting_.size() > kUnderway) encode_first();
}

void FilmWriter::encode_first() {
    waiting_.front()->made.wait();
    check(avcodec_send_frame(video_.get(), waiting_.front()->frame.get()), "encode");
    waiting_.pop_front();
    drain(*video_, 0);
}

void FilmWriter::drain(AVCodecContext& encoder, int track) {
    for (;;) {
        const int e = avcodec_receive_packet(&encoder, packet_);
        if (e == AVERROR(EAGAIN) || e == AVERROR_EOF) return;
        check(e, "encode");
        av_packet_rescale_ts(packet_, encoder.time_base, format_->streams[track]->time_base);
        packet_->stream_index = track;
        check(av_interleaved_write_frame(format_, packet_), "write");
    }
}

void FilmWriter::sound(AVPacket* packet, i64 start_ns) {
    AVStream* s = format_->streams[sound_track_];
    const AVRational unit{int(sound_unit_.num), int(sound_unit_.den)};
    const i64 shift = av_rescale_q(start_ns, kNs, unit);
    if (packet->pts != AV_NOPTS_VALUE) packet->pts -= shift;
    if (packet->dts != AV_NOPTS_VALUE) packet->dts -= shift;
    av_packet_rescale_ts(packet, unit, s->time_base);
    packet->stream_index = sound_track_;
    packet->pos = -1;
    const int e = av_interleaved_write_frame(format_, packet);
    av_packet_free(&packet);
    check(e, "write sound");
}

void FilmWriter::sound(const float* samples, u32 frames) {
    pending_.insert(pending_.end(), samples, samples + size_t(frames) * size_t(audio_->ch_layout.nb_channels));
    send_sound(false);
}

void FilmWriter::send_sound(bool last) {
    const size_t channels = size_t(audio_->ch_layout.nb_channels), whole = size_t(audio_->frame_size) * channels;
    size_t used = 0;
    while (pending_.size() - used >= whole || (last && used < pending_.size())) {
        const size_t frames = std::min(whole, pending_.size() - used) / channels;
        check(av_frame_make_writable(samples_.get()), "sound memory");
        samples_->nb_samples = int(frames);
        for (size_t c = 0; c < channels; ++c) {
            auto* out = reinterpret_cast<float*>(samples_->extended_data[c]);
            for (size_t i = 0; i < frames; ++i) out[i] = pending_[used + i * channels + c];
        }
        samples_->pts = samples_sent_;
        samples_sent_ += i64(frames);
        used += frames * channels;
        check(avcodec_send_frame(audio_.get(), samples_.get()), "encode sound");
        drain(*audio_, sound_track_);
    }
    pending_.erase(pending_.begin(), pending_.begin() + ptrdiff_t(used));
}

void FilmWriter::finish() {
    while (!waiting_.empty()) encode_first();
    check(avcodec_send_frame(video_.get(), nullptr), "encode");
    drain(*video_, 0);
    if (audio_) {
        send_sound(true);
        check(avcodec_send_frame(audio_.get(), nullptr), "encode sound");
        drain(*audio_, sound_track_);
    }
    check(av_write_trailer(format_), "finish the file");
    check(avio_closep(&format_->pb), "finish the file");
}

}  // namespace koma
