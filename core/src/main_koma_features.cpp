// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Checks what a viewer can do beyond plain playing: view, colours, chapters, parts, sound of other files, subtitles.

     koma_features <group> <slot> <runtime dir> <folder of tools/make_media.sh> [address]
     groups: view, parts, sound, still, text, remote

   Exit code 1 when a check failed. Small windows, no focus, no sound. */
#include <array>
#include <filesystem>
#include <fstream>
#include <map>
#include <thread>
#include <sstream>

#include <wincodec.h>

#include "checkkit.h"
#include "media.h"
#include "screen.h"

using namespace koma;
using namespace koma::test;

namespace {

std::string folder;

/* A picture that was saved, read again. */
Pixels read_png(const std::string& path) {
    Pixels out;
    ComPtr<IWICImagingFactory> factory;
    ComPtr<IWICBitmapDecoder> decoder;
    ComPtr<IWICBitmapFrameDecode> frame;
    ComPtr<IWICFormatConverter> convert;
    KOMA_HR(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&factory)));
    KOMA_HR(factory->CreateDecoderFromFilename(widen(path).c_str(), nullptr, GENERIC_READ, WICDecodeMetadataCacheOnLoad, &decoder));
    KOMA_HR(decoder->GetFrame(0, &frame));
    KOMA_HR(factory->CreateFormatConverter(&convert));
    KOMA_HR(convert->Initialize(frame.Get(), GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, nullptr, 0, WICBitmapPaletteTypeCustom));
    KOMA_HR(convert->GetSize(&out.width, &out.height));
    out.rgba.resize(size_t(out.width) * out.height * 4);
    KOMA_HR(convert->CopyPixels(nullptr, out.width * 4, UINT(out.rgba.size()), out.rgba.data()));
    return out;
}

Pixels shot(Bench& b) {
    static int number = 0;
    const std::string file = folder + "/shot" + std::to_string(GetCurrentProcessId()) + "-" + std::to_string(++number) + ".png";
    if (!b.api->save_png(b.core, file.c_str())) return {};
    const Pixels p = read_png(file);
    if (!std::getenv("KOMA_KEEP_SHOTS")) DeleteFileW(widen(file).c_str());
    return p;
}
const u8* at(const Pixels& p, double x, double y) {
    const u32 px = std::min(u32(x), p.width - 1), py = std::min(u32(y), p.height - 1);
    return p.rgba.data() + (size_t(py) * p.width + px) * 4;
}

/* In place.mkv the colour of a pixel says where in the film it is. Every point of the saved picture has to come from where
   the view puts it. Returns the largest error in shares of the film, or 9 when the size is wrong. */
double misplaced(Bench& b, const Placement& p, double (*lift)(double) = nullptr) {
    const RECT v = p.visible();
    const Pixels s = shot(b);
    if (s.width != u32(v.right - v.left) || s.height != u32(v.bottom - v.top)) {
        std::printf("        the picture has %ux%u, the window shows %ldx%ld of it\n", s.width, s.height, v.right - v.left, v.bottom - v.top);
        return 9;
    }
    double worst = 0;
    for (const double sx : {0.04, 0.3, 0.5, 0.77, 0.96})
        for (const double sy : {0.05, 0.35, 0.5, 0.7, 0.95}) {
            const double wx = std::floor(s.width * sx), wy = std::floor(s.height * sy);
            double x = (wx + 0.5 + v.left - p.x) / p.width, y = (wy + 0.5 + v.top - p.y) / p.height;
            p.turn.inverse().apply(x, y);
            const u8* c = at(s, wx, wy);
            const double fx = lift ? lift(c[0] / 255.0) : c[0] / 255.0, fy = lift ? lift(c[1] / 255.0) : c[1] / 255.0;
            worst = std::max({worst, std::abs(fx - x), std::abs(fy - y)});
        }
    return worst;
}

