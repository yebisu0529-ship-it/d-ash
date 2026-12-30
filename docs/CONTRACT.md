# Contracts

KOMA is the name of the program inside its code. What viewers see is `koma_kit::NAME`.

It was written on a PC with two large cards that are often kept at 100 % by other work, and playback must stay even while
that runs. It has to run as well on any PC with one NVIDIA RTX card, also when another chip drives the monitor.

| Part | Language | Output | Owns |
|---|---|---|---|
| `core/` | C++20 | `koma_core.dll` | demux, decode, GPU stages, video presentation |
| `pace/` | Blood | `koma_pace.dll` | which picture is due at which monitor refresh |
| `shell/` | Rust | `koma.exe` | window, input, overlay, sound device, subtitles, settings |
| `kit/` | Rust | a library in `koma.exe` | what talks to Windows and other programs without an interface: section 5 |

`core` calls `pace`. `shell` loads `koma_core.dll` at run time and talks to it through
`core/include/koma_core.h`, which is the whole contract between the two.

Terms: a *vsync* is one monitor refresh. A *slot* is one picture sent to the monitor. *Hold* is how many
vsyncs a slot stays. The *media clock* is the position in the file. The *sound clock* says which media time
is audible at which QPC time. *QPC time* is QueryPerformanceCounter in nanoseconds.

## 1. `koma_pace.dll`

Pure arithmetic on caller-owned plain structs. No clock, no I/O, no threads, no heap allocation in any
exported function. All integers are fixed width. Every export returns 0 on success and a negative code on
invalid input, and leaves the outputs unchanged in that case. No input may trap: check ranges first.

Structs are `@repr(C)`, fields in this order. Padding is written out so the C size is explicit.

```c
typedef struct { uint32_t smooth;   /* 0: one slot per source frame, 1: fixed output rate */
                 uint32_t hold;     /* vsyncs per slot when smooth, else 0 */
                 uint32_t out_mhz;  /* resulting slots per second in millihertz */
                 uint32_t reserved; } Cadence;            /* 16 bytes */

typedef struct { int64_t index;     /* number of an observed vsync */
                 int64_t qpc_ns;    /* when it happened */
                 int64_t period_ps; /* refresh period in picoseconds */ } Display;   /* 24 bytes */

typedef struct { int64_t media_ns;  /* media time audible (or due) at qpc_ns */
                 int64_t qpc_ns;
                 uint32_t rate_permille;   /* media time per real time, 1000 = normal */
                 uint32_t running;         /* 0: no usable sound clock, free-run on the display */ } Clock;   /* 24 bytes */

typedef struct { int64_t vsync;     /* vsync at which this slot should appear */
                 int64_t media_ns;  /* media time to show */
                 uint32_t gap;      /* vsyncs after the previous slot, at least 1 */
                 uint32_t flags;    /* bit 0 RESYNC: jumped to follow the clock, bit 1 SKIP: do not show this frame */ } Slot;   /* 24 bytes */

typedef struct { uint32_t kind;     /* 0 show first, 1 blend at step, 2 show second, 3 media is past the pair, 4 before it */
                 float step;        /* 0..1, position between the two frames */ } Pick;   /* 8 bytes */
```

`Pace` (planner state) and `Governor` (load state) are also plain structs with a fixed size. Callers only
store them and pass them back. In the generated header every struct name starts with `pace_` (`pace_Slot`), and
there are no constants for the flag bits and kinds.

### 1.1 `koma_pace_cadence(refresh_mhz, src_num, src_den, max_out_mhz, smooth, mut Cadence)`

- `smooth == 0`: `{0, 0, source rate}`.
- Otherwise `hold` is the smallest h >= 1 with `refresh / h <= max_out` (0.1 % tolerance, so 359.98 Hz and
  120 Hz give 3). `out = refresh / h`.
- When `out < 1.5 * source rate`, interpolation gains nothing: return `{0, 0, source rate}`.
- Examples: 360 Hz, 24 fps, max 120 -> hold 3, 120 Hz. 120 Hz, 24 fps -> hold 1. 60 Hz, 24 fps -> hold 1.
  144 Hz, 24 fps, max 120 -> hold 2, 72 Hz. 360 Hz, 119.88 fps, max 120 -> not smooth.

### 1.2 `koma_pace_start(mut Pace, Cadence, Display, Clock, first_media_ns, lead_vsyncs)`

Anchor the plan. The first slot appears no earlier than `lead_vsyncs` after the vsync that follows
`Clock.qpc_ns`. With a running clock it appears at the vsync closest to the moment the clock reaches
`first_media_ns`, but not earlier than that lead. There is no slot before the first one, so its `gap` is the usual
hold.

