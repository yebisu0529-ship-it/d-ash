// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <condition_variable>
#include <deque>
#include <mutex>
#include <optional>
#include <span>

#include "gpu.h"
#include "view.h"

struct AVFormatContext;
struct AVCodecContext;
struct AVCodecDescriptor;
struct AVStream;
struct AVPacket;
struct AVFrame;
struct AVBufferRef;
struct AVFilterGraph;
struct AVFilterContext;
struct SwsContext;

namespace koma {

struct Rational {
    u32 num = 0, den = 1;
    double value() const { return den ? double(num) / den : 0.0; }
};

struct TrackInfo {
    int id = -1;
    std::string language, title, codec;
    bool preferred = false;     /* the file wants it to be shown */
    bool added = false;         /* it comes from another file */
    bool forced = false;        /* subtitles for the parts that viewers of the film's own language need, too */
    enum class Kind { Text, Styled, Pictures } kind = Kind::Text;       /* of subtitles */
};
TrackInfo::Kind kind_of(const AVCodecDescriptor& codec);

struct Chapter {
    i64 start_ns = 0;
    std::string title;
};

struct MediaInfo {
    i64 duration_ns = 0;
    u32 width = 0, height = 0;          /* coded picture; 0 without moving pictures */
    FilmShape shape;                    /* the same with square pixels, and how it has to be turned */
    Rational fps;                       /* of the pictures that come out of the decoder */
    enum class Fields { Whole, Marked, All } fields = Fields::Whole;    /* which pictures are taken apart into two */
    bool remote = false, live = false;  /* over the network; without an end */
    bool bt709 = true;                  /* what its colours mean, for scripts that were made for the other kind */
    std::string codec, color;
    std::vector<TrackInfo> video, audio, subtitles;
    std::vector<Chapter> chapters;
};

/* A picture that stands still. */
struct Still {
    u32 width = 0, height = 0;
    std::vector<u8> rgba;
};

/* A file inside a file. */
struct Attachment {
    std::string name;
    const u8* data;
    size_t size;
};
std::vector<Attachment> fonts_in(std::span<AVStream* const> streams);

/* Where a film comes from, and what of it is wanted. */
struct Origin {
    std::string path;           /* a file or an address */
    std::string headers;        /* for http, as in koma_core.h */
    int video = -1;             /* the track of pictures; the best one by default */
    u32 deinterlace = 1;        /* KOMA_OPT_DEINTERLACE */
    bool only_sound = false;    /* its pictures do not matter */
};
bool is_address(const std::string& path);
/* The `server` of \\server\share\film, in every way in which Windows and FFmpeg take it; empty for a file of this PC. */
std::string other_computer(std::string_view name);
/* A file can name others, like the pieces of a stream, and Windows signs in on the computer that such a name leads to. So names
   that lead to another computer than `file` is on are refused. `file` is what will be opened, and has to live as long. */
void only_from_its_computer(AVFormatContext* format, const std::string& file);

/* Where a jump leads: to a moment of the film, or to a whole picture, `after` places behind the one that is on screen at that
   moment, or to a key picture near it. The film goes on from the moment, but from the beginning of the picture. */
struct Goal {
    i64 ns = 0;
    bool picture = false;
    u32 after = 0;
    int key = 0;                /* 1 the next key picture, -1 the one before */
    i64 until = INT64_MAX;      /* playing ends there */
};

/* Compressed packets of one stream. The reader blocks on `take`, the demuxer checks `seconds`. */
class PacketQueue {
public:
    struct Item {
        AVPacket* packet = nullptr;   /* null: end of file, or a flush when `flush` is set */
        u32 epoch = 0;
        bool flush = false;
        Goal goal;                    /* with `flush`: pictures and sound before this are dropped */
    };
    ~PacketQueue() { clear(); }
    void put(Item item, double seconds);
    /* Waits for an item. Empty when the queue was closed. */
    std::optional<Item> take();
    void clear();
    void close();
    void reopen();
    double seconds() const;
    size_t bytes() const;

private:
    mutable std::mutex mutex_;
    std::condition_variable ready_;
    struct Entry {
        Item item;
        double seconds;
        size_t bytes;
    };
    std::deque<Entry> items_;
    double seconds_ = 0;
    size_t bytes_ = 0;
    bool closed_ = false;
};

/* What went wrong while something was read or decoded. Damage in a film is skipped, because the rest of it is still wanted.
   After any other failure something is missing for no fault of the film. */
struct Trouble {
    u32 damaged = 0;
    std::string failure;              /* the first one */
    void add(const char* what, int error);
};

/* An open file. The demuxer side is used by one thread, each decoder by one other thread. */
class Media {
public:
    /* `interrupt` is polled during slow reads; returning true aborts them. */
    Media(const Origin& origin, std::function<bool()> interrupt);
    ~Media();
    Media(const Media&) = delete;
    Media& operator=(const Media&) = delete;

