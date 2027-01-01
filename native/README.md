# KPuppy Native

Native (non-browser) KPuppy client for LG webOS TVs, developed next to the web
app in this repository and installed side by side with it as
`com.kpuppy.native`. The specification is in [`SPEC.md`](SPEC.md) (in
Russian); progress reports for the owner are in [`STATUS.md`](STATUS.md).

Status: released to everybody since 0.6.0 (22 December 2026). What users get
is in [`CHANGELOG.md`](CHANGELOG.md). Since stage 4 a title's
card, its seasons and the player play KinoPub's streams through the TV's
media server. Stage 5 adds the side menu's other pages, as the web app has
them: search (words on an on-screen keyboard or the TV's own keyboard, with
its voice input; type and field filters; sorting; a search for an actor or
director from a card, which Back returns from), history (one feed by days,
with tabs for its series and its films), bookmarks (folders
made and deleted), collections, «I'm watching», settings (the device's
settings on KinoPub and the app's own: default quality, player, «Continue
watching», the menu kept open, language) and live TV.

Stage 2 brought KinoPub sign-in, home and catalogs. The app signs in
with KinoPub's device code (and a QR code of the sign-in page), then opens
on the web app's home screen: the side menu, the rows of posters (continue
watching, popular and fresh movies and series, new concerts, documentaries
and TV shows) and a grid for each section of the menu with the web app's
filters and sorting, all from KinoPub, paging as the focus nears the end.
The profile page shows the subscription and signs out. The interface is in
the TV's menu language (Russian, Ukrainian, English or German), or the one
chosen in the settings. Posters are
downloaded on worker threads and kept on disk; the last home screen is
shown at once on the next start. Stage 1's engine draws it all: on the
owner's TV the rows and grids scroll without dropped frames (measurements
in `STATUS.md`). The diagnostics screen (Up Up Down Down Left Right Left
Right) has the journal, "Send report", the frame counter switch and stage
0's probe; test builds add a control channel for scenario tests.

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
    icons.rs                  line icons and rating logos from SVG paths
    images.rs                 posters: download, disk cache, JPEG, scaling, texture budget
                              (JPEG and WebP by libjpeg-turbo and libwebp, csrc/jpeg.c)
    theme.rs                  colours, margins and radii of the interface
    motion.rs, anim.rs        springs: everything that moves, the one focus frame; scrolling
    look.rs                   parts of the interface: posters, frames, buttons, hints, facts
    scene.rs                  the picture of a frame: what lies over what and gives way to what
    stage.rs, light.rs        behind the pages: the light of a picture, the film's wide frame
    net.rs                    HTTPS client (rustls) and URL cleaning for the journal
    kinopub.rs                KinoPub requests and answers, as the web app uses them
    api.rs                    requests on worker threads, 5-minute answer cache
    session.rs                the KinoPub tokens on disk, refresh
    auth.rs                   sign-in with a device code, QR code
    feed.rs                   what the home rows and grids show, paging, filters
    browse.rs                 menu, tabs, rows, grids, filters, profile: layout and navigation
    browse_ui.rs              drawing of those screens, sign-in, clock, frame counter
    pages.rs, *_page.rs       the menu's other pages: watching, history, bookmarks,
                              collections, search, settings, live TV
    cardgrid.rs, covers.rs    grids of posters and of the bookmark folders
    names.rs                  the list of collections, in two columns
    lists.rs, keyboard.rs     lists that page in, the on-screen keyboard
    details.rs, store.rs      a title's details; places, voices and qualities remembered
    item.rs, item_ui.rs       a film's card, its full information
    people.rs                 photos of directors and actors: TMDB, Wikipedia, Wikidata
    spelling.rs               whether a Cyrillic and a Latin spelling are of one name
    faces.rs                  the face in a photo, which goes into the middle of its circle
    newest.rs                 whether there is a newer version, from the list Homebrew Channel reads
    seasons.rs                the episodes of a series, seasons as tabs
    player.rs, player_ui.rs   the player: state and keys; what stands over the video
    media.rs, luna.rs         playback through the TV's media server over the system bus
    acb.rs                    the picture before webOS 5: the TV's video plane, through libAcbAPI
    live.rs                   live channels whose playlists the TV cannot play as they are
    voice.rs                  speech recognition by the TV, in one press
    sysplayer.rs              handing a title to the TV's own player
    subtitles.rs, settings.rs subtitle files; the app's own settings
    i18n.rs, locale.rs        the four languages, the TV's menu language
    app.rs, input.rs          state, screen stack, remote keys, exit rules
    journal.rs, crash.rs      journal on disk, data cleaning, crash records; where a signal came
    report.rs                 the report: its parts, its number, its pages for the TV
    sentry.rs                 crashes, errors and reports on their way to the owner's Sentry project
    bus.rs                    one question to the TV's bus through luna-send-pub
    stats.rs                  frame timing
    probe.rs                  platform facts (CPU, memory, storage, libraries)
    ui.rs                     probe, diagnostics and report screens
    compat.rs                 getauxval for the glibc 2.12 sysroot
    control.rs                control channel (test builds only)
    fake.rs, showcase.rs      a made-up KinoPub, and one with titles and pictures from a folder
                              (test builds only)
    film.rs                   films of the interface, frame by frame (test builds only)
    video_probe.rs            ways to play video on the TV, tried out in stage 3 (test builds only)
  build.rs                    package version (x.y.z, test builds x.y.z+9000)
  assets/fonts/               Fira Sans and Fira Sans Condensed (SIL Open Font License),
                              cut down by scripts/cut-fonts.py
  assets/faces/               what the face finder has learnt (PICO, MIT licence)
  assets/tmdb/                TMDB's logo, which stands over its notice in the settings
  assets/i18n.tsv             the web app's strings (scripts/import-translations.py)
  assets/i18n-native.tsv      strings only the native app has
  testdata/                   test posters (public domain), drawn portraits and titles, for tests
                              and the fake server
  webos/                      appinfo.json template, icons, the entry of the Homebrew Channel feed
  scripts/
    build-webos.sh            ARM build, ELF check, IPK and Homebrew manifest
    fetch-webos-sysroot.sh    downloads the webOS sysroot (checksum pinned)
    check-elf.py              verifies the binary can load on the TV
    firmwares.py              whether the TVs' own libraries have what it needs, by webOS version
    import-translations.py    copies the web app's strings to assets/i18n.tsv
    cut-fonts.py              makes assets/fonts from the whole Fira Sans families
    licenses.py               the notices of the libraries inside, for the package
    release.py                version, notes and feed entry of a release (tests: test_release.py)
    film.sh                   records a film of the interface on a computer
  scenarios/                  scenario tests over the control channel, fake KinoPub server
  report-relay/               a relay for reports, never deployed: they go to Sentry (own README)
