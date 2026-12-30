// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include <algorithm>

#include "player.h"

using koma::Player;

struct KomaCore {
    Player player;
    explicit KomaCore(const KomaHost& host) : player(host) {}
};

namespace {

/* The log and NVIDIA's runtime belong to the process, so there is one player at a time. */
std::atomic<bool> taken{false};

void leave() {
    koma::send_log_to(nullptr, nullptr);
    taken = false;
}

KomaCore* create(const KomaHost* host) {
    if (taken.exchange(true)) return nullptr;
    koma::send_log_to(host->ctx, host->log);
    try {
        return new KomaCore(*host);
    } catch (const std::exception& e) {
        koma::log(koma::Level::Error, "start: %s", e.what());
        leave();
        return nullptr;
    }
}

void destroy(KomaCore* core) {
    if (!core) return;
    delete core;
    leave();
}

const KomaApi api = {
    KOMA_ABI_VERSION,
    sizeof(KomaApi),
    create,
    destroy,
    [](KomaCore* c, const KomaSource* source) { c->player.open(*source); },
    [](KomaCore* c) { c->player.close(); },
    [](KomaCore* c, int32_t paused) { c->player.set_paused(paused != 0); },
    [](KomaCore* c, int64_t position) { c->player.seek(position); },
    [](KomaCore* c, int32_t frames) { c->player.step(frames); },
    [](KomaCore* c, int32_t direction) { c->player.skip_key(direction); },
    [](KomaCore* c, int64_t from, int64_t to) { c->player.set_range(from, to); },
    [](KomaCore* c, uint32_t w, uint32_t h) { c->player.resize(w, h); },
    [](KomaCore* c, const KomaView* view) { c->player.set_view(*view); },
    [](KomaCore* c, const KomaColors* colors) { c->player.set_colors(*colors); },
    [](KomaCore* c, uint32_t option, uint32_t value) { c->player.set_option(option, value); },
    [](KomaCore* c, uint32_t option) -> uint32_t { return c->player.option(option); },
    [](KomaCore* c, KomaSnapshot* out) { c->player.snapshot(*out); },
    [](KomaCore* c, int32_t kind, KomaTrack* out, uint32_t capacity) -> uint32_t {
        const auto tracks = c->player.tracks(kind);
        std::copy_n(tracks.begin(), std::min<size_t>(tracks.size(), capacity), out);
        return uint32_t(tracks.size());
    },
    [](KomaCore* c, int32_t kind, int32_t id) { c->player.select_track(kind, id); },
    [](KomaCore* c, int32_t kind, const char* path) -> int32_t { return c->player.add_tracks(kind, path); },
    [](KomaCore* c, KomaChapter* out, uint32_t capacity) -> uint32_t {
        const auto chapters = c->player.chapters();
        for (size_t i = 0; i < chapters.size() && i < capacity; ++i) {
            out[i] = {chapters[i].start_ns, {}};
            koma::put_text(out[i].title, chapters[i].title);
        }
        return uint32_t(chapters.size());
    },
    [](KomaCore* c, char* out, uint32_t capacity) -> uint32_t {
        const std::string text = c->player.details();
        const size_t fits = capacity ? std::min<size_t>(text.size(), capacity - 1) : 0;
        if (capacity) std::copy_n(text.data(), fits, out), out[fits] = '\0';
        return uint32_t(text.size() + 1);
    },
    [](KomaCore* c, const char* path) -> int32_t { return c->player.save_png(path); },
    [](KomaCore* c, int64_t position, uint32_t max_width, uint8_t* pixels, uint32_t capacity, uint32_t* w, uint32_t* h) -> uint32_t {
        uint32_t width = 0, height = 0;
        const uint32_t bytes = c->player.thumbnail(position, max_width, pixels, capacity, width, height);
        *w = width;
        *h = height;
        return bytes;
    },
};

}  // namespace

extern "C" __declspec(dllexport) const KomaApi* koma_get_api(uint32_t version) { return version == KOMA_ABI_VERSION ? &api : nullptr; }
