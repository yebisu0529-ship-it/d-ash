// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "media.h"

#include <algorithm>
#include <cmath>
#include <cstdlib>

#include "av.h"

extern "C" {
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/channel_layout.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_cuda.h>
#include <libavutil/mastering_display_metadata.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <libswscale/swscale.h>
}

namespace koma {

namespace {

/* Sound that comes this much too early or too late begins anew. Some files give every packet a slightly wrong time, so
   less only counts when it lasts. */
constexpr i64 kGap = 100 * kMs, kSmallGap = 40 * kMs;
constexpr int kLasting = 8;

bool decodes_on_card(const AVCodecParameters* p) {
    const AVPixFmtDescriptor* d = av_pix_fmt_desc_get(static_cast<AVPixelFormat>(p->format));
    const bool full_chroma = d && d->log2_chroma_w == 0 && d->nb_components >= 3;
    if (p->codec_id == AV_CODEC_ID_H264 && full_chroma) return false;
    return !(d && (d->flags & AV_PIX_FMT_FLAG_RGB));
}

const AVCodec* card_decoder(AVCodecID id) {
    void* state = nullptr;
    while (const AVCodec* c = av_codec_iterate(&state)) {
        if (c->id != id || !av_codec_is_decoder(c)) continue;
        for (int i = 0;; ++i) {
            const AVCodecHWConfig* hw = avcodec_get_hw_config(c, i);
            if (!hw) break;
            if (hw->device_type == AV_HWDEVICE_TYPE_CUDA && (hw->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX)) return c;
        }
    }
    return nullptr;
}

AVPixelFormat pick_format(AVCodecContext*, const AVPixelFormat* offered) {
    for (const AVPixelFormat* f = offered; *f != AV_PIX_FMT_NONE; ++f)
        if (*f == AV_PIX_FMT_CUDA) return *f;
    for (const AVPixelFormat* f = offered; *f != AV_PIX_FMT_NONE; ++f) {
        const AVPixFmtDescriptor* d = av_pix_fmt_desc_get(*f);
        if (d && !(d->flags & AV_PIX_FMT_FLAG_HWACCEL)) return *f;
    }
    return AV_PIX_FMT_NONE;
}

struct Weights {
    double r, b;
};

Weights matrix_weights(AVColorSpace space, int height) {
    switch (space) {
        case AVCOL_SPC_BT709: return {0.2126, 0.0722};
        case AVCOL_SPC_BT2020_NCL:
        case AVCOL_SPC_BT2020_CL: return {0.2627, 0.0593};
        case AVCOL_SPC_BT470BG:
        case AVCOL_SPC_SMPTE170M: return {0.299, 0.114};
        case AVCOL_SPC_SMPTE240M: return {0.212, 0.087};
        default: return height >= 720 ? Weights{0.2126, 0.0722} : Weights{0.299, 0.114};
    }
}

/* `bits` is how many bits of a sample count; decoders on the card shift theirs to the top of 16. */
ColorParams color_params(const AVFrame* f, int bits, bool from_rgb) {
    ColorParams p{};
    p.scale = 1.0f / (255.0f * float(1 << (bits - 8)));
    const bool full = !from_rgb && f->color_range == AVCOL_RANGE_JPEG;
    p.offset_y = full ? 0.0f : 16.0f / 255.0f;
    p.gain_y = full ? 1.0f : 255.0f / 219.0f;
    p.gain_c = full ? 1.0f : 255.0f / 224.0f;
    const Weights w = from_rgb ? Weights{0.299, 0.114} : matrix_weights(f->colorspace, f->height);
    const double g = 1.0 - w.r - w.b;
    p.r_v = float(2.0 * (1.0 - w.r));
    p.b_u = float(2.0 * (1.0 - w.b));
    p.g_u = float(-2.0 * w.b * (1.0 - w.b) / g);
    p.g_v = float(-2.0 * w.r * (1.0 - w.r) / g);
    const Transfer t = f->color_trc == AVCOL_TRC_SMPTE2084 ? Transfer::Pq
                       : f->color_trc == AVCOL_TRC_ARIB_STD_B67 ? Transfer::Hlg
                                                                : Transfer::Sdr;
    p.transfer = static_cast<int>(t);
    p.peak = 1000.0f;
    if (const AVFrameSideData* s = av_frame_get_side_data(f, AV_FRAME_DATA_MASTERING_DISPLAY_METADATA)) {
        const auto* m = reinterpret_cast<const AVMasteringDisplayMetadata*>(s->data);
        if (m->has_luminance) p.peak = float(std::clamp(av_q2d(m->max_luminance), 400.0, 10000.0));
    }
    return p;
}

}  // namespace

/* ---------------------------------------------------------------- video */

/* Makes two whole pictures of an interlaced one, on the card when it is there already. The filter looks at the frames before
   and after. To build it anew for every jump takes time and leaves memory behind in the driver, so it goes on: the first frame
   after a jump is also put in as the one before itself, and what comes out for frames of another round is left out. */
class VideoDecoder::Fields {
public:
    Fields(bool all, AVRational unit) : all_(all), unit_(unit) {}
    ~Fields() { drop(); }