void view(Bench& b) {
    b.api->set_option(b.core, KOMA_OPT_UPSCALE, 1);
    CHECK(b.open(folder + "/place.mkv", 2, true), "place.mkv opens");
    b.wait(15, [](const KomaSnapshot& s) { return s.upscale_stage != KOMA_STAGE_LOADING; });
    const FilmShape film{960, 540};
    struct Case {
        const char* name;
        KomaView view;
    };
    const std::vector<Case> cases{
        {"as it is", {}},
        {"a quarter to the right", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 1, 0}},
        {"upside down", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 2, 0}},
        {"a quarter to the left", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 3, 0}},
        {"left and right swapped", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 0, 1}},
        {"top and bottom swapped", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 0, 2}},
        {"a quarter to the right, then swapped", {KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 1, 1}},
        {"twice as large", {KOMA_FIT_INSIDE, 0, 0, 2000, 0, 0, 0, 0}},
        {"twice as large, the right lower corner", {KOMA_FIT_INSIDE, 0, 0, 2000, -2500, -2500, 0, 0}},
        {"three times, off the middle", {KOMA_FIT_INSIDE, 0, 0, 3000, 1230, -777, 0, 0}},
        {"seven times, turned", {KOMA_FIT_INSIDE, 0, 0, 7000, 1230, -777, 3, 1}},
        {"half as large, moved aside", {KOMA_FIT_INSIDE, 0, 0, 500, 3000, -2000, 0, 0}},
        {"partly outside", {KOMA_FIT_INSIDE, 0, 0, 1000, 4000, 1000, 0, 0}},
        {"4:3 inside", {KOMA_FIT_INSIDE, 4, 3, 0, 0, 0, 0, 0}},
        {"2.35:1 filling the window", {KOMA_FIT_OUTSIDE, 235, 100, 0, 0, 0, 0, 0}},
        {"upright, filling the window", {KOMA_FIT_OUTSIDE, 0, 0, 0, 0, 0, 1, 0}},
        {"stretched, turned", {KOMA_FIT_STRETCH, 0, 0, 0, 0, 0, 1, 0}},
        {"pixel for pixel", {KOMA_FIT_PIXELS, 0, 0, 0, 0, 0, 0, 0}},
        {"half the pixels", {KOMA_FIT_PIXELS, 0, 0, 500, 0, 0, 0, 0}},
    };
    for (const Case& c : cases) {
        const u64 flips = b.now().flips;
        b.api->set_view(b.core, &c.view);
        const Placement p = place(c.view, film, b.w, b.h);
        const KomaSnapshot s = b.now();
        const bool told = s.place_x == p.x && s.place_y == p.y && s.place_width == i32(p.width) && s.place_height == i32(p.height);
        /* What is there is moved at once, and black where nothing was made yet. Afterwards comes a sharp one. */
        b.wait(5, [&](const KomaSnapshot& n) { return n.flips > flips; });
        pump(0.1);
        double off = misplaced(b, p);
        /* A picture can have come for another reason, like super resolution that is ready just now. */
        for (int tries = 0; off >= 0.02 && tries < 10; ++tries) pump(0.1), off = misplaced(b, p);
        CHECK(told && off < 0.02, "%s: %dx%d at %d, %d, colours off by %.3f", c.name, s.place_width, s.place_height, s.place_x, s.place_y, off);
    }
    /* While it plays, the pictures that are ready are moved to their new place at once. */
    b.api->set_view(b.core, &cases[0].view);
    b.api->set_paused(b.core, 0);
    pump(1.0);
    b.api->set_view(b.core, &cases[7].view);
    pump(0.03);
    const Placement large = place(cases[7].view, film, b.w, b.h);
    const double soon = misplaced(b, large);
    pump(0.6);
    const double later = misplaced(b, large);
    CHECK(soon < 0.02 && later < 0.02, "zooming while it plays: off by %.3f after 30 ms, %.3f later", soon, later);
    b.api->set_view(b.core, &cases[1].view);
    pump(0.7);
    const double turned = misplaced(b, place(cases[1].view, film, b.w, b.h));
    CHECK(turned < 0.02 && b.now().state == KOMA_PLAYING, "turning while it plays: off by %.3f", turned);
    b.api->set_view(b.core, &cases[0].view);

    b.api->seek(b.core, 2 * kSecond);
    b.api->set_paused(b.core, 1);
    pump(0.8);
    const auto grey = [&](const KomaColors& k) {
        b.api->set_colors(b.core, &k);
        pump(0.15);
        const Pixels s = shot(b);
        const u8* c = at(s, s.width * 0.5, s.height * 0.5);
        return std::array<int, 3>{c[0], c[1], c[2]};
    };
    const auto plain = grey({});
    const auto bright = grey({200, 0, 0, 0, 0}), flat = grey({0, -1000, 0, 0, 0}), none = grey({0, 0, -1000, 0, 0}), lifted = grey({0, 0, 0, 0, 1000});
    CHECK(std::abs(plain[0] - 128) < 4 && std::abs(plain[1] - 128) < 4, "the middle of the film is grey: %d %d %d", plain[0], plain[1], plain[2]);
    CHECK(std::abs(bright[0] - plain[0] - 51) < 3, "brightness adds: %d", bright[0]);
    CHECK(std::abs(flat[0] - 128) < 3 && std::abs(flat[2] - 128) < 3, "no contrast is grey: %d %d %d", flat[0], flat[1], flat[2]);
    CHECK(std::abs(lifted[0] - 181) < 4, "gamma lifts the middle: %d", lifted[0]);
    CHECK(std::abs(none[0] - none[2]) < 3, "no saturation has no colour: %d %d %d", none[0], none[1], none[2]);
    const KomaColors turn{0, 0, 0, 1800, 0};
    b.api->set_colors(b.core, &turn);
    pump(0.15);
    const Pixels hue = shot(b);
    const u8* corner = at(hue, hue.width * 0.98, hue.height * 0.04);     /* red there, and cyan after half a turn */
    CHECK(corner[0] < corner[1] && corner[0] < corner[2], "half a turn of the hue makes red cyan: %d %d %d", corner[0], corner[1], corner[2]);
    const auto back = grey({});
    CHECK(back == plain, "and all of it can be taken back: %d %d %d", back[0], back[1], back[2]);

    CHECK(b.open(folder + "/turned.mp4", 1, true), "turned.mp4 opens");
    pump(0.4);
    const KomaSnapshot s = b.now();
    const double off = misplaced(b, place({}, {960, 540, {1, false}}, b.w, b.h));
    CHECK(s.video_width == 540 && s.video_height == 960 && off < 0.02, "a film that was turned while recording stands upright: %ux%u, off by %.3f", s.video_width,
          s.video_height, off);
    std::vector<u8> pixels(320 * 320 * 4);
    uint32_t w = 0, h = 0;
    b.api->thumbnail(b.core, 2 * kSecond, 90, pixels.data(), uint32_t(pixels.size()), &w, &h);
    const u8* top = pixels.data() + (size_t(h / 20) * w + w * 19 / 20) * 4;       /* BGRA; the upper right corner was the upper left one */
    CHECK(w == 90 && h == 160 && top[2] < 40 && top[1] < 40, "and so does its preview: %ux%u, corner %d %d", w, h, top[2], top[1]);
}

/* Times at which clicks are heard, from the samples that went to the sound device. */
std::vector<double> clicks(Bench& b) {
    std::lock_guard lock(b.sound.m);
    std::vector<double> out;
    for (const auto& [pts, level] : b.sound.loud)
        if (out.empty() || double(pts) / 1e9 - out.back() > 0.2) out.push_back(double(pts) / 1e9);
    return out;
}
/* The largest distance of a click from the moment it belongs to, a whole second plus `shift`. */
double click_error_ms(const std::vector<double>& times, double shift) {
    double worst = times.size() < 2 ? 1000 : 0;
    for (const double t : times) worst = std::max(worst, std::abs(t - shift - std::round(t - shift)) * 1000);
    return worst;
}
void listen(Bench& b, double seconds) {
    {
        std::lock_guard lock(b.sound.m);
        b.sound.loud.clear();
        b.sound.listening = true;
    }
    b.wait(seconds, [](const KomaSnapshot&) { return false; });
    std::lock_guard lock(b.sound.m);
    b.sound.listening = false;
}

