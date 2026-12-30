# How the core works

## Threads

| Thread | Does | Hands on to |
|---|---|---|
| control | open, close, seek, switch tracks, one command after the other | |
| demux | reads packets 1.5 s ahead, 20 s from the network, decodes embedded subtitles | `PacketQueue` |
| demux sound | the same for a second file whose sound is heard | `PacketQueue` |
| decode | NVDEC or FFmpeg on the processor, interlaced pictures into two, YUV to RGB, DLSS 5 | `SourceQueue`, at most 14 pictures |
| render | frame generation, cut, super resolution, subtitles, copy to the display card | `PictureRing`, up to a second of finished pictures |
| present | sends flips to the monitor | |
| sound | decodes and stretches samples | the shell's sink |
| effects | starts NVIDIA's effects, once per card | `Effects` |

An *epoch* is a number that every seek and every open raises. Whatever carries an older one is dropped, so nothing has
to be cancelled. The position, the state and the clock change only while the epoch is still the one they are about: the
position and the state under `mutex_`, the clock under `clock_mutex_` after the epoch was raised.

A jump has a `Goal`: a moment of the film, or a whole picture for single steps. At a moment the film goes on from there,
also in the middle of a picture that has been on screen for seconds. For a whole picture the decoder finds out where it
begins (`File::found`), and the sound waits for that and begins there too.

Jumps are exact in every format. `Media::seek` looks for a key picture that is not behind the wanted moment and begins
again earlier when a file without an index, like a recording of television, leads into the middle between two.

A film can name other files: the pieces of a stream, for example. `only_from_its_computer` refuses those that are on another
computer than the film itself, because Windows would sign in there with the name of the viewer.

When a thread of the film fails, the film ends. Without its sound it goes on. When the presenter fails, nothing can be
shown any more, usually because the card was reset: the film ends and no other one opens until the core is made anew.

A `Workplace` is a card with a stream and the effects on it. It outlives the films, because starting the effects takes
seconds. Each effect serves every picture size and quality once it runs; only frame generation loads for some ten
milliseconds when one of them changes.

The first start of super resolution on a card is different: NVIDIA's driver compiles it, which takes 10 to 30 s, and keeps
every other call of the process to the card waiting. The film stood still for that long. So `Effects::compile_elsewhere` lets
`koma_export.exe` start it once, and the film plays on without the effect. The driver keeps the code in the folder that
`CUDA_CACHE_PATH` names, and a mark there says for which driver, library and card that has happened. The other effects compile
in a fraction of a second.

## Keeping the time

The shell's sound clock is the master. Without sound it is the system clock.

`koma_pace.dll` plans which media time is due at which refresh (`picture->vsync`), but it plans up to a second ahead and
cannot know what goes wrong until then. The presenter keeps the account of that:

- `slip_total_` is how many refreshes later than planned pictures appear, all added up. Only the presenter writes it.
- Every picture carries `slips`, the part of it that the renderer knew when it planned the picture. A picture appears at
  `vsync + slip_total_ - slips`, so `slip_total_ - slips` is how late it is.
- When playing starts, the presenter sets `slip_total_` to the distance between the plan and the real start, raises
  `run_`, and only then sets `rolling_`. The renderer ignores the clock until it sees `rolling_`. Pictures planned before
  that start are measured against `run_slips` instead of their own `slips`.
- The presenter makes up for a delay at once: pictures that would be late by more than their own hold are left out,
  smaller distances are spread over the next pictures. Both change `slip_total_` by what they saved.
- After a slip of more than two refreshes the renderer makes a new plan from the clock. Smaller ones the planner bends
  back by itself.

Flips go into a queue of three, one for every refresh; a picture that stays longer is sent again. So no single wake-up has to
be on time. Flips with a longer interval would save drawing, but where Windows composes the window such a flip comes later,
and straight to the monitor it stays longer.

Sound that is missing in the file is replaced by silence before it reaches the sink, so the sound clock always runs on.
`SoundDecoder` finds such places by comparing the time of every decoded frame with the end of the one before it.

Frame generation only works between pictures up to 150 ms apart. A picture that stays longer is a still, and the next one
comes when it is due.

The monitor reports when flips were shown (`GetFrameStatistics`), but on a second monitor these reports stop for long
stretches. Then the moment a place in the queue becomes free tells the time, corrected by what the rare reports say.

That queue is for pictures that Windows gives straight to the monitor, as it can in full screen when nothing lies above the
film. Otherwise it composes them with everything else, at the pace of the fastest monitor, and on a busy PC they fall behind
there. In most laptops another chip drives the monitor; Windows then takes every flip across to it and does not wait for the
interval between two flips at all, so they would appear as fast as they are sent. In both cases `Screen::keeps_time` is
false, and the presenter sends every flip itself when it is due: a quarter of a refresh after the second one before it, by
the clock of Windows' composition. It does so as well as long as nothing is known: at the start, and after every change of
the size. Windows is asked twice a second, and only its word for a plane of its own (`DXGI_FRAME_PRESENTATION_MODE_OVERLAY`)
means straight. "None" is what it says of a window that it has not shown yet. The log says which way the pictures go.
`KOMA_ELSEWHERE=1` makes a PC with two cards behave like such a laptop, and `koma_play --full --swap 2` goes from one way to
the other.

