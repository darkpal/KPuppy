# KPuppy Native

Native (non-browser) KPuppy client for LG webOS TVs, developed next to the web
app in this repository and installed side by side with it as
`com.kpuppy.native`. The specification is in [`SPEC.md`](SPEC.md) (in
Russian); progress reports for the owner are in [`STATUS.md`](STATUS.md).

Status: **stage 1** — the interface engine. The app opens on the home
screen of the web app: the side menu, the rows of posters with the fixed
focus slot, and a category grid for each section of the menu (movies,
series, concerts, 3D, documentaries, TV shows), drawn by its own frame loop
with OpenGL ES 2. The cards carry what the web cards carry (quality, year,
episode, three ratings, two-line title). The data is test data: real
public-domain posters with made-up ratings (`testdata/`). A frame counter is
drawn over the screens; the diagnostics screen (Up Up Down Down Left Right
Left Right) has the journal, "Send report", the counter switch and stage 0's
probe of remote codes and platform facts. Test builds add a control channel
for scenario tests on the TV. On the owner's TV the rows and grids scroll
without dropped frames, with about 2 ms of work in each 16.7 ms frame (the
measurements are in `STATUS.md`). There is no KinoPub functionality yet: that
is stage 2.

The web app in the repository root is unaffected by anything in `native/`.

## Layout

```text
native/
  Cargo.toml, Cargo.lock      Rust package (pinned toolchain in rust-toolchain.toml)
  src/
    main.rs                   start-up, window and GL context, main loop
    sdl.rs                    SDL2 bindings loaded at run time (dlopen)
    gfx.rs, atlas.rs          GLES 2 batch renderer and glyph atlas packer
    text.rs, fonts.rs         fontdue text rendering with a layout cache
    icons.rs                  menu icons and rating logos from SVG paths
    images.rs                 posters: worker threads, JPEG, scaling, texture budget
    browse.rs                 menu, rows and grids: layout and navigation
    browse_ui.rs              drawing of the menu, rows, grids, cards, frame counter
    catalog.rs                stage 1 test data (testdata/catalog.tsv)
    anim.rs                   ease-out scrolling
    app.rs, input.rs          state, screen stack, remote keys, exit rules
    journal.rs                journal on disk, data cleaning, crash records
    report.rs                 the report (JSON for the relay, pages for the TV)
    stats.rs                  frame timing
    probe.rs                  platform facts (CPU, memory, storage, libraries)
    ui.rs                     probe, diagnostics and report screens
    compat.rs                 getauxval for the glibc 2.12 sysroot
    control.rs                control channel (test builds only)
  build.rs                    package version (x.y.z, test builds x.y.z+9000)
  assets/fonts/               Roboto Regular, Medium and Bold (Apache License 2.0)
  testdata/                   test posters (public domain) and their titles
  webos/                      appinfo.json template and icons
  scripts/
    build-webos.sh            ARM build, ELF check, IPK and Homebrew manifest
    fetch-webos-sysroot.sh    downloads the webOS sysroot (checksum pinned)
    check-elf.py              verifies the binary can load on the TV
  scenarios/                  scenario tests over the control channel
  report-relay/               the report relay (one function, own README)
```

## Running on a computer

Needs Rust (rustup installs the pinned toolchain) and SDL2 with OpenGL ES
(Debian/Ubuntu: `libsdl2-2.0-0` and Mesa).

```bash
cd native
cargo test
cargo run --release -- --windowed            # 1280×720 window
cargo run --release -- --size 1920x1080      # TV-sized window
```

On a keyboard, the arrows move the focus, Enter stands in for OK, Escape
for Back and F1–F4 for the colour buttons; the mouse stands in for the Magic
Remote's pointer (hover, click, wheel). `--frames N` exits after N frames. For testing crash records,
`KPUPPY_TEST_CRASH=panic` or `=segv` crashes the app after
`KPUPPY_TEST_CRASH_FRAME` frames (default 60); the next run reports it.

## Diagnostics and reports