    const MediaInfo& info() const { return info_; }
    int video_stream() const { return video_; }     /* -1 without moving pictures */
    int audio_stream() const { return audio_; }
    void select_audio(int id);

    /* Null at the end of the file, and where it cannot be read any further. The caller owns the packet. */
    AVPacket* read();
    const Trouble& trouble() const { return trouble_; }
    /* What is read next begins with a key picture that is not behind that moment, if there is one. */
    void seek(i64 target_ns);
    /* To the first key picture from a moment on (1) or the last one up to it (-1), and says when that is. Nothing when there
       is none. */
    std::optional<i64> seek_key(i64 from_ns, int direction);
    /* Reads the packets of one stream only. */
    void only(int id);
    double packet_seconds(const AVPacket* packet) const;
    i64 time_of(const AVPacket* packet) const;
    AVStream* stream(int id) const;
    i64 start_ns() const { return start_ns_; }

    /* The picture that belongs to the sound, in the file or beside it. */
    std::optional<Still> cover() const;
    /* Fonts that came with the film. */
    std::vector<Attachment> fonts() const { return fonts_in(streams_); }
    /* What `details` of the interface says, without added tracks. */
    std::string details() const;

private:
    void open(const Origin& origin);
    void list_tracks();
    void describe_video(const Origin& origin);
    int clock_stream() const { return video_ >= 0 ? video_ : audio_; }
    void jump(i64 target_ns);
    void jump_to_start();
    /* Reads on to the first key picture, which `read` gives next, and says when it is. */
    std::optional<i64> find_key();
    /* When the first picture or sound is that can be had. `read` still gives it. */
    i64 first_time();
    void forget();

    AVFormatContext* format_ = nullptr;
    std::vector<AVStream*> streams_;        /* as they were at the start; FFmpeg may add some while it reads */
    std::function<bool()> interrupt_;
    std::string path_;
    std::deque<AVPacket*> ahead_;           /* read already, while looking for a key picture */
    MediaInfo info_;
    Trouble trouble_;
    int video_ = -1, audio_ = -1, cover_ = -1;
    i64 start_ns_ = 0;
};

/* Gives things of FFmpeg back to it. */
struct AvFree {
    void operator()(AVBufferRef* p) const;
    void operator()(AVCodecContext* p) const;
    void operator()(AVFrame* p) const;
    void operator()(SwsContext* p) const;
};

struct DecodedPicture {
    i64 pts_ns = 0, duration_ns = 0;
    YuvView view;                  /* valid until the next call on the decoder */
    ColorParams color{};
};

/* Hardware decoding on one card, with a fallback to the CPU. Used by one thread. */
class VideoDecoder {
public:
    /* Pictures are ready for work that is queued on `stream` afterwards. */
    VideoDecoder(const Media& media, const Card& card, CUstream stream);
    ~VideoDecoder();
    VideoDecoder(const VideoDecoder&) = delete;
    VideoDecoder& operator=(const VideoDecoder&) = delete;