    /* Takes the frame over. */
    void put(AVFrame* frame) {
        const std::array<int, 5> kind{frame->width, frame->height, frame->format, int(frame->colorspace), int(frame->color_range)};
        if (graph_ && (ended_ || kind != kind_)) drop();
        kind_ = kind;
        if (!graph_) build(frame);
        frame->pts = frame->best_effort_timestamp;
        frame->opaque = nullptr;
        const auto add = [this](AVFrame* f, int flags) {
            if (const int e = av_buffersrc_add_frame_flags(source_, f, flags); e < 0) fail("taking a picture apart: %s", av_text(e).c_str());
        };
        if (std::exchange(fresh_, false)) add(frame, AV_BUFFERSRC_FLAG_KEEP_REF);
        frame->opaque = reinterpret_cast<void*>(round_);
        add(frame, 0);
    }
    void end() {
        if (graph_ && !std::exchange(ended_, true)) (void)av_buffersrc_add_frame(source_, nullptr);
    }
    bool take(AVFrame* out) {
        while (graph_ && av_buffersink_get_frame(sink_, out) >= 0) {
            if (reinterpret_cast<uintptr_t>(out->opaque) == round_) return true;
            av_frame_unref(out);
        }
        return false;
    }
    AVRational unit() const { return av_buffersink_get_time_base(sink_); }
    void jumped() {
        ++round_;
        fresh_ = true;
    }

private:
    void drop() {
        avfilter_graph_free(&graph_);
        ended_ = false;
        fresh_ = true;
    }
    void build(const AVFrame* like) {
        const auto check = [this](int e) {
            if (e >= 0) return;
            drop();
            fail("no way to take interlaced pictures apart: %s", av_text(e).c_str());
        };
        graph_ = avfilter_graph_alloc();
        source_ = avfilter_graph_alloc_filter(graph_, avfilter_get_by_name("buffer"), "in");
        AVBufferSrcParameters* p = av_buffersrc_parameters_alloc();
        p->format = like->format;
        p->width = like->width;
        p->height = like->height;
        p->time_base = unit_;
        p->hw_frames_ctx = like->hw_frames_ctx;
        p->color_space = like->colorspace;
        p->color_range = like->color_range;
        const int set = av_buffersrc_parameters_set(source_, p);
        av_free(p);
        check(set);
        check(avfilter_init_str(source_, nullptr));
        AVFilterContext* split = nullptr;
        const AVFilter* kind = avfilter_get_by_name(like->format == AV_PIX_FMT_CUDA ? "bwdif_cuda" : "bwdif");
        check(avfilter_graph_create_filter(&split, kind, "split", all_ ? "mode=send_field:deint=all" : "mode=send_field:deint=interlaced", nullptr, graph_));
        check(avfilter_graph_create_filter(&sink_, avfilter_get_by_name("buffersink"), "out", nullptr, nullptr, graph_));
        check(avfilter_link(source_, 0, split, 0));
        check(avfilter_link(split, 0, sink_, 0));
        check(avfilter_graph_config(graph_, nullptr));
    }

