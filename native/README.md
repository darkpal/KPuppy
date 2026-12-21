# KPuppy Native

Native (non-browser) KPuppy client for LG webOS TVs, developed next to the web
app in this repository and installed side by side with it as
`com.kpuppy.native`. The specification is in [`SPEC.md`](SPEC.md) (in
Russian); progress reports for the owner are in [`STATUS.md`](STATUS.md).

Status: **stage 0** — a probe app that proves a Rust + SDL2 + OpenGL ES 2
program runs on the TV. It draws coloured rectangles and text, shows the codes
of every remote key pressed, the Magic Remote pointer position, frame timing
and platform facts, and exits on Back (pressed twice) or when OK is held for
three seconds. It already has the diagnostics required from the first stage:
a crash-proof journal, the diagnostics screen and "Send report" (shown on the
TV page by page until the report relay is deployed). Test builds add a
control channel for scenario tests on the TV. There is no KinoPub
functionality yet.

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
    app.rs, input.rs          state, screen stack, remote keys, exit rules
    journal.rs                journal on disk, data cleaning, crash records
    report.rs                 the report (JSON for the relay, pages for the TV)
    stats.rs                  frame timing
    probe.rs                  platform facts (CPU, memory, storage, libraries)
    ui.rs                     probe, diagnostics and report screens
    compat.rs                 getauxval for the glibc 2.12 sysroot
    control.rs                control channel (test builds only)
  build.rs                    package version (x.y.z, test builds x.y.z+9000)
  assets/fonts/               Roboto Regular and Medium (Apache License 2.0)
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

On a keyboard, Escape stands in for Back, F1–F4 for the colour buttons and
Enter for OK. `--frames N` exits after N frames. For testing crash records,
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
  Up Up Down Down Left Right Left Right: frame rate and time, slow frames,
  texture memory, device, app version, journal place, previous run, the
  journal itself, and the "Send report" button.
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
  ABI of webOS userland. Stage 0 uses Rust's default code generation for this
  target, which uses no FPU or NEON instructions, so it runs on any ARMv7 TV.
  Whether to enable VFP/NEON (the same ABI, much faster floating point) is
  decided in stage 1 from the CPU features the stage 0 screen reports.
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

`.github/workflows/native-prerelease.yml` publishes a pre-release when the
owner pushes a tag `native-v<version>` that matches the version in
`Cargo.toml`:

```bash
git fetch origin
git tag native-v0.1.0 origin/native/stage-0   # or a commit on main
git push origin native-v0.1.0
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
  "ТЕСТОВАЯ СБОРКА", the version is `0.1.0-test`, the package version is
  `0.1.9000` (webOS accepts only three numbers, so test builds add 9000 to
  the patch number) and the launcher title ends in TEST.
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
`smoke.py`, the stage 0 scenario:

1. pairs, checks it is a test build, reads the player state, and waits until
   the app has measured how often frames are presented;
2. opens diagnostics and the probe screen by name;
3. opens diagnostics with the key combination, opens the report, turns its
   pages, goes back with Back, taking a snapshot of each screen;
4. opens and closes diagnostics ten times with keys and checks that no frame
   was slower than 1.5 presentation intervals and memory grew by at most
   1 MiB;
5. checks it ends on the probe screen and that Back twice closes the app.

```bash
# against a desktop test build (code file in the SDL pref path)
python3 scenarios/smoke.py --code-file ~/.local/share/KPuppy/native/control-code

# against the TV, reading the code over root SSH
python3 scenarios/smoke.py --host <tv address> --tv-ssh root@<tv address> \
    --tv-key native/.tv-access/id_ed25519 \
    --code-path /media/developer/apps/usr/palm/applications/com.kpuppy.native/control-code \
    --out scenario-out
```

It prints each check, writes snapshots and `summary.json` to `--out`, and
exits with 0 when every check passed. `--max-slow-frames` and
`--max-rss-growth-kb` change the limits; `--keep-running` skips closing the
app.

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
  bindings with run-time function loading and no build-time GL dependency;
  [`femtovg`](https://crates.io/crates/femtovg), the stage 1 candidate for
  vector drawing, is built on it. GL strings are read with raw `glGetString`
  first, because glow aborts on an unexpected driver string.
- **Text with [`fontdue`](https://crates.io/crates/fontdue).** Pure Rust, no
  C library to cross-compile; glyphs are rasterized once into an RGBA atlas
  and each line's layout is cached, so a frame costs one lookup per string.
  Roboto is embedded in the binary. The final text and drawing stack is a
  stage 1 decision.
- **[`libc`](https://crates.io/crates/libc)** for `dlopen`, `uname` and the
  getauxval replacement.
- **[`miniz_oxide`](https://crates.io/crates/miniz_oxide)**, test builds
  only: compresses `SNAPSHOT` PNGs.

No other dependencies; nothing is compiled from C.