```

## Design

The rules the screens follow (the owner chose the direction on 21 December
2026; the decisions are in `STATUS.md`):

- **The picture first.** The film's frame fills the card; text stands on a
  shade at the bottom and takes about a fifth of the screen. Behind lists
  lies the light of a picture: a small blurred one made of it (`light.rs`),
  spread over the screen with a little noise against bands.
- **One focus frame.** Red around pictures, white around buttons. It flies
  from one target to the next and changes its size and colour on the way
  (`motion.rs`, `look::focus_card`, `look::focus_button`); the poster under
  it grows a little and leans where the focus came from.
- **Springs, not durations.** Everything moves by one of five springs
  (`FOCUS`, `SCROLL`, `LAYER`, `FADE`, `LIGHT`: response and damping). A new
  target keeps the speed a thing already has, so quick presses run together.
  `Motion::to(key, target, way)` gives the value of a named thing in this
  frame; a value not asked for in a frame is forgotten.
- **Nothing is cut.** A page goes while the next one comes: a poster grows
  into the film's frame and returns to its place, the three posters of a
  bookmark folder fly to their places in its grid and back (`covers::fly`), the
  title travels to the top, rows dissolve at the edges (`Painter::under`,
  `Painter::beside`), cards go to their new places when a list is sorted,
  and the page a film was started from stays until there is a picture.
  `scripts/film.sh` shows a change frame by frame.
- **Type.** Fira Sans, Regular for titles and text, Medium for what can be
  pressed; the condensed cut under posters; digits of one width where they
  change.
- **Units.** All numbers are in base units, 1920 × 1080 to the screen.

A frame is painted 1.4 to 2.1 times over at rest and 4.7 times at most, while
a card opens from the home screen (`overdraw`, `overdraw_max` in `STATS`).
Layers that something opaque covers, or that cannot be seen, are not drawn;
the few quads that fill the screen have short shader programs of their own;
and at most two lights fade over one another, however fast a row is run
through. While nothing on the screen changes, no more than ten frames a
second are drawn (25 in the player), until something does or a key is
pressed (`Gfx::same_frames`): nothing endless may move on a page at rest.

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
for Back, F1–F4 for the colour buttons and Page Down/Up for the channel
rocker's down and up arrows (CH−/CH+); the
mouse stands in for the Magic Remote's pointer (hover, click, wheel).
`--frames N` exits after N frames.

Without a KinoPub account, a test build talks to a fake server that answers
the app's requests from the test posters (`scenarios/fake_kinopub.py`; it
approves the sign-in code by itself and can simulate no network or a
session the server ended):

```bash
python3 scenarios/fake_kinopub.py --approve-after 3 &
KPUPPY_API_BASE=http://127.0.0.1:8765 \
    cargo run --release --features test-channel -- --windowed --size 1920x1080
```

`KPUPPY_API_BASE` is read only by test builds; release builds always talk
to KinoPub. For testing crash records,
`KPUPPY_TEST_CRASH=panic` or `=segv` crashes the app after
`KPUPPY_TEST_CRASH_FRAME` frames (default 60); the next run reports it.

## KinoPub and the data folder

The app keeps its files in its data folder (on the TV, the folder it is
installed in; on a computer, SDL's preference path):

| File | What | Who reads it |
| --- | --- | --- |
| `kinopub-session.json` | access and refresh tokens, mode 0600 | the app only: never read by tools, never in reports |
| `home.json` | the last home screen, mode 0600 | the next start, shown until fresh rows arrive |
| `posters/` | downloaded posters by a hash of their address, at most 150 MB (oldest go first) | the app |
| `playback.json` | places, voices and qualities chosen, by title; which countries' servers have given video; mode 0600 | the app |
| `searches.json` | recent searches, mode 0600 | the app |
| `people.json` | whose photo is where, for three months, mode 0600 | the app |
| `tmdb.txt` | one's own key for TMDB in place of the app's, put there by hand | the app only |
| `system-language` | the TV's menu language found last time | the next start |
| `settings.json` | the app's own settings: default quality, player, «Continue watching», the menu kept open, the language chosen, whether crashes are told of, whether newer versions are | the app |
| `device-registration` | how the device was registered with KinoPub | the app |
| `journal.log`, `journal.prev.log`, `session`, `last-report.json` | the journal (see below) | reports |
| `unsent-event` | a crash or an error until Sentry has taken it, mode 0600 | the next start |
| `film-played` | the version that has told that a film plays here, mode 0600 | the app, so that it tells it once |
| `newest.json` | the newest version, when it was looked up and when the viewer was told, mode 0600 | the app |
| `navigation.log` | test builds: focus moves for the navigation test, positions only | the agent, over SSH |
| `control-code` | test builds: the pairing code | scenario scripts, over SSH |

What the app sends: the requests of the web app (src/api/kinopub.ts) with
its client id, and the same device registration as the web app on that TV
(`Kinopub TV`, the web engine's Chrome build as hardware, `Web OS TV
(Kinopub TV)`, and its user agent), so KinoPub lists the native app like
the web app, without the app's name. For the photos of directors and actors
(`people.rs`) TMDB gets a title's number on IMDb when its card opens, so
that they are there by the time their row is seen. When the full information
is opened, the names of those not found by the number go to TMDB and to the
Russian Wikipedia, and the number to Wikidata. With a photo of Wikipedia's
in focus its author and licence
stand over the row. Faces are looked for on the TV itself (`faces.rs`): no
photo leaves it. Crashes, errors, reports and the word that a film plays go
to the owner's project in Sentry (`sentry.rs`; what is in them stands below). The journal records each request as
method, path with numbers replaced by `{id}`, parameter names without
values, status, time and size; never tokens, codes, account names, titles
or ids of what was watched.

Once a day (`newest.rs`) the app reads `homebrew/apps.json` of this
repository at raw.githubusercontent.com, the list that Homebrew Channel
reads: a version is told of once it can be had there. The request has the
name and the version of the app in its User-Agent and nothing of the TV or
of the account. It goes out 20 s after the start at the earliest, never while
something plays, and an hour after one that failed; a failure is seen in the
journal only. The version is read out of the address of the release's
manifest; the manifest itself is left alone, since GitHub's count of its
downloads says how many installed the version. Until the app is updated
there is a dot at the settings in the menu, a line in them that opens
Homebrew Channel (`luna://com.webos.applicationManager/launch`), and once a
day a message on the home screen. «Tell about new versions» in the settings
stops all of it, the request as well.

