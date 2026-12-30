// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "painter.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <map>
#include <mutex>
#include <optional>
#include <unordered_map>
#include <unordered_set>

#include <ass/ass.h>

extern "C" {
#include <libavcodec/avcodec.h>
}

namespace {

/* What one picture may cost. */
struct Allowance {
    koma::i64 work_ends = INT64_MAX;    /* processor time of the thread, because a busy PC is not the fault of a script */
    koma::i64 last_end = INT64_MAX;     /* the same for a piece of work that has begun */
    koma::i64 ask_at = INT64_MAX;       /* before this moment `work_ends` cannot be reached */
    koma::i64 room = INT64_MAX;         /* bytes for bitmaps */
    bool used_up = false;
    unsigned refused = 0;               /* so often there was no more */
    int refuse() {
        used_up = true;
        ++refused;
        return 0;
    }
};
thread_local Allowance allowance;

koma::i64 worked_ns() {
    FILETIME made, ended, kernel, user;
    GetThreadTimes(GetCurrentThread(), &made, &ended, &kernel, &user);
    const auto ns = [](FILETIME t) { return koma::i64((koma::u64(t.dwHighDateTime) << 32 | t.dwLowDateTime) * 100); };
    return ns(kernel) + ns(user);
}

}  // namespace

/* libass asks these before all work that can take long, during the longest, and for the memory of every bitmap. See PATCHES
   in tools/build_libass.py. */
extern "C" int koma_ass_go_on(void) {
    const koma::i64 now = koma::now_ns();
    if (now < allowance.ask_at) return 1;
    const koma::i64 left = allowance.work_ends - worked_ns();
    allowance.ask_at = now + left;
    return left > 0 ? 1 : allowance.refuse();
}
extern "C" int koma_ass_hold_out(void) {
    return allowance.last_end == INT64_MAX || worked_ns() < allowance.last_end ? 1 : allowance.refuse();
}
extern "C" int koma_ass_room(size_t bytes) {
    if (bytes > 256 << 20 || koma::i64(bytes) > allowance.room) return allowance.refuse();
    allowance.room -= koma::i64(bytes);
    return 1;
}
/* What libass makes while this grows lacks something, and is not kept for other pictures. */
extern "C" unsigned koma_ass_refused(void) { return allowance.refused; }

namespace koma {

PaintingLimits painting_limits;

namespace {

struct Area {
    i32 left = 0, top = 0, right = 0, bottom = 0;

    i32 width() const { return right - left; }
    i32 height() const { return bottom - top; }
    bool empty() const { return right <= left || bottom <= top; }
    void include(const Area& a) {
        if (a.empty()) return;
        *this = empty() ? a : Area{std::min(left, a.left), std::min(top, a.top), std::max(right, a.right), std::max(bottom, a.bottom)};
    }
    Area within(const Area& a) const {
        return {std::max(left, a.left), std::max(top, a.top), std::min(right, a.right), std::min(bottom, a.bottom)};
    }
};

Area film_of(const Canvas& c) {
    return {i32(std::lround(c.film_x)), i32(std::lround(c.film_y)), i32(std::lround(c.film_x + c.film_width)),
            i32(std::lround(c.film_y + c.film_height))};
}
/* The part of the film that is in the picture. */
Area visible_of(const Canvas& c) { return film_of(c).within({0, 0, i32(c.width), i32(c.height)}); }

u32 div255(u32 x) { return (x + 128 + ((x + 128) >> 8)) >> 8; }

void begin(Painting& out, const Area& area) {
    out.x = area.left;
    out.y = area.top;
    out.width = area.empty() ? 0 : u32(area.width());
    out.height = area.empty() ? 0 : u32(area.height());
    out.pixels.assign(size_t(out.width) * out.height * 4, 0);
}

/* What a caller got last. When it holds something else by now, "the same as before" would be wrong. */
struct Given {
    i32 x = 0, y = 0;
    u32 width = 0, height = 0;

