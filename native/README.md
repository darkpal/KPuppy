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
TV page by page until the report relay is deployed). There is no KinoPub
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
  assets/fonts/               Roboto Regular and Medium (Apache License 2.0)
  webos/                      appinfo.json template and icons
  scripts/
    build-webos.sh            ARM build, ELF check, IPK and Homebrew manifest
    fetch-webos-sysroot.sh    downloads the webOS sysroot (checksum pinned)
    check-elf.py              verifies the binary can load on the TV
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
`native/dist/com.kpuppy.native.manifest.json`.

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

## Installing on the TV

Until the app is in the Homebrew feed (stage 6 of the specification), install
the IPK from the GitHub pre-release (`native-v<version>`) with the webOS CLI,
the same way the web app's `npm run deploy` does:

```bash
ares-install --device <tv> com.kpuppy.native_<version>_arm.ipk
ares-launch --device <tv> com.kpuppy.native
```

webOS Dev Manager can install the same file.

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

No other dependencies; nothing is compiled from C.