## Where the picture goes

`view.h` computes it, without any state: `place` says where the whole picture lies in the window, `cut` which part of it has to
be made and for which pixels. Pictures are decoded, generated and enlarged the way the file has them; turning, mirroring and the
colours happen in the pixel shader when a picture is drawn, so they cost nothing and act at once.

A finished picture knows the `Placement` it was made for. In that place it is drawn pixel by pixel. When the window or the view
has changed since, it is stretched to where it belongs now, and once nothing has changed for `kResizeRest` the renderer makes
new ones.

Subtitles are painted for the window (`Canvas`), in the size of the monitor, and laid over the finished picture, turned back so
that the shader brings them upright again. That happens once per picture of the film, not for the generated ones, and again every
40 ms while one picture stays.

- `SubtitleTracks` holds the tracks of the film and of added files, `painter.h` paints them: `StyledTrack` with libass, and
  `PictureTrack` for what discs and television send.
- Files from the net must not stop the film. A picture of styled subtitles gets half a second of processor time and 1 GB for bitmaps
  (`painting_limits`), and what does not fit is left out. libass asks for both at the places that `PATCHES` in
  `tools/build_libass.py` adds, and what it made while the answer was no is not kept in its cache. Scripts that stay slow rest eight
  times as long as they took.
- Pictures of a disc build on each other. Those of the film come as it is read; those of an added file are decoded when they are wanted,
  from the last packet that stands for itself.

Without moving pictures `still_loop` gives the renderer the cover and at once the end of the film. The presenter then waits for the
end of the sound, as it does behind the last picture of any film, and the renderer goes on making the cover anew when its place
changes (`Picture::still`).

## Parts, delays, other files

- A `Goal` carries `until`, the end of the part that is repeated. The renderer and the sound both end there as if the film did, and
  the presenter begins the next round.
- `KOMA_OPT_SOUND_DELAY` is added to the times of the sound before it reaches the sink; everything after knows only the time of the
  film. The demuxer starts so much earlier.
- Tracks of added files have ids from 1000 on, a thousand for each file. The list of files belongs to the `Source`, so they are still
  there when the film is opened anew for another track.
- From the network a film starts, and starts again after the data has run out, once three seconds are there (`waiting_`).

## Sharing the card

Cards often have other work. On a large card the process asks for the realtime class of the GPU scheduler, and for the high
one on a small card, where its own jobs take long enough to hold up the desktop. That makes it next in line, but a turn
lasts only as long as there is work waiting. Therefore the renderer hands over up to 16 pictures without waiting, and once
the ring is full it rests until 24 are due.

How far the ring is filled ahead depends on the memory: a second when every card has 12 GB free, else 0.3 s.

Everything that one picture needs is queued on one stream, so images can be reused without waiting. Exceptions:

- `SourceImage::read` marks where the renderer is done with a decoded picture; the decoder waits for it before writing.
- Pictures cross over to Direct3D with two fences, `written_` and `read_`.
- A copy from host memory returns before the data has arrived. It must be queued on the stream of its reader.

`pace::Governor` lowers the work when the ring runs low: quality, then picture rate, then plain film pictures.

## Changing a setting while a film plays

The ring holds up to a second, which would be the delay of every switch. So the renderer keeps the source pictures of
that second (`past`), takes back all queued pictures but the next 0.2 s, and makes them again.

## Export

`main_koma_export.cpp` is a program of its own that shares the stages with the player but not its clockwork: nothing has
to be on time, so there is no ring, no plan and no realtime class. A decoder thread fills a `SourceQueue`, the main
thread generates, enlarges and hands pictures to `FilmWriter`, which converts them to YUV on the card and feeds NVENC.
Output pictures lie at multiples of the wanted rate; `pace::locate` says where between two film pictures that is.
Films with a 1000/1001 rate get such a rate again. Without a new rate every film picture keeps its own time.

## Checks

`tools/check.sh` runs everything below. They use real windows, the real cards and a simulated sound device whose clock
drifts and jitters.

- `koma_check formats|sync|seek|edges|odd|storm`: playing.
- `koma_features view|sound|still|parts|text`: everything else a viewer can do. In `place.mkv` the colour of a pixel says where in the
  film it is, and a click is heard every second, so every answer is known.
- `tools/check_remote.py` runs `koma_features remote` against a small web server on this PC.
- `koma_paint` compares painted subtitles with those of FFmpeg, and feeds the painter damaged and hostile scripts. With `koma_paint fuzz`
  that goes on for as long as one likes, and `tools/fuzz_paint.py` does it with AddressSanitizer.
- `tools/check_pictures.py` compares what is on screen with FFmpeg pixel by pixel, also with the effects on.

`tools/check_export.py` checks the export without a window. `tools/check_full.py` plays in full screen; start it through
`tools/when_idle.py`, which waits until nobody uses the PC and ends it at the first touch.

`koma_play` plays one film with options and prints figures. `KOMA_TRACE=<file>` writes a line per flip; `tools/trace.py`
and `tools/jumps.py` read it.