    Given() = default;
    explicit Given(const Painting& p) : x(p.x), y(p.y), width(p.width), height(p.height) {}
    bool still_in(const Painting& p) const {
        return p.width == width && (!width || (p.height == height && p.x == x && p.y == y && p.pixels.size() == size_t(width) * height * 4));
    }
};

u64 mix(u64 h, const void* data, size_t size) {
    const auto stir = [&h](u64 word) {
        h = (h ^ word) * 0x9E3779B97F4A7C15;
        h ^= h >> 32;
    };
    const u8* p = static_cast<const u8*>(data);
    u64 word = 0;
    for (; size >= 8; p += 8, size -= 8) {
        std::memcpy(&word, p, 8);
        stir(word);
    }
    word = u64(size) << 56;
    std::memcpy(&word, p, size);
    stir(word);
    return h;
}

}  // namespace

/* ---- ASS and SSA ---- */

namespace {

constexpr char kUsualFamily[] = "Yu Gothic";

/* More than any honest script has. libass looks through all styles for every event, and through the rest of the text for every
   bracket that is not closed. */
constexpr size_t kMostStyles = 4000, kMostEvents = 500'000, kMostBytes = 256 << 20;
constexpr size_t kLongestEvent = 2 << 20, kMostSigns = 20'000, kMostBrackets = 10'000;
/* So many lines at once look for a place, each of them among all others. */
constexpr u32 kMostFree = 500;
constexpr i64 kLastMs = 100LL * 365 * 24 * 3600 * 1000;

constexpr u32 kMostMessages = 20;

i64 to_ms(i64 ns) { return std::clamp((ns >= 0 ? ns : ns - kMs + 1) / kMs, -kLastMs, kLastMs); }

/* What an event is like. */
struct Look {
    bool moves = false;         /* another picture from moment to moment */
    bool placed = false;        /* says itself where it stands; the others make room for each other */
    bool cut = false;           /* libass makes its masks anew for every picture, although they can be the same */
    size_t length = 0;          /* so much of its text is used */
};

Look look_at(const char* text, const char* effect) {
    Look look;
    look.moves = look.placed = !std::strncmp(effect, "Banner;", 7) || !std::strncmp(effect, "Scroll ", 7);
    const size_t size = std::min(std::strlen(text), kLongestEvent);
    size_t signs = 0, brackets = 0;
    bool drawing = false, closing = true;
    while (look.length < size) {
        const char* p = text + look.length;
        const char* end = *p == '{' && closing ? static_cast<const char*>(std::memchr(p, '}', size - look.length)) : nullptr;
        if (!end) {
            if (*p == '{') closing = false;
            signs += (*p & 0xC0) != 0x80 && (!drawing || *p == '{');
            if (signs > kMostSigns) break;
            ++look.length;
            continue;
        }
        while (++p < end) {
            brackets += *p == '(';
            if (*p != '\\') continue;
            while (p[1] == ' ' || p[1] == '\t') ++p;
            const auto is = [tag = p + 1](const char* name) { return !std::strncmp(tag, name, std::strlen(name)); };
            if (is("t") || is("move")) look.moves = look.placed = true;
            else if (is("k") || is("K") || is("fad")) look.moves = true;
            else if (is("pos") || is("org")) look.placed = true;
            else if (is("clip") || is("iclip")) look.cut = true;
            else if (is("p") && !is("pbo")) drawing = std::strtol(p + 2 + std::strspn(p + 2, " ("), nullptr, 10) > 0;
        }
        if (brackets > kMostBrackets) break;
        look.length = size_t(end - text) + 1;
    }
    return look;
}

/* Leaves out what a script has too much of. */
std::string tame(std::string_view script) {
    std::string out;
    out.reserve(std::min(script.size() + 1, kMostBytes));
    size_t styles = 0, events = 0;
    while (!script.empty() && out.size() < kMostBytes) {
        const size_t end = std::min(script.find_first_of(std::string_view("\r\n\0", 3)), script.size());
        const std::string_view line = script.substr(0, end);
        script.remove_prefix(std::min(end + 1, script.size()));
        const std::string_view words = line.substr(std::min(line.find_first_not_of(" \t"), line.size()));
        if (words.starts_with("Style:") && ++styles > kMostStyles) continue;
        if (words.starts_with("Dialogue:") && ++events > kMostEvents) continue;
        out += line.substr(0, kMostBytes - out.size());
        out += '\n';
    }
    return out;
}

/* Tells an event from others, whatever number it has. */
u64 content_of(const ASS_Event& e) {
    const i64 numbers[] = {e.Start, e.Duration, e.Layer, e.Style, e.MarginL, e.MarginR, e.MarginV};
    u64 h = mix(0, numbers, sizeof numbers);
    for (const char* s : {e.Name, e.Effect, e.Text}) h = mix(h, s ? s : "", s ? std::strlen(s) : 0);
    return h;
}

/* How much red and blue count in the brightness. */
struct Matrix {
    double red, blue;
    bool operator==(const Matrix&) const = default;
};
constexpr Matrix kBt601{.299, .114}, kBt709{.2126, .0722};

/* VSFilter brings the colours of a script into the film by the matrix that the script names, BT.601 without one, and then the
   film is shown by its own. Authors have chosen their colours so that they look right after that. */
std::optional<Matrix> matrix_of(ASS_YCbCrMatrix m) {
    switch (m) {
        case YCBCR_DEFAULT:
        case YCBCR_BT601_TV:
        case YCBCR_BT601_PC: return kBt601;
        case YCBCR_BT709_TV:
        case YCBCR_BT709_PC: return kBt709;
        case YCBCR_SMPTE240M_TV:
        case YCBCR_SMPTE240M_PC: return Matrix{.212, .087};
        case YCBCR_FCC_TV:
        case YCBCR_FCC_PC: return Matrix{.30, .11};
        default: return std::nullopt;
    }
}

using u16 = std::uint16_t;
using Color = std::array<u8, 3>;

Color through(Color color, const Matrix& script, const Matrix& film) {
    const double r = color[0], b = color[2];
    const double y = script.red * r + (1 - script.red - script.blue) * color[1] + script.blue * b;
    const double red = y + (r - y) * (1 - film.red) / (1 - script.red), blue = y + (b - y) * (1 - film.blue) / (1 - script.blue);
    const double green = (y - film.red * red - film.blue * blue) / (1 - film.red - film.blue);
    const auto whole = [](double v) { return u8(std::lround(std::clamp(v, 0.0, 255.0))); };
    return {whole(red), whole(green), whole(blue)};
}

/* Lays a colour through a mask over pixels that are multiplied by alpha. Written so that the compiler finds simple loops over
   bytes: most of the time for a picture full of signs is spent here. */
void lay(u8* to, size_t to_pitch, const u8* mask, ptrdiff_t mask_pitch, i32 width, i32 height, Color color, u32 opacity) {
    const u32 pixel = color[0] | u32(color[1]) << 8 | u32(color[2]) << 16 | 0xFF000000;
    const std::vector<u32> inks(size_t(width), pixel);
    std::vector<u32> covers(size_t(width), 0);
    const u8 *ink = reinterpret_cast<const u8*>(inks.data()), *cover = reinterpret_cast<const u8*>(covers.data());
    for (i32 y = 0; y < height; ++y, to += to_pitch, mask += mask_pitch) {
        for (i32 x = 0; x < width; ++x) covers[size_t(x)] = div255(mask[x] * opacity) * 0x01010101u;
        for (size_t i = 0; i < size_t(width) * 4; ++i) {
            const u16 sum = u16(ink[i] * cover[i] + to[i] * (255 - cover[i]) + 128);
            to[i] = u8(u16(sum + (sum >> 8)) >> 8);
        }
    }
}

struct FontFile {
    std::string name;
    std::vector<u8> bytes;
};

/* All tracks of a film come with its fonts. They share one copy until they are painted, and most never are. */
std::shared_ptr<const FontFile> keep(const StyledTrack::Font& font) {
    static std::mutex mutex;
    static std::unordered_map<u64, std::weak_ptr<const FontFile>> known;
    const u64 key = mix(mix(0, font.name.data(), font.name.size()), font.data, font.size);
    std::lock_guard lock(mutex);
    std::erase_if(known, [](const auto& k) { return k.second.expired(); });
    if (auto file = known[key].lock(); file && file->bytes.size() == font.size && !std::memcmp(file->bytes.data(), font.data, font.size)) return file;
    auto file = std::make_shared<const FontFile>(font.name, std::vector<u8>(font.data, font.data + font.size));
    known[key] = file;
    return file;
}

template <auto F>
struct With {
    template <class T>
    void operator()(T* p) const { F(p); }
};

}  // namespace

struct StyledTrack::State {
    struct Line {
        Look look;
        i64 from = 0;
        u32 settled = 0;                /* the view in which it has found its place */
    };
    struct Span {
        i64 from = 0, to = 0;           /* ms */
        u32 line = 0;
    };
    /* The lines on screen at a moment, and from when to when they are the same. */
    struct Scene {
        std::vector<u32> lines;
        i64 since = 0, until = 0;
        bool moves = false, cut = false;
    };

