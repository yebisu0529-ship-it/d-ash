// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "player.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <future>
#include <iterator>

#include <wincodec.h>

extern "C" {
#include <libavcodec/packet.h>
}

namespace koma {

namespace {

constexpr size_t kRing = 132;       /* a second of pictures at 120 Hz; memory is taken as they are used */
constexpr i64 kSoundStart = 500 * kMs;      /* it can take this long until a device is heard after a start */

/* The folder with NVIDIA's libraries: the one the host names, or `nvidia` beside this library. Always a full
   path, because Windows searches the folder of a library only then. */
std::string runtime_dir(const KomaHost& host) {
    wchar_t path[1024] = {};
    if (host.runtime_dir) {
        GetFullPathNameW(widen(host.runtime_dir).c_str(), DWORD(std::size(path)), path, nullptr);
        return narrow(path);
    }
    HMODULE self = nullptr;
    GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                       reinterpret_cast<LPCWSTR>(&runtime_dir), &self);
    GetModuleFileNameW(self, path, DWORD(std::size(path)));
    const std::string file = narrow(path);
    return file.substr(0, file.find_last_of("\\/")) + "\\nvidia";
}

/* The sound tracks of a file that was added as number `number`. */
std::vector<TrackInfo> added_sounds(const Media& media, const std::string& path, int number) {
    std::vector<TrackInfo> out = media.info().audio;
    for (TrackInfo& t : out) {
        t.id += number * kAddedTracks;
        t.added = true;
        if (t.title.empty()) t.title = path.substr(path.find_last_of("\\/") + 1);
    }
    return out;
}

}  // namespace

Player::Player(const KomaHost& host) : host_(host), runtime_dir_(runtime_dir(host)), vfx_(runtime_dir_) {
    options_[KOMA_OPT_SMOOTH] = 2;
    options_[KOMA_OPT_SMOOTH_MAX_HZ] = 120;
    options_[KOMA_OPT_UPSCALE] = 1;
    options_[KOMA_OPT_COMPARE_AT] = 500;
    options_[KOMA_OPT_SPEED] = 1000;
    options_[KOMA_OPT_DEINTERLACE] = 1;
    options_[KOMA_OPT_SUBTITLE_SIZE] = 1000;
    present_wake_ = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);     /* little work, but it has to be on time */
    const auto window = static_cast<HWND>(host.hwnd);
    MonitorCard monitor(window);
    gpu_priority_ = raise_gpu_priority(monitor.bytes);
    /* Direct3D and CUDA take a quarter of a second each. Side by side they cost little more than one of them. */
    std::future<const Card*> cuda = std::async(std::launch::async, [&] { return start_cuda(monitor.luid); });
    screen_ = std::make_unique<Screen>(window, monitor);
    display_ = cuda.get();
    if (!display_) {
        /* The monitor hangs on a card that is too old. A newer one beside it makes the pictures, as for any other chip. */
        screen_.reset();
        std::vector<LUID> newer;
        for (const CardLoad& c : card_loads()) newer.push_back(c.luid);
        monitor = MonitorCard(window, newer);
        display_ = start_cuda(monitor.luid);
        if (!display_) fail("no card of NVIDIA that is new enough");
        screen_ = std::make_unique<Screen>(window, monitor);
    }
    ring_ = std::make_unique<PictureRing>(*screen_, *display_, kRing);
    log(Level::Info, "%s %s, flips follow a %.3f Hz clock, GPU priority %s", monitor.direct ? "monitor on" : "monitor on another chip than",
        display_->name().c_str(), screen_->refresh().mhz / 1000.0, gpu_priority_.c_str());
    present_thread_.start(L"koma present", [this] { present_loop(); }, [this](const char* e) {
        {
            std::lock_guard lock(mutex_);
            lost_ = std::string("the way to the monitor is lost: ") + e;
        }
        ++requests_;
        post({Command::Lost});
    });
    try {
        control_thread_.start(L"koma control", [this] {
            /* The host sets its options and often opens a film right after creating the player. When it does not, the
               effects start now, so that they are ready when a film comes. */
            bool idle = false;
            {
                std::unique_lock lock(command_mutex_);
                idle = !command_ready_.wait_for(lock, std::chrono::milliseconds(30), [&] { return !commands_.empty(); });
            }
            try {
                if (idle) choose_workplace();
            } catch (const std::exception& e) {
                log(Level::Error, "%s", e.what());
            }
            control_loop();
        });
    } catch (...) {
        quit_ = true;
        SetEvent(present_wake_);
        present_thread_.join();
        throw;
    }
}

Player::~Player() {
    ++requests_;
    post({Command::Quit});
    control_thread_.join();
    quit_ = true;
    SetEvent(present_wake_);
    present_thread_.join();
    thumbs_.reset();
    place_.reset();
    ring_.reset();
    screen_.reset();
    CloseHandle(present_wake_);
}

Player::File::~File() {
    if (!place) return;
    const Card::Use use(place->card);
    sources.release();
}

/* ---------------------------------------------------------------- cards */

const Card& Player::card(int ordinal) {
    auto& slot = cards_[ordinal];
    if (!slot) slot = std::make_unique<Card>(ordinal);
    return *slot;
}

