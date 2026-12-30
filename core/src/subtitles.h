// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <map>
#include <mutex>
#include <set>

#include "media.h"
#include "painter.h"

namespace koma {

struct SubtitleCue {
    i64 start_ns = 0, end_ns = 0;
    std::string text;           /* nothing when it is a picture */
    auto operator<=>(const SubtitleCue&) const = default;
};

/* The subtitles inside a film and those of files that were added to it. All tracks made of text are kept, so that switching
   between them shows the present line at once and the film does not have to be read again. */
class SubtitleTracks {
public:
    using Show = std::function<void(int track, const SubtitleCue& cue)>;
    /* `show` gets the cues of the selected track, on the thread that calls `add` or `select`. With `plain` only pictures are
       drawn here. */
    SubtitleTracks(const Media& media, bool plain, Show show);
    ~SubtitleTracks();
    SubtitleTracks(const SubtitleTracks&) = delete;
    SubtitleTracks& operator=(const SubtitleTracks&) = delete;

    bool has(int track) const;
    void add(const AVPacket* packet);
    /* The film is read on from another place. */
    void jumped();
    /* The tracks of another file, not yet part of a film. Throws when there are none. `interrupt` is polled while it reads. */
    struct Loose;
    static std::unique_ptr<Loose> read(const std::string& path, const std::function<bool()>& interrupt);
    /* They get numbers from `base` on. Returns the first one. */
    int join(std::unique_ptr<Loose> tracks, int base);
    /* Takes over the added tracks, and which one was chosen, from the same film opened before. */
    void inherit(SubtitleTracks& before);
    std::vector<TrackInfo> tracks() const;
    /* Shows everything known of this track, and what follows. -1 for none. */
    void select(int track);
    /* Before the first `select` the track that suits the viewer best. */
    int selected() const;
    /* What `select` was last called with, if at all. */
    std::optional<int> choice() const;

    void set_plain(bool plain);
    /* Whether a track is drawn into the pictures of the film. */
    bool draws(const TrackInfo& track) const { return track.kind == TrackInfo::Kind::Pictures || (track.kind == TrackInfo::Kind::Styled && !plain_); }
    /* What the selected track shows at a moment. False when that is the same as with the call before. */
    bool paint(i64 media_ns, const Canvas& canvas, const SubtitleTaste& taste, Painting& out);

private:
    struct Event {
        std::string text;                   /* as Matroska keeps it */
        i64 start_ns = 0, duration_ns = 0;
    };
    struct Font {
        std::string name;
        std::vector<u8> bytes;
    };
    struct Track {
        TrackInfo info;
        std::unique_ptr<AVCodecContext, AvFree> decoder;
        i64 origin_ns = 0;                  /* time of the file that is the beginning of the film */
        double tick = 0;                    /* nanoseconds of a time stamp */
        std::vector<SubtitleCue> cues;      /* sorted */
        std::string script;                 /* what a styled track says before its events, or all of it */
        std::vector<Event> events;
        std::set<std::pair<i64, size_t>> read;      /* the beginning and the hash of each, because a film is read again after jumps */
        size_t told = 0;                    /* events that the painter has */
        std::shared_ptr<const std::vector<Font>> fonts;     /* of an added file */
        std::unique_ptr<StyledTrack> styled;
        std::unique_ptr<PictureTrack> pictures;
        std::vector<AVPacket*> packets;     /* pictures of an added file, decoded when their time comes */
        size_t next = 0;
        i64 reached_ns = 0;                 /* media time up to which they are decoded */
        i64 time_of(i64 stamp) const;
        void keep(SubtitleCue cue, const std::function<void(const SubtitleCue&)>& tell);
        size_t run_up(i64 media_ns) const;
        void rest();
        Track() = default;
        explicit Track(TrackInfo i) : info(std::move(i)) {}
        Track(Track&& o) noexcept = default;
        Track& operator=(Track&&) = delete;
        ~Track();
    };
    static AVCodecContext* open_decoder(const AVStream* stream);
    struct Decoded;
    void decode_picture(Track& track, const AVPacket* packet, const std::function<void(const SubtitleCue&)>& tell);
    static void read_script(const std::string& path, Loose& out);
    static void read_tracks(const std::string& path, const std::function<bool()>& interrupt, Loose& out);
    /* Decodes one that is not made of pictures. `tell` gets what was not known before. */
    static void decode_text(Track& track, const AVPacket* packet, const std::function<void(const SubtitleCue&)>& tell);
    DrawnTrack* painter_of(Track& track, i64 media_ns);
    std::unique_ptr<StyledTrack> styled(const Track& track) const;
    void take(int track);

    const Media& media_;
    const Show show_;
    mutable std::mutex mutex_;
    std::map<int, Track> tracks_;
    int selected_ = -1;
    bool chosen_ = false;
    std::atomic<bool> plain_;
    const DrawnTrack* painted_ = nullptr;   /* by whom the last picture is */
};

struct SubtitleTracks::Loose {
    std::map<int, Track> tracks;
};

}  // namespace koma