    Film film;
    std::unique_ptr<ASS_Library, With<ass_library_done>> library;
    std::unique_ptr<ASS_Track, With<ass_free_track>> script;
    std::unique_ptr<ASS_Renderer, With<ass_renderer_done>> renderer;
    std::vector<std::shared_ptr<const FontFile>> fonts;         /* until there is a renderer */
    std::vector<Line> lines;                                    /* one for each event of the script */
    std::vector<Span> spans;                                    /* by their beginning */
    std::unordered_set<u64> packets, written;                   /* what `add` got, and what stood in the script itself */
    size_t bytes = 0;
    u32 messages = 0;

    /* libass goes through all events for every picture, so it only gets those on screen. */
    ASS_Track stage{};
    std::vector<ASS_Event> cast;

    Scene scene;
    Canvas canvas;
    SubtitleTaste taste;
    u32 view = 0;                       /* counts the changes of canvas and taste; 0 before the first painting */
    u32 arranged = 0;                   /* the view that libass knows */
    Given given;
    bool blank = true;                  /* the last painting was empty */
    bool current = false;               /* the last painting shows what libass has made last */
    bool partial = false;               /* something was left out of it */
    u64 print = 0;                      /* tells the last painting from others while there are masks made anew, else 0 */

    u32 strain = 0;                     /* so many pictures in a row took too long */
    i64 rest_until = 0;