const Card* Player::start_cuda(const LUID& monitor_card) {
    if (!LoadLibraryExW(L"nvcuda.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)) fail("the driver of NVIDIA is missing");
    keep_gpu_code();
    KOMA_CUDA(cuInit(0));
    for (const CardLoad& c : card_loads())
        if (!std::memcmp(&c.luid, &monitor_card, sizeof(LUID))) return &card(c.ordinal);
    return nullptr;
}

void Player::choose_workplace() {
    const u32 wish = options_[KOMA_OPT_GPU];
    const int needs = options_[KOMA_OPT_NEURAL] ? kCanNeural : options_[KOMA_OPT_SMOOTH] ? kCanSmooth : 0;
    int best = display_->ordinal();
    float best_score = 1e9f;
    bool roomy = true;
    for (const CardLoad& c : card_loads()) {
        const bool on_display = c.ordinal == display_->ordinal(), here = place_ && place_->card.ordinal() == c.ordinal;
        roomy &= c.free_bytes > 12'000'000'000ull;
        if ((wish == 1 && !on_display) || (wish == 2 && on_display)) continue;
        /* The display card needs no trip across the bus. A move costs seconds without the effects, and while one of them is
           starting everything would wait for it. How busy a card is says little about the next minute. */
        const float move = !here ? 0.0f : place_->effects.starting() ? 5.0f : 0.5f;
        float score = c.busy + (on_display ? 0.0f : 0.15f) - move;
        if (c.free_bytes < 4'000'000'000ull) score += 10.0f;
        if (c.generation < needs) score += 20.0f;       /* rather a full card than one that cannot do it */
        log(Level::Info, "%s: busy %.0f %%, %.0f GB free", c.name.c_str(), c.busy * 100, double(c.free_bytes) / 1e9);
        if (score < best_score) {
            best_score = score;
            best = c.ordinal;
        }
    }
    if (place_ && place_->card.ordinal() == best) {
        place_->effects.forgive();
        place_->roomy = roomy;
        return;
    }
    place_.reset();
    place_ = std::make_shared<Workplace>(vfx_, runtime_dir_, card(best), [this] {
        notify(KOMA_EV_STAGES);
        post({Command::Refresh});       /* the picture that stands still gets the effect as well */
    });
    place_->roomy = roomy;
    if (options_[KOMA_OPT_SMOOTH]) place_->effects.expect(place_->effects.smooth);
    if (options_[KOMA_OPT_UPSCALE]) place_->effects.expect(place_->effects.upscale);
    if (options_[KOMA_OPT_NEURAL]) place_->effects.expect(place_->effects.neural);
}

/* ---------------------------------------------------------------- commands */

void Player::post(Command c) {
    {
        std::lock_guard lock(command_mutex_);
        Command* const last = !commands_.empty() && commands_.back().kind == c.kind ? &commands_.back() : nullptr;
        /* While the seek bar is dragged only the newest position matters, and single steps add up. */
        if (last && c.kind == Command::Seek && !c.epoch)
            *last = std::move(c);
        else if (last && c.kind == Command::Step && (last->value > 0) == (c.value > 0))
            last->value += c.value;
        else if (!last || (c.kind != Command::Refresh && c.kind != Command::Again && c.kind != Command::Reopen && c.kind != Command::Range))
            commands_.push_back(std::move(c));
    }
    command_ready_.notify_one();
}

void Player::open(const KomaSource& source) {
    Command c{Command::Open};
    c.source.path = source.path;
    if (source.headers) c.source.headers = source.headers;
    if (source.sound && *source.sound) {
        c.source.added.push_back({KOMA_TRACK_AUDIO, source.sound});
        c.source.audio = 2 * kAddedTracks - 1;
    }
    c.value = source.start_ns;
    {
        std::lock_guard lock(mutex_);
        paused_ = source.paused != 0;
        c.file = ++opened_;
        c.request = ++requests_;
        range_from_ = range_to_ = -1;
    }
    post(std::move(c));
}

void Player::close() {
    ++requests_;
    post({Command::Close});
}

void Player::seek(i64 position_ns) {
    Command c{Command::Seek};
    c.value = position_ns;
    post(std::move(c));
}

void Player::step(int frames) {
    set_paused(true);       /* now, not when its turn comes: an `open` after it may want to play */
    Command c{Command::Step};
    c.value = frames;
    post(std::move(c));
}

void Player::skip_key(int direction) {
    Command c{Command::Key};
    c.value = direction > 0 ? 1 : -1;
    post(std::move(c));
}

void Player::set_range(i64 from_ns, i64 to_ns) {
    {
        std::lock_guard lock(mutex_);
        range_from_ = std::max<i64>(from_ns, -1);
        range_to_ = to_ns >= 0 ? std::max(to_ns, std::max<i64>(from_ns, 0) + 1) : -1;
    }
    post({Command::Range});
}

void Player::select_track(int kind, int id) {
    Command c{Command::Track};
    c.value = kind;
    c.id = id;
    c.request = requests_;
    post(std::move(c));
}

void Player::set_paused(bool paused) {
    bool restart = false;
    {
        std::lock_guard lock(mutex_);
        paused_ = paused;
        if (state_ == KOMA_PLAYING || state_ == KOMA_PAUSED) state_ = paused ? KOMA_PAUSED : KOMA_PLAYING;
        restart = state_ == KOMA_ENDED && !paused;
        ++serial_;
    }
    if (restart) seek(0);
    SetEvent(present_wake_);
    notify(KOMA_EV_STATE);
}

void Player::resize(u32 width, u32 height) {
    screen_->set_size(width, height);
    view_changed();
}

void Player::set_view(const KomaView& view) {
    {
        std::lock_guard lock(view_mutex_);
        view_ = view;
    }
    view_changed();
}

/* What is there is shown in its new place at once, and pictures for that place follow after a rest. */
void Player::view_changed() {
    resize_at_ = now_ns();
    resized_ = redraw_ = true;
    SetEvent(present_wake_);
}

void Player::set_colors(const KomaColors& colors) {
    {
        std::lock_guard lock(view_mutex_);
        tone_ = tone(colors);
    }
    redraw_ = true;
    SetEvent(present_wake_);
}

void Player::set_option(u32 option, u32 value) {
    if (option >= options_.size()) return;
    const u32 old = options_[option].exchange(value);
    if (old == value) return;
    switch (option) {
        case KOMA_OPT_SPEED:
        case KOMA_OPT_SOUND_DELAY:
        case KOMA_OPT_SOUND_EVEN: return post({Command::Again});
        case KOMA_OPT_DEINTERLACE: return post({Command::Reopen});
        case KOMA_OPT_COMPARE:
        case KOMA_OPT_COMPARE_AT:
            redraw_ = true;
            SetEvent(present_wake_);
            /* The original has to be rendered along; while paused nothing new would come by itself. */
            if (option == KOMA_OPT_COMPARE && old == 0) post({Command::Refresh});
            return;
        case KOMA_OPT_UPSCALE:
        case KOMA_OPT_NEURAL:
        case KOMA_OPT_SUBTITLE_DELAY:
        case KOMA_OPT_SUBTITLE_SIZE:
        case KOMA_OPT_SUBTITLE_RAISE: return post({Command::Refresh});
        case KOMA_OPT_SUBTITLE_PLAIN:
            if (const auto f = file()) {
                f->subtitles->set_plain(value != 0);
                notify(KOMA_EV_MEDIA);
            }
            return post({Command::Refresh});
        default: return;
    }
}

u32 Player::option(u32 option) const { return option < options_.size() ? options_[option].load() : 0; }

std::shared_ptr<Player::File> Player::file() const {
    std::lock_guard lock(mutex_);
    return file_;
}

void Player::control_loop() {
    for (;;) {
        Command c{Command::Quit};
        {
            std::unique_lock lock(command_mutex_);
            command_ready_.wait(lock, [&] { return !commands_.empty(); });
            c = std::move(commands_.front());
            commands_.pop_front();
        }
        if (c.kind == Command::Quit) {
            do_close();
            return;
        }
        obey(c);
    }
}

void Player::obey(const Command& c) {
    if (c.kind == Command::Open) return do_open(c.source, c.value, c.file, c.request, false);
    if (c.kind == Command::Close) {
        do_close();
        return set_state(KOMA_EMPTY);
    }
    if (c.kind == Command::Lost) {
        do_close();
        return set_state(KOMA_FAILED, lost_.c_str());
    }
    const std::shared_ptr<File> f = file_;      /* only this thread changes it */
    if (!f) return;
    const MediaInfo& info = f->media->info();
    switch (c.kind) {
        case Command::Seek:
            if (info.live || (c.epoch && c.epoch != epoch_)) return;
            return restart_at({std::clamp<i64>(c.value, 0, info.duration_ns > 0 ? info.duration_ns - 1 : INT64_MAX / 4)});
        case Command::Refresh:
            if (paused_ && f->moves()) restart_at(here());      /* without moving pictures the renderer sees to it */
            return;
        case Command::Again: return restart_at(here());
        case Command::Reopen: return reopen([](Source&) {});
        case Command::Step: {
            if (!f->moves()) return;
            wait_for_picture();
            if (c.value > 0) return restart_at({position_ns_, true, u32(c.value)});
            /* Back: the picture that was on screen just before this one began, and for more of them about as much earlier. */
            const i64 more = i64(double(-c.value - 1) * 1e9 / info.fps.value());
            return restart_at({std::max<i64>(0, began_ns_ - 1 * kMs - more), true});
        }
        case Command::Key:
            if (!f->moves() || info.live) return;
            wait_for_picture();
            return restart_at({position_ns_, true, 0, int(c.value)});
        case Command::Range: {
            const i64 at = position_ns_;
            i64 from = 0, to = 0;
            bool other_end = false;
            {
                std::lock_guard lock(mutex_);
                if (info.live) range_from_ = range_to_ = -1;        /* there is no way back */
                if (state_ != KOMA_PLAYING && state_ != KOMA_PAUSED) return;
                from = std::max<i64>(range_from_, 0);
                to = range_to_;
                other_end = (to >= 0 && at < to ? to : INT64_MAX) != goal_.until;
            }
            /* Whoever ends the part here and now wants to hear it again. */
            if (to >= 0 && at >= to && at - to < kSecond) return restart_at({from});
            if (other_end) restart_at(here());
            return;
        }
        case Command::Track: {
            if (c.request != requests_) return;
            if (c.value == KOMA_TRACK_SUBTITLE) {
                f->subtitles->select(c.id);
                /* Pictures that were made already do not have them, or have the ones from before. Subtitles that are pictures
                   themselves were not even kept while the film was read. */
                replan_ = true;
                const std::vector<TrackInfo> all = f->subtitles->tracks();
                const bool unread = std::any_of(all.begin(), all.end(), [&](const TrackInfo& t) {
                    return t.id == c.id && t.kind == TrackInfo::Kind::Pictures && !t.added;
                });
                if (f->moves() && (paused_ || unread)) restart_at(here());
                return;
            }
            /* The number may be from a film that was open before. */
            const auto known = [&](const std::vector<TrackInfo>& tracks) {
                return std::any_of(tracks.begin(), tracks.end(), [&](const TrackInfo& t) { return t.id == c.id; });
            };
            if (c.value == KOMA_TRACK_VIDEO) {
                if (known(info.video) && c.id != f->media->video_stream()) reopen([&](Source& s) { s.video = c.id; });
            } else if (c.id != f->audio_id) {
                std::vector<TrackInfo> sounds;
                {
                    std::lock_guard lock(mutex_);
                    sounds = f->source.sounds;
                }
                if (known(info.audio) || known(sounds)) reopen([&](Source& s) { s.audio = c.id; });
            }
            return;
        }
        default: return;
    }
}

void Player::reopen(const std::function<void(Source&)>& change) {
    Source source;
    {
        std::lock_guard lock(mutex_);
        source = file_->source;
    }
    change(source);
    do_open(std::move(source), position_ns_, about_, requests_, true);
}

void Player::do_open(Source source, i64 start_ns, u32 number, u32 request, bool again) {
    /* The same film once more, for another track: what was added to it stays. */
    const std::shared_ptr<File> before = again ? file_ : nullptr;
    do_close();
    if (before) {
        source.added = before->source.added;
        source.sounds = before->source.sounds;
    }
    bool lost = false;
    {
        std::lock_guard lock(mutex_);
        about_ = number;
        lost = !lost_.empty();
        state_ = lost ? KOMA_FAILED : KOMA_OPENING;
        error_ = lost_;
        ++serial_;
    }
    notify(KOMA_EV_STATE);
    if (lost) return;
    const auto unwanted = [this, request] { return requests_ != request; };
    try {
        auto f = std::make_shared<File>();
        f->source = std::move(source);
        const Source& s = f->source;
        f->media = std::make_unique<Media>(Origin{s.path, s.headers, s.video, options_[KOMA_OPT_DEINTERLACE]},
                                           [raw = f.get(), unwanted] { return raw->stop || unwanted(); });
        const MediaInfo& info = f->media->info();
        if (s.audio >= kAddedTracks)
            open_sound(*f, unwanted);
        else if (std::any_of(info.audio.begin(), info.audio.end(), [&](const TrackInfo& t) { return t.id == s.audio; }))
            f->media->select_audio(s.audio);
        if (!f->sound) f->audio_id = f->media->audio_stream();
        f->shape = info.shape;
        if (!f->moves()) {
            f->cover = f->media->cover();
            f->shape = f->cover ? FilmShape{f->cover->width, f->cover->height} : FilmShape{16, 9};
        }
        f->details = f->media->details();
        f->subtitles = std::make_unique<SubtitleTracks>(*f->media, options_[KOMA_OPT_SUBTITLE_PLAIN] != 0, [this](int track, const SubtitleCue& cue) {
            if (host_.subtitle) host_.subtitle(host_.ctx, track, cue.start_ns, cue.end_ns, cue.text.c_str());
        });
        if (before) {
            f->subtitles->inherit(*before->subtitles);
            if (const auto choice = before->subtitles->choice()) f->subtitles->select(*choice);
        }
        choose_workplace();
        f->place = place_;
        if (f->heard().audio_stream() >= 0 && host_.audio.configure)
            f->has_sound = host_.audio.configure(host_.audio.ctx, &f->sound_rate, &f->sound_channels) != 0 && f->sound_rate && f->sound_channels;
        late_ = skipped_ = 0;
        av_error_ns_ = 0;
        for (Mean* m : {&ms_decode_, &ms_smooth_, &ms_upscale_, &ms_neural_, &ms_output_, &budget_}) m->clear();
        resize_at_ = 0;
        plain_width_ = plain_height_ = 0;
        resized_ = broken_ = false;
        {
            std::lock_guard lock(mutex_);
            file_ = f;
            flips_ = 0;
        }
        remote_ = info.remote || (f->sound && f->sound->info().remote);
        length_ = f->moves() ? std::max(info.duration_ns, f->sound ? f->sound->info().duration_ns : 0) : f->heard().info().duration_ns;
        /* What goes on without an end begins anew: where it was counts from another moment. */
        restart_at({info.live ? 0 : start_ns});
        /* Never which film: the viewer may want to leave no trace, and an address can hold a secret. */
        log(Level::Info, "opened %ux%u %.3f fps %s %s, work on %s", info.width, info.height, info.fps.value(), info.codec.c_str(), info.color.c_str(),
            f->place->card.name().c_str());
        {
            /* Before the threads run, because one of them may have to report a failure at once. */
            std::lock_guard lock(mutex_);
            state_ = paused_ ? KOMA_PAUSED : KOMA_PLAYING;
            ++serial_;
        }
        start_threads(*f);
        notify(KOMA_EV_MEDIA | KOMA_EV_STATE);
    } catch (const std::exception& e) {
        do_close();
        if (unwanted()) return;     /* nobody waits for this file any more */
        log(Level::Error, "%s", e.what());
        set_state(KOMA_FAILED, e.what());
    }
}

/* The sound comes from another file. When that does not work the film goes on with its own. */
void Player::open_sound(File& f, const std::function<bool()>& unwanted) {
    Source& s = f.source;
    const int number = s.audio / kAddedTracks;
    int track = s.audio % kAddedTracks;
    try {
        f.sound = std::make_unique<Media>(Origin{s.added.at(size_t(number) - 1).path, s.headers, -1, 0, true},
                                          [raw = &f, unwanted] { return raw->stop || unwanted(); });
        if (track == kAddedTracks - 1) track = f.sound->audio_stream();
        f.sound->select_audio(track);
        f.audio_id = s.audio = number * kAddedTracks + track;
        if (std::none_of(s.sounds.begin(), s.sounds.end(), [&](const TrackInfo& t) { return t.id / kAddedTracks == number; }))
            for (TrackInfo& t : added_sounds(*f.sound, s.added[size_t(number) - 1].path, number)) s.sounds.push_back(std::move(t));
    } catch (const std::exception& e) {
        if (unwanted()) throw;
        log(Level::Warning, "sound from another file: %s", e.what());
        f.sound.reset();
        s.audio = -1;
    }
}

void Player::do_close() {
    std::shared_ptr<File> f;
    {
        std::lock_guard lock(mutex_);
        f = std::move(file_);
        file_ = nullptr;
        if (f) ++epoch_;
    }
    waiting_ = false;
    if (!f) return;
    stop_clock();
    f->stop = true;
    f->video.close();
    f->audio.close();
    f->sources.wake();
    ring_->wake();
    SetEvent(present_wake_);
    f->demux_thread.join();
    f->sound_demux_thread.join();
    f->video_thread.join();
    f->sound_thread.join();
    f->render_thread.join();
    if (f->has_sound) host_.audio.flush(host_.audio.ctx);
}

Goal Player::here() const {
    std::lock_guard lock(mutex_);
    return shown_epoch_ == epoch_ ? Goal{position_ns_} : goal_;
}

void Player::restart_at(Goal goal) {
    const std::shared_ptr<File> f = file_;
    u32 epoch = 0;
    {
        std::lock_guard sink(sink_mutex_);
        {
            std::lock_guard lock(mutex_);
            goal.until = range_to_ >= 0 && goal.ns < range_to_ && !f->media->info().live ? range_to_ : INT64_MAX;
            goal_ = goal;
            position_ns_ = goal.ns;
            epoch = ++epoch_;
            ++serial_;
            if (state_ == KOMA_ENDED) state_ = paused_ ? KOMA_PAUSED : KOMA_PLAYING;
        }
        stop_clock();       /* after the epoch has changed, or the presenter could start it again */
        waiting_ = remote_ && f->moves();
        f->sound_begun = f->sound_over = f->read_out = f->sound_read_out = false;
        if (f->has_sound) host_.audio.flush(host_.audio.ctx);
    }
    f->sources.clear(epoch);
    f->sources.wake();
    ring_->wake();
    SetEvent(present_wake_);
    notify(KOMA_EV_STATE);
}

void Player::wait_for_picture() const {
    const u32 request = requests_;
    for (const i64 end = now_ns() + kSecond; now_ns() < end && request == requests_; Sleep(1)) {
        std::lock_guard lock(mutex_);
        if (shown_epoch_ == epoch_ || (state_ != KOMA_PLAYING && state_ != KOMA_PAUSED)) return;
    }
}

void Player::start_threads(File& f) {
    /* One of the threads has failed: the others stop as well, and so does the sound. */
    const auto on_error = [this, &f](const char* e) {
        f.stop = true;
        f.video.close();
        f.audio.close();
        f.sources.wake();
        ring_->wake();
        set_state(KOMA_FAILED, e);
        broken_ = true;
        SetEvent(present_wake_);
    };
    /* Without its sound the film goes on. */
    const auto on_silence = [this, &f](const char*) {
        f.has_sound = false;
        f.audio.close();
        std::lock_guard sink(sink_mutex_);
        host_.audio.flush(host_.audio.ctx);
    };
    f.video_thread.start(L"koma decode", [this, &f] { f.moves() ? video_loop(f) : still_loop(f); }, on_error);
    if (f.has_sound) f.sound_thread.start(L"koma sound", [this, &f] { sound_loop(f); }, on_silence);
    f.render_thread.start(L"koma render", [this, &f] { render_loop(f); }, on_error);
    f.demux_thread.start(L"koma demux", [this, &f] { demux_loop(f); }, on_error);
    if (f.has_sound && f.sound) f.sound_demux_thread.start(L"koma demux sound", [this, &f] { sound_demux_loop(f); }, on_silence);
}

void Player::set_state(KomaState state, const char* error) {
    {
        std::lock_guard lock(mutex_);
        state_ = state;
        error_ = error ? error : "";
        ++serial_;
    }
    notify(state == KOMA_ENDED ? KOMA_EV_STATE | KOMA_EV_ENDED : KOMA_EV_STATE);
}

void Player::notify(u32 events) const {
    if (host_.notify) host_.notify(host_.ctx, events);
}

/* ---------------------------------------------------------------- clock */

pace::Clock Player::read_clock() {
    std::lock_guard lock(clock_mutex_);
    if (sink_running_) {
        i64 media = 0, qpc = 0;
        if (host_.audio.clock(host_.audio.ctx, &media, &qpc)) {
            clock_.media_ns = media;
            clock_.qpc_ns = qpc;
            clock_.running = true;
        }
        /* Without a reading the last one runs on: sound tracks often end before the picture does. */
    }
    return clock_;
}

void Player::start_clock(i64 media_ns, u32 epoch) {
    bool sound = false;
    {
        std::lock_guard lock(mutex_);
        sound = file_ && file_->has_sound;
    }
    std::lock_guard lock(clock_mutex_);
    if (epoch != epoch_) return;
    clock_started_ns_ = now_ns();
    clock_ = {media_ns, clock_started_ns_, options_[KOMA_OPT_SPEED].load(), !sound};
    sink_running_ = sound;
    if (sound) host_.audio.set_paused(host_.audio.ctx, 0);
}

void Player::stop_clock() {
    std::lock_guard lock(clock_mutex_);
    if (sink_running_) host_.audio.set_paused(host_.audio.ctx, 1);
    clock_.running = false;
    sink_running_ = false;
}

/* Whether anything of the sound track is still to be heard. */
Player::Sound Player::sound_left() {
    std::shared_ptr<File> f;
    {
        std::lock_guard lock(mutex_);
        f = file_;
    }
    if (!f || !f->has_sound) return Sound::Over;
    i64 media = 0, qpc = 0;
    std::lock_guard lock(clock_mutex_);
    if (host_.audio.clock(host_.audio.ctx, &media, &qpc)) return Sound::Heard;
    if (!f->sound_over) return Sound::Unclear;
    /* The rest of it is in the sink. Right after a start it may only not be heard yet. */
    return f->sound_begun && now_ns() - clock_started_ns_ < kSoundStart ? Sound::Unclear : Sound::Over;
}

/* ---------------------------------------------------------------- place on screen */

Placement Player::placement(const FilmShape& film) const {
    u32 w, h;
    screen_->size(w, h);
    std::lock_guard lock(view_mutex_);
    return place(view_, film, w, h);
}

Drawing Player::drawing(const Picture& p) const {
    const Placement now = placement(p.film);
    Drawing d;
    d.picture = p.view.Get();
    d.paired = p.paired;
    d.lines = p.paired ? p.height / 2 : p.height;
    d.turn = now.turn;
    /* In the place it was made for it fits pixel by pixel. Until there are pictures for a new place, it is stretched. */
    if (now == p.made_for)
        d.box = {double(p.place.left), double(p.place.top), double(p.place.right - p.place.left), double(p.place.bottom - p.place.top)};
    else
        d.box = now.box_of(p.part);
    const RECT seen = now.visible();
    const u32 mode = options_[KOMA_OPT_COMPARE];
    const u32 share = mode == 0 ? 0 : mode == 1 ? std::min(options_[KOMA_OPT_COMPARE_AT].load(), 1000u) : 1000;
    d.split = seen.left + LONG(i64(seen.right - seen.left) * share / 1000);
    std::lock_guard lock(view_mutex_);
    d.tone = tone_;
    return d;
}

bool Player::has_stock() const {
    constexpr double kStock = 3.0, kPlenty = 10.0;      /* seconds */
    const std::shared_ptr<File> f = file();
    if (!f) return true;
    const auto enough = [&](const PacketQueue& queue, const Media& from, bool read_out) {
        return !from.info().remote || read_out || queue.seconds() > kStock;
    };
    const bool pictures = !f->moves() || enough(f->video, *f->media, f->read_out);
    /* A film can be silent for a long time. */
    const bool sound = !f->has_sound || enough(f->audio, f->heard(), f->sound ? f->sound_read_out : f->read_out) || (!f->sound && f->video.seconds() > kPlenty);
    return pictures && sound;
}

/* ---------------------------------------------------------------- queries */

void Player::snapshot(KomaSnapshot& out) const {
    out = {};
    std::shared_ptr<File> f;
    {
        std::lock_guard lock(mutex_);
        f = file_;
        out.state = state_;
        out.serial = serial_;
        out.file = about_;
        put_text(out.error, error_);
    }
    const Refresh r = screen_->refresh();
    out.refresh_mhz = r.mhz;
    put_text(out.display_gpu, display_->name());
    out.position_ns = position_ns_;
    out.output_mhz = output_mhz_;
    out.hold_vsyncs = hold_;
    out.smooth_level = level_;
    out.ms_decode = ms_decode_.get();
    out.ms_smooth = ms_smooth_.get();
    out.ms_upscale = ms_upscale_.get();
    out.ms_neural = ms_neural_.get();
    out.ms_output = ms_output_.get();
    out.gpu_budget = budget_.get();
    out.ready_frames = u32(ring_->ready());
    out.ready_capacity = ring_limit_;
    out.flips = flips_;
    out.late_flips = late_;
    out.skipped_frames = skipped_;
    out.av_error_ns = av_error_ns_;
    if (!f) return;
    const MediaInfo& info = f->media->info();
    out.duration_ns = f->moves() ? info.duration_ns : f->heard().info().duration_ns;
    const auto trait = [&](bool has, KomaTrait t) { out.traits |= has ? t : 0; };
    trait(f->moves(), KOMA_HAS_VIDEO);
    trait(f->cover.has_value(), KOMA_HAS_COVER);
    trait(f->audio_id >= 0, KOMA_HAS_SOUND);
    trait(info.remote, KOMA_IS_REMOTE);
    trait(info.live, KOMA_IS_LIVE);
    trait(waiting_ && out.state == KOMA_PLAYING, KOMA_IS_WAITING);
    trait(info.fields != MediaInfo::Fields::Whole, KOMA_IS_INTERLACED);
    if (f->moves() || f->cover) {
        const Placement p = placement(f->shape);
        out.shown_width = p.width;
        out.shown_height = p.height;
        out.place_x = p.x;
        out.place_y = p.y;
        out.place_width = i32(p.width);
        out.place_height = i32(p.height);
        std::lock_guard lock(view_mutex_);
        seen_size(view_, f->shape, out.video_width, out.video_height);
    }
    if (f->moves()) out.source_mhz = u32(info.fps.value() * 1000 + 0.5);
    out.smooth_stage = f->place->effects.smooth.stage();
    out.upscale_stage = f->place->effects.upscale.stage();
    out.neural_stage = f->place->effects.neural.stage();
    put_text(out.codec, info.codec);
    put_text(out.color, info.color);
    put_text(out.work_gpu, f->place->card.name());
}

std::vector<KomaTrack> Player::tracks(int kind) const {
    std::shared_ptr<File> f;
    std::vector<TrackInfo> list;
    int selected = -1;
    {
        std::lock_guard lock(mutex_);
        if (!(f = file_)) return {};
        if (kind == KOMA_TRACK_AUDIO) {
            list = f->media->info().audio;
            list.insert(list.end(), f->source.sounds.begin(), f->source.sounds.end());
            selected = f->audio_id;
        }
    }
    if (kind == KOMA_TRACK_VIDEO) {
        list = f->media->info().video;
        selected = f->media->video_stream();
    } else if (kind == KOMA_TRACK_SUBTITLE) {
        list = f->subtitles->tracks();
        selected = f->subtitles->selected();
    }
    std::vector<KomaTrack> out;
    for (const TrackInfo& t : list) {
        KomaTrack k{t.id, t.id == selected};
        k.flags = (kind == KOMA_TRACK_SUBTITLE && f->subtitles->draws(t) ? KOMA_TRACK_DRAWN : 0) | (t.added ? KOMA_TRACK_ADDED : 0) |
                  (t.forced ? KOMA_TRACK_FORCED : 0);
        put_text(k.language, t.language);
        put_text(k.title, t.title);
        put_text(k.codec, t.codec);
        out.push_back(k);
    }
    return out;
}

int Player::add_tracks(int kind, const std::string& path) {
    if (kind != KOMA_TRACK_AUDIO && kind != KOMA_TRACK_SUBTITLE) return -1;
    /* They are for the film of now, however long reading them takes. */
    const std::function<bool()> unwanted = [this, request = requests_.load()] { return quit_ || requests_ != request; };
    try {
        std::unique_ptr<Media> sound;
        std::unique_ptr<SubtitleTracks::Loose> lines;
        if (kind == KOMA_TRACK_AUDIO)
            sound = std::make_unique<Media>(Origin{path, "", -1, 0, true}, unwanted);
        else
            lines = SubtitleTracks::read(path, unwanted);
        /* It can be on its way to be opened, or once more for another track. */
        for (; !unwanted(); Sleep(10)) {
            int first = -1;
            {
                std::lock_guard lock(mutex_);
                if (!file_ && state_ != KOMA_OPENING) return -1;
                if (!file_) continue;
                Source& s = file_->source;
                s.added.push_back({KomaTrackKind(kind), path});
                const int number = int(s.added.size());
                if (sound) {
                    std::vector<TrackInfo> tracks = added_sounds(*sound, path, number);
                    first = tracks.front().id;
                    std::move(tracks.begin(), tracks.end(), std::back_inserter(s.sounds));
                } else {
                    first = file_->subtitles->join(std::move(lines), number * kAddedTracks);
                }
            }
            notify(KOMA_EV_MEDIA);
            return first;
        }
    } catch (const std::exception& e) {
        log(Level::Warning, "a file that was to be added: %s", e.what());
    }
    return -1;
}

std::vector<Chapter> Player::chapters() const {
    const std::shared_ptr<File> f = file();
    return f ? f->media->info().chapters : std::vector<Chapter>{};
}

std::string Player::details() const {
    std::shared_ptr<File> f;
    std::string out;
    {
        std::lock_guard lock(mutex_);
        if (!(f = file_)) return {};
        out = f->details;
        size_t n = f->media->info().audio.size();
        for (const TrackInfo& t : f->source.sounds) {
            const std::string group = "audio#" + std::to_string(++n) + '\t';
            out += group + "codec\t" + t.codec + '\n';
            if (!t.language.empty() && t.language != "und") out += group + "language\t" + t.language + '\n';
            out += group + "file\t" + f->source.added[size_t(t.id / kAddedTracks) - 1].path + '\n';
        }
    }
    size_t n = 0;
    for (const TrackInfo& t : f->subtitles->tracks()) {
        const std::string group = "subtitle#" + std::to_string(++n) + '\t';
        if (t.added) out += group + "codec\t" + t.codec + '\n' + group + "file\t" + t.title + '\n';
    }
    return out;
}

namespace {

void write_png(const std::wstring& path, u32 width, u32 height, u32 stride, u8* rgba) {
    const HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    {
        ComPtr<IWICImagingFactory> factory;
        ComPtr<IWICStream> stream;
        ComPtr<IWICBitmapEncoder> encoder;
        ComPtr<IWICBitmapFrameEncode> frame;
        ComPtr<IPropertyBag2> bag;
        KOMA_HR(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&factory)));
        KOMA_HR(factory->CreateStream(&stream));
        KOMA_HR(stream->InitializeFromFilename(path.c_str(), GENERIC_WRITE));
        KOMA_HR(factory->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder));
        KOMA_HR(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache));
        KOMA_HR(encoder->CreateNewFrame(&frame, &bag));
        KOMA_HR(frame->Initialize(bag.Get()));
        KOMA_HR(frame->SetSize(width, height));
        WICPixelFormatGUID format = GUID_WICPixelFormat24bppBGR;
        KOMA_HR(frame->SetPixelFormat(&format));
        std::vector<u8> line(size_t(width) * 3);
        for (u32 y = 0; y < height; ++y) {
            const u8* s = rgba + size_t(stride) * y;
            for (u32 x = 0; x < width; ++x) {
                line[x * 3] = s[x * 4 + 2];
                line[x * 3 + 1] = s[x * 4 + 1];
                line[x * 3 + 2] = s[x * 4];
            }
            KOMA_HR(frame->WritePixels(1, width * 3, UINT(line.size()), line.data()));
        }
        KOMA_HR(frame->Commit());
        KOMA_HR(encoder->Commit());
    }
    if (SUCCEEDED(com)) CoUninitialize();
}

}  // namespace