void sound(Bench& b) {
    CHECK(b.open(folder + "/place.mkv", 0, false), "place.mkv opens");
    const auto heard = [&](const char* what, double from, double shift, double limit) {
        b.api->seek(b.core, i64(from * 1e9));
        pump(0.05);
        listen(b, 2.2);
        const std::vector<double> times = clicks(b);
        const double error = click_error_ms(times, shift);
        CHECK(error < limit, "%s: %zu clicks, %.2f ms off at most, picture against sound %.1f ms", what, times.size(), error, double(b.now().av_error_ns) / 1e6);
    };
    const auto delay = [&](int ms) { b.api->set_option(b.core, KOMA_OPT_SOUND_DELAY, u32(ms)); };
    heard("as it is", 1.3, 0, 1);
    delay(300);
    heard("300 ms later", 1.3, 0.3, 1);
    delay(-300);
    heard("300 ms earlier", 1.3, -0.3, 1);
    delay(0);
    b.api->set_option(b.core, KOMA_OPT_SOUND_EVEN, 1);
    heard("evened out", 1.3, 0, 3);
    b.api->set_option(b.core, KOMA_OPT_SOUND_EVEN, 0);

    const int id = b.api->add_tracks(b.core, KOMA_TRACK_AUDIO, (folder + "/clicks_between.wav").c_str());
    KomaTrack tracks[4]{};
    CHECK(id > 0 && b.api->tracks(b.core, KOMA_TRACK_AUDIO, tracks, 4) == 2 && tracks[1].id == id && tracks[1].flags == KOMA_TRACK_ADDED && !tracks[1].selected,
          "sound from another file joins the tracks: %d, %s", id, tracks[1].title);
    CHECK(b.api->add_tracks(b.core, KOMA_TRACK_AUDIO, (folder + "/ja.srt").c_str()) == -1, "a file without sound is refused");
    b.api->select_track(b.core, KOMA_TRACK_AUDIO, id);
    b.wait(5, [&](const KomaSnapshot& s) { return b.api->tracks(b.core, KOMA_TRACK_AUDIO, tracks, 4) == 2 && tracks[1].selected && s.state == KOMA_PLAYING && s.flips > 5; });
    heard("the added sound", 1.3, 0.5, 1);
    heard("the added sound after a jump", 6.2, 0.5, 1);
    b.api->step(b.core, 1);
    pump(0.5);
    CHECK(std::abs(b.sound_ms()) < 2, "it starts with the picture after a single step, %.2f ms off", b.sound_ms());
    b.api->set_paused(b.core, 0);
    b.api->select_track(b.core, KOMA_TRACK_AUDIO, tracks[0].id);
    b.wait(5, [&](const KomaSnapshot& s) { return b.api->tracks(b.core, KOMA_TRACK_AUDIO, tracks, 4) == 2 && tracks[0].selected && s.state == KOMA_PLAYING && s.flips > 5; });
    heard("and its own sound again", 2.3, 0, 1);

    b.begin(folder + "/place.mkv", 0, false, (folder + "/clicks_between.wav").c_str());
    b.wait(5, [](const KomaSnapshot& s) { return s.file == 2 && s.state == KOMA_PLAYING && s.flips > 5; });
    heard("a second file given with the film", 1.3, 0.5, 1);
    b.begin(folder + "/place.mkv", 0, false, "Z:/not/there.wav");
    b.wait(5, [](const KomaSnapshot& s) { return s.file == 3 && s.state == KOMA_PLAYING && s.flips > 5; });
    heard("one that is not there leaves the film its own", 1.3, 0, 1);
}

void still(Bench& b) {
    const auto ended = [](const KomaSnapshot& s) { return s.state == KOMA_ENDED || s.state == KOMA_FAILED; };
    CHECK(b.open(folder + "/cover.mp3", 0, false), "a sound file with a cover opens");
    KomaSnapshot s = b.now();
    CHECK((s.traits & (KOMA_HAS_VIDEO | KOMA_HAS_COVER | KOMA_HAS_SOUND)) == (KOMA_HAS_COVER | KOMA_HAS_SOUND) && s.video_width == 960 && std::abs(double(s.duration_ns) / 1e9 - 6) < 0.1,
          "its traits are %x, its cover %ux%u, its length %.2f s", s.traits, s.video_width, s.video_height, double(s.duration_ns) / 1e9);
    listen(b, 2.2);
    CHECK(click_error_ms(clicks(b), 0) < 30, "it plays: %zu clicks, %.1f ms off, at %.2f s", clicks(b).size(), click_error_ms(clicks(b), 0), double(b.now().position_ns) / 1e9);
    const double cover = misplaced(b, place({}, {960, 540}, b.w, b.h));
    CHECK(cover < 0.03, "the cover is seen, colours off by %.3f", cover);
    const KomaView zoomed{KOMA_FIT_INSIDE, 0, 0, 2000, 0, 0, 1, 0};
    b.api->set_view(b.core, &zoomed);
    pump(0.8);
    const double large = misplaced(b, place(zoomed, {960, 540}, b.w, b.h));
    CHECK(large < 0.03 && b.now().state == KOMA_PLAYING, "and can be turned and zoomed: %.3f", large);
    const KomaView usual{};
    b.api->set_view(b.core, &usual);
    const i64 a = b.now().position_ns, t = now_ns();
    b.api->set_paused(b.core, 1);
    pump(0.6);
    const i64 held = b.now().position_ns;
    pump(0.4);
    CHECK(b.now().position_ns == held && held - a < 200 * kMs, "a pause holds it at %.2f s", double(held) / 1e9);
    b.api->set_paused(b.core, 0);
    b.wait(8, ended);
    const double took = double(now_ns() - t) / 1e9 - 1.0, rest = 6 - double(a) / 1e9;
    CHECK(b.now().state == KOMA_ENDED && std::abs(took - rest) < 0.5, "and it ends after the other %.2f of %.2f s", took, rest);
    b.api->set_paused(b.core, 0);
    CHECK(b.wait(3, [](const KomaSnapshot& n) { return n.state == KOMA_PLAYING && n.position_ns > 100 * kMs && n.position_ns < 2 * kSecond; }), "play begins anew");
    b.api->seek(b.core, 4 * kSecond);
    CHECK(b.wait(3, [](const KomaSnapshot& n) { return n.position_ns > 4100 * kMs && n.position_ns < 5 * kSecond; }), "a jump works, at %.2f s", double(b.now().position_ns) / 1e9);
    b.api->set_range(b.core, 1 * kSecond, 2 * kSecond);
    b.api->seek(b.core, 1500 * kMs);
    b.wait(2, [](const KomaSnapshot& n) { return n.position_ns < 2 * kSecond; });
    int rounds = 0;
    i64 last = 0;
    bool outside = false;
    b.wait(3.6, [&](const KomaSnapshot& n) {
        rounds += n.position_ns < last - 400 * kMs;
        outside |= n.position_ns > 2100 * kMs;
        last = n.position_ns;
        return false;
    });
    CHECK(rounds >= 2 && !outside, "a part of it is repeated, %d times in 3.6 s", rounds);

    /* A cover is made anew for every place. Those that come too late must not be left lying around. */
    b.api->set_range(b.core, -1, -1);
    for (int i = 0; i < 150; ++i) {
        const KomaView v{KOMA_FIT_INSIDE, 0, 0, 1000 + u32(i % 40) * 50, 0, 0, u32(i % 4), 0};
        b.api->set_view(b.core, &v);
        pump(0.17);
        b.api->seek(b.core, i64(i % 5) * kSecond);
        pump(0.001 * (i % 23));
    }
    b.api->set_view(b.core, &zoomed);
    pump(0.8);
    const double after = misplaced(b, place(zoomed, {960, 540}, b.w, b.h));
    CHECK(after < 0.03 && b.now().state == KOMA_PLAYING, "150 views and jumps later it still follows: %.3f", after);
    b.api->set_view(b.core, &usual);

    CHECK(b.open(folder + "/alone/plain.flac", 0, false), "one without a cover opens");
    s = b.now();
    CHECK((s.traits & (KOMA_HAS_VIDEO | KOMA_HAS_COVER | KOMA_HAS_SOUND)) == KOMA_HAS_SOUND && s.video_width == 0, "traits %x, no picture", s.traits);
    CHECK(b.wait(3, [](const KomaSnapshot& n) { return n.position_ns > kSecond; }), "and plays, at %.2f s", double(b.now().position_ns) / 1e9);
    std::vector<u8> pixels(320 * 320 * 4);
    uint32_t w = 0, h = 0;
    CHECK(b.api->thumbnail(b.core, 0, 90, pixels.data(), uint32_t(pixels.size()), &w, &h) == 0, "there are no previews");
    b.api->step(b.core, 1);
    b.api->skip_key(b.core, 1);
    b.api->set_paused(b.core, 0);
    CHECK(b.wait(3, [](const KomaSnapshot& n) { return n.position_ns > 2 * kSecond; }), "steps do no harm");
}

