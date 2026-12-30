# The player

The program itself, in Rust: window, input, the interface over the video, playlist, sound output,
subtitles, and settings. Decoding and picture presentation happen in `koma_core.dll`; the two talk through
[`../core/include/koma_core.h`](../core/include/koma_core.h). Films are written into new files by
`koma_export.exe`, a process of its own, as [`../docs/CONTRACT.md`](../docs/CONTRACT.md), section 3, describes.
What has to do with Windows and with other programs, but not with the interface, is in the crate
[`../kit`](../kit/README.md). What the interface looks like and does is specified in [`../docs/UI.md`](../docs/UI.md),
and what it has of Media Player Classic in [`../docs/MPC.md`](../docs/MPC.md).

## Build

```
cargo build --release
```

The result is `target/x86_64-pc-windows-msvc/release/koma.exe`, which `../tools/build.py` puts beside the core under the name that
viewers see, `koma_kit::NAME`. Dependencies are the `windows` crate with its own parts and `koma_kit`; the build works offline.
`build.rs` gives the program its icon, its manifest and what Explorer says about it. For that it needs `llvm-rc` of LLVM, in the
folder that `KOMA_LLVM` names or in `C:\Program Files\LLVM\bin`.

`koma_core.dll`, `koma_export.exe` and what they need are looked for in `bin\` beside the program and then beside it, yt-dlp there and
in PATH as well. NVIDIA's libraries are in the folder `nvidia` beside the core, or else in `%LOCALAPPDATA%\<name>\nvidia`, where
the viewer can have them loaded to.

## Try it without the core

`koma.exe --help` lists all options. These are for trying things:

| Command | Effect |
|---|---|
| `koma.exe --demo` | A simulated video in a normal window. Words in the name of the film choose its kind; the top of [`src/core/demo_film.rs`](src/core/demo_film.rs) lists them. |
| `koma.exe --pretend <what>` | As if this PC had `no-card`, an `old-driver`, an `old-card` or an `old-cpu`. With `no-parts` NVIDIA's libraries are missing, and a stand-in for their servers brings links to those of this PC within three seconds. With `no-runtime` Microsoft's C++ runtime is missing as well, for the first 20 seconds. |
| `koma.exe --ui-shot <folder> [--font <family>] [state ...]` | Every important state, or only the named ones, as PNG files: the window at 1600x900, at 2560x1440 with 150 %, and at 640x360, over a bright and a dark picture, the pages of the settings, and the menus as Windows draws them. Opens no window that anybody sees and uses no graphics card. Most PCs do not have LINE Seed JP; `--font "Yu Gothic UI"` shows what is seen there. |
| `koma.exe --script "<steps>" [film ...]` | Runs steps in a small window that stays behind the others, takes no focus, makes no sound whatever the volume is, and closes by itself. |
| `koma.exe --actions` | The name of every action, its Japanese name, and its keys in both layouts. `../tools/check_mpc.py` compares them with the documents. |
| `--settings <file>` | Keeps the settings, the last list and saved pictures beside this file, away from `%APPDATA%\<name>`. |

The steps of a script are separated by `;`:

| Steps | |
|---|---|
| `ready`, `exported`, `wait 500` | until the film is open, until no export runs, and milliseconds |
| `move 300 200`, `click 300 200`, `right 300 200`, `press`, `release`, `leave`, `wheel -1` | the mouse, in pixels of the window |
| `key S`, `key ctrl+E`, `type 1:30` | keys as in the settings, and letters |
| `do next-film`, `menu 映像/補間/高画質` | an action by its name, and a way through the menu |
| `word あとで` | a click on what is written on screen, first in the window of the settings if that is open |
| `drop a.mkv\|b.srt`, `minimize`, `restore` | |
| `capture bar.png`, `capture-settings page.png` | the window with video and interface, also while other windows cover it |
| `report` | prints the state of the core, the list and the tracks, how often the program woke up, and how many layers it drew |

A script never touches the clipboard, the registry, the recycle bin, the power state, the media keys, or NVIDIA's libraries. It says
so instead. An export or a sheet of scenes takes the proposed name without asking.

`cargo build --example koma_export` makes a stand-in for the export program. Beside `koma.exe` it lets the whole
export run without a graphics card; the name of the film decides how it ends (see the top of
[`examples/koma_export.rs`](examples/koma_export.rs)).

## Test

```
cargo test                          # everything that needs no device
cargo test -- --include-ignored     # also the default sound device, with digital silence
cargo clippy --all-targets -- -D warnings
```

One test compares `koma_core.h` with `src/core/ffi.rs`. When it fails, the header has changed: bring
`ffi.rs` in line with it, then update the fingerprint in the test.

Tests that need real windows (the order of windows in full screen, menus, dialogs, the whole program with the
simulated core) open them on a hidden desktop of their own, through `hidden::on_hidden_desktop`. Nobody
sees them, and they take no focus. What does not come to its end there within two minutes fails. The mouse of the
person at the PC still counts for menus: the entry under it is chosen when a menu opens, seen or not. The tests of the export run the stand-in, which `cargo test` builds along.

Two more checks need a built program. `python ../tools/check_mpc.py` compares the actions and keys with `docs/MPC.md`
and `docs/UI.md`. `python ../tools/check_shell.py` runs scripts with the real core and the films of `tools/make_media.sh`:
chapters, tracks, the list, options, streams, an export, NVIDIA's libraries that arrive while a film plays, and that no film is named
in the log.

## Where things are

| File | Contents |
|---|---|
| `src/main.rs`, `src/cli.rs` | The start, and the command line, which later calls hand over to the window that is open. |
| `src/program.rs`, `build.rs`, `res/` | The name, where things lie, what is taken over from the time when the program was called KOMA, and what Explorer shows of it. |
| `src/app/` | Ties everything together on the window thread: inputs, core states, and mail in, effects out. `mod.rs` has the life of the program, `films.rs` opening films and what is remembered, `files.rs` dialogs, pictures and exports, `parts.rs` NVIDIA's libraries and the new core after they have come, `mail.rs` answers and media keys, `effects.rs` what the interface asks for, `glue.rs` the words of `koma_kit`. |
| `src/workers.rs` | Everything that could make the window wait: looking through files, previews, the lengths of films. Answers come as mail, with the number of the film or request they belong to. |
| `src/saver.rs` | Writes the settings and the last list, both in one step that no other window can interrupt, and once more when that fails. |
| `src/window/` | The Win32 window: its size and place, its messages as inputs, full screen and when it lies above everything. |
| `src/popup.rs`, `src/settings_window.rs` | The menus of Windows, and the window of the settings. |
| `src/overlay.rs` | DirectComposition: one visual per layer, fades, movement, device loss. Both windows use it. |
| `src/ui/` | The interface as a pure state machine; see below. |
| `src/draw/` | Draws layers with Direct2D and DirectWrite, on screen or into a picture. |
| `src/sound/` | `queue.rs` says which media time is heard, `mod.rs` has the WASAPI thread, `devices.rs` finds the devices, `shape.rs` has boost, balance and channels, `watchdog.rs` notices a device that stands still although every call succeeds. |
| `src/core/` | The core behind a trait: `real.rs` loads the DLL, `demo.rs` simulates it, `ffi.rs` mirrors the header. `link.rs` keeps commands until the core is there and decides which film a state is about. |
| `src/parts.rs` | Who brings NVIDIA's libraries: the kit, or a stand-in for tests and scripts. |
| `src/export.rs` | Starts `koma_export.exe`, reads what it says, stops it. |
| `src/subtitles.rs`, `src/contact.rs`, `src/lengths.rs` | Reading subtitle files, the sheet of scenes, how long films are. |
| `src/dialog.rs`, `src/folder.rs`, `src/place.rs`, `src/settings.rs` | File dialogs, file order, files and addresses, what is remembered. |
| `src/disk.rs`, `src/elsewhere.rs` | Every question about films goes through the first one, because Windows signs in on another computer when somebody asks about a file there. The second one knows which paths lead there. |
| `src/shot/`, `src/rehearse.rs`, `src/capture.rs`, `src/hidden.rs` | `--ui-shot`, `--script`, pictures of windows, and the desktop that nobody sees. |

In `src/ui/`:

| File | Contents |
|---|---|
| `actions.rs`, `keys.rs`, `commands.rs` | The one table of everything the viewer can do, its keys in both layouts, and doing it. |
| `choices.rs`, `pages.rs` | The one table of settings, and the settings window made from it. |
| `menu.rs` | The menus as data, made from the state. |
| `events.rs` | What goes into the interface, and what it asks for. |
| `mod.rs`, `films.rs`, `playback.rs`, `look.rs`, `tracks.rs` | The state, opening films and what follows them, moving through one, the view of the picture, sound and subtitle tracks. |
| `ending.rs` | What comes after the last film. It is the only place that knows of an action of Windows, and every sign of the viewer takes it away there. |
| `playlist/`, `panel.rs` | The list as a model, with `mixed.rs` for the way through it in no order, and the list on screen. |
| `messages.rs`, `typing.rs`, `sheet.rs`, `export.rs`, `colors.rs`, `info.rs`, `parts.rs` | Toasts and questions, going to a time, and what opens over the picture. |
| `lack.rs`, `refusals.rs` | A PC on which nothing can be played, and one that does not offer 補間, 超解像 or DLSS 5. |
| `layout.rs`, `pointer.rs`, `view/`, `scene.rs`, `words.rs` | Places, used for drawing and for the mouse alike, layers made from the state, and texts. |
| `rehearsal.rs`, `shots.rs`, `tests/` | The interface with the simulated core, for tests and pictures. |

Settings are plain text in `%APPDATA%\<name>\settings.txt`, one line each. Beside it are the last list as
`playlist.m3u8` and a log, `<name>.log`. What can be made or loaded again is in `%LOCALAPPDATA%\<name>`: NVIDIA's libraries, and in
`gpu-code` what the driver has made of our code for the card. The empty `settings.txt.lock` lets several windows save one after the other.

## Good to know

- Every input goes through `Ui::handle`, which returns effects. Nothing in `src/ui/` touches a window, the
  core, or a clock, so a behaviour is tested by sending events to it. `src/ui/tests/` does that against the
  demo core.
- A new action is one line in `ui/actions.rs` and an arm in `ui/commands.rs`. Keys, menu texts, the page of keys and
  `--actions` follow. A new setting is one line in `ui/choices.rs`.
- While a menu is open, Windows runs the thread. A timer keeps `App::work` going, so nobody may hold the `App` then.
- A layer is drawn again only when its operations differ from the last ones. When nothing is visible, the
  overlay takes its root away, so that Windows can send the video straight to the monitor.
- The sound sink stays silent after `configure` until the core calls `set_paused(0)`. Only real sound is
  written to the device, never filler silence, so a gap cannot shift the clock.
- The interface follows snapshots of the core, not its event bits: an event can arrive after the next film was
  opened. `CoreLink::look` drops every state that is not about the film opened last.
- The export starts outside the job of the program that started KOMA, where that is allowed, and is never waited
  for. Closing the window leaves it running.
