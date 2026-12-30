// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "view.h"

#include <algorithm>
#include <cmath>

namespace koma {

namespace {

/* Pixels around a cut that are made as well, so that super resolution knows what is beside the edge. */
constexpr double kMargin = 4;

void seen(const KomaView& view, const FilmShape& film, double& width, double& height) {
    const Turn turn = film.turn.then(turn_of(view.turn, view.mirror));
    width = turn.sideways() ? film.height : film.width;
    height = turn.sideways() ? film.width : film.height;
    if (view.shape_w && view.shape_h) width = height * view.shape_w / view.shape_h;
}

Box turned(const Turn& turn, double x0, double y0, double x1, double y1) {
    turn.apply(x0, y0);
    turn.apply(x1, y1);
    return {std::min(x0, x1), std::min(y0, y1), std::abs(x1 - x0), std::abs(y1 - y0)};
}

}  // namespace

void Turn::apply(double& x, double& y) const {
    const double a = x, b = y;
    switch (quarters) {
        case 0: break;
        case 1: x = 1 - b, y = a; break;
        case 2: x = 1 - a, y = 1 - b; break;
        default: x = b, y = 1 - a; break;
    }
    if (swapped) x = 1 - x;
}

Turn turn_of(u32 quarters, u32 mirror) {
    /* To swap top and bottom is to turn by half and swap left and right. */
    return Turn{quarters & 3, false}.then({mirror & 2, (mirror & 3) == 1 || (mirror & 3) == 2});
}

PixelTurn pixel_turn(Turn turn, u32 width, u32 height) {
    const int w = int(width), h = int(height);
    PixelTurn t;
    switch (turn.quarters) {
        case 0: break;
        case 1: t = {0, -1, h - 1, 1, 0, 0}; break;
        case 2: t = {-1, 0, w - 1, 0, -1, h - 1}; break;
        default: t = {0, 1, 0, -1, 0, w - 1}; break;
    }
    if (turn.swapped) t.xx = -t.xx, t.xy = -t.xy, t.x0 = (turn.sideways() ? h : w) - 1 - t.x0;
    return t;
}

RECT Placement::visible() const {
    const LONG left = std::clamp<LONG>(x, 0, LONG(window_width)), top = std::clamp<LONG>(y, 0, LONG(window_height));
    return {left, top, std::clamp<LONG>(x + LONG(width), left, LONG(window_width)), std::clamp<LONG>(y + LONG(height), top, LONG(window_height))};
}

Box Placement::box_of(const Box& part) const {
    const Box b = turned(turn, part.x, part.y, part.x + part.width, part.y + part.height);
    return {x + b.x * width, y + b.y * height, b.width * width, b.height * height};
}

Placement place(const KomaView& view, const FilmShape& film, u32 window_width, u32 window_height) {
    double w = 0, h = 0;
    seen(view, film, w, h);
    Placement p{window_width, window_height};
    p.turn = film.turn.then(turn_of(view.turn, view.mirror));
    if (w <= 0 || h <= 0) return p;
    const double fit_x = window_width / w, fit_y = window_height / h;
    double kx = 1, ky = 1;
    switch (view.fit) {
        case KOMA_FIT_OUTSIDE: kx = ky = std::max(fit_x, fit_y); break;
        case KOMA_FIT_STRETCH: kx = fit_x, ky = fit_y; break;
        case KOMA_FIT_PIXELS: break;
        default: kx = ky = std::min(fit_x, fit_y); break;
    }
    const double zoom = view.zoom ? std::clamp(view.zoom, 50u, 20000u) / 1000.0 : 1.0;
    const auto size = [&](double v) { return u32(std::clamp(std::lround(v * zoom), 2L, 200'000L)); };
    p.width = size(w * kx);
    p.height = size(h * ky);
    const auto middle = [](u32 window, u32 picture, i32 off) {
        const i64 left = i64(window) - i64(picture);
        return i32((left >= 0 ? left / 2 : -((1 - left) / 2)) + std::llround(double(std::clamp(off, -100'000, 100'000)) * picture / 10'000));
    };
    p.x = middle(window_width, p.width, view.off_x);
    p.y = middle(window_height, p.height, view.off_y);
    return p;
}

void seen_size(const KomaView& view, const FilmShape& film, u32& width, u32& height) {
    double w = 0, h = 0;
    seen(view, film, w, h);
    width = u32(std::lround(w));
    height = u32(std::lround(h));
}

Cut cut(const Placement& p, u32 width, u32 height) {
    Cut c{0, 0, width, height, p.plain_width(), p.plain_height(), {p.x, p.y, p.x + LONG(p.width), p.y + LONG(p.height)}, {0, 0, 1, 1}};
    const RECT v = p.visible();
    const bool whole = v.left == c.place.left && v.top == c.place.top && v.right == c.place.right && v.bottom == c.place.bottom;
    if (whole || !p.width || !p.height || !width || !height) return c;
    const auto share = [](LONG at, i32 from, u32 size) { return (double(at) - from) / size; };
    const Box seen = turned(p.turn.inverse(), share(v.left, p.x, p.width), share(v.top, p.y, p.height), share(v.right, p.x, p.width), share(v.bottom, p.y, p.height));
    const auto range = [](double from, double length, u32 size, u32& at, u32& count) {
        const double a = std::floor(from * size + 1e-6) - kMargin, b = std::ceil((from + length) * size - 1e-6) + kMargin;
        at = u32(std::clamp(a, 0.0, size - 1.0));
        count = u32(std::clamp(b, at + 1.0, double(size))) - at;
    };
    range(seen.x, seen.width, width, c.x, c.width);
    range(seen.y, seen.height, height, c.y, c.height);
    c.part = {double(c.x) / width, double(c.y) / height, double(c.width) / width, double(c.height) / height};
    const Box on_screen = p.box_of(c.part);
    c.place = {std::lround(on_screen.x), std::lround(on_screen.y), std::lround(on_screen.x + on_screen.width), std::lround(on_screen.y + on_screen.height)};
    c.place.right = std::max(c.place.right, c.place.left + 2);
    c.place.bottom = std::max(c.place.bottom, c.place.top + 2);
    c.out_width = u32(c.place.right - c.place.left);
    c.out_height = u32(c.place.bottom - c.place.top);
    if (p.turn.sideways()) std::swap(c.out_width, c.out_height);
    return c;
}

Tone tone(const KomaColors& k) {
    Tone t;
    t.plain = !k.brightness && !k.contrast && !k.saturation && !k.hue && !k.gamma;
    if (t.plain) return t;
    const auto permille = [](i32 v) { return std::clamp(v, -1000, 1000) / 1000.0; };
    const double contrast = 1 + permille(k.contrast), strength = contrast * (1 + permille(k.saturation));
    const double angle = std::clamp(k.hue, -1800, 1800) / 1800.0 * 3.14159265358979323846;
    const double lift = 0.5 - 0.5 * contrast + permille(k.brightness);
    const double weight[3] = {0.2126, 0.7152, 0.0722};
    /* Brightness stays apart from colour: blue minus brightness and red minus brightness turn and grow, green follows. */
    const double co = std::cos(angle) * strength, si = std::sin(angle) * strength;
    const double blue = 1.8556, red = 1.5748;
    for (int in = 0; in < 3; ++in) {
        const double y = weight[in], u = ((in == 2) - y) / blue, v = ((in == 0) - y) / red;
        const double y2 = y * contrast, u2 = u * co - v * si, v2 = u * si + v * co;
        const double r = y2 + red * v2, b = y2 + blue * u2;
        t.rows[0][in] = float(r);
        t.rows[1][in] = float((y2 - weight[0] * r - weight[2] * b) / weight[1]);
        t.rows[2][in] = float(b);
    }
    for (auto& row : t.rows) row[3] = float(lift);
    t.exponent = float(std::exp2(-permille(k.gamma)));
    return t;
}

}  // namespace koma