    const bool all_;
    const AVRational unit_;
    AVFilterGraph* graph_ = nullptr;
    AVFilterContext *source_ = nullptr, *sink_ = nullptr;
    std::array<int, 5> kind_{};
    uintptr_t round_ = 1;       /* counts the jumps */
    bool fresh_ = true;         /* no frame of this round is in it yet */
    bool ended_ = false;
};

void AvFree::operator()(AVBufferRef* p) const { av_buffer_unref(&p); }
void AvFree::operator()(AVCodecContext* p) const { avcodec_free_context(&p); }
void AvFree::operator()(AVFrame* p) const { av_frame_free(&p); }
void AvFree::operator()(SwsContext* p) const { sws_freeContext(p); }

VideoDecoder::VideoDecoder(const Media& media, const Card& card, CUstream stream)
    : media_(media), stream_(stream), frame_(av_frame_alloc()), kept_(av_frame_alloc()), converted_(av_frame_alloc()) {
    const AVStream* s = media.stream(media.video_stream());
    const AVCodec* codec = decodes_on_card(s->codecpar) ? card_decoder(s->codecpar->codec_id) : nullptr;
    on_gpu_ = codec != nullptr;
    if (!codec) codec = avcodec_find_decoder(s->codecpar->codec_id);
    if (!codec) fail("no decoder for %s", avcodec_get_name(s->codecpar->codec_id));
    codec_.reset(avcodec_alloc_context3(codec));
    avcodec_parameters_to_context(codec_.get(), s->codecpar);
    codec_->pkt_timebase = s->time_base;
    if (const auto fields = media.info().fields; fields != MediaInfo::Fields::Whole)
        fields_ = std::make_unique<Fields>(fields == MediaInfo::Fields::All, s->time_base);
    if (on_gpu_) {
        device_.reset(av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_CUDA));
        auto* cuda = static_cast<AVCUDADeviceContext*>(reinterpret_cast<AVHWDeviceContext*>(device_->data)->hwctx);
        cuda->cuda_ctx = card.context();
        cuda->stream = stream;
        if (const int e = av_hwdevice_ctx_init(device_.get()); e < 0) fail("decoder device: %s", av_text(e).c_str());
        codec_->hw_device_ctx = av_buffer_ref(device_.get());
        codec_->get_format = pick_format;
        codec_->thread_count = 1;
        codec_->extra_hw_frames = 2 + (fields_ ? 4 : 0);    /* the frame in hand and the one put aside, and what `Fields` looks at */
    } else {
        codec_->thread_count = 0;
    }
    if (const int e = avcodec_open2(codec_.get(), codec, nullptr); e < 0) fail("decoder: %s", av_text(e).c_str());
}

VideoDecoder::~VideoDecoder() {
    for (const Staging& s : staging_)
        if (s.data) cuMemFree(s.data);
}

void VideoDecoder::send(const AVPacket* packet) {
    if (packet && packet->size == 0) return;        /* stands for a picture that was dropped */
    const int e = avcodec_send_packet(codec_.get(), packet);
    if (e < 0 && e != AVERROR_EOF && e != AVERROR(EAGAIN)) trouble_.add("decoding a picture", e);
}

bool VideoDecoder::receive() {
    av_frame_unref(frame_.get());
    const int e = avcodec_receive_frame(codec_.get(), frame_.get());
    if (e >= 0) return true;
    if (e != AVERROR_EOF && e != AVERROR(EAGAIN)) trouble_.add("decoding a picture", e);
    if (e == AVERROR_EOF && fields_) fields_->end();
    return false;
}

bool VideoDecoder::next() {
    AVRational base = media_.stream(media_.video_stream())->time_base;
    i64 ts = AV_NOPTS_VALUE;
    if (fields_) {
        av_frame_unref(frame_.get());
        while (!fields_->take(frame_.get())) {
            if (receive())
                fields_->put(frame_.get());
            else if (!fields_->take(frame_.get()))
                return false;
            else
                break;
        }
        base = fields_->unit();
        ts = frame_->pts;
    } else {
        if (!receive()) return false;
        ts = frame_->best_effort_timestamp;
    }
    now_.duration_ns = frame_->duration > 0 ? to_ns(frame_->duration, base) : i64(1e9 / std::max(media_.info().fps.value(), 1.0));
    now_.pts_ns = ts == AV_NOPTS_VALUE ? next_pts_ : to_ns(ts, base) - media_.start_ns();
    next_pts_ = now_.pts_ns + now_.duration_ns;
    return true;
}

void VideoDecoder::keep() {
    av_frame_unref(kept_.get());
    av_frame_move_ref(kept_.get(), frame_.get());
    kept_time_ = now_;
}

bool VideoDecoder::has_kept() const { return kept_->buf[0] != nullptr; }

void VideoDecoder::forget() { av_frame_unref(kept_.get()); }

void VideoDecoder::flush(i64 from_ns) {
    av_frame_unref(frame_.get());
    forget();
    avcodec_flush_buffers(codec_.get());
    if (fields_) fields_->jumped();
    next_pts_ = from_ns;
}

