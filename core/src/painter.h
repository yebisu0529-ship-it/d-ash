// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <memory>
#include <string>
#include <string_view>
#include <vector>

#include "util.h"

struct AVSubtitle;

namespace koma {

/* A picture of the film that subtitles are painted for: its size in pixels, and where the whole film lies in it. Parts of the
   film are outside while the viewer has zoomed in. Everything as the viewer sees it, so already turned. */
struct Canvas {
    u32 width = 0, height = 0;
    double film_x = 0, film_y = 0, film_width = 0, film_height = 0;
    bool operator==(const Canvas&) const = default;
};

/* How the viewer wants them. */
struct SubtitleTaste {
    u32 size = 1000;    /* permille of their own size */
    u32 raise = 0;      /* dialogue stands so much higher, permille of the height of the visible film */
    bool operator==(const SubtitleTaste&) const = default;
};

/* The part of a canvas that has something on it. */
struct Painting {
    i32 x = 0, y = 0;
    u32 width = 0, height = 0;      /* 0: there is nothing to see */
    std::vector<u8> pixels;         /* RGBA in rows without gaps, the colours multiplied by alpha */
};

/* A subtitle track that is drawn into the film. Used by one thread at a time. */
class DrawnTrack {
public:
    virtual ~DrawnTrack() = default;
    /* Paints what is to be seen at a moment of the film; the moments come in any order. False when that is the same as with
       the call before, and `out` is as it was. */
    virtual bool paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) = 0;
};

/* What a picture of styled subtitles may cost: processor time, and bytes for bitmaps. What needs more is left out of it.
   Only tests change this. */
struct PaintingLimits {
    i64 work_ns = kSecond / 2, bytes = i64(1) << 30;
};
extern PaintingLimits painting_limits;

/* ASS and SSA, painted by libass. */
class StyledTrack final : public DrawnTrack {
public:
    struct Font {
        std::string name;
        const u8* data = nullptr;   /* copied */
        size_t size = 0;
    };
    struct Film {
        u32 width = 0, height = 0;  /* as coded in the file */
        bool bt709 = true;          /* its colours; old scripts mean BT.601 and look wrong otherwise */
    };
    struct Line {
        i64 start_ns = 0, end_ns = 0;
        std::string text;           /* with its override tags */
    };

    /* `script` is a whole file in UTF-8, or only what comes before the events, as Matroska keeps it. `fonts` come with the
       film. Throws when it is no script. */
    StyledTrack(std::string_view script, const std::vector<Font>& fonts, const Film& film);
    ~StyledTrack() override;
    /* An event as Matroska keeps it: ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text. One that is there
       already changes nothing. */
    void add(std::string_view event, i64 start_ns, i64 duration_ns);
    /* All events, in the order they start. */
    std::vector<Line> lines() const;
    bool paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) override;

private:
    struct State;
    std::unique_ptr<State> state_;
};

/* Subtitles that are pictures: PGS, VobSub, DVB. */
class PictureTrack final : public DrawnTrack {
public:
    static constexpr i64 kUntilNext = INT64_MAX;

    PictureTrack();
    ~PictureTrack() override;
    /* What FFmpeg has decoded, also an empty one, which ends what is on screen. Places in it count in a picture of
       `width` x `height`. With `kUntilNext` it stays until another one begins. One that is there already changes nothing.
       Only the newest few hundred are kept. */
    void add(const AVSubtitle& subtitle, u32 width, u32 height, i64 start_ns, i64 end_ns);
    /* The film is read on from another place. What stays "until next" is not shown any further than it was painted, because
       the one that ends it can lie in between. */
    void jumped();
    bool paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) override;

private:
    struct State;
    std::unique_ptr<State> state_;
};

}  // namespace koma