    static void hear(int level, const char* format, va_list args, void* self);
    void admit(u32 event);
    Scene look(i64 now) const;
    void start();
    void arrange();
    ASS_Image* render(i64 now, const Scene& s, int* change);
    void settle(i64 now);
    void compose(const ASS_Image* images, Painting& out) const;
};

void StyledTrack::State::hear(int level, const char* format, va_list args, void* self) {
    State& s = *static_cast<State*>(self);
    if (level > 2 || s.messages > kMostMessages) return;        /* up to 2: errors and warnings */
    if (++s.messages > kMostMessages) return log(Level::Info, "subtitles: libass has more to say, but that is enough");
    char line[300];
    std::vsnprintf(line, sizeof line, format, args);
    for (char* c = line; *c; ++c)
        if (u8(*c) < ' ') *c = ' ';
    log(level < 2 ? Level::Warning : Level::Info, "subtitles: %s", line);
}

/* Takes an event that libass has read into the lists, except for `spans`, which have to be sorted. */
void StyledTrack::State::admit(u32 event) {
    ASS_Event& e = script->events[event];
    e.Duration += e.Start;
    e.Start = std::clamp<i64>(e.Start, -kLastMs, kLastMs);
    e.Duration = std::clamp<i64>(e.Duration, -kLastMs, kLastMs) - e.Start;
    Look look = look_at(e.Text, e.Effect ? e.Effect : "");
    look.cut |= script->styles[e.Style].BorderStyle == 4;
    e.Text[look.length] = 0;
    lines.push_back({look, e.Start});
    bytes += look.length;
}

StyledTrack::StyledTrack(std::string_view script, const std::vector<Font>& fonts, const Film& film) : state_(std::make_unique<State>()) {
    State& s = *state_;
    s.film = film;
    s.library.reset(ass_library_init());
    if (!s.library) fail("libass does not start");
    ass_set_message_cb(s.library.get(), State::hear, &s);
    ass_set_extract_fonts(s.library.get(), 1);
    s.script.reset(ass_new_track(s.library.get()));
    if (!s.script) fail("libass does not start");
    ass_set_check_readorder(s.script.get(), 0);

    const std::string text = tame(script);
    ass_process_codec_private(s.script.get(), text.data(), int(text.size()));
    /* There are Matroska files with an empty header, and their events can be read all the same. */
    if (s.script->track_type == ASS_Track::TRACK_TYPE_UNKNOWN && !s.script->n_events && text.find_first_not_of(" \t\n") != text.npos)
        fail("this is no ASS script");

    for (u32 i = 0; i < u32(s.script->n_events); ++i) {
        ASS_Event& e = s.script->events[i];
        e.ReadOrder = int(i);
        s.admit(i);
        s.spans.push_back({e.Start, e.Start + e.Duration, i});
        s.written.insert(content_of(e));
    }
    std::stable_sort(s.spans.begin(), s.spans.end(), [](const auto& a, const auto& b) { return a.from < b.from; });
    s.stage = *s.script;
    for (const Font& f : fonts)
        if (f.data && f.size && f.size <= INT_MAX) s.fonts.push_back(keep(f));
}

StyledTrack::~StyledTrack() = default;

void StyledTrack::add(std::string_view event, i64 start_ns, i64 duration_ns) {
    State& s = *state_;
    if (event.size() > kLongestEvent || s.lines.size() >= kMostEvents || s.bytes >= kMostBytes) return;
    constexpr i64 kLast = kLastMs * kMs;
    start_ns = std::clamp(start_ns, -kLast, kLast);
    const i64 start = to_ms(start_ns), end = to_ms(start_ns + std::clamp(duration_ns, i64(0), kLast)), times[] = {start, end};
    if (!s.packets.insert(mix(mix(0, times, sizeof times), event.data(), event.size())).second) return;

    ASS_Track* script = s.script.get();
    const int count = script->n_events;
    ass_process_chunk(script, event.data(), int(event.size()), start, end - start);
    if (script->n_events == count) return;
    if (s.written.contains(content_of(script->events[count]))) {
        ass_free_event(script, count);
        script->n_events = count;
        return;
    }
    s.admit(u32(count));
    const State::Span span{start, end, u32(count)};
    s.spans.insert(std::upper_bound(s.spans.begin(), s.spans.end(), span, [](const auto& a, const auto& b) { return a.from < b.from; }), span);
    s.scene.until = s.scene.since;      /* look again */
}

std::vector<StyledTrack::Line> StyledTrack::lines() const {
    std::vector<Line> out;
    out.reserve(state_->spans.size());
    for (const State::Span& s : state_->spans) out.push_back({s.from * kMs, s.to * kMs, state_->script->events[s.line].Text});
    return out;
}

StyledTrack::State::Scene StyledTrack::State::look(i64 now) const {
    Scene s{{}, INT64_MIN, INT64_MAX};
    u32 free = 0;
    for (const Span& span : spans) {
        if (span.from > now) {
            s.until = std::min(s.until, span.from);
            break;
        }
        if (span.to > now) {
            const Look& look = lines[span.line].look;
            if (look.placed || ++free <= kMostFree) s.lines.push_back(span.line);
            s.moves |= look.moves;
            s.cut |= look.cut;
            s.since = std::max(s.since, span.from);
            s.until = std::min(s.until, span.to);
        } else {
            s.since = std::max(s.since, std::max(span.from, span.to));
        }
    }
    std::sort(s.lines.begin(), s.lines.end());
    return s;
}

void StyledTrack::State::start() {
    if (renderer) return;
    for (const auto& f : fonts) ass_add_font(library.get(), f->name.c_str(), reinterpret_cast<const char*>(f->bytes.data()), int(f->bytes.size()));
    fonts.clear();
    renderer.reset(ass_renderer_init(library.get()));
    if (!renderer) fail("libass does not start");
    ass_set_fonts(renderer.get(), nullptr, kUsualFamily, ASS_FONTPROVIDER_DIRECTWRITE, nullptr, 1);
    ass_set_use_margins(renderer.get(), 1);
}

/* Tells libass about the canvas and the taste. */
void StyledTrack::State::arrange() {
    if (arranged == view) return;
    arranged = view;
    ASS_Renderer* r = renderer.get();
    const Area whole = film_of(canvas), seen = visible_of(canvas);
    ass_set_frame_size(r, seen.width(), seen.height());
    ass_set_margins(r, whole.top - seen.top, seen.bottom - whole.bottom, whole.left - seen.left, seen.right - whole.right);
    if (film.width && film.height) {
        /* The coded size of a film that is turned by a quarter lies on its side. */
        const double shape = canvas.film_width / canvas.film_height, coded = double(film.width) / film.height;
        const bool sideways = std::abs(std::log(shape * coded)) < std::abs(std::log(shape / coded));
        ass_set_storage_size(r, int(sideways ? film.height : film.width), int(sideways ? film.width : film.height));
        ass_set_pixel_aspect(r, sideways ? shape * coded : shape / coded);
    }
    ass_set_font_scale(r, taste.size / 1000.0);
    /* libass counts the height above the margin of a line. */
    const int margin = script->styles[script->default_style].MarginV, height = stage.PlayResY > 0 ? stage.PlayResY : 288;
    ass_set_line_position(r, std::min(taste.raise / 10.0 / (1 - std::clamp(double(margin) / height, 0.0, 0.5)), 100.0));
}

ASS_Image* StyledTrack::State::render(i64 now, const Scene& s, int* change) {
    cast.clear();
    for (const u32 i : s.lines) cast.push_back(script->events[i]);
    stage.events = cast.data();
    stage.n_events = stage.max_events = int(cast.size());
    ASS_Image* images = ass_render_frame(renderer.get(), &stage, now, change);
    /* Here libass keeps the place of each line. */
    for (size_t i = 0; i < cast.size(); ++i) script->events[s.lines[i]].render_priv = cast[i].render_priv;
    return images;
}

/* libass gives a line the best free place when it first sees it, and leaves it there. So that a moment looks the same however
   one comes to it, the lines that are new to this view are first painted as they were just after they began, and before them
   those that were on screen at that time. */
void StyledTrack::State::settle(i64 now) {
    constexpr i64 kFirstPicture = 42;
    constexpr size_t kMostMoments = 16;
    const auto free_lines = [this](std::vector<u32> all) {
        std::erase_if(all, [this](u32 i) { return lines[i].look.placed; });
        return all;
    };
    const std::vector<u32> seen = free_lines(scene.lines);
    std::vector<u32> open = seen;
    std::vector<i64> moments;
    while (!open.empty() && moments.size() < kMostMoments) {
        Line& line = lines[open.back()];
        open.pop_back();
        const i64 m = line.from + kFirstPicture;
        if (std::exchange(line.settled, view) == view || m >= now) continue;
        moments.push_back(m);
        const std::vector<u32> others = free_lines(look(m).lines);
        open.insert(open.end(), others.begin(), others.end());
    }
    std::sort(moments.begin(), moments.end());
    for (const i64 m : moments) {
        Scene there = look(m);
        there.lines = free_lines(std::move(there.lines));
        if (there.lines == seen) continue;
        render(m, there, nullptr);
        current = false;
    }
}

void StyledTrack::State::compose(const ASS_Image* images, Painting& out) const {
    const Area seen = visible_of(canvas), frame{0, 0, seen.width(), seen.height()};
    const auto place = [&](const ASS_Image& i) { return Area{i.dst_x, i.dst_y, i.dst_x + i.w, i.dst_y + i.h}.within(frame); };
    Area used;
    for (const ASS_Image* i = images; i; i = i->next) used.include(place(*i));
    begin(out, used);
    out.x += seen.left;
    out.y += seen.top;

    const Matrix shown = film.bt709 ? kBt709 : kBt601;
    const Matrix written_for = matrix_of(script->YCbCrMatrix).value_or(shown);
    const size_t pitch = size_t(out.width) * 4;
    for (const ASS_Image* i = images; i; i = i->next) {
        const Area a = place(*i);
        if (a.empty()) continue;
        Color color{u8(i->color >> 24), u8(i->color >> 16), u8(i->color >> 8)};
        if (written_for != shown) color = through(color, written_for, shown);
        lay(out.pixels.data() + size_t(a.top - used.top) * pitch + size_t(a.left - used.left) * 4, pitch,
            i->bitmap + ptrdiff_t(a.top - i->dst_y) * i->stride + (a.left - i->dst_x), i->stride, a.width(), a.height(), color, 255 - (i->color & 255));
    }
}

static u64 print_of(const ASS_Image* images) {
    u64 h = 0;
    for (const ASS_Image* i = images; i; i = i->next) {
        const i64 what[] = {i->w, i->h, i->dst_x, i->dst_y, i64(i->color)};
        h = mix(h, what, sizeof what);
        for (int y = 0; y < i->h; ++y) h = mix(h, i->bitmap + ptrdiff_t(y) * i->stride, size_t(i->w));
    }
    return h;
}

bool StyledTrack::paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) {
    State& s = *state_;
    const i64 now = to_ms(media_ns);
    const bool first = !s.view || !s.given.still_in(out), same_view = !first && s.canvas == canvas && s.taste == taste;
    bool same_lines = now >= s.scene.since && now < s.scene.until;
    if (!same_lines) {
        State::Scene scene = s.look(now);
        same_lines = scene.lines == s.scene.lines;
        s.scene = std::move(scene);
    }
    if (same_view && same_lines && !s.scene.moves && !s.partial) return false;
    if (!same_view) {
        s.canvas = canvas;
        s.taste = taste;
        ++s.view;
    }

    const ASS_Image* images = nullptr;
    const i64 patience = painting_limits.work_ns;
    s.partial = false;
    if (!s.scene.lines.empty() && !visible_of(canvas).empty()) {
        if (now_ns() < s.rest_until) {
            s.partial = true;       /* until the rest is over */
            if (same_view && same_lines) return false;
        } else {
            s.start();
            const i64 begun = worked_ns();
            allowance = {begun + patience, begun + 3 * patience, now_ns() + patience, painting_limits.bytes};
            const Finally calm{[] { allowance = {}; }};
            s.arrange();
            s.settle(now);
            int change = 2;
            images = s.render(now, s.scene, &change);
            s.partial = allowance.used_up;
            const i64 took = worked_ns() - begun;
            s.strain = s.partial || took > patience ? s.strain + 1 : 0;
            /* A slow start is forgiven. What stays slow gets long rests, so that the film goes on. */
            if (s.strain == 2) log(Level::Warning, "these subtitles take too long to paint, and parts of them are left out");
            if (s.strain > 1) s.rest_until = now_ns() + 8 * std::max(took, patience);
            if (same_view && s.current && !change) return false;
        }
    }
    const u64 print = s.scene.cut ? print_of(images) : 0;
    const bool same = !first && (images ? same_view && print && print == s.print : s.blank);
    s.print = print;
    s.current = images;
    s.blank = !images;
    if (same) return false;
    s.compose(images, out);
    s.given = Given(out);
    return true;
}