DecodedPicture VideoDecoder::describe(const AVFrame* f, Time time) {
    DecodedPicture out;
    out.pts_ns = time.pts_ns;
    out.duration_ns = time.duration_ns;
    YuvView& v = out.view;
    v.width = u32(f->width);
    v.height = u32(f->height);
    int bits = 8;
    bool from_rgb = false;
    if (f->format == AV_PIX_FMT_CUDA) {
        const auto* frames = reinterpret_cast<const AVHWFramesContext*>(f->hw_frames_ctx->data);
        using L = YuvView::Layout;
        switch (frames->sw_format) {
            case AV_PIX_FMT_NV12: v.layout = L::SemiPlanar8; break;
            case AV_PIX_FMT_NV16: v.layout = L::SemiPlanar8, v.half_rows = false; break;
            case AV_PIX_FMT_P010:
            case AV_PIX_FMT_P012:
            case AV_PIX_FMT_P016: v.layout = L::SemiPlanar16, bits = 16; break;
            case AV_PIX_FMT_P210:
            case AV_PIX_FMT_P212:
            case AV_PIX_FMT_P216: v.layout = L::SemiPlanar16, v.half_rows = false, bits = 16; break;
            case AV_PIX_FMT_YUV444P: v.layout = L::Planar8, v.half_columns = v.half_rows = false; break;
            case AV_PIX_FMT_YUV444P10MSB:
            case AV_PIX_FMT_YUV444P12MSB:
            case AV_PIX_FMT_YUV444P16: v.layout = L::Planar16, v.half_columns = v.half_rows = false, bits = 16; break;
            default: fail("decoder format %s is not supported", av_get_pix_fmt_name(frames->sw_format));
        }
        for (size_t i = 0; i < 3; ++i) {
            v.plane[i] = reinterpret_cast<CUdeviceptr>(f->data[i]);
            v.pitch[i] = size_t(f->linesize[i]);
        }
    } else {
        if (on_gpu_) {
            log(Level::Warning, "this %s stream is decoded on the CPU", media_.info().codec.c_str());
            on_gpu_ = false;
        }
        from_rgb = av_pix_fmt_desc_get(static_cast<AVPixelFormat>(f->format))->flags & AV_PIX_FMT_FLAG_RGB;
        bits = upload(f, v);
    }
    out.color = color_params(f, bits, from_rgb);
    return out;
}

/* Three planes of whole bytes or words, which the card reads as they are. */
static bool card_reads(const AVPixFmtDescriptor& d) {
    if (d.nb_components != 3 || d.log2_chroma_w > 1 || d.log2_chroma_h > d.log2_chroma_w) return false;
    if (d.flags & (AV_PIX_FMT_FLAG_RGB | AV_PIX_FMT_FLAG_BE | AV_PIX_FMT_FLAG_PAL | AV_PIX_FMT_FLAG_BITSTREAM | AV_PIX_FMT_FLAG_FLOAT)) return false;
    for (int i = 0; i < 3; ++i) {
        const AVComponentDescriptor& c = d.comp[i];
        if (c.plane != i || c.offset || c.shift || c.step != (c.depth > 8 ? 2 : 1) || c.depth != d.comp[0].depth) return false;
    }
    return true;
}