- **Journal.** Recent events (keys, screens, window and app events, slow
  frames, start-up facts, errors) in a ring of 400 entries, also appended
  line by line to `journal.log` in the app's data folder: the SDL pref path,
  else `$HOME/.kpuppy-native`, else `data/` next to the executable, else
  `/tmp`. At start the previous run's file becomes `journal.prev.log`.
- **Cleaning.** Every line is cleaned when it is written (`journal::sanitize`):
  URLs keep only scheme and host; e-mail addresses, values of sensitive keys
  (tokens, codes, account names, titles, searches, ids), bearer tokens and
  long opaque strings become `<redacted>`. Typed text is never recorded.
  The rules are covered by tests.
- **Crashes.** A `session` marker says whether the last run exited
  cleanly. A Rust panic writes its location and message to the journal
  before the process aborts; SIGSEGV, SIGBUS, SIGILL, SIGFPE and SIGABRT
  write `fatal signal N` (async-signal-safe) and then go to the previous
  handler. The next run shows the cause on screen and in the report.
- **Diagnostics screen.** Opened from anywhere with
  Up Up Down Down Left Right Left Right: frame rate and time, the app's
  work per frame, slow frames, texture memory, posters (textures, decoding and upload times), device, app
  version, journal place, previous run, the journal itself, and three
  buttons: "Send report", the frame counter switch and "Remote and system"
  (stage 0's probe screen: remote codes, pointer, platform facts).
- **Frame counter.** Drawn over the menu, rows and grids (on by default in
  stage 1): frames per second against the measured presentation rate, the
  average and worst frame time, the app's work per frame, slow frames in
  the last 10 s and in total, the last 120 frame times as bars (red: a
  missed vsync) and the poster memory.
- **Frame timing.** With vsync the TV's driver holds the first GL call on a
  frame buffer until the display has freed one. The loop makes that call
  (the clear) right after the swap, so every frame ends in step with the
  display: the next frame reads input and the clock just after the display
  took the last one, animations are computed for times one refresh apart,
  and the time between frame ends is the time between frames on the screen.
  A frame counts as slow when that time exceeds 1.5 presentation intervals;
  when the app had that frame and the one before ready within half an
  interval, the slow frame is the TV's ("от ТВ" on the counter and the
  diagnostics screen, "held by the TV" in the journal).
  The "work" is the app's own time per frame (input, drawing, uploads),
  without the wait for the display. GPU time is not shown: the Mali driver
  lists `GL_EXT_disjoint_timer_query`, but its time-elapsed queries report
  about 0 ms per frame, as a tiled GPU shades the pixels only after the
  swap.
- **Report.** Summary, remote keys, platform facts, this run's journal and
  the previous run's last lines, cleaned and capped at 60 KiB
  (`report.rs`). Shown on the TV page by page (Left/Right) and saved as
  `last-report.json`. Sending it to the relay comes once the relay is
  deployed ([`report-relay/`](report-relay/README.md)).

## Building for the TV

On Linux x86_64 (Ubuntu 24.04 is what is tested) with `gcc-arm-linux-gnueabi`,
`python3`, `readelf` (binutils) and Node.js:

```bash
sudo apt install gcc-arm-linux-gnueabi
cd native
./scripts/build-webos.sh
```

The result is `native/dist/com.kpuppy.native_<version>_arm.ipk` and
`native/dist/com.kpuppy.native.manifest.json`. `./scripts/build-webos.sh
--test` builds the test build instead (next section):
`native/dist/com.kpuppy.native_<major>.<minor>.<patch + 9000>_arm.ipk`, no
manifest.

How the build works:

- **Target.** `armv7-unknown-linux-gnueabi`: 32-bit ARMv7, soft-float ABI, the
  ABI of webOS userland. The code uses the FPU and NEON
  (`-C target-feature=-soft-float,+vfp3,+d32,+neon`; rustc calls these
  features unstable) while calls between functions keep the soft-float
  convention, so the binary links with the TV's libraries as before. The
  owner's TV reports NEON and VFPv4; the change cut start-up from 0.93 to
  0.42 s.