/* ---- Subtitles that are pictures ---- */

namespace {

constexpr size_t kMostPictures = 300, kMostPictureBytes = 256 << 20;
constexpr i32 kLongestSide = 8192;

/* A part of a subtitle picture with something on it. */
struct Piece {
    Area area;                                          /* on the canvas of the subtitles */
    std::vector<u8> pixels;                             /* numbers of colours */
    std::array<std::array<u8, 4>, 256> colors{};        /* RGBA, multiplied by alpha */
};

/* Some discs keep a line at the top and one at the bottom in the same rectangle. They become two pieces. */
void add_pieces(const AVSubtitleRect& rect, i32 canvas_height, std::vector<Piece>& out) {
    if (rect.type != SUBTITLE_BITMAP || !rect.data[0] || !rect.data[1] || rect.w <= 0 || rect.h <= 0 || rect.w > kLongestSide || rect.h > kLongestSide) return;
    Piece blank;
    for (int i = 0; i < std::min(rect.nb_colors, 256); ++i) {
        u32 argb;
        std::memcpy(&argb, rect.data[1] + 4 * i, 4);
        const u32 alpha = argb >> 24;
        blank.colors[i] = {u8(div255((argb >> 16 & 255) * alpha)), u8(div255((argb >> 8 & 255) * alpha)), u8(div255((argb & 255) * alpha)), u8(alpha)};
    }
    const i32 x = std::clamp(rect.x, -kLongestSide, kLongestSide), y = std::clamp(rect.y, -kLongestSide, kLongestSide), gap = canvas_height / 12;
    const auto row = [&](i32 line) { return rect.data[0] + ptrdiff_t(line) * rect.linesize[0]; };
    const auto seen = [&](u8 pixel) { return blank.colors[pixel][3] != 0; };
    const auto finish = [&](const Area& a) {
        Piece p = blank;
        p.area = {x + a.left, y + a.top, x + a.right, y + a.bottom};
        for (i32 line = a.top; line < a.bottom; ++line) p.pixels.insert(p.pixels.end(), row(line) + a.left, row(line) + a.right);
        out.push_back(std::move(p));
    };
    Area used;
    for (i32 line = 0; line < rect.h; ++line) {
        const u8 *begins = row(line), *ends = begins + rect.w;
        const u8* first = std::find_if(begins, ends, seen);
        if (first == ends) continue;
        while (!seen(ends[-1])) --ends;
        if (!used.empty() && line - used.bottom > gap) {
            finish(used);
            used = {};
        }
        used.include({i32(first - begins), line, i32(ends - begins), line + 1});
    }
    if (!used.empty()) finish(used);
}

struct Rect {
    double x = 0, y = 0, width = 0, height = 0;
};

/* Where an area of the subtitles' canvas lies when that canvas covers a film. */
Rect lie(const Area& a, double width, double height, const Rect& film) {
    const double film_shape = film.width / film.height;
    double shape = width / height;
    if (shape < 1.6)
        /* DVD and SD: the pixels are not square, and the canvas is meant for 4:3 or 16:9, unless the file says nothing about that. */
        shape = std::min({shape, 4.0 / 3, 16.0 / 9}, [&](double a, double b) { return std::abs(std::log(film_shape / a)) < std::abs(std::log(film_shape / b)); });
    /* Of a film without its black bars the canvas shows more than there is. */
    double w = std::max(film.width, film.height * shape), h = w / shape;
    if (std::abs(film_shape / shape - 1) < .03) w = film.width, h = film.height;
    const double sx = w / width, sy = h / height;
    return {film.x + (film.width - w) / 2 + a.left * sx, film.y + (film.height - h) / 2 + a.top * sy, a.width() * sx, a.height() * sy};
}

/* Moves a stretch into another. It keeps some of the distances to the edges that it had on its own canvas. */
double inside(double at, double length, double from, double to, double before, double after) {
    const double most = .04 * (to - from), low = from + std::clamp(before, 0.0, most), high = to - std::clamp(after, 0.0, most) - length;
    return low > high ? (from + to - length) / 2 : std::clamp(at, low, high);
}

/* Catmull-Rom. For every new pixel the first old one that counts, and the weights of `count` of them. */
struct Taps {
    i32 count = 0;
    std::vector<i32> first;
    std::vector<float> weights;