    /* Null packet drains the decoder at the end of the file. */
    void send(const AVPacket* packet);
    /* Goes to the next finished frame in display order. False when more packets are needed. */
    bool next();
    i64 pts_ns() const { return now_.pts_ns; }
    /* That frame on the card, for work that is queued on the stream afterwards. Valid until the next call. */
    DecodedPicture picture() { return describe(frame_.get(), now_); }
    /* Puts that frame aside in place of an earlier one. */
    void keep();
    bool has_kept() const;
    DecodedPicture kept() { return describe(kept_.get(), kept_time_); }
    void forget();
    /* After a jump. Frames that carry no time of their own count from `from_ns`. */
    void flush(i64 from_ns);
    bool on_gpu() const { return on_gpu_; }
    const Trouble& trouble() const { return trouble_; }

private:
    struct Time {
        i64 pts_ns = 0, duration_ns = 0;
    };
    class Fields;
    bool receive();
    DecodedPicture describe(const AVFrame* frame, Time time);
    /* Brings a frame decoded by the processor to the card. Returns how many bits of a sample count. */
    int upload(const AVFrame* frame, YuvView& view);

    const Media& media_;
    const CUstream stream_;
    template <class T>
    using Av = std::unique_ptr<T, AvFree>;
    Av<AVBufferRef> device_;
    Av<AVCodecContext> codec_;
    Av<AVFrame> frame_, kept_, converted_;
    Av<SwsContext> sws_;
    std::unique_ptr<Fields> fields_;    /* takes interlaced pictures apart */
    Time now_, kept_time_;
    i64 next_pts_ = 0;             /* for a frame without a time */
    Trouble trouble_;
    struct Staging {
        CUdeviceptr data = 0;
        size_t pitch = 0, line = 0, rows = 0;
    };
    std::array<Staging, 3> staging_{};
    bool on_gpu_ = false;
};

struct SoundBlock {
    const float* samples = nullptr;   /* interleaved, valid until the next call */
    u32 frames = 0;
    i64 pts_ns = 0;
};

/* What is done to the sound on its way. */
struct SoundShape {
    u32 speed = 1000;       /* permille */
    bool even = false;      /* quiet and loud passages come closer together */
    bool operator==(const SoundShape&) const = default;
};

/* Decodes one sound track and converts it to the device format and the playback speed. */
class SoundDecoder {
public:
    SoundDecoder(const Media& media, int stream, u32 rate, u32 channels, const SoundShape& shape);
    ~SoundDecoder();
    SoundDecoder(const SoundDecoder&) = delete;
    SoundDecoder& operator=(const SoundDecoder&) = delete;

    void send(const AVPacket* packet);
    /* Blocks follow on each other, except where the file leaves something out or begins anew. */
    std::optional<SoundBlock> receive();
    /* Samples before `from_ns` are dropped after a seek. */
    void flush(i64 from_ns);
    const SoundShape& shape() const { return shape_; }
    const Trouble& trouble() const { return trouble_; }

private:
    void build_filter(const AVFrame* like);
    void drop_filter();
    void empty_filter();

    const Media& media_;
    const int stream_;
    const u32 rate_, channels_;
    const SoundShape shape_;
    AVCodecContext* codec_ = nullptr;
    AVFrame* frame_ = nullptr;
    AVFrame* out_ = nullptr;
    AVFilterGraph* graph_ = nullptr;
    AVFilterContext *source_ = nullptr, *sink_ = nullptr;
    int in_rate_ = 0, in_format_ = -1, in_channels_ = 0;
    i64 from_ns_ = 0;
    i64 base_ns_ = 0;       /* media time of the first sample that entered the filter */
    i64 taken_ = 0;         /* samples that entered it since, and those that left it */
    i64 produced_ = 0;
    i64 next_ns_ = 0;       /* when the coming frame begins if nothing is missing before it */
    int astray_ = 0;        /* frames in a row that say something else */
    bool anchored_ = false; /* the filter is at work */
    bool waiting_ = false;  /* `frame_` waits for the filter to be empty */
    Trouble trouble_;
};

}  // namespace koma