int VideoDecoder::upload(const AVFrame* f, YuvView& v) {
    const AVPixFmtDescriptor* d = av_pix_fmt_desc_get(static_cast<AVPixelFormat>(f->format));
    if (!card_reads(*d)) {
        const AVPixelFormat want = d->comp[0].depth > 8 ? AV_PIX_FMT_YUV444P10 : AV_PIX_FMT_YUV444P;
        sws_.reset(sws_getCachedContext(sws_.release(), f->width, f->height, static_cast<AVPixelFormat>(f->format), f->width, f->height, want,
                                        SWS_BILINEAR | SWS_ACCURATE_RND, nullptr, nullptr, nullptr));
        if (!sws_) fail("no conversion from %s", d->name);
        if (converted_->width != f->width || converted_->height != f->height || converted_->format != want) {
            av_frame_unref(converted_.get());
            converted_->width = f->width;
            converted_->height = f->height;
            converted_->format = want;
            if (av_frame_get_buffer(converted_.get(), 64) < 0) fail("out of memory");
        }
        if (!(d->flags & AV_PIX_FMT_FLAG_RGB)) {
            const int full = f->color_range == AVCOL_RANGE_JPEG;
            const int* table = sws_getCoefficients(SWS_CS_DEFAULT);
            sws_setColorspaceDetails(sws_.get(), table, full, table, full, 0, 1 << 16, 1 << 16);
        }
        sws_scale(sws_.get(), f->data, f->linesize, 0, f->height, converted_->data, converted_->linesize);
        f = converted_.get();
        d = av_pix_fmt_desc_get(want);
    }
    const int bits = d->comp[0].depth;
    v.layout = bits > 8 ? YuvView::Layout::Planar16 : YuvView::Layout::Planar8;
    v.half_columns = d->log2_chroma_w != 0;
    v.half_rows = d->log2_chroma_h != 0;
    for (int i = 0; i < 3; ++i) {
        const size_t line = size_t(i && v.half_columns ? (f->width + 1) / 2 : f->width) * (bits > 8 ? 2 : 1);
        const size_t rows = size_t(i && v.half_rows ? (f->height + 1) / 2 : f->height);
        Staging& s = staging_[size_t(i)];
        if (s.line != line || s.rows != rows) {
            if (s.data) cuMemFree(s.data);
            s = {};
            KOMA_CUDA(cuMemAllocPitch(&s.data, &s.pitch, line, rows, 4));
            s.line = line;
            s.rows = rows;
        }
        CUDA_MEMCPY2D c{};
        c.srcMemoryType = CU_MEMORYTYPE_HOST;
        c.srcHost = f->data[i];
        c.srcPitch = size_t(f->linesize[i]);
        c.dstMemoryType = CU_MEMORYTYPE_DEVICE;
        c.dstDevice = s.data;
        c.dstPitch = s.pitch;
        c.WidthInBytes = line;
        c.Height = rows;
        KOMA_CUDA(cuMemcpy2DAsync(&c, stream_));    /* returns before the data has arrived, so it must be in line with the reader */
        v.plane[size_t(i)] = s.data;
        v.pitch[size_t(i)] = s.pitch;
    }
    return bits;
}

/* ---------------------------------------------------------------- sound */

SoundDecoder::SoundDecoder(const Media& media, int stream, u32 rate, u32 channels, const SoundShape& shape)
    : media_(media), stream_(stream), rate_(rate), channels_(channels), shape_(shape) {
    const AVStream* s = media.stream(stream);
    const AVCodec* codec = avcodec_find_decoder(s->codecpar->codec_id);
    if (!codec) fail("no decoder for %s", avcodec_get_name(s->codecpar->codec_id));
    codec_ = avcodec_alloc_context3(codec);
    avcodec_parameters_to_context(codec_, s->codecpar);
    codec_->pkt_timebase = s->time_base;
    if (const int e = avcodec_open2(codec_, codec, nullptr); e < 0) fail("sound decoder: %s", av_text(e).c_str());
    frame_ = av_frame_alloc();
    out_ = av_frame_alloc();
}

SoundDecoder::~SoundDecoder() {
    drop_filter();
    av_frame_free(&frame_);
    av_frame_free(&out_);
    avcodec_free_context(&codec_);
}

void SoundDecoder::drop_filter() {
    avfilter_graph_free(&graph_);
    source_ = sink_ = nullptr;
}

void SoundDecoder::build_filter(const AVFrame* like) {
    drop_filter();
    in_rate_ = like->sample_rate;
    in_format_ = like->format;
    in_channels_ = like->ch_layout.nb_channels;
    char layout[128] = {};
    AVChannelLayout known{};
    if (like->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC)
        av_channel_layout_default(&known, in_channels_);
    else
        av_channel_layout_copy(&known, &like->ch_layout);
    av_channel_layout_describe(&known, layout, sizeof layout);
    av_channel_layout_uninit(&known);
    char out_layout[128] = {};
    AVChannelLayout wanted{};
    av_channel_layout_default(&wanted, int(channels_));
    av_channel_layout_describe(&wanted, out_layout, sizeof out_layout);
    av_channel_layout_uninit(&wanted);

    /* Half a second of the sound decides how loud its middle is. */
    std::string tempo = shape_.even ? "dynaudnorm=f=100:g=5:p=0.9:m=8," : "";
    double left = shape_.speed / 1000.0;
    while (left < 0.5) tempo += "atempo=0.5,", left /= 0.5;
    if (std::abs(left - 1.0) > 1e-6) {
        char step[48];
        std::snprintf(step, sizeof step, "atempo=%.6f,", left);
        tempo += step;
    }
    char text[768];
    std::snprintf(text, sizeof text,
                  "abuffer=sample_rate=%d:sample_fmt=%s:channel_layout=%s:time_base=1/%d[a];"
                  "[a]%saresample=%u,aformat=sample_fmts=flt:sample_rates=%u:channel_layouts=%s[b];[b]abuffersink",
                  in_rate_, av_get_sample_fmt_name(static_cast<AVSampleFormat>(in_format_)), layout, in_rate_, tempo.c_str(), rate_, rate_,
                  out_layout);
    graph_ = avfilter_graph_alloc();
    AVFilterInOut *in = nullptr, *out = nullptr;
    int e = avfilter_graph_parse2(graph_, text, &in, &out);
    avfilter_inout_free(&in);
    avfilter_inout_free(&out);
    if (e >= 0) e = avfilter_graph_config(graph_, nullptr);
    if (e < 0) fail("sound conversion: %s", av_text(e).c_str());
    for (unsigned i = 0; i < graph_->nb_filters; ++i) {
        AVFilterContext* c = graph_->filters[i];
        const std::string name = c->filter->name;
        if (name == "abuffer") source_ = c;
        if (name == "abuffersink") sink_ = c;
    }
}