    Taps(double at, double scale, i32 from, i32 to) {
        const double squeeze = std::min(scale, 1.0), reach = 2 / squeeze;
        count = i32(std::ceil(2 * reach));
        for (i32 i = from; i < to; ++i) {
            const double middle = (i + .5 - at) / scale - .5;
            first.push_back(i32(std::floor(middle - reach)) + 1);
            const size_t row = weights.size();
            double sum = 0;
            for (i32 k = 0; k < count; ++k) {
                const double d = std::abs(first.back() + k - middle) * squeeze;
                const double w = d < 1 ? (1.5 * d - 2.5) * d * d + 1 : d < 2 ? ((-.5 * d + 2.5) * d - 4) * d + 2 : 0;
                weights.push_back(float(w));
                sum += w;
            }
            for (size_t k = row; k < weights.size(); ++k) weights[k] = float(weights[k] / sum);
        }
    }
};

/* So far reaches a scaled picture. */
Area reach_of(const Rect& r, double scale_x, double scale_y) {
    const double x = std::max(scale_x, 1.0), y = std::max(scale_y, 1.0);
    return {i32(std::floor(r.x - x)), i32(std::floor(r.y - y)), i32(std::ceil(r.x + r.width + x)), i32(std::ceil(r.y + r.height + y))};
}

/* Scales RGBA that is multiplied by alpha to a place, and lays it over what is there. */
void scale_over(const std::vector<u8>& pixels, i32 width, i32 height, const Rect& to, Painting& out) {
    const double scale_x = to.width / width, scale_y = to.height / height;
    const Area area = reach_of(to, scale_x, scale_y).within({out.x, out.y, out.x + i32(out.width), out.y + i32(out.height)});
    if (area.empty()) return;
    const Taps across(to.x, scale_x, area.left, area.right), down(to.y, scale_y, area.top, area.bottom);
    std::vector<float> row(size_t(width) * 4);
    for (i32 y = area.top; y < area.bottom; ++y) {
        const i32 i = y - area.top, top = down.first[i];
        std::fill(row.begin(), row.end(), 0.0f);
        for (i32 k = std::max(0, -top); k < std::min(down.count, height - top); ++k) {
            const u8* from = pixels.data() + size_t(top + k) * width * 4;
            const float w = down.weights[size_t(i) * down.count + k];
            for (size_t n = 0; n < row.size(); ++n) row[n] += w * from[n];
        }
        u8* pixel = out.pixels.data() + (size_t(y - out.y) * out.width + size_t(area.left - out.x)) * 4;
        for (i32 x = 0; x < area.width(); ++x, pixel += 4) {
            const i32 left = across.first[x];
            const float* weights = across.weights.data() + size_t(x) * across.count;
            float sum[4] = {};
            for (i32 k = std::max(0, -left); k < std::min(across.count, width - left); ++k)
                for (i32 c = 0; c < 4; ++c) sum[c] += weights[k] * row[size_t(left + k) * 4 + c];
            /* The filter swings beyond hard edges, and no colour may be stronger than alpha. */
            const float alpha = std::clamp(sum[3], 0.0f, 255.0f);
            const u32 rest = 255 - u32(alpha + .5f);
            for (i32 c = 0; c < 4; ++c) pixel[c] = u8(u32(std::clamp(sum[c], 0.0f, alpha) + .5f) + div255(pixel[c] * rest));
        }
    }
}

}  // namespace