- **Tests as ARM code.** `cargo test --target armv7-unknown-linux-gnueabi`
  with the same flags runs under `qemu-arm -L /usr/arm-linux-gnueabi`
  (Ubuntu's ARM libc). The webOS sysroot's own dynamic loader crashes under
  qemu-user before `main`, with this and with earlier builds alike; on the
  TV the system's loader is used.
- **Sysroot.** The headers and libraries of the TV base system come from the
  community SDK [`openlgtv/buildroot-nc4`](https://github.com/openlgtv/buildroot-nc4)
  (release `2026.11-webos`). `fetch-webos-sysroot.sh` downloads it, checks its
  SHA-256 and unpacks only the sysroot; no program from the SDK is run.
- **Compiler and linker.** The distribution's `arm-linux-gnueabi-gcc` links
  against that sysroot. `-B`/`-L` flags make it use the sysroot's glibc 2.12
  instead of its own newer glibc, so the binary needs nothing newer than
  `GLIBC_2.9` and runs on every webOS version.
- **getauxval.** Rust's std needs glibc 2.17 and calls `getauxval` (2.16+);
  `src/compat.rs` supplies it by reading `/proc/self/auxv`. It is not exported
  from the executable, so the TV's own libraries keep their libc's version.
- **Check.** `check-elf.py` fails the build unless the binary is ARM EABI5
  soft-float with `/lib/ld-linux.so.3`, needs only base-system libraries that
  the sysroot has, needs no glibc newer than 2.12 and no libgcc newer than
  GCC 7 (webOS 5/6 ship GCC 8 runtimes), and does not export `getauxval`.
- **Package.** `ares-package` from `@webos-tools/cli` (pinned) builds the IPK.
- **Release or test.** The script fails if a release binary contains the
  control channel or a test binary lacks it (it looks for the channel's
  marker string in the executable).

## Installing on the TV

Until the app is in the Homebrew feed (stage 6 of the specification), install
the IPK from the GitHub pre-release (`native-v<version>`) with the webOS CLI,
the same way the web app's `npm run deploy` does:

```bash
ares-install --device <tv> com.kpuppy.native_<version>_arm.ipk
ares-launch --device <tv> com.kpuppy.native
```

webOS Dev Manager can install the same file. On the owner's TV with
Homebrew Channel's SSH server `ares-install` fails right after the upload;
`scenarios/install-on-tv.sh` installs over root SSH instead (see "Access to
the TV"). The test build has the same app id, so installing it replaces the
release build and the other way round; the launcher shows it as
"KPuppy Native TEST".

## Pre-releases

`.github/workflows/native-prerelease.yml` publishes a pre-release when a
tag `native-v<version>` that matches the version in `Cargo.toml` is pushed.
The agent pushes it once the owner approves the stage (the owner decided so
on 21 December); the owner can push it too:

```bash
git fetch origin
git tag native-v<version> origin/main
git push origin native-v<version>
```

It runs the same tests and builds as `native.yml` with read-only rights;
a second job, the only one allowed to write, attaches the release IPK, the
test IPK, the Homebrew Channel manifest and `SHA256SUMS` to a GitHub
pre-release with their checksums in the description. Pre-releases are never
marked as the latest release, so the web app's "latest release" link and its
Homebrew feed are unaffected. A tag that does not match `Cargo.toml` fails
the run, and an existing release is never overwritten: to publish again,
delete that release and tag or raise the version. Full releases and the
Homebrew feed entry are stage 6.

## Test builds and the control channel

native/SPEC.md (section 9) asks for a service channel through which an agent
drives the app on the TV and reads results back, so that scenario tests run
without the owner. It is in `src/control.rs`, behind the Cargo feature
`test-channel`:

- **Only in test builds.** The module is compiled only with the feature
  (`#[cfg]`, not a setting), and `build-webos.sh` checks that release
  binaries do not contain it.
- **Marked.** A yellow strip across the top of every screen says
  "ТЕСТОВАЯ СБОРКА", the version ends in `-test` (`0.2.0-test`), the
  package version adds 9000 to the patch number (`0.2.9000`; webOS accepts
  only three numbers) and the launcher title ends in TEST.
- **Pairing.** The app picks a random six-digit code at start, shows it in
  the strip and writes it to `control-code` (mode 0600) in its data folder,
  where a scripted test can read it over SSH. Every command except `PING`
  needs `PAIR <code>` first, on each connection. Five wrong codes lock the
  channel until the app restarts. The code never goes into the journal or
  reports; pairing, disconnects and the lock do.
- **Local network only.** TCP port 5787; connections from addresses other
  than loopback, private (10/8, 172.16/12, 192.168/16), link-local and IPv6
  unique-local ones are closed without an answer. One connection at a time.
- **Nothing beyond the list.** One text command per line, one JSON object
  per line back:

| Command | Answer |
| --- | --- |
| `PING` | `{"ok":true}` (works before pairing) |
| `PAIR <code>` | pairs this connection |
| `INFO` | app, version, package version, build, device, data folder, drawable size, refresh rate |
| `PRESS <button>` | acts like a remote key: `Up Down Left Right Ok Back Exit Red Green Yellow Blue` |
| `SCREEN probe\|diagnostics\|report` | opens that screen (`report` builds a new report) |
| `SNAPSHOT` | the next frame as PNG in base64, read from the GL back buffer |
| `STATS` | frame rate, average and worst frame time, slow frames, memory (RSS and peak), texture memory |
| `TREE` | the screen stack, the visible elements and the focus |
| `PLAYER` | the player state (`null` until stage 3) |

  Synthetic presses are journalled as `ctrl press <button>` and not counted
  as remote keys, so the key table still shows only what the real remote
  sent. A synthetic OK never triggers the hold-to-exit; two Backs on the
  probe screen do close the app, as from the remote.

To run a test build on a computer:

```bash
cargo run --release --features test-channel -- --windowed
```

## Scenario tests

`scenarios/` holds Python 3 (standard library only) scripts that talk to the
control channel: `kpuppy_control.py` (client), `tv.py` (the TV commands
below, limited in code to what section 9 of the specification allows) and
two scenarios.

`browse.py` (stage 1) scrolls what the owner will scroll and checks every
phase for frames slower than 1.5 presentation intervals. A slow frame the
TV held, where the app had that frame and the one before ready within half
an interval and the display gave the buffer back late, is reported apart
and does not fail a phase (`smoke.py` counts the same way):

1. waits for the home screen, the measured presentation rate and the first
   screen of posters;
2. walks the second row to its last card and back, one card every 0.15 s,
   checking that the focused card sits in the fixed slot and the first card
   at the row's edge; then the same with a "held" key (0.05 s apart);
3. goes down every row and back up, checking that rows keep their column;
4. opens the movies grid, goes 30 rows down and back, then "holds" Down
   and Right;
5. opens the menu with Left from the first column and the series grid
   with OK;
6. checks the poster textures stay within their budget and, once the
   budget is full, that scrolling the grid again takes no more memory.

`smoke.py` checks the screens behind the diagnostics combination:

1. pairs, checks it is a test build, reads the player state, and waits until
   the app has measured how often frames are presented;
2. opens diagnostics, the probe screen and the home screen by name;
3. opens diagnostics with the key combination, opens the report, turns its
   pages, goes back with Back, taking a snapshot of each screen;
4. opens and closes diagnostics ten times with keys and checks that no frame
   was slower than 1.5 presentation intervals and memory grew by at most
   1 MiB;
5. checks it ends on the home screen and that Back (to the menu) and Back
   twice there close the app.

```bash
# against a desktop test build (code file in the SDL pref path); software
# rendering misses frames, so the limit is lifted there
python3 scenarios/browse.py --code-file ~/.local/share/KPuppy/native/control-code \
    --max-slow-frames 1000

# against the TV, reading the code over root SSH
python3 scenarios/browse.py --host <tv address> --tv-ssh root@<tv address> \
    --tv-key native/.tv-access/id_ed25519 \
    --code-path /media/developer/apps/usr/palm/applications/com.kpuppy.native/control-code \
    --out scenario-out
```

Both print each check, write snapshots and `summary.json` to `--out`, and
exit with 0 when every check passed. `--max-slow-frames` changes the limit
of slow frames (per phase in `browse.py`); `smoke.py --keep-running` skips
closing the app.

## Access to the TV

Verified on the owner's TV, an LG OLED55GX3LA with webOS 5.4.1, rooted with
Homebrew Channel, with the owner's consent to these commands (native/SPEC.md,
section 9). They run on a computer in the same network: here the Linux VM of
the Claude desktop app on the owner's Mac, with an SSH key made for this
purpose (kept in `native/.tv-access/`, ignored by git) whose public half is
in the TV's `/home/root/.ssh/authorized_keys`.

| Purpose | Command | On the TV |
| --- | --- | --- |
| install | `TV=<address> KEY=<key> scenarios/install-on-tv.sh <ipk>`: `scp` to `/media/developer/temp`, `luna-send-pub … appInstallService/dev/install`, delete the copy | works |
| install with ares | `ares-install <ipk>` | fails: "Unable to exec" right after the upload |
| start / stop | `luna-send -n 1 luna://com.webos.applicationManager/launch '{"id":"com.kpuppy.native"}' </dev/null`, the same with `closeByAppId` | works |
| remove | `luna-send -n 1 luna://com.webos.appInstallService/dev/remove '{"id":"com.kpuppy.native"}' </dev/null` | not tried yet |
| pairing code, journal, report (read) | `ssh root@<tv> cat <app folder>/{control-code,journal.log,journal.prev.log,session,last-report.json}` | works |
| memory and load (read) | `ssh root@<tv> cat /proc/meminfo`, `ssh root@<tv> cat /proc/loadavg` | works |
| screen contents | `SNAPSHOT` over the control channel (port 5787) | works; one frame takes about 250 ms |

`scenarios/tv.py` wraps exactly these. Things learned on the way:

- In a non-interactive SSH session `luna-send` exits without a reply unless
  its stdin is `/dev/null`.
- The app runs in a jail as an unprivileged user (uid 6551) and its data
  folder is its own install folder,
  `/media/developer/apps/usr/palm/applications/com.kpuppy.native/` (the SDL
  pref path and `$HOME` both point there). The journal survived reinstalling
  the same version.
- Homebrew Channel's SSH server kept accepting passwords after a key was
  added and the TV restarted.
- Nothing else runs on the TV: no system files or settings, no other apps or
  their data, no reboots, no packages or services, nothing about root access
  or the firmware.

## What the TV showed

Facts the probe and the scenarios found on the OLED55GX3LA (webOS 5.4.1):

- **System.** Kernel 4.4 aarch64 with a 32-bit userland (glibc 2.28),
  4 × Cortex-A55 (NEON and VFPv4 in AT_HWCAP; the kernel does not set the
  VFPD32 bit, which NEON implies), 2.6 GB RAM, about 0.7–0.8 GB available.
  SDL 2.0.10 with the Wayland driver and LG's extensions, Mali-G51 with
  OpenGL ES 3.2, a 1920×1080 GUI plane on a 3840×2160 panel.
- **Key events.** LG's SDL adds an `inputSource` field to
  `SDL_KeyboardEvent` (also in the sysroot's `SDL_events.h`), so key data
  sits 4 bytes later than upstream; `sdl.rs` reads that layout when the
  library has LG's extensions. Magic Remote keys arrive with
  `inputSource` 2.
- **Remote (MR20GA).** Colours 486–489, digits 30–39, CH+ 480, CH− 481,
  arrows 79–82, Back 482, Play 450 (not in `SDL_webOS.h`), Pause 72. The
  wheel arrives as a mouse click while the pointer is shown and as Return
  (40) once it has hidden; moving the remote sends 484 (pointer shown); no
  485 was seen when it hid. Home, settings, volume and the app buttons stay
  with the system: the app only loses focus.
- **Frame pacing.** webOS reports the panel's 120 Hz, frames are presented
  at 60 Hz; the app measures the rate and counts slow frames against it.
- **Times.** About 0.93 s to the first frame, of which about 0.67 s is font
  setup; laying out text is slow in the soft-float build (the first opening
  of diagnostics, 52 layouts and 208 glyphs, takes one 42–45 ms frame).

## Dependencies and why

- **SDL2, loaded at run time.** The TV has a system libSDL2 built by LG with
  webOS extensions (`SDL_webOS.h`): 2.0.10 on webOS 5 and 6. The sysroot's
  libSDL2 is only a link stub (no Wayland backend) and must not be shipped.
  `src/sdl.rs` opens the system library with `dlopen` and resolves only
  functions that exist in SDL 2.0.10; the webOS extensions are optional. A
  missing function therefore cannot stop the app from starting, which a
  normal link (resolved at load time) would. A libSDL2 placed in `lib/` next
  to the executable would win, should bundling become necessary.
- **OpenGL ES 2.0 through [`glow`](https://crates.io/crates/glow).** Thin
  bindings with run-time function loading and no build-time GL dependency.
  GL strings are read with raw `glGetString` first, because glow aborts on
  an unexpected driver string.
- **Own batch renderer, not a vector library.** The interface is
  rectangles, rounded rectangles, text, icons and posters. `gfx.rs` draws
  them all with one shader: rounded corners and the focus shadow come from
  a signed distance in the fragment shader, glyphs and icons share one
  atlas, and quads are batched until the texture changes, so a screen of
  cards costs about one draw call per poster plus one for all the text.
  [`femtovg`](https://crates.io/crates/femtovg) (the stage 0 candidate)
  would tessellate paths and use the stencil buffer for every rounded
  shape; nothing here needs general paths at run time.
- **Text with [`fontdue`](https://crates.io/crates/fontdue).** Pure Rust, no
  C library to cross-compile; glyphs are rasterized once into an RGBA atlas
  and each line's layout and wrapping is cached, so a frame costs one lookup
  per string. Roboto is embedded in the binary; Bold stands in for the web
  app's weights 600 and 700.
- **Icons with [`kurbo`](https://crates.io/crates/kurbo) and
  [`ab_glyph_rasterizer`](https://crates.io/crates/ab_glyph_rasterizer).**
  The web app's Material icons and rating logos are SVG paths; kurbo parses
  them (arcs included) and the rasterizer turns them into antialiased
  coverage once per size, into the atlas. Both are small and pure Rust.
- **Posters with [`zune-jpeg`](https://crates.io/crates/zune-jpeg).** A pure
  Rust JPEG decoder with DCT scaling (decoding a large poster straight at a
  half, quarter or eighth of its size). Decoding, the cover crop and the
  Catmull-Rom scaling (`images.rs`) run on two worker threads at a lower
  priority; the render thread uploads at most four finished posters per
  frame and stops after 2 ms. Textures stay under 48 MB, the least recently
  drawn go first. The disk cache of scaled posters comes with the network
  in stage 2.
- **[`libc`](https://crates.io/crates/libc)** for `dlopen`, `uname` and the
  getauxval replacement.
- **[`miniz_oxide`](https://crates.io/crates/miniz_oxide)**, test builds
  only: compresses `SNAPSHOT` PNGs.

No other dependencies; nothing is compiled from C.

## Test data

`testdata/catalog.tsv` lists 44 films with their Russian and original titles
and years; `testdata/posters/` holds their posters, public domain in the
United States according to Wikimedia Commons (sources in
[`testdata/README.md`](testdata/README.md)), cropped to 2:3 and scaled to
270×405, about the size KinoPub serves. The rows and grids repeat them with
different ids, so every card has a texture of its own, as with KinoPub.
Quality, ratings and episode numbers are made up. The package carries the
posters next to the executable.