On a poor network (a TV in Russia, 23 December 2026: every tenth connection
hung in the TLS handshake for all of the 20 s an answer may take, the others
took a fifth of a second):

- A connection has 5 s to come about. One that does not is tried again, up
  to three times and not later than 8 s after the start: nothing of the
  request was sent yet, so nothing is done twice.
- Once a film's addresses are there it waits 1.5 s more for the device's
  settings and 3 s for the place on the server, then goes without: the TV
  keeps a place of its own.
- The addresses and the place are asked for a second time if no answer has
  come in 3 s, or if the first request was lost: over a new connection, and
  on a thread of its own, as the workers may all wait for what hangs. The
  first answer counts (`Twice` in `api.rs`). On 30 December 2026 two of the
  four requests of a card got no answer for 20 s, while the other two took a
  fifth of a second; that they went over kept connections which had died is
  likely and not proven. Nothing else is repeated so: some of KinoPub's GETs
  change things.
- That KinoPub has no stream is told on its own word only: an answer without
  addresses, or a 404. That viewer was told so for lack of an answer, with
  «Back» as the only button. If the addresses do not come, the page tells of
  the connection and has «Retry», which begins from the title. So does «Watch»
  after a start that was prepared ahead and failed.
- When a stream does not play or breaks off, the app goes its way itself
  before it tells anything: the playlist, its best level, the head of a piece
  (`live::walk`). Each answer has 6 s and, if none comes, 6 more over a new
  connection; the whole look is waited for 10 s. It does the same when a
  stream has not come in 4 s, and at once with a server that has given no film
  here yet: the media server may wait for ever for a server that is not there.
  The media server's own words are no guide: to an HTTP 403 webOS 11.2 says
  40403, to a 404 webOS 5.4 says 202 «Media Not Found», and both say 100
  «Playing error» to much else.
- A server that has given films here (half a minute of one will do) and is
  silent for once is asked once more, with new addresses, before any other; so
  is one whose connection hung. A line under the ring says so. On 26 December
  2026 a server got 4 s, did not answer, and played the same film half a
  minute later, once the viewer had pressed «Retry».
- Another voice or quality has an address of its own. If its stream does not
  come, what played before goes on at its place, the choice is not remembered,
  and a line over the film says so: that evening a film ended on the error
  page instead. Where it took a look to get a film going, the app goes the way
  of the new stream first, twice if need be, and the film plays on meanwhile.
- Quick taps on an arrow are one jump: the first goes at once, the media
  server and KinoPub hear of the last place 0.3 s after the last tap. They
  used to hear of each, 15 times in three seconds that evening.
- Subtitles that did not come for lack of a connection are asked for again,
  2 s later and four times in all.
- If the servers refuse, or the film had begun and everything is there, new
  addresses are asked for and it goes on at its place with the same quality
  and voice: once in two minutes by itself, and at every «Retry».
- The player takes classic hls, as the web app does, and stays with it. The
  other kinds that KinoPub gives a video in (hls4, hls2, a file) are not tried
  when a server refuses: the owner decided so on 24 December 2026.