struct PictureTrack::State {
    struct Event {
        i64 end = 0;
        i32 width = 0, height = 0;      /* of the canvas */
        std::vector<Piece> pieces;
        size_t bytes = 0;
        u64 print = 0;                  /* tells it from others that look different */
        u64 age = 0;
    };
    /* Pieces that stay together. */
    struct Block {
        Area area;
        bool speech = false;            /* dialogue at the bottom */
        std::vector<const Piece*> pieces;
        Rect place;
    };

    std::map<i64, Event> events;        /* by their beginning */
    size_t bytes = 0;
    u64 added = 0;
    std::optional<i64> last;            /* the one read last, while the film is read on from there */
    i64 painted = INT64_MIN;            /* so far since the last jump */

    bool begun = false;
    Given given;
    u64 shown = 0;                      /* `print` of the event in the last painting, 0 for none */
    Canvas canvas;
    SubtitleTaste taste;

    const Event* at(i64 moment) const;
    std::vector<Block> arrange(const Event& e) const;
};

PictureTrack::PictureTrack() : state_(std::make_unique<State>()) {}
PictureTrack::~PictureTrack() = default;

void PictureTrack::add(const AVSubtitle& subtitle, u32 width, u32 height, i64 start_ns, i64 end_ns) {
    State& s = *state_;
    State::Event e;
    e.end = end_ns;
    e.width = i32(std::min(width, u32(kLongestSide)));
    e.height = i32(std::min(height, u32(kLongestSide)));
    Area used;
    for (unsigned i = 0; i < subtitle.num_rects; ++i) add_pieces(*subtitle.rects[i], e.height ? e.height : 480, e.pieces);
    for (const Piece& p : e.pieces) {
        used.include(p.area);
        e.bytes += sizeof p + p.pixels.size();
        e.print = mix(mix(mix(e.print, &p.area, sizeof p.area), &p.colors, sizeof p.colors), p.pixels.data(), p.pixels.size());
    }
    /* Files without the size of the canvas are DVDs. */
    if (!e.width || !e.height) e.width = 720, e.height = used.bottom > 480 ? 576 : 480;
    e.width = std::max(e.width, used.right);
    e.height = std::max(e.height, used.bottom);
    const i32 size[] = {e.width, e.height};
    e.print = mix(e.print, size, sizeof size);

    State::Event& known = s.events[start_ns];
    /* After a jump into the middle of a stream the decoder can lack parts of a picture, so the fuller one stays. */
    if (e.bytes > known.bytes || !known.age) {
        s.bytes += e.bytes - known.bytes;
        known = std::move(e);
    }
    known.end = end_ns;
    known.age = ++s.added;
    s.last = start_ns;
    while (s.events.size() > kMostPictures || (s.bytes > kMostPictureBytes && s.events.size() > 1)) {
        const auto oldest = std::min_element(s.events.begin(), s.events.end(), [](const auto& a, const auto& b) { return a.second.age < b.second.age; });
        s.bytes -= oldest->second.bytes;
        s.events.erase(oldest);
    }
}