std::map<std::string, std::string> details(Bench& b) {
    std::string text(b.api->details(b.core, nullptr, 0), '\0');
    b.api->details(b.core, text.data(), uint32_t(text.size()));
    std::map<std::string, std::string> out;
    std::istringstream in(text.c_str());
    for (std::string line; std::getline(in, line);) {
        const size_t a = line.find('\t'), z = line.find('\t', a + 1);
        if (a != std::string::npos && z != std::string::npos) out[line.substr(0, a) + "." + line.substr(a + 1, z - a - 1)] = line.substr(z + 1);
    }
    return out;
}

void parts(Bench& b) {
    /* When an effect is ready the picture is made anew, which looks like the answer to a jump. */
    for (const KomaOption o : {KOMA_OPT_SMOOTH, KOMA_OPT_UPSCALE}) b.api->set_option(b.core, o, 0);
    CHECK(b.open(folder + "/chapters.mkv", 0, true), "chapters.mkv opens");
    KomaChapter chapters[8]{};
    const uint32_t n = b.api->chapters(b.core, chapters, 8);
    CHECK(n == 3 && chapters[1].start_ns == 3 * kSecond && chapters[2].start_ns == 7500 * kMs && std::string(chapters[0].title) == "はじまり" && std::string(chapters[2].title) == "おわり",
          "%u chapters: %s at %.1f, %s at %.1f, %s at %.1f s", n, chapters[0].title, double(chapters[0].start_ns) / 1e9, chapters[1].title, double(chapters[1].start_ns) / 1e9,
          chapters[2].title, double(chapters[2].start_ns) / 1e9);
    auto d = details(b);
    CHECK(d["video#1.codec"] == "h264" && d["video#1.width"] == "960" && d["video#1.rate"] == "24" && d["audio#1.codec"] == "flac" && d["audio#1.channels"] == "mono" &&
              d["audio#1.sample_rate"] == "48000" && d["tag.title"] == "Chapters" && !d["file.container"].empty() && !d["file.bytes"].empty(),
          "the details are right: %s, %s, %sx%s, %s per second, %s %s, comment \"%s\"", d["file.container"].c_str(), d["video#1.codec"].c_str(), d["video#1.width"].c_str(),
          d["video#1.height"].c_str(), d["video#1.rate"].c_str(), d["audio#1.codec"].c_str(), d["audio#1.channels"].c_str(), d["tag.comment"].c_str());

    /* A key picture every two seconds. */
    const auto key = [&](int way) { return double(b.next_picture([&] { b.api->skip_key(b.core, way); })) / 1e9; };
    b.seek(2700 * kMs);
    const double next = key(1), one_more = key(1), before = key(-1), again = key(-1), first = key(-1), stays = key(-1);
    CHECK(std::abs(next - 4) < 0.002 && std::abs(one_more - 6) < 0.002 && std::abs(before - 4) < 0.002 && std::abs(again - 2) < 0.002 && first < 0.002 && stays < 0.002,
          "key pictures: from 2.7 to %.3f, %.3f, back to %.3f, %.3f, %.3f, %.3f", next, one_more, before, again, first, stays);
    b.seek(11500 * kMs);
    const double end = key(1);
    CHECK(std::abs(end - 11.5) < 0.05, "behind the last key picture nothing happens: %.3f", end);
    b.seek(3 * kSecond);
    key(1);
    CHECK(std::abs(b.sound_ms()) < 2, "the sound goes along, %.2f ms off", b.sound_ms());

    for (const char* name : {"dense.mkv", "dense.ts"}) {
        CHECK(b.open(folder + "/" + name, 3, true), "%s opens", name);
        /* The very first picture, also when the jump ends shortly after it. */
        b.api->seek(b.core, 0);
        pump(0.4);
        const double start = misplaced(b, place({}, {960, 540}, b.w, b.h)), begin = double(b.step(1)) / 1e9;
        b.seek(240 * kMs);
        const double second = double(b.step(1)) / 1e9;
        CHECK(start < 0.02 && std::abs(begin - 0.0417) < 0.002 && std::abs(second - 0.25) < 0.002, "%s: its first picture is found, and those after it: %.3f, %.3f", name, begin, second);
        b.seek(2 * kSecond);
        const double one = key(-1), two = key(-1), three = key(1);
        b.seek(2100 * kMs);
        const double here = key(-1);
        CHECK(std::abs(one - 1.75) < 0.003 && std::abs(two - 1.5) < 0.003 && std::abs(three - 1.75) < 0.003 && std::abs(here - 2) < 0.003,
              "%s: none is left out when they are close: from 2 back to %.3f, %.3f, on to %.3f, from 2.1 back to %.3f", name, one, two, three, here);
    }
    b.open(folder + "/chapters.mkv", 0, true);

    KomaTrack tracks[4]{};
    CHECK(b.api->tracks(b.core, KOMA_TRACK_VIDEO, tracks, 4) == 2 && tracks[0].selected, "there are two tracks of pictures");
    b.api->select_track(b.core, KOMA_TRACK_VIDEO, tracks[1].id);
    CHECK(b.wait(6, [](const KomaSnapshot& s) { return s.video_width == 854 && s.flips > 0; }), "the other one can be chosen: %ux%u at %.2f s", b.now().video_width,
          b.now().video_height, double(b.now().position_ns) / 1e9);

    /* A part again and again. */
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 2);
    CHECK(b.open(folder + "/place.mkv", 0, false), "place.mkv opens");
    b.wait(6, [](const KomaSnapshot& s) { return s.smooth_stage != KOMA_STAGE_LOADING; });
    b.api->set_range(b.core, 3 * kSecond, 4 * kSecond);
    b.api->seek(b.core, 3200 * kMs);
    listen(b, 0.1);
    int rounds = 0;
    i64 last = 0, highest = 0, lowest = INT64_MAX;
    std::vector<double> pauses;
    i64 turned = 0;
    b.wait(4.5, [&](const KomaSnapshot& s) {
        if (s.position_ns < last - 500 * kMs) ++rounds, turned = now_ns();
        if (turned && s.position_ns > 3050 * kMs) pauses.push_back(double(now_ns() - turned) / 1e6 - 50), turned = 0;
        if (rounds) lowest = std::min(lowest, s.position_ns);
        highest = std::max(highest, s.position_ns);
        last = s.position_ns;
        return false;
    });
    CHECK(rounds >= 3 && lowest >= 3 * kSecond && highest <= 4 * kSecond, "from 3 to 4 s, %d times in 4.5 s, between %.3f and %.3f s, a pause of %.0f ms in between", rounds,
          double(lowest) / 1e9, double(highest) / 1e9, pauses.empty() ? 0.0 : *std::max_element(pauses.begin(), pauses.end()));
    b.api->seek(b.core, 6 * kSecond);
    pump(1.0);
    CHECK(b.now().position_ns > 6500 * kMs, "a jump behind the part leaves it: %.2f s", double(b.now().position_ns) / 1e9);
    b.api->seek(b.core, 2 * kSecond);
    pump(0.6);
    const i64 here = b.now().position_ns;
    b.api->set_range(b.core, 1500 * kMs, here);
    CHECK(b.wait(1.5, [&](const KomaSnapshot& s) { return s.position_ns < here - 300 * kMs; }), "an end set here and now begins the first round: %.2f after %.2f s",
          double(b.now().position_ns) / 1e9, double(here) / 1e9);
    b.api->set_range(b.core, -1, -1);
    CHECK(b.wait(3, [&](const KomaSnapshot& s) { return s.position_ns > here + 300 * kMs; }), "without the part it goes on, at %.2f s", double(b.now().position_ns) / 1e9);
    b.api->set_range(b.core, 11 * kSecond, -1);
    b.api->seek(b.core, 11200 * kMs);
    CHECK(b.wait(4, [](const KomaSnapshot& s) { return s.position_ns < 11150 * kMs && s.position_ns >= 11 * kSecond; }), "a part without an end goes to the end of the film: %.2f s",
          double(b.now().position_ns) / 1e9);

    /* 25 pictures a second of two fields each. */
    CHECK(b.open(folder + "/fields.ts", 0, false), "fields.ts opens");
    pump(1.2);
    KomaSnapshot s = b.now();
    CHECK((s.traits & KOMA_IS_INTERLACED) && s.source_mhz == 50'000 && s.state == KOMA_PLAYING, "interlaced pictures become twice as many: %.1f per second", s.source_mhz / 1000.0);
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 0);
    b.api->seek(b.core, 2 * kSecond);
    b.api->set_paused(b.core, 1);
    pump(1.0);
    std::vector<double> steps;
    i64 before_ns = b.now().position_ns;
    for (int i = 0; i < 4; ++i) {
        const i64 to = b.step(1);
        steps.push_back(double(to - before_ns) / 1e6);
        before_ns = to;
    }
    CHECK(std::abs(steps[1] - 20) < 1 && std::abs(steps[2] - 20) < 1 && std::abs(steps[3] - 20) < 1, "each field is a picture of its own: steps of %.1f %.1f %.1f ms", steps[1], steps[2], steps[3]);
    /* The bar walks 8 pixels with every field: taken apart its edges are straight, otherwise lines beside each other differ. */
    const auto combing = [&] {
        const Pixels p = shot(b);
        u64 sum = 0;
        for (u32 y = p.height / 4; y + 1 < p.height * 3 / 4; ++y)
            for (u32 x = 0; x < p.width; ++x) sum += u64(std::abs(int(at(p, x, y)[1]) - int(at(p, x, y + 1)[1])));
        return double(sum) / double(p.height / 2);
    };
    const KomaView pixels{KOMA_FIT_PIXELS, 0, 0, 0, 0, 0, 0, 0};
    b.api->set_view(b.core, &pixels);
    pump(0.6);
    const double apart = combing();
    b.api->set_option(b.core, KOMA_OPT_DEINTERLACE, 0);
    b.wait(5, [](const KomaSnapshot& n) { return !(n.traits & KOMA_IS_INTERLACED) && n.state == KOMA_PAUSED && n.flips > 0; });
    pump(0.4);
    const double whole = combing();
    CHECK(whole > apart * 4, "their lines do not alternate any more: %.0f, and %.0f as they are", apart, whole);
    b.api->set_option(b.core, KOMA_OPT_DEINTERLACE, 1);
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 2);
}