/* What is still in the filter comes out of it with the next calls of `receive`, and then it is over with it. */
void SoundDecoder::empty_filter() {
    anchored_ = false;
    if (av_buffersrc_add_frame(source_, nullptr) < 0) drop_filter();
}

void SoundDecoder::send(const AVPacket* packet) {
    if (packet && packet->size == 0) return;
    const int e = avcodec_send_packet(codec_, packet);
    if (e < 0 && e != AVERROR_EOF && e != AVERROR(EAGAIN)) trouble_.add("decoding sound", e);
}

std::optional<SoundBlock> SoundDecoder::receive() {
    const AVRational unit = media_.stream(stream_)->time_base;
    const i64 per_frame = i64(shape_.speed) * 1'000'000;      /* media time, still to be divided by the rate */
    av_frame_unref(out_);
    for (;;) {
        for (; sink_ && av_buffersink_get_frame(sink_, out_) >= 0; av_frame_unref(out_)) {
            const u32 n = u32(out_->nb_samples);
            const i64 pts = base_ns_ + av_rescale(produced_, per_frame, rate_);
            produced_ += n;
            u32 skip = 0;
            if (pts < from_ns_) skip = u32(std::min<i64>(n, av_rescale(from_ns_ - pts, rate_, per_frame)));
            if (skip < n)
                return SoundBlock{reinterpret_cast<const float*>(out_->data[0]) + size_t(skip) * channels_, n - skip,
                                  pts + av_rescale(skip, per_frame, rate_)};
        }
        if (!waiting_) {
            av_frame_unref(frame_);
            const int e = avcodec_receive_frame(codec_, frame_);
            if (e == AVERROR_EOF && anchored_) {
                empty_filter();
                continue;
            }
            if (e < 0) {
                if (e != AVERROR_EOF && e != AVERROR(EAGAIN)) trouble_.add("decoding sound", e);
                return std::nullopt;
            }
            if (frame_->nb_samples <= 0 || frame_->sample_rate <= 0) continue;
        }
        const i64 ts = frame_->best_effort_timestamp;
        const i64 at = ts == AV_NOPTS_VALUE ? next_ns_ : to_ns(ts, unit) - media_.start_ns();
        const i64 off = std::abs(at - next_ns_);
        astray_ = off > kSmallGap ? astray_ + 1 : 0;
        const bool other = frame_->sample_rate != in_rate_ || frame_->format != in_format_ || frame_->ch_layout.nb_channels != in_channels_;
        waiting_ = anchored_ && (other || off > kGap || astray_ > kLasting);
        if (waiting_) {
            empty_filter();
            continue;
        }
        if (!anchored_) {
            build_filter(frame_);
            base_ns_ = at;
            taken_ = produced_ = astray_ = 0;
            anchored_ = true;
        }
        taken_ += frame_->nb_samples;
        next_ns_ = base_ns_ + av_rescale(taken_, kSecond, in_rate_);
        frame_->pts = AV_NOPTS_VALUE;
        if (frame_->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC) av_channel_layout_default(&frame_->ch_layout, in_channels_);
        if (const int e = av_buffersrc_add_frame(source_, frame_); e < 0) trouble_.add("converting sound", e);
    }
}

void SoundDecoder::flush(i64 from_ns) {
    avcodec_flush_buffers(codec_);
    drop_filter();
    anchored_ = waiting_ = false;
    from_ns_ = next_ns_ = from_ns;
}

}  // namespace koma
