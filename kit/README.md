# koma_kit

The part of the player that talks to Windows and to other programs. It has no interface: no text for the viewer, and no
window that is seen. The shell depends on it as `koma_kit = { path = "../kit" }`.
[`../docs/CONTRACT.md`](../docs/CONTRACT.md), section 5, lists every signature.

The name of the player stands at the top of [`src/lib.rs`](src/lib.rs) and nowhere else. Everything that Windows or a
viewer sees of it comes from there.

| Module | What it does |
|---|---|
| `playlist` | Reads the playlists of all usual players, and writes four kinds. |
| `single` | One window for all files: later programs hand their arguments to the first one. |
| `media_controls` | Media keys and Windows' own media controls, also while another window has the focus. |
| `association` | Offers the player under "Open with", and takes that back. |
| `power` | Sleep, hibernate, shut down, sign out, lock, monitor off. |
| `clipboard` | Files and addresses out of the clipboard, text and pictures into it. |
| `recycle` | Moves a film into the recycle bin, and never deletes it for good. |
| `web_video` | Finds the film on the page of a video site, through `yt-dlp.exe`. |
| `parts` | Fetches NVIDIA's libraries from NVIDIA's own servers, checks them, and removes them. |

`files`, `places`, `text` and `com` are private helpers: replacing a file in one step, telling files from addresses,
guessing the encoding of a list, and COM for the length of a call.

## What the shell has to know

- **On a worker thread:** `playlist::read` and `write`, `clipboard::read` and `copy_png`, `recycle`,
  `web_video::resolve`, `parts::fetch` and `remove`, and `power::perform`. Sleeping returns only when the PC is awake
  again.
- **Callbacks:** `single::listen` calls back on its own thread, `media_controls` on threads of Windows. Neither may wait
  for the window thread.
- **One window:** call `listen` first and `tell` only when it returns `None`. When `tell` returns `false`, the arguments
  still belong to the caller. The example at the top of [`src/single.rs`](src/single.rs) shows the whole exchange. Names
  of files have to be complete before they are told, because the listener has another current folder. A window that
  closes drops its `Listener` first and then deals with everything it has heard.
- **Streams that look like lists:** an `.m3u8` file can be an HLS stream. `playlist::read` then returns one entry, the
  file itself.
- **Clipboard:** the window that is passed as the owner has to handle its messages while something is copied. Otherwise
  the next copy waits five seconds for it.

## NVIDIA's libraries

`parts` never asks the viewer anything. Before `fetch`, the shell shows all of `TERMS` with their addresses and gets the
agreement to them. `missing_bytes` says how much it will be: 622 MB for somebody who has nothing yet.

- **While it works:** `tell` runs on the thread that called `fetch`, up to ten times a second, and must not wait for the
  window. The numbers begin with what an earlier try has left. They go back when some of that is damaged, and stand
  still for a moment at the end, while the last library is unpacked.
- **Ending it:** set `stop`, and `fetch` returns an error within a second. Look at your own `stop` before you call that
  a failure. What has arrived stays, and the next call goes on from there.
- **Failures:** the text is for the log. For the viewer it is enough that a new try loses nothing. A broken connection
  is taken up again without a word. A server that says nothing is given up after a minute and a half, a PC without a
  network after 15 seconds.
- **Using them:** let the core load the libraries only after `Ok`. `are_there` compares names and sizes and is quick
  enough for every start. `fetch` also compares the contents, which takes a second when everything is there. So it
  repairs as well.
- **Removing them:** Windows does not delete a library that is loaded. `remove` then takes the others and returns an
  error. Call it when the core has let go of them, or once more at the next start.
- **Room:** 825 MB on the disk, and 1.4 GB while they arrive. `fetch` looks for that before it asks any server.
- **Two programs:** the second one waits and tells how far the first one is.

[`src/parts/table.rs`](src/parts/table.rs) says where each library lies in NVIDIA's archives. After a change in
`tools/fetch.py`, `python kit/tools/parts_table.py` makes it anew. A test fails when the two do not agree.

## Test

```
cargo test
cargo test -- --include-ignored      # also the three tests below, of which one fetches 622 MB
cargo clippy --all-targets -- -D warnings
```

On a PC that has never built this crate, the crates it needs come first. Set `CARGO_NET_OFFLINE=false` for one
`cargo fetch`, because `.cargo/config.toml` keeps cargo from the network otherwise.

With a filter, `cargo test` does not build the programs in `examples/`, which some tests start. Run
`cargo build --examples` before.

Nothing in the tests touches what belongs to the person at the PC:

| What | Where the tests do it |
|---|---|
| Registry | In a hive in a temporary file. `tests/open_with.rs` makes its own process see that hive, and asks Windows what it offers. |
| Clipboard | In a window station of its own, which has its own clipboard. A hidden desktop would share that of the owner. |
| Recycle bin | With scratch files, which are taken out again, and only while the bin is empty enough that Windows does not delete something to make room. |
| Windows that Windows opens | In a process on a hidden desktop. The test fails when one of them is visible. |
| Power | Only `possible` is called. |
| Network | Only a small web server inside of the tests. `examples/yt_dlp.rs` stands in for `yt-dlp.exe`. |

Three tests are ignored by default:

- `windows_shows_what_plays_and_brings_the_keys` appears among the media controls of Windows for two seconds. Run it
  when nobody is at the PC, for example through `tools/when_idle.py`.
- `the_real_program_understands_the_questions` needs `yt-dlp.exe` in `PATH`. It works offline.
- `the_real_libraries_arrive_also_in_two_halves` fetches the 622 MB from NVIDIA into a temporary folder and compares
  them with `../dist/nvidia`. Run it when the table or the transport has changed.

## Good to know

- **Recycle bin:** Windows deletes a file that is larger than the bin for good, and reports success. Its only warning is
  a question with a "yes" that does the same. `recycle` therefore gives the file a second name while Windows works, and
  makes that the first one again when the file did not arrive in the bin. A crash in between leaves
  `<name>-<process>-1.keep` beside the film. A disk that knows no second names, such as one with exFAT, offers no such
  safety, and `recycle` refuses there.
- **Rights:** a player that runs as administrator and a usual one do not hear each other. The name of the pipe contains
  the user, the session and the level of rights, and both ends check them.
- **Which PCs:** Windows 10 2004 or newer, and a processor with AVX2. `.cargo/config.toml` is only for the tests of this
  crate. The program is built with that of the shell or with `tools/build.py`.
- **Old lists:** text that is neither UTF-8 nor UTF-16 is read as Shift-JIS, on every PC.
- **Site programs:** `web_video` ignores the settings file of `yt-dlp`, because that is made for downloading. It asks
  for at most 4K, and for SDR when the same picture exists in both.