- At the first refusal the app asks how the account stands (the owner's idea).
  Without an active subscription no server gives anything: the page says so,
  and none is looked for. An account may have five devices, its users say:
  with more of them the page tells how many there are.
- If that does not help at a film's start, the other servers of Kino.watch
  are tried, one after another (the owner's idea). The Netherlands, which a
  new device is set to as by the web app, may not work in Russia: two TVs
  with a Russian system language got 403 on 23 December 2026. The device is
  set to the next server, whose name stands under the ring, its addresses are
  asked for, and the stream is opened; the app looks at once whether anybody
  is there, and waits 4 s for each answer, twice, and 8 s in all. The change
  itself has 25 s: on a poor network it took 10.8. It may take a
  moment to come through: while the new addresses name the old place (`loc=nl`
  in KinoPub's), they are asked for again, three times 1.5 s apart. The first
  server that plays is kept, and a line on the screen says so. If the film was
  only missing (404), if no server gives it, or if the search ends in any
  other way, the device gets back the one it had, also when the player is
  closed in the middle. A film that broke off never moves the device. «Apply
  recommended settings» leaves the server alone.
- If nothing helps, the page tells what was found: the server refused, with
  its status; it does not answer; or the TV cannot play the stream. After all
  the servers it names a likely cause: a VPN or a way around blocking that
  does not cover the servers with the video, and the domains it comes from, to
  be added to the VPN's list.
- The journal has it in a line or two, and an error is told to Sentry once the
  look is back, 20 s later at most: «the stream's servers answer the app
  itself: playlist 200; level 200; a piece: 200» means that they refuse only
  the media server, «playlist 403 “403 Forbidden” from a.net → b.net (nginx,
  IPv4 after a redirect)» that they refuse this place on the net. Of the page
  that refuses, the first words are kept without numbers and names. If the
  server's name has IPv6 addresses, their number stands there too: the media
  server may take another than the app.
- When all of it is there and the TV never began to play it, the app reads the
  head of the stream once more and writes what it is made of (`live::inside`,
  the owner's wish of 1 January 2027): «inside the stream: HLS 3,
  avc1.640028,mp4a.40.2 1920x1080 23.976, H.264 (0x1b) 5526 packets + AC-3
  (0x81) 48 packets». That is the version of HLS, the codecs, the frame's size
  and rate as the playlist names them, and what the first megabyte holds; the
  media server may wait for a stream that the table names and that has 0
  packets. A fragmented MP4 reads «HLS 7, …, MAP 1, fragmented MP4: hvc1 +
  ec-3». The error waits for the line, 20 s at most. The bits a second are left
  out, and so is all else by which the film could be known.
- KinoPub's own server is blocked by providers in Russia: it takes the
  connection, and the TLS handshake gets no answer (`NetError::Cut`). Pages
  then say that instead of «no connection».
- A request with a body goes over a new connection if its host was last asked
  more than 15 s ago: the kept one may be forgotten on the way, and ureq never
  sends a body twice.

Logging out deletes the tokens, the saved home screen, the recent searches
and the list of photos. A refresh that
fails for lack of network keeps the session (the web app would sign out);
only a server that refuses the refresh ends it.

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
  write where they came (`crash.rs`, async-signal-safe): `fatal signal 11 in
  libGLESv2.so.2 at 0x1a2b from kpuppy-native at 0x3c4d touching 0x0`, and
  then go to the previous handler. The next run shows the cause on the
  diagnostics screen, puts it in the report and tells the owner.
- **Telling the owner.** With a DSN in the build (`KPUPPY_SENTRY_DSN`) the
  app sends the owner's Sentry project four things (`sentry.rs`), on a
  thread of its own:

  | What | When | What is in it |
  | --- | --- | --- |
  | A crash | at the next start, eight seconds after it; at once if the run was shorter than 15 s, since this one may end the same way; what keeps the app from starting, right then | the place, the last 60 lines of that run's journal |
  | An error the app goes on after: a stream that cannot be opened, the TV's player that does not start | at once, each kind once in a run, three at most | the error, the last 80 lines of the journal; where the TV does not play a stream, what the stream is made of is among them |
  | A report | only by hand: «Send a report» in the settings or on the diagnostics screen | the whole report as a file, under a number of six characters that the TV shows |
  | «A film plays» | once by each version, when a film or an episode has gone on for 30 s, by its own time; if it does not get through, the next run tries again | the TV's model, the versions of webOS and of the app, nothing else |

  With the first three go the versions of the app and of webOS, the firmware,
  the TV's model and the interface language. There is no account, no
  title, no search, no address and nothing that tells one TV from another of
  its model: the lines are cleaned when they are written and once more
  before they go. Sentry would note the country and the town of the address
  an event comes from; each event says that it comes from nowhere, and then
  it does not. All but the report stop with «Report how the app works» in
  the settings; a report goes only when somebody sends it. Without a network
  a crash waits in `unsent-event`. A build without a DSN sends nothing, has
  no switch, and shows the report page by page to be photographed.
- **Counting the TVs where films play.** The issue «A film plays» has one
  event from each TV and version; look at those of the environment
  `production`, the rest are checks. Its tags `model` and `webos` and its
  releases say which. A word that is missing says little: the switch may be
  off, or nobody has watched for half a minute yet.
- **Reading an address.** The program in the package has no symbols; the
  build puts them beside it, and a release has them among its files. Another
  build of the same commit will not do: the linker may lay it out differently.

  ```bash
  gunzip kpuppy-native_<version>_symbols.gz
  arm-linux-gnueabi-addr2line -Cfie kpuppy-native_<version>_symbols 0x3c4d
  ```
- **Diagnostics screen.** Opened from anywhere with
  Up Up Down Down Left Right Left Right: frame rate and time, the app's
  work per frame, slow frames, texture memory, posters (textures, decoding and upload times), device, app
  version, journal place, previous run, the journal itself, and three
  buttons: "Send report", the frame counter switch and "Remote and system"
  (stage 0's probe screen: remote codes, pointer, platform facts).
- **Frame counter.** Drawn over the menu, rows and grids (on from the start
  in a test build, off in an ordinary one): frames per second against the measured presentation rate, the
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
  (`report.rs`). From the settings it is sent and its number shows; on the
  diagnostics screen it can be read page by page too (Left/Right). The last
  one is saved as `last-report.json`.

## Building for the TV

On Linux x86_64 (Ubuntu 24.04 is what is tested) with `gcc-arm-linux-gnueabi`,
`python3`, `readelf` (binutils) and Node.js:

```bash
sudo apt install gcc-arm-linux-gnueabi
cd native
./scripts/build-webos.sh
```

The result is `native/dist/com.kpuppy.native_<version>_arm.ipk` and
`native/dist/com.kpuppy.native.manifest.json`; the symbols of that build stay
beside them as `kpuppy-native_<version>_symbols.gz`. `./scripts/build-webos.sh
--test` builds the test build instead (next section):
`native/dist/com.kpuppy.native_<major>.<minor>.<patch + 9000>_arm.ipk`, no
manifest.

The photos of directors and actors come from TMDB, which wants a key. The
app's key is not in the repository: a build takes it from the environment
(`KPUPPY_TMDB_KEY`), and the workflows of releases and pre-releases give it
the repository's secret `TMDB_KEY`. In the package it is masked, which hides it from programs
that look for keys, not from a person. A build without it is complete too:
the photos then come from Wikipedia, as they do where TMDB does not answer.

Crashes and reports go to the Sentry project in `KPUPPY_SENTRY_DSN`, which
the same workflows take from the secret `SENTRY_DSN`. A DSN only lets an app
send events, so it need not be hidden in the package; it is a secret of the
repository so that nobody's own builds send theirs to the owner.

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

Users install releases from Homebrew Channel: the repository
`https://git.new/kpuppy` has the app next to the web app. An IPK of a
release, a pre-release or one's own build goes on the TV with the webOS CLI,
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

## Releasing

A release reaches everybody who has the repository in Homebrew Channel, so
the agent makes one only after the owner's clear yes. One commit on `main` is
enough:

1. `version` in `Cargo.toml` (and `Cargo.lock`: `cargo check` writes it): a
   number that no release or pre-release has had.
2. In `CHANGELOG.md` the first heading becomes that version and the day,
   `## 0.6.0 — 22 декабря 2026`, over what users will notice since the last
   release, in Russian. For the work after it a new first heading,
   `## Следующая версия`, comes in a later commit.

`.github/workflows/native-release.yml` sees the version in the changelog and
does the rest in about four minutes: it checks that the secrets `TMDB_KEY` and
`SENTRY_DSN` are there and that TMDB and Sentry take them, runs the tests,
builds, publishes the GitHub release `native-v<version>` (GitHub shows it as
Latest until the next release of either app), and only then points
`com.kpuppy.native` in `homebrew/apps.json` at it with a commit of its own.
Among the tests it sends Sentry a report and the word of a film as a TV
would, «Report CHECK» and «A film plays»: those issues are archived there for
good, so that nobody gets mail of them. If a step
fails, users see nothing of it; fix it and press **Run workflow**
(Actions → Native release): what is done already is skipped. The name and the
description in the feed are in `webos/homebrew.json`; `scripts/release.py`
writes the entry and leaves the web app's as it is.

An update through Homebrew Channel goes the same way as
`scenarios/install-on-tv.sh`, over the app's own folder, and keeps the
sign-in and the settings.

## Pre-releases

`.github/workflows/native-prerelease.yml` publishes a pre-release
`native-v<version>` for a trial, the version being the one in `Cargo.toml`.
The owner presses **Run workflow** on `main` (Actions → Native pre-release),
and the run tags the commit it built. The agent cannot start it: its session
may push commits to `main`, but GitHub refuses it tags and writes through the
API. Pushing a matching tag works too:

```bash
git fetch origin
git tag native-v<version> origin/main
git push origin native-v<version>
```

It runs the same tests and builds as `native.yml` with read-only rights;
a second job, the only one allowed to write, attaches the release IPK, the
test IPK, the Homebrew Channel manifest and `SHA256SUMS` to a GitHub
pre-release with their checksums in the description. Pre-releases are never
marked as the latest release and are not in the Homebrew feed. A tag that
does not match `Cargo.toml` fails the run, and an existing release is never
overwritten: to publish again, delete that release and tag or raise the
version.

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
| `HOLD <button>`, `RELEASE <button>` | the key goes down and stays down (it repeats, as from the remote), and comes up |
| `PRESS <button>` | acts like a remote key: `Up Down Left Right Ok Back Exit Red Green Yellow Blue ChannelUp ChannelDown Play Pause Stop Rewind Forward 0` |
| `POINTER <x>,<y>` | moves the pointer to a point in 1920×1080 units, as the Magic Remote does |
| `CLICK` | the wheel pressed where the pointer is |
| `AWAY`, `BACK` | the app believes it went to the background, and came back |
| `EARS` | whether the TV lets the app use its speech recognition: what it answers when asked for its languages; the microphone stays off |
| `LOSE <n>` | the next pretended streams, the one that plays first, lose their decoder to another app (off the TV) |
| `WHEEL <n>` | wheel notches where the pointer is |
| `SCREEN <page>\|probe\|diagnostics\|report` | opens a menu page (`home`, `movies`, `series`, …, `user`) or that screen (`report` builds a new report) |
| `SNAPSHOT` | the next frame as PNG in base64, read from the GL back buffer |
| `STATS` | frame rate, average and worst frame time, slow frames, memory (RSS and peak), texture memory, how full the letter atlas is, how many times over the last frame painted the screen and its draw calls |
| `TREE` | the screen stack, the visible elements and the focus: positions, counts and states, never titles, ids, codes or account names; a grid lists the positions of titles rated above 0 and below 5 on IMDb and a card says whether it is one (`imdb_below_5`: the owner allows tests on his account only with those) |
| `PLAY <way> <address>` | player research: plays an open test stream one way — `luna` (the TV's media server over the system bus, the player's way), `gst` (the TV's GStreamer with a webOS exported window), `gst-native`, `gst-plain` (GStreamer without a window); refused with less than 500 MB of available memory |
| `PLAY seek <s>`, `PLAY pause`, `PLAY resume`, `PLAY audio <n>` | acts on what plays (`luna` only): seek to a second, pause, play on, choose an audio track |
| `PLAY stop` | stops it and waits until its pipeline is torn down |
| `PLAYER` | the player of a card (stage 4): phase, position, length, quality, voice and subtitle choices, the media server's audio tracks, panels, prompts and cards over the picture; otherwise what the player research sees (stage, element chain, decoder, position, buffering, errors without stream addresses, CPU load, available memory); `null` when nothing plays |
| `TYPE <text>` | text as the TV's keyboard sends it (`+` for a space), to the field that has the focus |
| `FAKE next\|off\|state\|slow:<ms>\|…` | the made-up KinoPub (`src/fake.rs`): `next` turns it on for the next launch only, `off` takes that back, `slow:<ms>` makes every answer wait that long (loading screens), `only:<status>:<quality>` leaves one quality and puts the others on a server that answers so (`only` ends it), `newest:<a>:<b>:<c>` puts this version into the list of Homebrew Channel (`newest`: the app's own) and has the app look at once, `state` tells what it was sent (marks, toggles, lists) or `null` in the real mode. In that mode the app keeps its session, home screen and playback file in `fake/` of its data folder, is signed in at once and plays public test streams (Big Buck Bunny at Mux; Apple's example with two voices for series with an even id). `KPUPPY_FAKE=1` does the same on a computer |

  Synthetic presses are journalled as `ctrl press <button>` and not counted
  as remote keys, so the key table still shows only what the real remote
  sent. A synthetic OK never triggers the hold-to-exit; two Backs on the
  probe screen do close the app, as from the remote.

To run a test build on a computer:

```bash
cargo run --release --features test-channel -- --windowed
```

### Pictures and films of the interface

A test build on a computer can show titles of its own: `KPUPPY_SHOWCASE=
<folder>` together with `KPUPPY_FAKE=1` takes texts from `titles.json` in
that folder and the wide frames and episode pictures it names. The yellow
banner is off then, the clock stands still, and the player shows the
title's frame in place of a video. `KPUPPY_SHOWCASE_FAIL=<path>` makes one
address answer 502, for the error screens.

`scripts/film.sh script.txt out.mp4 [showcase folder]` records exact 60
frames a second however slowly they are drawn: the app's clock goes one
sixtieth on with every frame (`KPUPPY_FILM`, `src/film.rs`). A line of the
script is `<seconds> <command>`, with the commands of the control channel
and `record` and `end`:

```text
1.0 SCREEN home
2.0 record
2.5 PRESS Ok
5.0 end
```

Animations are checked on such films, frame by frame.

## Scenario tests

`scenarios/` holds Python 3 (standard library only) scripts that talk to the
control channel: `kpuppy_control.py` (client), `tv.py` (the TV commands
below, limited in code to what section 9 of the specification allows) and
three scenarios.

`browse.py` (stages 1 and 2) scrolls what the owner will scroll and checks every
phase for frames slower than 1.5 presentation intervals. A slow frame the
TV held, where the app had that frame and the one before ready within half
an interval and the display gave the buffer back late, is reported apart
and does not fail a phase (`smoke.py` counts the same way):

1. waits for the home screen with its rows loaded, the measured
   presentation rate and the first screen of posters;
2. checks that a story is told above the rows to choose from and not
   above «Continue watching», then
   walks the second row to its last card and back, one card every 0.15 s,
   checking that the last card ends at the right margin and the first one
   stands at the row's edge; then the same with a "held" key (0.05 s apart),
   which stops at the fourth place, where the focus stays while a row runs;
3. goes down every row and back up, checking that rows keep their column;
4. opens the movies grid, goes 30 rows down and back, then "holds" Down
   and Right;
5. opens the menu with Left from the first column, goes into the
   catalogue's pages with Right and opens the series grid with OK;
6. moves the pointer onto a card, then checks that Down lands on the card
   under it, Right moves on without the row jumping, and a trembling
   pointer (a few units) leaves the focus where the keys put it;
7. pages a grid down with the channel rocker's down arrow (CH−), checks that
   Back opens the menu and Right, over the list of pages, returns to the
   same card, and pages back up with CH+;
8. sets a filter (4K only) through its list, checks the grid reloads, and
   clears it with «Reset»;
9. checks the poster textures stay within their budget and, once the
   budget is full, that scrolling the grid again takes no more memory.

The app must be signed in: on the TV the owner signs in once; on a
computer the fake server approves the code by itself. Snapshots taken on
the TV show the owner's rows; they stay in the output folder on his
computer.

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

`player.py` (stage 4) finds a film and a series, opens their cards and
plays them through the TV's media server: start, seek, quality, voice,
subtitles, the pause screen, the stream details, leaving, going on from the
place and «From the start» on the card, the seasons screen, CH+ and CH−,
the next episode card, the move to the next episode and the question where
from for an episode chosen from the list. `--parts start` only starts a
film and says how long the picture took. `--parts refused` (made-up KinoPub)
plays what refusals of the stream's server lead to: `FAKE refuse:<n>:<status>`
makes the next n answers name files on a server of the test build that
answers with that status. `--parts silent` does the same with a server that is
not there (status 1) and one that takes the connection and says nothing (0).
`--parts rough` is a poor network: a quality that does not come, a server that
is silent for once, a film that plays on while another quality is waited
for (`FAKE only:<status>:<quality>`), and requests that get no answer
(`FAKE hang:<n>`: the next n for a video's addresses or its place).
`--parts account` tells of an ended subscription and of too many devices
(`FAKE account:<0 or 1>:<devices>`), and `FAKE blocked:<0 or 1>` cuts the
connections to the made-up KinoPub as a provider does.
`--parts servers` has some of Kino.watch's servers refuse: `FAKE
servers:<status>:<id>:…` (7, 8 and 9 are the made-up ones). `--kinopub fake` restarts the app
once with the made-up KinoPub and normally at the end; `--kinopub real`
uses the owner's account and opens and plays only titles rated below 5 on
IMDb. Before it starts it checks that no other app is in front and that
the TV has 500 MB free, and stops below 300 MB. `--screensaver-minutes`
plays that long without a key and watches the app in front. A shell of the
desktop bridge lives at most 180 s, so on the TV run `--parts film` and
`--parts series` separately.

```bash
python3 scenarios/player.py --host <tv address> --tv-ssh root@<tv address> \
    --tv-key <key> --code-path <app folder>/control-code --kinopub fake --parts film
```

`old_tv.py` runs on a computer only: the player as on a TV before webOS 5,
with a made-up media server and libAcbAPI (see [webOS 3 and 4](#webos-3-and-4)).

`watch_player.py` presses nothing: while the owner plays something himself
it writes down each second the phase, the position, the buffer and the
media server's events, without titles or addresses.

`pages.py` (stage 5) goes through the side menu (six sections and the
profile, a section's pages, the tabs at the top) and its pages: «I'm watching»,
history (red removes a title, the tabs), bookmarks (a folder opened, made
and deleted), collections (opened, sorted, red loads all), search (two
letters on the on-screen keyboard, a result's card, searches for its
director and an actor and back, the search remembered), settings (a device setting and the server saved and restored,
«Continue watching» off and on, the menu kept open), a newer version (its
message, dot and line, and all of it switched off), live TV (a film as
a channel plays) and the TV's keyboard (the microphone key opens it; the
TV's own screen picture shows it). `--kinopub real` only looks: nothing is
removed, made, changed or played, and the owner's own lists are not
photographed. The part `moves` (made-up KinoPub only) goes through what moves
in the interface, each thing three times, and counts the frames that came
late and how often the screen was painted. `--parts` picks pages; on the TV run a few at a time (the
180 s limit of the bridge's shell).

Two runs need the owner's leave each time. `--play-live N` with
`--kinopub real --parts live` watches the channel at place N of his
account for `--live-seconds` (60): the player's phase, position and
buffer each second and the media server's first events, without the
channel's name or address. `--parts tvplayer` (made-up KinoPub, never in
the default list) chooses «Native (webOS)», hands a film to the TV's
«Photo & Video» app, closes that app and chooses the built-in player
again. A public live test stream never starts in the TV's media server
while KinoPub's channels do, so live playback is checked on his channel.

```bash
python3 scenarios/pages.py --host <tv address> --tv-ssh root@<tv address> \
    --tv-key <key> --code-path <app folder>/control-code --kinopub fake --parts search,settings
```

`play.py` (stages 3 and 4) plays an open HLS test stream one way (`--way
luna`, the default, or `gst`, `gst-native`, `gst-plain`), can act on it at
set times (`--actions "10:seek 300;15:pause;17:resume"`), and prints each
second what `PLAYER` reports. While it plays, the app's window is transparent with a panel at
the bottom, so the TV's video plane shows under it. The TV's capture
service shows the picture with the video plane (`luna-send -n 1
luna://com.webos.service.capture/executeOneShot` with `"method":"DISPLAY"`
and a path in the app's own folder; seen on 21 Dec 2026). The probe stops itself when the TV's available memory
falls below 300 MB.

```bash
python3 scenarios/play.py --host <tv address> --tv-ssh root@<tv address> \
    --tv-key <key> --code-path <app folder>/control-code --way luna --keep-playing
```

All of them print each check, write `summary.json` (and the snapshots) to
`--out`, and exit with 0 when every check passed. `--max-slow-frames` changes the limit
of slow frames (per phase in `browse.py`); `smoke.py --keep-running` skips
closing the app.

## Access to the TV

Verified on the owner's TV, an LG OLED55GX3LA with webOS 5.4.1, rooted with
Homebrew Channel, with the owner's consent to these commands (native/SPEC.md,
section 9). They run in the Linux VM of the Claude desktop app on a computer
in the same network: the owner's Mac, with an SSH key made for this purpose
(kept in `native/.tv-access/`, ignored by git), or his Windows PC, with a
second key (kept in `D:\#Claude\KPuppy\tv-access`). Their public halves,
`kpuppy-native-agent` and `kpuppy-native-agent-pc`, are in the TV's
`/home/root/.ssh/authorized_keys`. On the PC the scenarios run from a clone
of the repository in the VM, and their output goes to that folder.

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
- Turned off over SSH (`luna://com.webos.service.tvpower/power/powerOff`,
  with the owner's leave for that time only), the TV did not wake over the
  network any more; an hour before, not turned off this way, it had woken at
  once. The call may end in a full power-off: [Glasshouse measured
  it](https://rorygallagher2024.github.io/glasshouse/development/TV-RESEARCH/)
  on a G5 with Quick Start+ off. So see at once whether it still wakes, or
  leave the turning off to the remote.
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
  sits 4 bytes later than upstream; `sdl.rs` reads that layout on any TV.
  Magic Remote keys arrive with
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

## webOS 3 and 4

Trial support since 0.7.0. When it came out none of it had run on such a TV:
the owner's has webOS 5.4.1, and volunteers try it.

What has come by 1 January 2027, to Sentry. None of these TVs has sent a
report, so it is not known whether the picture is right.

- **webOS 4.** «A film plays» from a TV of 2018 with webOS 4.4.3 (55SK8100PLA)
  and three of 2019 with webOS 4.10.2 (55SM8600PLA, 50UM7300PLB and
  75SM9000PLA), all with 0.7.7, and no refusal of the video plane or of the
  media server with it.
- **webOS 3, what plays.** One TV of 2016, an OLED65C6V with webOS 3.4.3 and
  0.7.3, which does not tell yet that a film plays. By its journal of 29
  December an episode in 1080p, asked for with the kind of transport named,
  was loaded in 1.7 s and went on for more than four minutes, after another
  one.
- **webOS 3, what does not.** On 1 January two videos did not start there, one
  in 1080p with 13 voices and one in 2160p with 5. The media server told
  `sourceInfo` within a second and had a minute of the stream after seven,
  never told `videoInfo`, and gave up with «Playing error» after 68 and 47 s;
  asked without the kind of transport it refused at once. The app itself got
  the playlists and a piece. What these videos are made of the journal does
  not say, so the cause is not known; from 0.7.9 on it does («inside the
  stream», under [KinoPub](#kinopub-and-the-data-folder)). HEVC is the first
  thing to look at: a new sign-in switches it on, and for webOS 3 LG names only
  version 3 of HLS.

The support rests on what others measured and published (22 December 2026).
Only the facts are used; their licences differ from this repository's, and no
code of theirs is in it.

| Where | What it tells |
| --- | --- |
| [iqui27/nuvio-native-legacy](https://github.com/iqui27/nuvio-native-legacy), `src/video.c` | measured on an LG C9 with webOS 4.10; testers report the same package working on webOS 3.4.3 |
| [webosbrew/samples](https://github.com/webosbrew/samples), `media/smp/acb` | the order of the calls and the pauses between them, on a 43UH6100 with webOS 3.4.0 |
| [xbmc/xbmc](https://github.com/xbmc/xbmc), `MediaPipelineWebOS.cpp`; [mariotaku/ss4s](https://github.com/mariotaku/ss4s), `modules/webos/smp` | the same calls in Kodi and Moonlight |
| [webosbrew/dev-toolbox-cli](https://github.com/webosbrew/dev-toolbox-cli), `common/data` | libraries and symbols of 14 firmwares, webOS 1.2 to 11.2 |
| LG: [streaming protocols](https://webostv.developer.lge.com/develop/specifications/streaming-protocol-drm), [TLS and root certificates](https://webostv.developer.lge.com/develop/specifications/tls) | HLS by version; Let's Encrypt's root is known from webOS 5 on, before that only after an update of the TV |

What is different there, and what the app does about it:

- **The picture.** The media server is the same (`com.webos.media`), but SDL
  has no `SDL_webOSCreateExportedWindow`. The film goes to one video plane
  under the surfaces of all apps, and `libAcbAPI.so.1` (webOS 2 to 4) says
  whose stream is on it. `acb.rs` registers the app when a stream is asked
  for, and once it is loaded tells the TV its name, that it is loaded, to
  connect it, what its picture and sound are, where they go, and that it
  plays, with 200 to 300 ms after each step. The calls return at once and are
  carried out later: one that comes too soon is lost, and the film has sound
  and no picture. The library is slow and has a thread of its own.
- **Giving it back.** What is registered outlives the process, and the next
  run is refused. So the plane is given back when the stream ends, when the
  app ends by SIGTERM, and in the crash handler. After a SIGKILL the next run
  registers twice.
- **Asking for a stream.** `windowId` has to be `window_id_dummy`: with none
  the stream gets a name and is never fetched. With `mediaTransportType`,
  which webOS 5 insists on, webOS 4.10 does the same. So the first load
  leaves it out; if the server refuses, or says nothing for 10 s, the stream
  is asked for once more with it, and the way that worked is remembered for
  the run.
- **The window.** SDL calls its whole surface opaque, and the compositor may
  then leave out what is under it. `Sdl::let_the_plane_through` takes that
  back (`wl_surface.set_opaque_region` with none), and the GL configuration
  is asked for with alpha.
- **Another app in front.** There is one plane for all, so the stream is let
  go at once and loads again, paused at its place, when the app is back. SDL
  tells of it by the app's own events there, not only the window's.
- **Graphics.** The smallest TVs of webOS 4 have a Mali-4xx: OpenGL ES 2.0
  and half precision in every fragment program. Nothing but the noise over
  dark gradients is lost (`KPUPPY_HALF_FLOATS=1` with
  `MESA_GLES_VERSION_OVERRIDE=2.0` shows it on a computer).
- **Encrypted streams.** The media server takes them by the TV's own
  certificates, and a TV that was never updated may refuse. The error screen
  then says to switch off SSL/HTTPS in the settings.
- **4K and HDR** stay off in a new sign-in on any TV that says it is not 4K.
- **Voice search.** Where the TV does not know the service, its own keyboard
  opens, as on any TV that refuses. Not on webOS 3: LG's SDL there (2.0.3)
  ends the app in `SDL_StartTextInput`, with SIGSEGV in libwayland-client (the
  OLED65C6V, 1 January 2027). `Sdl::has_tv_keyboard` tells such an SDL apart,
  and the search page says that this TV cannot recognise speech.

A report from such a TV tells how far a film came. The journal has the lines
«Picture of a film: on the TV's video plane (ACB)», «media server: …» for
each thing the server said of the stream with the seconds after it was asked,
«video plane: stream 1, loaded 1, connect 1, picture 1 (…), sound 1, window 1
(…), Playing 1» with what each call returned (0 is a no), and «video plane
answers: …» for what the TV said later. The first refusal, and a stream that
neither way of asking starts, also go to Sentry by themselves.

Checked without such a TV:

- `scenarios/old_tv.py` plays films on a computer through the app's real
  path. `old_tv/bus.c` stands in for the bus and the media server,
  `old_tv/acb.c` for libAcbAPI, and both behave as measured, down to a call
  that comes too soon and a plane that was not given back. Its parts: a film,
  the next episode, another app in front, SIGTERM, a crash, a SIGKILL, a
  server that wants the transport named, one that says nothing, and a plane
  that refuses. `--player` runs `player.py` on the same stand-ins.
- `cargo test -- --ignored a_stream_through_the_library` with the stand-in
  in `LD_LIBRARY_PATH`, also built for ARM and run by `qemu-arm`: the calls
  have the right shape on that processor.
- `scripts/firmwares.py`: every library and function the app needs is in
  each firmware on the list from webOS 2.2.3 on.

```bash
cargo build --release --features test-channel
python3 scenarios/old_tv.py                 # gcc, the headers of GLib 2, Xvfb
python3 scripts/firmwares.py <the TV's executable> dev-toolbox-cli/common/data
```

## Dependencies and why

- **SDL2, loaded at run time.** The TV has a system libSDL2 built by LG with
  webOS extensions (`SDL_webOS.h`): 2.0.10 on webOS 5 and 6. The sysroot's
  libSDL2 is only a link stub (no Wayland backend) and must not be shipped.
  `src/sdl.rs` opens the system library with `dlopen` and requires only
  functions LG's SDL has had since webOS 2; the webOS extensions are optional. A
  missing function therefore cannot stop the app from starting, which a
  normal link (resolved at load time) would. A libSDL2 placed in `lib/` next
  to the executable would win, should bundling become necessary.
- **OpenGL ES 2.0 through [`glow`](https://crates.io/crates/glow).** Thin
  bindings with run-time function loading and no build-time GL dependency.
  GL strings are read with raw `glGetString` first, because glow aborts on
  an unexpected driver string.
- **Own batch renderer, not a vector library.** The interface is
  rectangles, rounded rectangles, text, icons and posters. `gfx.rs` draws
  them with three small shader programs: one for letters, pictures and shapes
  (rounded corners come from a signed distance), and two for the few quads
  that cover much of the screen, wide gradients with noise and the film's
  frame with its soft edges. Glyphs and icons share one atlas, and quads are
  batched until the texture or the program changes, so a screen of cards
  costs about one draw call per poster plus one for all the text.
  [`femtovg`](https://crates.io/crates/femtovg) (the stage 0 candidate)
  would tessellate paths and use the stencil buffer for every rounded
  shape; nothing here needs general paths at run time.
- **Text with [`fontdue`](https://crates.io/crates/fontdue).** Pure Rust, no
  C library to cross-compile; glyphs are rasterized once into an RGBA atlas
  and each line's layout and wrapping is cached, so a frame costs one lookup
  per string. Fira Sans is embedded in the binary: Regular, Medium and
  SemiBold, and the condensed Medium and SemiBold for the lines under
  posters. `scripts/cut-fonts.py` cuts the families down to Latin, Greek and
  Cyrillic and turns their kerning into the plain table fontdue reads.
- **Icons with [`kurbo`](https://crates.io/crates/kurbo) and
  [`ab_glyph_rasterizer`](https://crates.io/crates/ab_glyph_rasterizer).**
  The web app's Material icons and rating logos are SVG paths; kurbo parses
  them (arcs included) and the rasterizer turns them into antialiased
  coverage once per size, into the atlas. Both are small and pure Rust.
- **Posters with libjpeg-turbo
  ([`mozjpeg-sys`](https://crates.io/crates/mozjpeg-sys)) and libwebp
  ([`libwebp-sys`](https://crates.io/crates/libwebp-sys)).** C libraries with
  NEON code: a decoder in Rust took 1.5 s for one of KinoPub's 4K frames on
  the TV, these take 0.25 s. They decode a large picture straight at a part
  of its size. Downloading, decoding, the cover
  crop and the Catmull-Rom scaling (`images.rs`) run on four worker threads
  at a lower priority (they mostly wait for the network); the render thread
  uploads at most four finished posters per frame and stops after 2 ms.
  Textures stay under 48 MB, the least recently drawn go first. Downloaded
  posters stay on disk, 150 MB at most. The few PNG pictures are for
  [`zune-png`](https://crates.io/crates/zune-png), in Rust.
- **Faces by [PICO](https://github.com/nenadmarkus/pico).** Only what its
  authors taught it, 210 KB in `assets/faces`; the hundred lines that read it
  are in `faces.rs`. A photo takes about 2 ms on a computer, on a worker
  thread, and never leaves the TV.
- **HTTPS with [`ureq`](https://crates.io/crates/ureq) 2 and
  [`rustls`](https://crates.io/crates/rustls)** (crypto from
  [`ring`](https://crates.io/crates/ring), root certificates from
  `webpki-roots`). A blocking client is enough: requests run on worker
  threads, never on the render thread. rustls instead of the TV's OpenSSL:
  no dependency on the system's library version, and certificates the
  app carries. ring's C and assembly, like the picture decoders', are
  compiled against the sysroot's glibc 2.12 headers and without the stack
  protector (its canary would tie the binary to the dynamic loader on 32-bit
  ARM).
- **[`serde_json`](https://crates.io/crates/serde_json)** reads KinoPub's
  answers leniently (numbers that come as strings, nulls).
- **[`qrcode`](https://crates.io/crates/qrcode)** (without its image
  dependencies) makes the QR code of the sign-in page.
- **[`libc`](https://crates.io/crates/libc)** for `dlopen`, `uname` and the
  getauxval replacement.
- **[`miniz_oxide`](https://crates.io/crates/miniz_oxide)**, test builds
  only: compresses `SNAPSHOT` PNGs.

No other dependencies; from C are ring, the two picture decoders and
`csrc/jpeg.c`, which calls one of them.

## Test data

`testdata/catalog.tsv` lists 44 films with their Russian and original titles
and years; `testdata/posters/` holds their posters, public domain in the
United States according to Wikimedia Commons (sources in
[`testdata/README.md`](testdata/README.md)), cropped to 2:3 and scaled to
270×405, about the size KinoPub serves. Unit tests decode them, and the fake
KinoPub server builds its catalog from them with made-up quality, ratings
and episodes. The package no longer carries them.
