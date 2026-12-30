// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#ifndef KOMA_CORE_H
#define KOMA_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define KOMA_ABI_VERSION 4u

/* All times are int64 nanoseconds. "qpc" times are QueryPerformanceCounter scaled to nanoseconds.
   Paths and text crossing this boundary are UTF-8, NUL-terminated.
   Callbacks run on core threads: they must not block and must not call back into the API,
   except KomaAudioSink functions, which may take a short lock. */

typedef struct KomaCore KomaCore;

typedef enum KomaState {
    KOMA_EMPTY = 0,
    KOMA_OPENING = 1,
    KOMA_PLAYING = 2,
    KOMA_PAUSED = 3,
    KOMA_ENDED = 4,
    KOMA_FAILED = 5
} KomaState;

typedef enum KomaStage {
    KOMA_STAGE_OFF = 0,
    KOMA_STAGE_LOADING = 1,
    KOMA_STAGE_ACTIVE = 2,
    KOMA_STAGE_IDLE = 3,       /* requested, but this video or window size does not need it */
    KOMA_STAGE_UNAVAILABLE = 4
} KomaStage;

/* Numbers that can be negative cross as the bits of an int32. */
typedef enum KomaOption {
    KOMA_OPT_SMOOTH = 1,       /* 0 off, 1 low, 2 medium, 3 high */
    KOMA_OPT_SMOOTH_MAX_HZ = 2,/* highest output rate for smooth playback, default 120 */
    KOMA_OPT_UPSCALE = 3,      /* 0 off (bicubic), 1 VSR high, 2 VSR ultra, 3 VSR for clean high-bitrate sources */
    KOMA_OPT_COMPARE = 4,      /* 0 off, 1 split at KOMA_OPT_COMPARE_AT, 2 show the unprocessed picture */
    KOMA_OPT_COMPARE_AT = 5,   /* split position in permille of the part of the picture that is in the window */
    KOMA_OPT_GPU = 6,          /* 0 automatic, 1 display card, 2 other card; applies at the next open */
    KOMA_OPT_NEURAL = 7,       /* DLSS 5 strength in permille, 0 off */
    KOMA_OPT_SPEED = 8,        /* permille, 250..4000 */
    KOMA_OPT_LOOP = 9,         /* 0 off, 1 repeat the file */
    KOMA_OPT_DEINTERLACE = 10, /* 0 never, 1 where the file says that its pictures are interlaced, 2 always; default 1 */
    KOMA_OPT_SOUND_DELAY = 11, /* milliseconds, -10000..10000: the sound is heard so much later than the file says */
    KOMA_OPT_SOUND_EVEN = 12,  /* 1 brings quiet and loud passages closer together */
    /* For subtitles that the core draws, see KOMA_TRACK_DRAWN. */
    KOMA_OPT_SUBTITLE_DELAY = 13,  /* milliseconds, positive for later */
    KOMA_OPT_SUBTITLE_SIZE = 14,   /* permille of their own size, 250..4000, default 1000 */
    KOMA_OPT_SUBTITLE_RAISE = 15,  /* dialogue stands so much higher, permille of the height of the picture, 0..900 */
    KOMA_OPT_SUBTITLE_PLAIN = 16   /* 1: the host draws everything that is text, also what has a look of its own */
} KomaOption;

typedef enum KomaEvent {
    KOMA_EV_STATE = 1,         /* state, position jump, or error changed */
    KOMA_EV_MEDIA = 2,         /* a new file is open: size, duration, tracks, chapters are valid; or tracks were added */
    KOMA_EV_STAGES = 4,        /* a processing stage changed */
    KOMA_EV_ENDED = 8
} KomaEvent;

/* What to open. */
typedef struct KomaSource {
    const char* path;          /* a file, or an address like https://... */
    const char* sound;         /* NULL, or a second file or address whose first sound track belongs to the film */
    const char* headers;       /* NULL, or header lines for http, each ending in \r\n. `Set-Cookie: name=value; Domain=...;
                                  Path=...` is a cookie, one a line, and goes only to the hosts that it names. */
    int64_t start_ns;
    int32_t paused;
    uint32_t reserved;
} KomaSource;

typedef enum KomaTrackKind { KOMA_TRACK_AUDIO = 1, KOMA_TRACK_SUBTITLE = 2, KOMA_TRACK_VIDEO = 3 } KomaTrackKind;

typedef enum KomaTrackFlag {
    KOMA_TRACK_DRAWN = 1,      /* subtitles that the core draws into the picture: made of pictures, or text with a look of its own */
    KOMA_TRACK_ADDED = 2,      /* from another file, see `add_tracks` */
    KOMA_TRACK_FORCED = 4      /* subtitles for what is not in the language of the film, to be shown even without a wish for any */
} KomaTrackFlag;

typedef struct KomaTrack {
    int32_t id;                /* pass to select_track */
    int32_t selected;
    uint32_t flags;            /* KomaTrackFlag bits */
    uint32_t reserved;
    char language[16];
    char title[128];
    char codec[32];
} KomaTrack;