### 1.3 `koma_pace_smooth(mut Pace, Display, Clock, mut Slot)`

Next slot at a fixed output rate. `gap == hold` always, except on RESYNC.
Media time advances by `hold * period * rate` plus a correction that pulls towards the sound clock:

- error = (media time the clock will have at the slot's vsync) - (planned media time)
- |error| > 80 ms: jump to the clock's value and set RESYNC. Media time may go backwards only here.
- otherwise correct a part of the error, at most 0.5 % of the step, so that the correction is invisible.
- `Clock.running == 0`: no correction.

Steady state: with a clock that drifts by up to 200 ppm and jitters by up to +-3 ms per reading, the plan
stays within 2 ms of the true clock and each step differs from the nominal one by at most 0.5 %.

### 1.4 `koma_pace_film(mut Pace, Display, Clock, pts_ns, duration_ns, mut Slot)`

Next slot for one source frame. The ideal moment is when the (smoothed) clock reaches `pts_ns`; the target is
a whole vsync near it.

- Rounding must be steady. 24 fps at 360 Hz is exactly 15 vsyncs, so a clock that jitters must not produce
  14, 16, 14, 16. Prefer `previous + round(duration / period)` while it is within 0.75 vsync of the ideal
  moment, otherwise take the nearest vsync. The plan keeps its last `round(duration / period)` until the exact
  ratio is more than 0.6 away from it, so that 24 fps at 60 Hz (2.5 vsyncs) stays 3, 2, 3, 2 when `duration_ns`
  varies by a nanosecond.
- `duration_ns == 0` means unknown: the frame takes the nearest vsync.
- 23.976 fps at 360 Hz: holds of 15 with a 16 about once in 66 frames, never two corrections in a row.
- Target not after the previous slot: set SKIP and leave the previous vsync as it is. Only such a slot has `gap` 0.
- |error| > 80 ms: re-anchor and set RESYNC.
- `gap = vsync - previous vsync`.

### 1.5 `koma_pace_slip(mut Pace, vsyncs)`

`vsyncs` is a signed `int64_t`. The monitor showed something `vsyncs` later than planned, or earlier when it is
negative. Later slots move by the same amount, so the next slot is still at least one vsync after the previous one
in the shifted count. Values beyond +-1,000,000,000 are refused with a negative code.

### 1.6 `koma_pace_locate(media_ns, first_pts_ns, second_pts_ns, snap_permille, mut Pick)`

Where a media time lies between two source frames. Within `snap_permille` of either end, show that frame
instead of a generated one.

### 1.7 `koma_pace_govern(mut Governor, now_ns, fill_permille, requested, mut level, mut hold_factor)`

Decides how much work playback may ask for. `fill_permille` is how full the queue of finished pictures is; above
1000 it counts as full. `requested` is the smooth level 0..3 the user chose. Rungs, best first: `requested`, then
each lower level down to 1, then level 1 with `hold_factor` 2 (half the output rate), then level 0. `hold_factor`
is 1 elsewhere.

- Below 150 for 3 calls in a row: one rung down.
- Above 700 without interruption for the current patience: one rung up. Patience starts at 4 s and doubles on
  every step down, up to 60 s. After a quiet minute, counted from the last step in either direction, it is 4 s again.
- A step up proves itself by lasting a minute. When a step down comes sooner, patience goes on doubling as if no
  quiet minute before the step up had shortened it, and the step up must not repeat sooner than the new patience.
  So a rung that always fails is tried after 8, 16, 32 and 60 s, and from then on once a minute.
- A changed `requested` resets everything to the top rung.

### 1.8 Proof obligations

Tests live beside the code and run with `blood test`. Property tests with generated input for: gap and vsync
monotonicity, the 0.5 % and 80 ms rules, the steady state in 1.3 and 1.4 with jitter and drift, `locate`
covering its range without gaps, no trap for any input. A `pkg/verify` model of the governor that explores
its states and proves: the rung stays in range, it always leaves an overloaded rung, and it cannot alternate
between two rungs faster than the patience allows. A test that the exported functions allocate nothing.

## 2. Shell and core

The header comments are binding. In addition:

- The core owns the swap chain on the window itself. The shell never draws into the window. Its overlay is a
  DirectComposition visual on a *topmost* target of the same window, and its root is removed while nothing is
  shown, so that Windows can send the video straight to the monitor.
- The core fills the window's client area with black around the picture.
- The sound clock is the master. `clock` must be accurate: it accounts for silence the device played because
  the queue ran dry, and for the device latency.
- Loading order: the shell shows its window first and loads `koma_core.dll` on another thread.

### 2.1 Where the picture is

The core alone computes it, from the size of the window, the shape of the picture and `KomaView`, and answers with
`place_*` in every snapshot, also right after `resize` and `set_view`. Whatever the shell draws in relation to the picture
uses that: subtitles, the split line, dragging and zooming. The part of the picture in the window is the *visible part*;
`KOMA_OPT_COMPARE_AT` counts in it.

The place follows from the view like this. The picture has the shape `shape_w : shape_h`, or that of the file after its own
turn and that of the view. `fit` and `zoom` give its size, `off_*` the distance of its middle from that of the window. A
change shows with the next refresh, at first from the pictures that are ready, so for about a fifth of a second it can be
less sharp or have black edges.

### 2.2 Subtitles

| Kind | Who draws | What the host gets |
|---|---|---|
| Text without a look of its own (SubRip, WebVTT, mov_text ...) | the shell | cues with text |
| ASS and SSA, unless `KOMA_OPT_SUBTITLE_PLAIN` is set | the core, flag `KOMA_TRACK_DRAWN` | cues with text, for jumps from line to line |
| Pictures (PGS, VobSub, DVB) | the core, flag `KOMA_TRACK_DRAWN` | cues without text |

Files beside the film: the shell reads `.srt` and `.vtt` itself. Everything else goes through `add_tracks`; a Matroska file
may bring fonts. The lines of a film are known as far as it has been read, and stay known. So after a jump to where nobody has been
yet, a line that began before the key picture there is missing. When
`KOMA_OPT_SUBTITLE_PLAIN` changes, the flags of the tracks change with it, and the cues of the selected one are sent again.

### 2.3 Sound without pictures

A file without moving pictures plays like a film that shows one picture all the time: the cover in the file, or a file named
`cover`, `folder`, `front`, or like the film itself (`.jpg`, `.jpeg`, `.png`) beside it. Without any there is black, and
`video_width` is 0.

### 2.4 `details`

Lines of `group<TAB>name<TAB>value`, values without units, unknown things left out. A tabulator or line break in a value is
a blank.

| Group | Names |
|---|---|
| `file` | `container`, `bytes`, `duration_ns`, `bitrate` (bits per second) |
| `video#n` | `codec`, `profile`, `width`, `height`, `shape` (`16:9`, only when pixels are not square), `rate` (per second), `bitrate`, `pixels` (`yuv420p10le`), `color`, `turn` (degrees), `interlaced` (`1`), `language`, `title` |
| `audio#n` | `codec`, `profile`, `channels` (`stereo`), `sample_rate`, `bitrate`, `language`, `title`, `file` (of an added one) |
| `subtitle#n` | `codec`, `language`, `title`, `file` |
| `tag` | whatever the file has: `title`, `artist`, `album`, `comment`, ... |

`#n` counts the tracks of a kind from 1, in the order of `tracks`.

## 3. `koma_export.exe`

Writes a film with the effects into a new file, faster or slower than it plays. The shell starts it as a process of its
own, so that neither playing nor closing the window touches it. It works at the normal GPU priority unless told otherwise.

```
koma_export <film> <new file.mp4> [options]
  --size 0|1440|2160     short side of the picture; 0 keeps the size; never makes it smaller
  --rate 0|60|120        pictures per second; 0 keeps the rate and generates nothing
  --smooth 1|2|3         quality of the generated pictures, default 3
  --upscale 0|1|2|3      as KOMA_OPT_UPSCALE, default 2; only used when the size grows
  --neural 0..1000       as KOMA_OPT_NEURAL, default 0
  --codec h264|hevc|av1  default h264, which ends at 4096 pixels a side
  --sound <track>        id of the sound track as in KomaTrack; -1 for none; default the one that plays first
  --sound-file <file>    the sound comes from this file instead of the film, and --sound counts its tracks
  --from <s> --to <s>    only this part
  --hurry 0|1            1 puts the export before all other work on the card, like playing; default 0
  --card <n>             GPU to work on; default the less busy one
  --quality <n>          the encoder's own number, less is better; default 24, 26 and 33 for the three codecs
  --runtime <folder>     NVIDIA's libraries; default nvidia/ beside the program
  --replaces <ticks>     when the file was written that may be lost (100 ns since 1601), 0 for none; default the one that is there
```

It writes lines of UTF-8 to standard output:

| Line | Meaning |
|---|---|
| `part <path>` | the unfinished file, once at the start |
| `progress <permille> <pictures per second> <seconds left>` | about four times a second; seconds left is -1 while unknown |
| `note <text>` | something was done differently from what was asked, for the log |
| `named <path>` | somebody has taken the name in the meantime, so the film is called this; before `done` |
| `done <bytes>` | the file is complete |
| `failed <text>` | why there is none, in English |

`stop` on standard input ends it early. A closed standard input does not: then the shell is gone and the work goes on.
Exit code 0 means done, 1 failed, 2 stopped. Until it is complete the file is called `<new file.mp4>.part`, or `.1.part`
and so on when that name is taken. The program removes it after a failure or a stop. Whoever starts the program removes the
file named by `part` only when the program ends without `failed` or `done`, and never one it has guessed the name of. A
finished film that could not get its name stays, and the failure says `is now called <path>`.

The file under the final name that `--replaces` means is replaced, at the end. No other one is: when a file has appeared there
or has changed in the meantime, the film gets a free name beside it, `film (2).mp4`. When the old file is in use the export
fails at once, because it could not be replaced. Damaged places in the film are skipped with a `note`; a film that cannot be read to its end for any
other reason is a failure.

A part starts with the picture that is on screen at `--from`, and its last picture and its sound end at `--to`. Sound that is
copied ends with the packet in which that is, up to 25 ms later.

`koma_export --prepare <card> <runtime folder>` writes no film. The core calls it before super resolution starts for the first
time on a card (docs/CORE.md).

## 4. Folder layout at run time

```
<NAME>/
  <NAME>.exe                            the shell with the kit in it
  bin/                                  or all of this beside the program, as in dist/
    koma_core.dll  koma_pace.dll  koma_export.exe
    av*.dll  sw*.dll                    FFmpeg
    fribidi.dll                         for right-to-left writing in subtitles
    nvidia/                             NVIDIA's libraries, only where the program is made
%LOCALAPPDATA%/<NAME>/nvidia/           NVIDIA's libraries, fetched from NVIDIA when the viewer has agreed
```

`koma_core.dll` loads on every PC with Windows 10 or later. Without NVIDIA's driver or with a card or driver that is too old
`create` returns NULL, and `koma_ready` says which of the three it is. Without NVIDIA's libraries everything plays, and
their stages are `KOMA_STAGE_UNAVAILABLE`.

## 5. `kit/`

A Rust library crate `koma_kit` without any interface of its own: no text for the viewer, no window that is seen. Functions
that can take long say so and are called on a worker thread. Errors are `Err` with an English text for the log, without what an
address says behind its question mark. Nothing here
writes anywhere it was not told to, and tests never touch the owner's registry, clipboard, power, or programs.

```rust
/// Playlist files. Reads .m3u, .m3u8, .pls, .mpcpl, .asx, .wpl, .xspf, .cue (its FILE lines); writes .m3u8, .m3u, .pls,
/// .mpcpl. Relative names count from the folder of the list. UTF-8, UTF-16 and Shift-JIS are told apart.
pub mod playlist {
    pub enum Place { File(PathBuf), Web(String) }
    pub struct Entry { pub place: Place, pub title: Option<String>, pub seconds: Option<f64> }
    pub fn is_playlist(path: &Path) -> bool;
    pub fn read(path: &Path) -> io::Result<Vec<Entry>>;               // an .m3u8 that is a stream gives one entry: itself
    pub fn write(path: &Path, entries: &[Entry]) -> io::Result<()>;   // in one step: the old or the new file. Refuses a list
                                                                      // that is too large to be read again
    pub const WRITTEN: [&str; 4];                                     // extensions, the usual one first
}

/// One window for all files. The first program under a name listens, later ones hand their arguments over. `listen` comes
/// first, `tell` only after `None`; when that says `false`, nobody was heard and the arguments are still the caller's. Names of
/// files are told whole. `heard` runs on a thread of the listener, after `tell` has returned.
pub mod single {
    pub struct Listener;                                              // stops listening when dropped
    pub fn listen(name: &str, heard: impl Fn(Vec<String>) + Send + 'static) -> Result<Option<Listener>, String>;
    pub fn tell(name: &str, arguments: &[String]) -> bool;            // lets the listener come to the front as well
}

/// The media keys of keyboards and headsets and Windows' own media controls, also while another window has the focus.
pub mod media_controls {
    pub enum Key { Play, Pause, Toggle, Stop, Next, Previous, Forward, Back, Seek(i64) }
    pub struct Now { pub title: String, pub artist: String, pub playing: bool, pub position_ns: i64,
                     pub duration_ns: i64, pub next: bool, pub previous: bool }
    pub struct Controls;
    impl Controls {
        pub fn new(hwnd: HWND, pressed: impl Fn(Key) + Send + Sync + 'static) -> Result<Controls, String>;
        pub fn show(&self, now: Option<&Now>);                        // None while nothing is open
    }
}

/// "Open with KOMA": offers the program to Windows for these extensions. The viewer chooses it as the usual one in the
/// settings of Windows. Everything lies below `root`, HKEY_CURRENT_USER in the program and a scratch key in tests.
pub mod association {
    pub fn register(root: HKEY, program: &Path, videos: &[&str], sounds: &[&str]) -> Result<(), String>;
    pub fn unregister(root: HKEY) -> Result<(), String>;              // leaves nothing behind but what others have put there
    pub fn registered(root: HKEY) -> Option<PathBuf>;                 // which program is registered
    pub fn open_windows_settings();                                   // the page where the usual program is chosen
}

pub mod power {
    pub enum Action { Sleep, Hibernate, ShutDown, SignOut, Lock, MonitorOff }
    pub fn possible(action: Action) -> bool;
    pub fn perform(action: Action) -> Result<(), String>;
}

pub mod clipboard {
    pub enum Content { Files(Vec<PathBuf>), Address(String), Nothing }
    pub fn read(owner: HWND) -> Content;                              // text counts when it is an address or an existing file
    pub fn copy_text(owner: HWND, text: &str) -> Result<(), String>;
    pub fn copy_png(owner: HWND, png: &Path) -> Result<(), String>;   // as "PNG" and as a bitmap, for every program
}

pub fn replace(file: &Path, contents: &[u8]) -> io::Result<()>;       // in one step: the old or the new file, never half of one
pub struct NotRecycled { pub why: String /* for the log */, pub now: Option<PathBuf> /* where it is now, if not in its place */ }
pub fn recycle(owner: HWND, file: &Path) -> Result<(), NotRecycled>;  // may block; never deletes for good, also not a file
                                                                      // that is larger than the bin: then it fails

/// Pages of video sites, through yt-dlp when the viewer has it.
pub mod web_video {
    pub struct Found { pub title: String, pub seconds: Option<f64>, pub address: String, pub sound: Option<String>,
                       pub headers: String }                          // as in KomaSource
    pub fn helper(program_folder: &Path) -> Option<PathBuf>;          // yt-dlp.exe beside KOMA or in PATH
    pub fn is_media(address: &str) -> bool;                           // plays without help: .mp4, .m3u8, rtmp:// ...
    pub fn resolve(helper: &Path, address: &str, stop: &AtomicBool) -> Result<Found, String>;   // takes seconds
}

/// NVIDIA's libraries, which do not belong into the package. Fetches them from NVIDIA's own servers, 622 MB, after the
/// viewer has agreed to all of `TERMS`. The shell asks, nothing here does.
pub mod parts {
    pub struct Terms { pub name: &'static str, pub address: &'static str }
    pub const TERMS: [Terms; 4];                                      // the texts of NVIDIA, on its own public pages
    pub fn folder() -> PathBuf;                                       // %LOCALAPPDATA%\<NAME>\nvidia
    pub fn are_there(folder: &Path) -> bool;                          // quick: all names with their sizes
    pub fn missing_bytes(folder: &Path) -> u64;                       // still to be fetched, 0 only when all are there; quick as well
    pub const RUNTIME: Terms;                                         // Microsoft's C++ runtime, which some of them need
    pub fn runtime_is_there() -> bool;                                // quick
    pub fn fetch(folder: &Path, tell: impl Fn(u64, u64), stop: &AtomicBool) -> Result<(), String>;   // takes minutes. Bytes
                                                                      // done and in all. What is there stays after a failure
    pub fn remove(folder: &Path) -> io::Result<()>;                   // only the files it knows, and the folder when it is empty.
                                                                      // When one of them is loaded nothing goes, and it fails
}
```

The sound device stays in `shell/src/sound`, with these additions:

```rust
pub struct Device { pub id: String, pub name: String, pub usual: bool }
pub enum Channels { AsTheyAre, Mono, Swapped, LeftOnly, RightOnly }
pub struct Shape { pub boost: u32 /* permille, 1000..=4000 */, pub balance: i32 /* -1000 left ..= 1000 right */, pub channels: Channels }
impl Sound {
    pub fn devices() -> Vec<Device>;                                  // may take a moment
    pub fn use_device(&self, id: Option<String>);                     // None: the usual one of Windows, also when that changes
    pub fn set_shape(&self, shape: Shape);                            // at once; loud parts are rounded off, never cut hard
}
```

A chosen device that is not there: the usual one plays, and the chosen one takes over when it comes back.
