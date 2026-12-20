#!/usr/bin/env bash
# Downloads the community webOS SDK (openlgtv/buildroot-nc4) and unpacks only
# its sysroot: headers and libraries of the TV base system (glibc 2.12 and
# friends) that the app links against. No program from the SDK is run; the
# compiler is the distribution's arm-linux-gnueabi-gcc.
#
# Prints the sysroot path on stdout. Reuses an existing copy.
set -euo pipefail

SDK_RELEASE=2026.11-webos
SDK_FILE=arm-webos-linux-gnueabi_sdk-buildroot-x86_64.tar.gz
SDK_URL="https://github.com/openlgtv/buildroot-nc4/releases/download/$SDK_RELEASE/$SDK_FILE"
SDK_SHA256=6037927d651a0ee7721337af5ee23f015cde5cfac298cd457db9d5f3df6c56f6

cache="${WEBOS_SYSROOT_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/kpuppy-native}"
dest="$cache/webos-sysroot-$SDK_RELEASE"
if [ -f "$dest/sysroot/usr/lib/libc.so" ]; then
  echo "$dest/sysroot"
  exit 0
fi

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $SDK_URL" >&2
curl -fsSL --retry 3 -o "$tmp/$SDK_FILE" "$SDK_URL"
actual="$(sha256 "$tmp/$SDK_FILE")"
if [ "$actual" != "$SDK_SHA256" ]; then
  echo "Checksum mismatch for $SDK_FILE: got $actual, expected $SDK_SHA256" >&2
  exit 1
fi
mkdir -p "$tmp/out"
tar -xzf "$tmp/$SDK_FILE" -C "$tmp/out" --strip-components=2 \
  "arm-webos-linux-gnueabi_sdk-buildroot/arm-webos-linux-gnueabi/sysroot"
mkdir -p "$dest"
rm -rf "$dest/sysroot"
mv "$tmp/out/sysroot" "$dest/sysroot"
echo "$dest/sysroot"
