// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <future>
#include <map>

#include "effects.h"
#include "koma_core.h"
#include "media.h"
#include "pace.h"
#include "ring.h"
#include "sources.h"
#include "subtitles.h"

namespace koma {

/* A card with a stream and the effects on it. It outlives the films, because starting the effects takes seconds. */
struct Workplace {
    Workplace(const VfxLibrary& library, const std::string& runtime_dir, const Card& card, std::function<void()> on_change)
        : card(card), stream(card), decoding(card), effects(library, runtime_dir, card, stream, decoding, std::move(on_change)) {}
    ~Workplace() {
        const Card::Use use(card);
        cuStreamSynchronize(stream);
        cuStreamSynchronize(decoding);
    }
    const Card& card;
    const Stream stream, decoding;      /* for the renderer, and for the decoder with DLSS 5 */
    Effects effects;
    bool roomy = false;     /* memory to spare on both cards */
};

/* What is open: a film, files whose tracks were added to it, and the tracks that were chosen. */
struct Source {
    std::string path, headers;
    struct Added {
        KomaTrackKind kind;
        std::string path;
    };
    std::vector<Added> added;
    std::vector<TrackInfo> sounds;      /* of the added files */
    int video = -1, audio = -1;         /* -1 for the one that suits best */
};
/* Tracks of the added file number n have numbers from (n + 1) * kAddedTracks on; the last one stands for whichever is best. */
inline constexpr int kAddedTracks = 1000;

inline constexpr i64 kResizeRest = 150 * kMs;       /* a dragged window settles this long before pictures change size */

class Player {
public:
    explicit Player(const KomaHost& host);
    ~Player();
    Player(const Player&) = delete;
    Player& operator=(const Player&) = delete;

    void open(const KomaSource& source);
    void close();
    void set_paused(bool paused);
    void seek(i64 position_ns);
    void step(int frames);
    void skip_key(int direction);
    void set_range(i64 from_ns, i64 to_ns);
    void resize(u32 width, u32 height);
    void set_view(const KomaView& view);
    void set_colors(const KomaColors& colors);
    void set_option(u32 option, u32 value);
    u32 option(u32 option) const;
    void snapshot(KomaSnapshot& out) const;
    std::vector<KomaTrack> tracks(int kind) const;
    void select_track(int kind, int id);
    int add_tracks(int kind, const std::string& path);
    std::vector<Chapter> chapters() const;
    std::string details() const;
    bool save_png(const std::string& path);
    u32 thumbnail(i64 position_ns, u32 max_width, u8* pixels, u32 capacity, u32& width, u32& height);

private:
    /* Everything that belongs to one open file. */
    struct File {
        Source source;                      /* guarded by mutex_ once the file is open */
        std::unique_ptr<Media> media;
        std::unique_ptr<Media> sound;       /* another file whose sound is heard instead */
        std::shared_ptr<Workplace> place;
        FilmShape shape;                    /* of the film or of its cover */
        std::optional<Still> cover;         /* instead of moving pictures */
        std::string details;
        PacketQueue video, audio;
        std::unique_ptr<SubtitleTracks> subtitles;
        SourceQueue sources{14};
        std::atomic<bool> stop{false};
        std::atomic<bool> has_sound{false};
        std::atomic<bool> sound_begun{false}, sound_over{false};    /* the sink has got some of it, and the last of it */
        std::atomic<bool> read_out{false}, sound_read_out{false};   /* nothing more comes from the film, and from the other file */
        u32 sound_rate = 0, sound_channels = 0;
        int audio_id = -1;                  /* as the host knows it */
        Worker demux_thread, sound_demux_thread, video_thread, sound_thread, render_thread;
        ~File();

        bool moves() const { return media->video_stream() >= 0; }
        const Media& heard() const { return sound ? *sound : *media; }

        /* When a jump leads to a whole picture, its decoder finds out where that begins, and the sound begins there too. */
        void found(u32 epoch, i64 pts_ns) {
            found_ns = pts_ns;
            found_epoch = epoch;
        }
        bool where_found(u32 epoch, i64& pts_ns) const {
            if (found_epoch != epoch) return false;
            pts_ns = found_ns;
            return true;
        }
        std::atomic<i64> found_ns{0};
        std::atomic<u32> found_epoch{0};
    };

    struct Command {
        /* Refresh makes the picture that stands still again, with the settings and the size of now. Again begins anew at the
           present moment, because the sound has to change. Reopen does the same with the file. Lost comes from the presenter
           when it cannot go on. */
        enum Kind { Open, Close, Seek, Step, Key, Range, Refresh, Again, Reopen, Track, Lost, Quit } kind;
        Source source;
        i64 value = 0;
        int id = -1;
        u32 epoch = 0;      /* with Seek: only if nothing has started anew since this epoch */
        u32 file = 0;       /* with Open: its number */
        u32 request = 0;    /* with Open and Track: the newest request at the time; a newer one makes it pointless */
    };
    void post(Command c);
    void control_loop();
    void obey(const Command& c);
    /* `again` is for the film that is open already: its subtitles, its part to repeat and its number stay. */
    void do_open(Source source, i64 start_ns, u32 number, u32 request, bool again);
    void reopen(const std::function<void(Source&)>& change);
    void do_close();
    void open_sound(File& f, const std::function<bool()>& unwanted);
    /* Where the film is, or where it is just going to. */
    Goal here() const;
    /* Starts a new epoch at a position; everything decoded or planned before it is dropped. */
    void restart_at(Goal goal);
    /* Until the picture of the newest jump is on screen, or for a second. */
    void wait_for_picture() const;
    void start_threads(File& f);
    void set_state(KomaState state, const char* error = nullptr);
    void notify(u32 events) const;
    std::shared_ptr<File> file() const;
    const Card& card(int ordinal);
    /* Null when there is no code for that card. */
    const Card* start_cuda(const LUID& monitor_card);
    /* Settles on the better card for the next film. */
    void choose_workplace();

