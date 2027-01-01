# KPuppy

![License](https://img.shields.io/badge/license-MIT-blue)
![webOS](https://img.shields.io/badge/webOS-5.4%2B-green)

Kino.watch (formerly KinoPub) client for LG webOS TV — movies, series, Live TV, collections, and a remote-friendly player.

Based on [twttr/KPuppy](https://github.com/twttr/KPuppy). This fork: https://github.com/darkpal/KPuppy

## Install (Homebrew Channel)

Add this repository URL in Homebrew Channel → Settings → Add repository:

```text
https://git.new/kpuppy
```

The short link redirects to the full feed URL, which works as well:

```text
https://raw.githubusercontent.com/darkpal/KPuppy/main/homebrew/apps.json
```

Packages of both apps are published via [GitHub Releases](https://github.com/darkpal/KPuppy/releases).

Подробная инструкция на русском (root, установка, частые проблемы): [docs/INSTALL.md](docs/INSTALL.md).

## Features

- Catalogs: movies, series, concerts, documentaries, TV shows, 3D
- Live TV (HLS) and collections («Подборки»)
- Continue watching, bookmarks, «Я смотрю», history, search (webOS keyboard / Magic Remote voice)
- Title card with plot, cast, similar titles (grid), playback quality
- Built-in and native webOS players; audio tracks and subtitles; resume from last position
- Magic Remote pointer/click across the UI; languages: Russian, Ukrainian, English, German

## Screenshots

<img src=".github/screenshots/screen1.png" alt="Home" width="400"> <img src=".github/screenshots/screen2.png" alt="Title details" width="400">
<img src=".github/screenshots/screen3.png" alt="Catalog" width="400"> <img src=".github/screenshots/screen4.png" alt="Player" width="400">

## KPuppy Native

The same client written anew as a native TV app (Rust, OpenGL ES) instead of a page in the TV's browser. It is a separate app, KPuppy Native, in the same Homebrew Channel repository: it installs next to KPuppy, changes nothing in it and has its own sign-in.

- The last home screen is there half a second after the start; rows, grids and transitions are drawn at 60 frames a second
- Voice search with one press of the green button, words shown as you speak
- History as one feed by days; facts and a frame of the film over the home rows
- Title details with photos of directors and actors, similar titles
- Hardware playback; voices, quality, subtitles and episodes as lists over the film, each with a colour button of the remote
- When it crashes or cannot start a video, it tells the developer where the error was, with the TV's model, the versions and the last lines of its journal. From 0.7.9 on those lines also say how a video that the TV does not play is packed: its codecs and the size of its frame. From 0.7.5 on it also tells once in each version that a film plays: the model and the versions, nothing else. No account, no titles, no searches. Settings → "Report how the app works" (up to 0.7.4 "Report crashes") switches this off
- From 0.7.7 on it tells when a new version is out: once a day it reads the number of the latest one from GitHub, in the list that Homebrew Channel reads, and sends nothing about the TV or the account. Settings → "Tell about new versions" switches this off

Made for webOS 5 and 6, tested on one TV: an LG OLED GX with webOS 5.4. By the app's own signals films also play on users' TVs with webOS 4.4, 4.10, 5.6, 6.5, 6.6, 7.6 and 11.2. webOS 3 has trial support: on the one TV known so far, of 2016 with webOS 3.4, episodes have played and some videos do not start. If you have a TV with webOS 3 or 4, please [tell how it goes](https://webos-forums.ru/topic5763.html). What is new: [native/CHANGELOG.md](native/CHANGELOG.md) (in Russian); how it is built: [native/README.md](native/README.md).

<img src=".github/screenshots/native-home.jpg" alt="Home of KPuppy Native" width="400"> <img src=".github/screenshots/native-card.jpg" alt="Title card" width="400">
<img src=".github/screenshots/native-history.jpg" alt="History by days" width="400"> <img src=".github/screenshots/native-player.jpg" alt="Player" width="400">

The films in these pictures are the app's test catalog: old posters in the public domain and drawn frames.

This product uses the TMDB API but is not endorsed or certified by TMDB.

## Requirements

- Node.js 18+
- webOS TV SDK (ares-cli)

## Development

```bash
npm install
npm run dev
npm test
npm run build
```

Shared project knowledge:

- [Performance baseline, backlog, and multi-agent hand-offs](docs/PERFORMANCE.md)
- [Release and Homebrew publishing](docs/RELEASE.md)
- [webOS large-image rendering constraints](.cursor/rules/webos-image-rendering.mdc)

Capture README screenshots (device-code login once; tokens in gitignored `.kpuppy-tokens.json`):

```bash
npm run capture:screenshots
```

## Deployment

```bash
npm run package
npm run deploy
ares-launch com.kpuppy.app
```

## Tech Stack

- Preact, TypeScript, Vite, Vitest

## License

MIT — see [LICENSE](LICENSE).

This project is based on [twttr/KPuppy](https://github.com/twttr/KPuppy) (MIT). Modifications in this fork © 2026 darkpal.
