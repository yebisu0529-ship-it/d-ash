// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include "koma_core.h"
#include "util.h"

namespace koma {

/* How a picture is turned before the viewer sees it: by quarters clockwise, and then left and right change places or not.
   Every way of turning and mirroring is one of these eight. */
struct Turn {
    u32 quarters = 0;
    bool swapped = false;

    bool sideways() const { return quarters & 1; }
    /* This one first, `next` after it. */
    Turn then(Turn next) const { return {(quarters + (swapped ? 4 - next.quarters : next.quarters)) & 3, swapped != next.swapped}; }
    /* What brings the turned picture back. */
    Turn inverse() const { return {swapped ? quarters : (4 - quarters) & 3, swapped}; }
    /* A point of the picture, as shares of its width and height, becomes the point where it is after turning. */
    void apply(double& x, double& y) const;
    bool operator==(const Turn&) const = default;
};
/* The mirror bits of KomaView. */
Turn turn_of(u32 quarters, u32 mirror);
/* The same for whole pixels: pixel (x, y) of a picture is seen at (xx x + xy y + x0, yx x + yy y + y0). */
struct PixelTurn {
    int xx = 1, xy = 0, x0 = 0, yx = 0, yy = 1, y0 = 0;
};
PixelTurn pixel_turn(Turn turn, u32 width, u32 height);

/* The film as the file gives it: its size with square pixels, before it is turned. */
struct FilmShape {
    u32 width = 0, height = 0;
    Turn turn;
    bool operator==(const FilmShape&) const = default;
};

struct Box {
    double x = 0, y = 0, width = 0, height = 0;
};

/* Where the whole picture lies in the window, in pixels. Parts of it can be outside. */
struct Placement {
    u32 window_width = 0, window_height = 0;
    i32 x = 0, y = 0;
    u32 width = 0, height = 0;
    Turn turn;                      /* of the file and the viewer together */

    /* Its size before turning. */
    u32 plain_width() const { return turn.sideways() ? height : width; }
    u32 plain_height() const { return turn.sideways() ? width : height; }
    /* The part of the window that shows something of it. */
    RECT visible() const;
    /* Where a part of the film lies, given as shares of the picture before turning. */
    Box box_of(const Box& part) const;
    bool operator==(const Placement&) const = default;
};
Placement place(const KomaView& view, const FilmShape& film, u32 window_width, u32 window_height);
/* Size of the picture as it is seen, at the resolution of the film. */
void seen_size(const KomaView& view, const FilmShape& film, u32& width, u32& height);

/* What has to be made of a picture: everything, or while parts of it are outside only what the window shows. */
struct Cut {
    u32 x = 0, y = 0, width = 0, height = 0;        /* pixels of the picture, before turning */
    u32 out_width = 0, out_height = 0;              /* their size on screen, before turning */
    RECT place{};                                   /* and their place in the window */
    Box part;                                       /* as shares of the picture */
};
Cut cut(const Placement& placement, u32 width, u32 height);

/* Colours on their way to the monitor: three rows of factors for red, green, blue and one, and then an exponent. */
struct Tone {
    float rows[3][4] = {{1, 0, 0, 0}, {0, 1, 0, 0}, {0, 0, 1, 0}};
    float exponent = 1;
    bool plain = true;
};
Tone tone(const KomaColors& colors);

}  // namespace koma