typedef struct KomaChapter {
    int64_t start_ns;
    char title[128];
} KomaChapter;

typedef enum KomaFit {
    KOMA_FIT_INSIDE = 0,       /* as large as the window allows */
    KOMA_FIT_OUTSIDE = 1,      /* the window is full; what does not fit is cut off */
    KOMA_FIT_STRETCH = 2,      /* exactly the window, whatever that does to the shape */
    KOMA_FIT_PIXELS = 3        /* one pixel of the film is one of the monitor */
} KomaFit;

/* How the picture lies in the window. All zero is the usual way: as large as fits, in the middle. */
typedef struct KomaView {
    uint32_t fit;              /* KomaFit */
    uint32_t shape_w, shape_h; /* width to height of the whole picture as it is seen; 0 for the shape the file gives it */
    uint32_t zoom;             /* permille on top of `fit`, 50..20000; 0 counts as 1000 */
    int32_t off_x, off_y;      /* how far the middle of the picture lies right of and below that of the window, in 1/10000 of
                                  the width and height that the picture has on screen */
    uint32_t turn;             /* quarter turns clockwise, 0..3, on top of what the file says */
    uint32_t mirror;           /* after turning: 1 swaps left and right, 2 top and bottom, 3 both */
} KomaView;

/* Changes of the colours on the way to the monitor. All zero leaves them as they are. */
typedef struct KomaColors {
    int32_t brightness;        /* added, permille of the way from black to white, -1000..1000 */
    int32_t contrast;          /* permille more, around the middle grey, -1000..1000 */
    int32_t saturation;        /* permille more, -1000 is grey */
    int32_t hue;               /* tenths of a degree, -1800..1800 */
    int32_t gamma;             /* permille, -1000..1000: the middle grey gets brighter (1000: exponent 1/2) or darker */
} KomaColors;

typedef enum KomaTrait {
    KOMA_HAS_VIDEO = 1,        /* moving pictures */
    KOMA_HAS_COVER = 2,        /* instead of them one picture that belongs to the sound */
    KOMA_HAS_SOUND = 4,
    KOMA_IS_REMOTE = 8,        /* read over the network: there are no previews */
    KOMA_IS_LIVE = 16,         /* has no end, and jumps do nothing */
    KOMA_IS_WAITING = 32,      /* it wants to play, but the data for it has not come yet */
    KOMA_IS_INTERLACED = 64    /* its pictures are interlaced and are taken apart */
} KomaTrait;

typedef struct KomaSnapshot {
    int32_t state;             /* KomaState */
    uint32_t serial;           /* increases on every open, seek, and state change */
    uint32_t file;             /* which call of `open` the state is about, counted from 1; 0 before the first */
    uint32_t traits;           /* KomaTrait bits */
    int64_t position_ns;
    int64_t duration_ns;       /* 0 when unknown */
    uint32_t video_width, video_height;   /* the picture as it is seen, turned and in its shape, at the resolution of the
                                             file; 0 without any picture */
    uint32_t shown_width, shown_height;   /* size of the whole picture on screen, in pixels */
    int32_t place_x, place_y, place_width, place_height;   /* where it lies in the window; parts can lie outside */
    uint32_t source_mhz;       /* source frame rate in millihertz */
    uint32_t refresh_mhz;      /* monitor refresh rate in millihertz */
    uint32_t output_mhz;       /* frames actually sent to the monitor per second, millihertz */
    uint32_t hold_vsyncs;      /* refreshes per output frame; 0 when each source frame has its own hold */
    int32_t smooth_stage, upscale_stage, neural_stage;   /* KomaStage */
    uint32_t smooth_level;     /* level in use now; can be lower than requested under load */
    float ms_decode, ms_smooth, ms_upscale, ms_neural, ms_output;   /* recent mean per frame */
    float gpu_budget;          /* share of real time spent rendering, 0..1 and above 1 when too slow */
    uint32_t ready_frames, ready_capacity;
    uint64_t flips;            /* frames sent to the monitor since open */
    uint64_t late_flips;       /* frames shown 5 ms or more after their moment */
    uint64_t skipped_frames;   /* source frames never shown */
    int64_t av_error_ns;       /* picture minus sound, positive when the picture is late */
    char codec[32];
    char color[32];
    char display_gpu[64];
    char work_gpu[64];
    char error[256];
} KomaSnapshot;

/* Implemented by the shell. The core decodes and resamples, the shell owns the audio device. */
typedef struct KomaAudioSink {
    void* ctx;
    /* Once per open and per track change. Returns 1 and the format the core must deliver
       (interleaved float32), or 0 when there is no usable device; the core then plays without sound.
       Afterwards the sink is paused. */
    int32_t (*configure)(void* ctx, uint32_t* sample_rate, uint32_t* channels);
    /* Queue samples. pts_ns is the media time of the first frame, rate_permille the playback speed the
       samples were stretched for (1000 = normal). Returns how many frames were taken; the rest is offered again. */
    uint32_t (*push)(void* ctx, const float* samples, uint32_t frames, int64_t pts_ns, uint32_t rate_permille);
    /* No more samples follow until the next flush: play out what is queued. */
    void (*finish)(void* ctx);
    /* Drop everything queued and forget the clock. */
    void (*flush)(void* ctx);
    void (*set_paused)(void* ctx, int32_t paused);
    /* The media time being heard at *qpc_ns. Returns 0 while nothing is audible yet, or paused, or played out. */
    int32_t (*clock)(void* ctx, int64_t* media_ns, int64_t* qpc_ns);
} KomaAudioSink;

