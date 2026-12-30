// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <deque>

#include "media.h"

struct AVPacket;

namespace koma {

/* Writes an MP4 file: pictures from the card through its hardware encoder, and one sound track, copied or encoded as AAC.
   Used by one thread, with the card current. Times are nanoseconds from the start of the file. */
class FilmWriter {
public:
    enum class Codec { H264, Hevc, Av1 };

    /* `quality` is the encoder's own number, where less is better; 0 takes what suits the codec. Once `interrupt` returns
       true, nothing is written any more and every call fails. */
    FilmWriter(const std::string& path, const Card& card, u32 width, u32 height, Rational rate, Codec codec, u32 quality,
               std::function<bool()> interrupt);
    ~FilmWriter();
    FilmWriter(const FilmWriter&) = delete;
    FilmWriter& operator=(const FilmWriter&) = delete;

    /* Before `begin`: how the pictures have to be turned for the viewer. They are written as they come. */
    void turn(Turn turn);
    /* One of these before `begin`, or none for a silent film. */
    void copy_sound(const AVStream* from);
    void encode_sound(u32 rate, u32 channels);
    void begin();

    /* The image may still be in the making on `stream`; it can be used again for work queued there afterwards. */
    void picture(const Image& image, i64 pts_ns, i64 duration_ns, CUstream stream);
    /* A packet of the track given to `copy_sound`, with its times counted from `start_ns`. Takes it over. */
    void sound(AVPacket* packet, i64 start_ns);
    /* Interleaved samples, one after the other from the start of the file on. */
    void sound(const float* samples, u32 frames);
    void finish();

private:
    template <class T>
    using Av = std::unique_ptr<T, AvFree>;
    struct Waiting {
        Av<AVFrame> frame;
        GpuMark made;
    };
    void encode_first();
    void drain(AVCodecContext& encoder, int track);
    void send_sound(bool last);

    const Card& card_;
    const bool deep_;
    const std::function<bool()> interrupt_;
    AVFormatContext* format_ = nullptr;
    Av<AVBufferRef> device_, frames_;
    Av<AVCodecContext> video_, audio_;
    Av<AVFrame> samples_;
    std::vector<float> pending_;            /* interleaved, less than one frame of the encoder */
    i64 samples_sent_ = 0;
    int sound_track_ = -1;
    Rational sound_unit_;                   /* of the times in copied packets */
    AVPacket* packet_ = nullptr;
    std::deque<std::unique_ptr<Waiting>> waiting_;
};

}  // namespace koma