/* Where two pictures differ. */
struct Changed {
    double left = 1, top = 1, right = 0, bottom = 0;    /* shares of the picture */
    u32 pixels = 0;
    double width() const { return right - left; }
    double height() const { return bottom - top; }
};
Changed changed(const Pixels& a, const Pixels& b) {
    Changed c;
    if (a.width != b.width || a.height != b.height || !a.width) return c;
    for (u32 y = 0; y < a.height; ++y)
        for (u32 x = 0; x < a.width; ++x) {
            const u8 *p = at(a, x, y), *q = at(b, x, y);
            if (std::abs(p[0] - q[0]) + std::abs(p[1] - q[1]) + std::abs(p[2] - q[2]) < 60) continue;
            ++c.pixels;
            c.left = std::min(c.left, double(x) / a.width);
            c.right = std::max(c.right, double(x + 1) / a.width);
            c.top = std::min(c.top, double(y) / a.height);
            c.bottom = std::max(c.bottom, double(y + 1) / a.height);
        }
    return c;
}

/* Subtitles that the core draws. What they look like in detail is checked by koma_paint. */
void text(Bench& b) {
    const std::string film = folder + "/subtitles.mkv";
    CHECK(b.open(film, 2, true), "subtitles.mkv opens");
    KomaTrack t[4]{};
    CHECK(b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 4) == 2 && !t[0].flags && t[1].flags == KOMA_TRACK_DRAWN, "%s is for the host, %s is drawn here", t[0].codec, t[1].codec);
    const auto see = [&](double second) {
        b.seek(i64(second * 1e9));
        pump(0.15);
        return shot(b);
    };
    const auto choose = [&](int id) {
        {
            std::lock_guard lock(b.cue_mutex);
            b.cues.clear();
        }
        b.api->select_track(b.core, KOMA_TRACK_SUBTITLE, id);
        pump(0.4);
    };
    const auto told = [&](int id, const char* what) {
        std::lock_guard lock(b.cue_mutex);
        return std::any_of(b.cues.begin(), b.cues.end(), [&](const Bench::Cue& c) { return c.track == id && c.text.find(what) != std::string::npos; });
    };
    const Pixels none = see(2);
    choose(t[0].id);
    CHECK(changed(see(2), none).pixels == 0 && told(t[0].id, "ひとつめ"), "lines without a look of their own are told and not drawn");
    choose(t[1].id);
    const Changed c = changed(see(2), none);
    CHECK(c.pixels > 50 && c.top > 0.6 && std::abs((c.left + c.right) / 2 - 0.5) < 0.06 && told(t[1].id, "English subtitle"),
          "the others are drawn at the bottom, from %.2f, %.2f to %.2f, %.2f, and told as well", c.left, c.top, c.right, c.bottom);
    choose(-1);
    const Pixels late_none = see(4.5), early_none = see(0.5);
    choose(t[1].id);
    CHECK(changed(see(0.5), early_none).pixels == 0 && changed(see(4.5), late_none).pixels == 0, "before and after its time a line is not there");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, 1000);
    CHECK(changed(see(4.5), late_none).pixels > 50, "a second later it is");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, u32(-1000));
    CHECK(changed(see(0.5), early_none).pixels > 50 && changed(see(4.5), late_none).pixels == 0, "and a second earlier");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, 0);
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_SIZE, 1800);
    const Changed larger = changed(see(2), none);
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_SIZE, 1000);
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_RAISE, 400);
    const Changed higher = changed(see(2), none);
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_RAISE, 0);
    CHECK(larger.height() > c.height() * 1.4, "they can be larger: %.3f and %.3f of the height", c.height(), larger.height());
    CHECK(std::abs(c.bottom - higher.bottom - 0.4) < 0.08, "and higher: the lower edge at %.2f instead of %.2f", higher.bottom, c.bottom);
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_PLAIN, 1);
    pump(0.3);
    b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 4);
    CHECK(!t[1].flags && changed(see(2), none).pixels == 0, "the host can have them all to itself");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_PLAIN, 0);

    /* Whatever the picture does, a line of dialogue stands upright at the bottom of what is seen of it. */
    for (const auto& [name, view] : {std::pair{"in a turned film", KomaView{KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 1, 0}}, {"in a swapped film", KomaView{KOMA_FIT_INSIDE, 0, 0, 0, 0, 0, 0, 1}},
                                     {"in a zoomed film", KomaView{KOMA_FIT_INSIDE, 0, 0, 3000, 1000, -500, 0, 0}},
                                     {"in a zoomed and turned one", KomaView{KOMA_FIT_INSIDE, 0, 0, 3000, 1000, -500, 3, 1}}}) {
        b.api->set_view(b.core, &view);
        pump(0.5);
        const Pixels with = see(2);
        choose(-1);
        const Changed d = changed(with, see(2));
        choose(t[1].id);
        CHECK(d.pixels > 50 && d.top > 0.55 && d.bottom <= 1 && std::abs((d.left + d.right) / 2 - 0.5) < 0.08 && d.width() * with.width > d.height() * with.height,
              "%s it stands from %.2f, %.2f to %.2f, %.2f", name, d.left, d.top, d.right, d.bottom);
    }
    const KomaView usual{};
    b.api->set_view(b.core, &usual);

    /* A picture that stays for five seconds, and lines that come and go meanwhile. */
    const std::string lines = folder + "/slides.ass";
    {
        std::FILE* f = _wfopen(widen(lines).c_str(), L"wb");
        std::fputs("[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
                   "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, "
                   "MarginV, Encoding\nStyle: Default,Yu Gothic,48,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,3,0,2,20,20,20,1\n\n[Events]\nFormat: Layer, "
                   "Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,\x82\xD0\x82\xC6\x82\xC2\nDialogue: "
                   "0,0:00:03.00,0:00:04.00,Default,,0,0,0,,\x82\xD3\x82\xBD\x82\xC2\n", f);
        std::fclose(f);
    }
    int id_of_lines = -1;
    for (const u32 smooth : {0u, 2u}) {
        b.api->set_option(b.core, KOMA_OPT_SMOOTH, smooth);
        CHECK(b.open(folder + "/slides.mkv", 0, true), "slides.mkv opens");
        const int id = id_of_lines = b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, lines.c_str());
        const Pixels bare = shot(b);
        choose(id);
        if (!smooth) CHECK(id == 1000 && told(id, "ひとつ"), "a script in Shift-JIS joins the tracks");
        b.api->set_paused(b.core, 0);
        std::string seen;
        for (const double when : {0.6, 1.5, 2.5, 3.5, 4.5}) {
            b.wait(5, [&](const KomaSnapshot& s) { return s.position_ns > i64(when * 1e9); });
            seen += changed(shot(b), bare).pixels > 50 ? 'x' : '-';
        }
        CHECK(seen == "-x-x-", "smooth %u: lines come and go while one picture stays: %s", smooth, seen.c_str());
    }
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 2);
    const int srt = b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, (folder + "/en.srt").c_str());
    choose(srt);
    CHECK(srt == 2000 && told(srt, "English subtitle"), "a plain file joins them too");
    CHECK(b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, (folder + "/alone/plain.flac").c_str()) == -1, "a file without subtitles is refused");
    const u32 serial = b.now().serial;
    b.api->set_option(b.core, KOMA_OPT_DEINTERLACE, 2);
    CHECK(b.wait(6, [&](const KomaSnapshot& s) { return s.serial > serial + 1 && (s.traits & KOMA_IS_INTERLACED) && s.flips > 0; }) &&
              b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 4) == 2 && t[0].id == id_of_lines && t[1].id == srt && t[1].selected,
          "and does not keep the film from being opened anew, with the files that were added before");
    b.api->set_option(b.core, KOMA_OPT_DEINTERLACE, 1);
    DeleteFileW(widen(lines).c_str());

    CHECK(b.open(folder + "/forced.mkv", 0, true) && b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 2) == 2 && !t[0].flags &&
              t[1].flags == (KOMA_TRACK_DRAWN | KOMA_TRACK_FORCED), "forced subtitles are not the same as the usual ones");

    /* The same words at the same time in two places, and a font that only the file has. */
    CHECK(b.open(folder + "/layers.mkv", 0, true), "layers.mkv opens");
    b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 1);
    see(0.5);       /* from there to the next whole picture, which is at 2 s, the lines are read */
    const Pixels bare = see(2);
    choose(t[0].id);
    const Pixels inside = see(2);
    const Changed all = changed(inside, bare);
    CHECK(all.top < 0.2 && all.bottom > 0.9, "equal lines are all drawn, from %.2f to %.2f", all.top, all.bottom);
    see(0.5);
    const Changed again = changed(see(2), inside);
    CHECK(again.pixels == 0, "and once each after a jump back: %d other pixels", int(again.pixels));
    CHECK(b.open(folder + "/place.mkv", 2, true), "place.mkv opens");
    const int layers = b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, (folder + "/layers.mks").c_str());
    b.api->tracks(b.core, KOMA_TRACK_SUBTITLE, t, 1);
    choose(layers);
    const Changed other = changed(see(2), inside);
    CHECK(t[0].flags == (KOMA_TRACK_DRAWN | KOMA_TRACK_ADDED) && other.pixels == 0, "a Matroska file with nothing but subtitles looks the same: %d other pixels",
          int(other.pixels));

    /* A picture from a disc that stays for 90 seconds, in parts with times of their own. */
    const int disc = b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, (folder + "/long.sup").c_str());
    choose(-1);
    const Pixels at_9 = see(9.96), at_10 = see(10.05), at_2 = see(2);
    choose(disc);
    CHECK(disc > layers && changed(see(9.96), at_9).pixels == 0 && changed(see(10.05), at_10).pixels > 50, "a picture from a disc begins when it should");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, u32(-80000));
    CHECK(changed(see(2), at_2).pixels > 50, "and is seen after a jump far into its time");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, u32(-99000));
    CHECK(changed(see(2), at_2).pixels == 0, "until it is over");
    b.api->set_option(b.core, KOMA_OPT_SUBTITLE_DELAY, 0);
}