typedef struct KomaHost {
    void* ctx;
    void* hwnd;                /* the core presents video into this window */
    const char* runtime_dir;   /* folder with the NVIDIA libraries, or NULL for the default beside the core */
    KomaAudioSink audio;
    void (*notify)(void* ctx, uint32_t events);   /* KomaEvent bits */
    /* Cue from the subtitle track that was selected with select_track. All cues that the core knows already come right after
       the selection, the others while the film plays. Text may contain ASS override tags. Cues of a track that the core
       draws come too, because the host wants to know when somebody speaks; without text when they are pictures. */
    void (*subtitle)(void* ctx, int32_t track, int64_t start_ns, int64_t end_ns, const char* text);
    void (*log)(void* ctx, int32_t level, const char* line);   /* 0 error, 1 warning, 2 info */
} KomaHost;

typedef struct KomaApi {
    uint32_t version;
    uint32_t size;
    KomaCore* (*create)(const KomaHost* host);
    void (*destroy)(KomaCore* core);
    /* Commands return at once and take effect on core threads. `open` and `close` also end an `open` that is still
       going on. A state that is about an earlier file can still show up until the newest `open` has begun. */
    void (*open)(KomaCore* core, const KomaSource* source);
    void (*close)(KomaCore* core);
    void (*set_paused)(KomaCore* core, int32_t paused);
    void (*seek)(KomaCore* core, int64_t position_ns);
    void (*step)(KomaCore* core, int32_t frames);        /* +1 or -1, pauses first */
    /* To the next key picture (+1), or to the one before (-1). Does nothing when the file does not say where they are. */
    void (*skip_key)(KomaCore* core, int32_t direction);
    /* Repeats a part of the open film: when playing reaches `to_ns`, it goes on at `from_ns`. A jump behind the part leaves
       it. -1 stands for the beginning or the end of the film; both -1 end the repeating. Opening a film does so too. */
    void (*set_range)(KomaCore* core, int64_t from_ns, int64_t to_ns);
    void (*resize)(KomaCore* core, uint32_t width, uint32_t height);
    void (*set_view)(KomaCore* core, const KomaView* view);
    void (*set_colors)(KomaCore* core, const KomaColors* colors);
    void (*set_option)(KomaCore* core, uint32_t option, uint32_t value);
    uint32_t (*get_option)(KomaCore* core, uint32_t option);
    void (*snapshot)(KomaCore* core, KomaSnapshot* out);
    uint32_t (*tracks)(KomaCore* core, int32_t kind, KomaTrack* out, uint32_t capacity);  /* returns the count */
    void (*select_track)(KomaCore* core, int32_t kind, int32_t id);   /* id -1 turns subtitles off */
    /* Adds the sound tracks or the subtitles of another file to the open film, as long as that stays open. Returns the id of
       the first one, or -1 when there is none. They are not selected by it. Blocks. */
    int32_t (*add_tracks)(KomaCore* core, int32_t kind, const char* path);
    uint32_t (*chapters)(KomaCore* core, KomaChapter* out, uint32_t capacity);            /* returns the count */
    /* What is known about the open file: lines `group<TAB>name<TAB>value`, see docs/CONTRACT.md. Returns the bytes that all of
       it takes, with the zero at the end; what does not fit is left out. */
    uint32_t (*details)(KomaCore* core, char* out, uint32_t capacity);
    /* Write the picture on screen, without the overlay, as a PNG file. Returns 1 on success. Blocks. */
    int32_t (*save_png)(KomaCore* core, const char* path);
    /* One small preview for the seek bar: BGRA, max_width wide at most. Returns bytes written, 0 when unavailable.
       Blocks; call it from a worker thread. */
    uint32_t (*thumbnail)(KomaCore* core, int64_t position_ns, uint32_t max_width,
                          uint8_t* pixels, uint32_t capacity, uint32_t* width, uint32_t* height);
} KomaApi;

/* The export `koma_get_api`. Returns NULL when the requested version is not supported. */
typedef const KomaApi* (*KomaGetApi)(uint32_t version);

/* What the PC lacks. */
typedef enum KomaReady {
    KOMA_READY = 0,
    KOMA_NO_CARD = 1,          /* no NVIDIA card, or no driver for it */
    KOMA_OLD_DRIVER = 2,
    KOMA_OLD_CARD = 3          /* from before the first RTX */
} KomaReady;

/* The export `koma_ready`: returns a KomaReady. For when `create` has returned NULL, which is safe on every PC; KOMA_READY
   then means that the reason is another one. */
typedef int32_t (*KomaIsReady)(void);

#ifdef __cplusplus
}
#endif

#endif