    /* Reads the film, or the other file its sound comes from. */
    void demux_loop(File& f);
    void sound_demux_loop(File& f);
    void video_loop(File& f);
    void still_loop(File& f);
    void sound_loop(File& f);
    void render_loop(File& f);
    void present_loop();

    bool stale(const File& f, u32 epoch) const { return f.stop || epoch != epoch_.load(); }
    /* Where a picture of the film belongs, with the window and the view of now. */
    Placement placement(const FilmShape& film) const;
    /* The picture in its present place. */
    Drawing drawing(const Picture& p) const;
    void view_changed();
    void serve_shots();
    /* Whether enough of a film from the network has arrived to go on for a while. */
    bool has_stock() const;

    /* The clock everything follows: the sound device, or the system clock without sound. */
    pace::Clock read_clock();
    /* Does nothing when a newer epoch has begun. */
    void start_clock(i64 media_ns, u32 epoch);
    void stop_clock();
    enum class Sound { Heard, Unclear, Over };
    Sound sound_left();

    KomaHost host_;
    const std::string runtime_dir_;
    const VfxLibrary vfx_;
    std::map<int, std::unique_ptr<Card>> cards_;
    std::unique_ptr<Screen> screen_;
    const Card* display_ = nullptr;
    std::unique_ptr<PictureRing> ring_;
    std::shared_ptr<Workplace> place_;      /* belongs to the control thread */
    std::string gpu_priority_;

    std::array<std::atomic<u32>, 32> options_{};
    std::atomic<u32> requests_{0};          /* calls of `open` and `close`; a new one ends an `open` that is going on */
    std::atomic<bool> quit_{false};
    std::atomic<bool> broken_{false};       /* a thread of the open file has failed */

    mutable std::mutex mutex_;              /* guards file_ (the pointer) and everything down to serial_ */
    std::shared_ptr<File> file_;
    KomaState state_ = KOMA_EMPTY;
    std::string error_;
    std::string lost_;                      /* why nothing can be shown any more */
    u32 opened_ = 0, about_ = 0;            /* calls of `open`, and the one that state_ is about */
    i64 range_from_ = -1, range_to_ = -1;   /* the part that is repeated */
    Goal goal_;                             /* of the epoch */
    u32 shown_epoch_ = 0;                   /* of the picture on screen */
    i64 began_ns_ = 0;                      /* when that picture began in the film */
    u32 serial_ = 0;
    /* These are read by everybody, but written only with the mutex held, so that they agree with the ones above. */
    std::atomic<u32> epoch_{0};
    std::atomic<bool> paused_{true};
    std::atomic<i64> position_ns_{0};
    std::atomic<u64> flips_{0};

    std::mutex command_mutex_;
    std::condition_variable command_ready_;
    std::deque<Command> commands_;
    Worker control_thread_, present_thread_;

    std::mutex sink_mutex_;                 /* keeps sound of an old epoch out of the sink */

    std::mutex clock_mutex_;
    pace::Clock clock_;                     /* last reading, or the running system clock */
    bool sink_running_ = false;
    i64 clock_started_ns_ = 0;

    mutable std::mutex view_mutex_;
    KomaView view_{};
    Tone tone_;

    /* Presenter and renderer. */
    HANDLE present_wake_ = nullptr;
    std::atomic<i64> slip_total_{0};        /* how far the monitor has been off the plans so far, all added up */
    std::atomic<u32> run_{0};               /* how often playing was started; written after slip_total_, before rolling_ */
    std::atomic<bool> replan_{false};
    std::atomic<bool> redraw_{false};
    std::atomic<u32> ring_limit_{4};
    std::atomic<i64> resize_at_{0};
    std::atomic<bool> resized_{false};      /* a picture that stands still has the old size or view */
    std::atomic<bool> rolling_{false};
    std::atomic<i64> length_{0};            /* of the film, 0 when nobody knows */
    std::atomic<bool> remote_{false};       /* the film or its sound comes over the network */
    std::atomic<bool> waiting_{false};      /* and there is not enough of it yet */
    Picture* shown_ = nullptr;              /* on screen now; the presenter's own */
    std::mutex shot_mutex_;
    std::vector<std::promise<Pixels>> shots_;       /* pictures that somebody wants to have */

    std::atomic<u64> late_{0}, skipped_{0};
    std::atomic<i64> av_error_ns_{0};
    std::atomic<u32> output_mhz_{0}, hold_{0}, level_{0};
    std::atomic<u32> plain_width_{0}, plain_height_{0};     /* size of the whole picture on screen, before turning */
    std::atomic<float> budget_neural_{0.0f};
    /* What the threads are busy with, for the log when pictures stay away. */
    std::atomic<const char*> decoder_does_{"nothing"}, renderer_does_{"nothing"};
    Mean ms_decode_, ms_smooth_, ms_upscale_, ms_neural_, ms_output_, budget_;

    std::mutex thumb_mutex_;
    struct Thumbs;
    std::unique_ptr<Thumbs> thumbs_;
};

}  // namespace koma