void PictureTrack::jumped() {
    State& s = *state_;
    if (const auto e = s.last ? s.events.find(*s.last) : s.events.end(); e != s.events.end() && e->second.end == kUntilNext)
        e->second.end = std::max(e->first, s.painted + 1);      /* that moment included */
    s.last.reset();
    s.painted = INT64_MIN;
}

const PictureTrack::State::Event* PictureTrack::State::at(i64 moment) const {
    const auto next = events.upper_bound(moment);
    if (next == events.begin()) return nullptr;
    const Event& e = std::prev(next)->second;
    return moment < e.end && !e.pieces.empty() ? &e : nullptr;
}

/* A picture stays at its place in the film as long as all of it is to be seen there. Otherwise, and speech at the bottom always,
   it is placed as if the whole film were fitted into the visible part, and moved inside. libass treats lines the same way. */
std::vector<PictureTrack::State::Block> PictureTrack::State::arrange(const Event& e) const {
    std::vector<Block> blocks;
    for (const Piece& p : e.pieces) {
        const bool speech = 3 * (p.area.top + p.area.bottom) > 4 * e.height;
        const auto joins = [&](const Block& b) {
            return b.speech == speech && (speech || !Area{b.area.left - 2, b.area.top - 2, b.area.right + 2, b.area.bottom + 2}.within(p.area).empty());
        };
        auto b = std::find_if(blocks.begin(), blocks.end(), joins);
        if (b == blocks.end()) b = blocks.insert(b, Block{{}, speech, {}, {}});
        b->area.include(p.area);
        b->pieces.push_back(&p);
    }

    const Area area = visible_of(canvas);
    const Rect seen{double(area.left), double(area.top), double(area.width()), double(area.height())};
    const double shape = canvas.film_width / canvas.film_height;
    const double fit_width = std::min(seen.width, seen.height * shape), fit_height = fit_width / shape;
    for (Block& b : blocks) {
        /* 0, half or 1: the edge to which it belongs, or the middle. */
        const auto side = [](double from, double to, double length) { return from + to < length * 2 / 3 ? 0.0 : from + to > length * 4 / 3 ? 1.0 : .5; };
        const double at_x = side(b.area.left, b.area.right, e.width), at_y = side(b.area.top, b.area.bottom, e.height);
        const auto resize = [&](const Rect& r, double k) { return Rect{r.x + r.width * (1 - k) / 2, r.y + r.height * (1 - k) * at_y, r.width * k, r.height * k}; };
        const double size = taste.size / 1000.0;
        b.place = resize(lie(b.area, e.width, e.height, {canvas.film_x, canvas.film_y, canvas.film_width, canvas.film_height}), size);
        const Rect& p = b.place;
        const bool whole = p.x >= seen.x - 1 && p.y >= seen.y - 1 && p.x + p.width <= seen.x + seen.width + 1 && p.y + p.height <= seen.y + seen.height + 1;
        if (whole && !b.speech) continue;
        const Rect plain = lie(b.area, e.width, e.height, {seen.x + (seen.width - fit_width) * at_x, seen.y + (seen.height - fit_height) * at_y, fit_width, fit_height});
        const double unit_x = plain.width / b.area.width(), unit_y = plain.height / b.area.height();
        b.place = resize(plain, std::min({size, seen.width / plain.width, seen.height / plain.height}));
        b.place.x = inside(b.place.x, b.place.width, seen.x, seen.x + seen.width, b.area.left * unit_x, (e.width - b.area.right) * unit_x);
        b.place.y = inside(b.place.y, b.place.height, seen.y, seen.y + seen.height, b.area.top * unit_y, (e.height - b.area.bottom) * unit_y);
        if (b.speech) b.place.y = std::max(b.place.y - taste.raise / 1000.0 * seen.height, seen.y);
    }
    return blocks;
}

bool PictureTrack::paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out) {
    State& s = *state_;
    s.painted = std::max(s.painted, media_ns);
    const Area seen = visible_of(canvas);
    const State::Event* e = seen.empty() ? nullptr : s.at(media_ns);
    const u64 print = e ? e->print : 0;
    const bool same = s.begun && s.given.still_in(out) && s.shown == print && (!e || (s.canvas == canvas && s.taste == taste));
    s.begun = true;
    s.shown = print;
    s.canvas = canvas;
    s.taste = taste;
    if (same) return false;

    begin(out, {});
    s.given = {};
    if (!e) return true;
    const std::vector<State::Block> blocks = s.arrange(*e);
    Area used;
    for (const State::Block& b : blocks)
        used.include(reach_of(b.place, b.place.width / b.area.width(), b.place.height / b.area.height()).within(seen));
    begin(out, used);
    s.given = Given(out);
    for (const State::Block& b : blocks) {
        /* Put together before it is scaled, or there would be seams between its pieces. */
        const i32 width = b.area.width(), height = b.area.height();
        std::vector<u8> sheet(size_t(width) * height * 4);
        for (const Piece* p : b.pieces) {
            const u8* from = p->pixels.data();
            for (i32 y = p->area.top; y < p->area.bottom; ++y) {
                u8* to = sheet.data() + (size_t(y - b.area.top) * width + size_t(p->area.left - b.area.left)) * 4;
                for (i32 x = p->area.left; x < p->area.right; ++x, ++from, to += 4) {
                    const std::array<u8, 4>& color = p->colors[*from];
                    for (i32 c = 0; c < 4; ++c) to[c] = u8(color[c] + div255(to[c] * (255 - color[3])));
                }
            }
        }
        scale_over(sheet, width, height, b.place, out);
    }
    return true;
}

}  // namespace koma