/* The presenter paints the picture a second time, into memory: turned, cut and coloured as it is on screen. */
bool Player::save_png(const std::string& path) {
    try {
        std::future<Pixels> shot;
        {
            std::lock_guard lock(shot_mutex_);
            shot = shots_.emplace_back().get_future();
        }
        SetEvent(present_wake_);
        if (shot.wait_for(std::chrono::seconds(5)) != std::future_status::ready) fail("the presenter does not answer");
        Pixels p = shot.get();
        write_png(widen(path), p.width, p.height, p.width * 4, p.rgba.data());
        return true;
    } catch (const std::exception& e) {
        log(Level::Error, "save picture: %s", e.what());
        return false;
    }
}

void Player::serve_shots() {
    std::vector<std::promise<Pixels>> wanted;
    {
        std::lock_guard lock(shot_mutex_);
        wanted.swap(shots_);
    }
    for (std::promise<Pixels>& w : wanted) try {
        const RECT part = shown_ ? placement(shown_->film).visible() : RECT{};
        if (!shown_ || !shown_->view || part.right <= part.left || part.bottom <= part.top) fail("there is no picture");
        ring_->before_read(shown_);
        const Drawing d = drawing(*shown_);
        w.set_value(screen_->grab(d, part));
        ring_->after_read(shown_);
    } catch (...) {
        w.set_exception(std::current_exception());
    }
}

