#!/bin/bash
# Films the interface of a test build on a computer: exact 60 frames a
# second, however slowly they are drawn (native/src/film.rs).
#
#   scripts/film.sh <script> <out.mp4> [showcase folder]
#
# Needs Xvfb, ffmpeg and target/release/kpuppy-native built with
# --features test-channel. A line of the script: "<seconds> <command>",
# e.g. "1.5 PRESS Right", "2 record", "20 end".
set -e
script=$(realpath "$1") out=$(realpath -m "$2") show=${3:+$(realpath "$3")}
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkfifo "$work/frames"
ffmpeg -loglevel error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 60 -i "$work/frames" \
    -vf vflip,format=yuv420p -c:v libx264 -preset "${PRESET:-medium}" -crf "${CRF:-18}" -movflags +faststart "$out" &
encoder=$!
export HOME="$work" XDG_DATA_HOME="$work" KPUPPY_FAKE=1 KPUPPY_FILM="$script" KPUPPY_FILM_OUT="$work/frames"
[ -n "$show" ] && export KPUPPY_SHOWCASE="$show"
xvfb-run -a -s "-screen 0 1920x1080x24" "${KPUPPY_BIN:-target/release/kpuppy-native}" --windowed --size 1920x1080 \
    > "$work/app.log" 2>&1 || { tail -5 "$work/app.log"; kill $encoder; exit 1; }
wait $encoder
# Lines of the script the app did not understand.
grep "film: " "$work/app.log" >&2 || true