/* tools/check_remote.py gives the address of a server on this PC. */
void remote(Bench& b, const std::string& address) {
    const auto playing = [](const KomaSnapshot& s) { return s.state == KOMA_PLAYING && s.position_ns > 200 * kMs; };
    CHECK(b.open(address + "/place.mkv", 0, false) && b.wait(10, playing), "a film opens over http");
    KomaSnapshot s = b.now();
    CHECK((s.traits & (KOMA_IS_REMOTE | KOMA_IS_LIVE | KOMA_HAS_VIDEO)) == (KOMA_IS_REMOTE | KOMA_HAS_VIDEO) && std::abs(double(s.duration_ns) / 1e9 - 12) < 0.1,
          "it is known to be remote, %.2f s long", double(s.duration_ns) / 1e9);
    b.api->seek(b.core, 6300 * kMs);
    CHECK(b.wait(10, [](const KomaSnapshot& n) { return n.position_ns > 6600 * kMs; }), "a jump works, at %.2f s", double(b.now().position_ns) / 1e9);
    listen(b, 2.2);
    CHECK(click_error_ms(clicks(b), 0) < 1 && std::abs(double(b.now().av_error_ns)) < 25e6, "%zu clicks, %.2f ms off, picture against sound %.1f ms", clicks(b).size(),
          click_error_ms(clicks(b), 0), double(b.now().av_error_ns) / 1e6);
    std::vector<u8> pixels(320 * 320 * 4);
    uint32_t w = 0, h = 0;
    CHECK(b.api->thumbnail(b.core, 0, 90, pixels.data(), uint32_t(pixels.size()), &w, &h) == 0, "no previews are fetched");

    /* Slower than the film needs: it stands still now and then and goes on by itself. */
    CHECK(b.open(address + "/slow/place.mkv", 0, false), "a film from a slow server opens");
    double waited = 0;
    int pauses = 0;
    bool before = true;
    i64 at = now_ns();
    b.wait(16, [&](const KomaSnapshot& n) {
        const bool waits = (n.traits & KOMA_IS_WAITING) != 0;
        if (waits) waited += double(now_ns() - at) / 1e9;
        pauses += waits && !before;
        before = waits;
        at = now_ns();
        return n.position_ns > 7 * kSecond || n.state != KOMA_PLAYING;
    });
    s = b.now();
    CHECK(s.state == KOMA_PLAYING && s.position_ns > 7 * kSecond && waited > 0.5 && pauses < 12, "it comes to %.2f s, waited %.1f s, stopped %d times on the way",
          double(s.position_ns) / 1e9, waited, pauses);

    /* A film from the network with sound from this PC, longer than anybody reads ahead. */
    b.begin(address + "/late.mkv", 0, false, (folder + "/clicks_between.wav").c_str());
    CHECK(b.wait(12, [](const KomaSnapshot& n) { return n.state == KOMA_PLAYING && n.position_ns > kSecond; }) && !(b.now().traits & KOMA_IS_WAITING),
          "a film from there with sound from here plays, at %.2f s", double(b.now().position_ns) / 1e9);
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 0);
    b.open(address + "/place.mkv", 11.93, false);
    CHECK(b.wait(6, [](const KomaSnapshot& n) { return n.state == KOMA_ENDED; }) && b.now().position_ns <= b.now().duration_ns, "the last two pictures of a film are played to the end, %.2f s", double(b.now().position_ns) / 1e9);
    b.api->set_option(b.core, KOMA_OPT_SMOOTH, 2);

    /* While a server does not answer about a file that is to be added, the film changes. */
    b.open(folder + "/vertical.mp4", 0, false);
    int sound = 0, lines = 0;
    i64 answered = 0;
    std::thread slow([&] {
        sound = b.api->add_tracks(b.core, KOMA_TRACK_AUDIO, (address + "/silence/sound.wav").c_str());
        answered = now_ns();
    });
    std::thread slower([&] { lines = b.api->add_tracks(b.core, KOMA_TRACK_SUBTITLE, (address + "/silence/lines.srt").c_str()); });
    pump(0.6);
    const i64 changed_at = now_ns();
    b.open(folder + "/place.mkv", 0, false);
    slow.join();
    slower.join();
    CHECK(sound == -1 && lines == -1 && answered - changed_at < 2 * kSecond && b.api->tracks(b.core, KOMA_TRACK_AUDIO, nullptr, 0) == 1, "it does not get them: %d, %d, after %.0f ms", sound, lines,
          double(answered - changed_at) / 1e6);

    KomaSource locked{};
    const std::string film = address + "/locked/place.mkv";
    locked.path = film.c_str();
    b.api->open(b.core, &locked);
    CHECK(b.wait(8, [](const KomaSnapshot& n) { return n.state == KOMA_FAILED; }), "a film behind a lock does not open: %s", b.now().error);
    const u32 number = b.now().file;
    locked.headers = "X-Key: koma\r\n";
    b.api->open(b.core, &locked);
    CHECK(b.wait(10, [&](const KomaSnapshot& n) { return n.file == number + 1 && n.state == KOMA_PLAYING && n.position_ns > 200 * kMs; }), "with the right header it does");
    /* One way needs the cookie, the other one leads to another host, which refuses whoever brings it. */
    locked.headers = "Set-Cookie: ticket=koma; Domain=127.0.0.1; Path=/\r\nX-Key: koma\r\n";
    for (const auto& [way, what] : {std::pair{"/ticket/place.mkv", "a cookie goes where it belongs"}, {"/away/place.mkv", "and nowhere else"}}) {
        const std::string there = address + way;
        locked.path = there.c_str();
        const u32 last = b.now().file;
        b.api->open(b.core, &locked);
        CHECK(b.wait(10, [&](const KomaSnapshot& n) { return n.file == last + 1 && (n.state == KOMA_PLAYING || n.state == KOMA_FAILED); }) && b.now().state == KOMA_PLAYING, "%s", what);
    }

    for (const auto& [name, computer] : std::initializer_list<std::pair<const char*, const char*>>{
             {"C:\\films\\a.mkv", ""}, {"a.ts", ""}, {"/films/a.ts", ""}, {"\\\\?\\C:\\a.ts", ""}, {"file:///C:/a.ts", ""}, {"http://nas/a.ts?b=??", ""}, {"crypto+https://nas/a.ts", ""},
             {"\\\\NAS\\films\\a.ts", "nas"}, {"//nas/a.ts", "nas"}, {"/\\nas\\a.ts", "nas"}, {"file://nas/a.ts", "nas"}, {"FILE:////nas/a.ts", "nas"}, {"crypto+file://nas/a.ts", "nas"},
             {"crypto://nas/a.ts", "nas"}, {"\\\\?\\UNC\\nas\\a.ts", "nas"}, {"//./unc/nas/a.ts", "nas"}, {"\\\\?\\GLOBALROOT\\Device\\Mup\\nas\\a.ts", "?"}, {"\\??\\UNC\\nas\\a.ts", "?"}})
        if (const std::string found = other_computer(name); found != computer) CHECK(false, "%s is on \"%s\"", name, found.c_str());
    /* This PC is another computer as well, when it is called by a name and its user may do that. */
    const std::string shared = folder.size() > 2 && folder[1] == ':' ? "//localhost/" + folder.substr(0, 1) + "$" + folder.substr(2) : "";
    if (!shared.empty() && std::filesystem::exists(widen(shared + "/hls/place00.ts"))) {
        std::ofstream(std::filesystem::path(widen(folder + "/hls/elsewhere.m3u8"))) << "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:2,\n" << shared << "/hls/place00.ts\n#EXT-X-ENDLIST\n";
        CHECK(!b.open(folder + "/hls/elsewhere.m3u8", 0, false), "a list cannot lead to another computer: %s", b.now().error);
        CHECK(b.open(shared + "/hls/elsewhere.m3u8", 0, false) && b.wait(10, playing), "but to others on its own");
        b.open(folder + "/vertical.mp4", 0, false);
        std::error_code kept;
        std::filesystem::remove(widen(folder + "/hls/elsewhere.m3u8"), kept);
        CHECK(!kept, "and nothing keeps the list open");
    }

    /* A server that never answers must not hold up anything. */
    b.begin(address + "/silence/place.mkv", 0, false);
    pump(0.5);
    const i64 t = now_ns();
    const bool good = b.open(folder + "/vertical.mp4", 0, false);
    const double ms = double(now_ns() - t) / 1e6;
    CHECK(good && ms < 3000, "while a server does not answer another film opens after %.0f ms", ms);

    CHECK(b.open(address + "/hls/place.m3u8", 0, false) && b.wait(10, playing), "a film in pieces (HLS) opens");
    s = b.now();
    b.api->seek(b.core, 5 * kSecond);
    CHECK(std::abs(double(s.duration_ns) / 1e9 - 12) < 0.3 && b.wait(10, [](const KomaSnapshot& n) { return n.position_ns > 5300 * kMs; }), "%.2f s long, jumps to %.2f s",
          double(s.duration_ns) / 1e9, double(b.now().position_ns) / 1e9);
    CHECK(b.open(address + "/hls/live.m3u8", 0, false) && b.wait(10, playing), "a live one opens");
    s = b.now();
    b.api->seek(b.core, 0);
    pump(0.3);
    CHECK((s.traits & KOMA_IS_LIVE) && !s.duration_ns && b.now().position_ns > s.position_ns, "it has no length, and jumps change nothing: %.2f, %.2f s",
          double(s.position_ns) / 1e9, double(b.now().position_ns) / 1e9);
    b.api->set_range(b.core, 0, b.now().position_ns + 300 * kMs);
    const i64 from = b.now().position_ns;
    CHECK(b.wait(4, [&](const KomaSnapshot& n) { return n.position_ns > from + kSecond; }), "nor can a part of it be repeated: %.2f s", double(b.now().position_ns) / 1e9);
    CHECK(b.open(address + "/hls/live.m3u8", 600, false) && b.wait(6, playing), "opened at a moment that is long past it plays at once, at %.2f s",
          double(b.now().position_ns) / 1e9);
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    SetConsoleOutputCP(CP_UTF8);
    if (argc < 5) return 2;
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    const std::string group = narrow(argv[1]), runtime = narrow(argv[3]);
    folder = narrow(argv[4]);
    try {
        Bench b(u32(std::stoi(narrow(argv[2]))), runtime.c_str());
        if (group == "view") view(b);
        if (group == "sound") sound(b);
        if (group == "still") still(b);
        if (group == "parts") parts(b);
        if (group == "text") text(b);
        if (group == "remote" && argc > 5) remote(b, narrow(argv[5]));
    } catch (const std::exception& e) {
        CHECK(false, "%s", e.what());
    }
    std::printf("%s: %s\n", group.c_str(), failures ? "FAILED" : "passed");
    return failures ? 1 : 0;
}