/* ---------------------------------------------------------------- seek bar previews */

struct Player::Thumbs {
    std::string path;
    int track = -1;
    std::unique_ptr<Media> media;
    std::unique_ptr<VideoDecoder> decoder;
    const Card* card = nullptr;
    std::unique_ptr<Stream> stream;
    Image full, preview;
    std::vector<u32> plain;     /* the preview before it is turned */
    ~Thumbs() {
        if (!card) return;
        const Card::Use use(*card);
        decoder.reset();
        stream.reset();
        full.reset();
        preview.reset();
    }
};

u32 Player::thumbnail(i64 position_ns, u32 max_width, u8* pixels, u32 capacity, u32& width, u32& height) {
    const std::shared_ptr<File> f = file();
    if (!f || !f->moves() || f->media->info().remote) return 0;
    std::lock_guard lock(thumb_mutex_);
    try {
        const int track = f->media->video_stream();
        if (!thumbs_ || thumbs_->path != f->source.path || thumbs_->track != track) {
            thumbs_.reset();
            auto t = std::make_unique<Thumbs>();
            t->path = f->source.path;
            t->track = track;
            t->media = std::make_unique<Media>(Origin{t->path, "", track, 0}, [this] { return quit_.load(); });
            t->card = &f->place->card;
            const Card::Use use(*t->card);
            t->stream = std::make_unique<Stream>(*t->card);
            t->decoder = std::make_unique<VideoDecoder>(*t->media, *t->card, *t->stream);
            thumbs_ = std::move(t);
        }
        Thumbs& t = *thumbs_;
        const Card::Use use(*t.card);
        /* As wide as asked, unless an upright picture needs more room than there is. */
        const FilmShape shape = t.media->info().shape;
        u32 seen_width = 0, seen_height = 0;
        Turn turn;
        {
            std::lock_guard view(view_mutex_);
            seen_size(view_, shape, seen_width, seen_height);
            turn = shape.turn.then(turn_of(view_.turn, view_.mirror));
        }
        const double ratio = double(seen_height) / std::max(seen_width, 1u);
        const double most = std::min({double(max_width), double(seen_width), std::sqrt(capacity / 4 / ratio)});
        width = std::max(2u, u32(most));
        height = std::max(2u, std::min(u32(std::lround(width * ratio)), capacity / 4 / width));
        if (u64(width) * height * 4 > capacity) return 0;
        const u32 plain_width = turn.sideways() ? height : width, plain_height = turn.sideways() ? width : height;
        t.media->seek(position_ns);
        t.decoder->flush(position_ns);
        for (int packets = 0; packets < 400; ++packets) {
            AVPacket* p = t.media->read();
            const bool end = p == nullptr;
            if (end || p->stream_index == t.media->video_stream()) t.decoder->send(p);
            av_packet_free(&p);
            if (t.decoder->next()) {
                const DecodedPicture d = t.decoder->picture();
                if (!t.full.is(d.view.width, d.view.height)) t.full = Image(d.view.width, d.view.height);
                if (!t.preview.is(plain_width, plain_height)) t.preview = Image(plain_width, plain_height);
                t.card->yuv_to_rgba(d.view, t.full, d.color, *t.stream);
                t.card->resize(t.full, t.preview, *t.stream);
                t.stream->wait();
                t.plain.resize(size_t(width) * height);
                CUDA_MEMCPY2D c{};
                c.srcMemoryType = CU_MEMORYTYPE_DEVICE;
                c.srcDevice = t.preview.data;
                c.srcPitch = t.preview.pitch;
                c.dstMemoryType = CU_MEMORYTYPE_HOST;
                c.dstHost = t.plain.data();
                c.dstPitch = c.WidthInBytes = size_t(plain_width) * 4;
                c.Height = plain_height;
                KOMA_CUDA(cuMemcpy2D(&c));
                const PixelTurn k = pixel_turn(turn, plain_width, plain_height);
                u32* const out = reinterpret_cast<u32*>(pixels);
                for (int y = 0; y < int(plain_height); ++y)
                    for (int x = 0; x < int(plain_width); ++x) {
                        const u32 rgba = t.plain[size_t(y) * plain_width + size_t(x)];
                        out[size_t(k.yx * x + k.yy * y + k.y0) * width + size_t(k.xx * x + k.xy * y + k.x0)] =
                            (rgba & 0xFF00FF00u) | (rgba & 0xFF) << 16 | (rgba >> 16 & 0xFF);
                    }
                return width * height * 4;
            }
            if (end) break;
        }
    } catch (const std::exception& e) {
        log(Level::Warning, "preview: %s", e.what());
        thumbs_.reset();
    }
    return 0;
}

}  // namespace koma
