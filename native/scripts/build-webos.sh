#!/usr/bin/env bash
# Builds KPuppy Native for LG webOS (ARMv7, soft-float ABI, linked against
# glibc 2.12) and writes to native/dist/:
#   com.kpuppy.native_<version>_arm.ipk
#   com.kpuppy.native.manifest.json   (Homebrew Channel manifest)
#   kpuppy-native_<version>_symbols.gz   (for addresses of crashes)
#
# With --test it builds the test build instead (native/SPEC.md, section 9):
# the control channel is compiled in, the package version is the patch
# number plus 9000 (0.1.0 -> 0.1.9000), the title says TEST, and there is
# no Homebrew Channel manifest:
#   com.kpuppy.native_<major>.<minor>.<patch + 9000>_arm.ipk
#
# Needs: rustup (installs the toolchain from rust-toolchain.toml), the
# Debian/Ubuntu package gcc-arm-linux-gnueabi, python3 and readelf, Node.js
# (npx runs ares-package), curl and tar (sysroot download).
# Set WEBOS_SYSROOT to use an already unpacked sysroot, KPUPPY_TMDB_KEY to
# give the app its key for TMDB (photos of directors and actors); without it
# they come from Wikipedia. The key never appears in the output.
# KPUPPY_SENTRY_DSN is the project that crashes and reports go to
# (src/sentry.rs); without it nothing is sent.
set -euo pipefail
cd "$(dirname "$0")/.."

KIND=release
case "${1:-}" in
  "") ;;
  --test) KIND=test ;;
  --mirror) KIND=mirror ;;
  *) echo "usage: $0 [--test|--mirror]" >&2; exit 2 ;;
esac

TARGET=armv7-unknown-linux-gnueabi
APP_ID=com.kpuppy.native
ARES_CLI=@webos-tools/cli@3.2.6
REPO=darkpal/KPuppy

command -v arm-linux-gnueabi-gcc >/dev/null || {
  echo "arm-linux-gnueabi-gcc not found (Debian/Ubuntu: apt install gcc-arm-linux-gnueabi)" >&2
  exit 1
}
SYSROOT="${WEBOS_SYSROOT:-$(scripts/fetch-webos-sysroot.sh)}"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if ! [[ "$VERSION" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]]; then
  echo "Cargo.toml version $VERSION is not three numbers, which webOS requires" >&2
  exit 1
fi
if (( BASH_REMATCH[3] >= 9000 )); then
  echo "patch numbers from 9000 up are reserved for test builds" >&2
  exit 1
fi
MARKER=kpuppy-control-channel
TITLE="KPuppy Native"
FEATURES=()
PACKAGE_VERSION="$VERSION"
if [ "$KIND" = test ]; then
  PACKAGE_VERSION="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.$((BASH_REMATCH[3] + 9000))"
  TITLE="KPuppy Native TEST"
  FEATURES=(--features test-channel)
fi
if [ "$KIND" = mirror ]; then
  APP_ID=com.kpuppy.session
  TITLE="KPuppy Mirror+"
  PACKAGE_VERSION="0.7.11"
  FEATURES=(--features mirror-plus)
  unset KPUPPY_SENTRY_DSN KPUPPY_TMDB_KEY
fi
export KPUPPY_PACKAGE_VERSION="$PACKAGE_VERSION"
if [ -n "${KPUPPY_SENTRY_DSN:-}" ] && ! [[ "$KPUPPY_SENTRY_DSN" =~ ^https://[A-Za-z0-9]+@[A-Za-z0-9./:-]+/[0-9]+$ ]]; then
  echo "KPUPPY_SENTRY_DSN is not a DSN: https://<key>@<host>/<project>" >&2
  exit 1
fi

# Link against the sysroot's glibc 2.12 rather than the cross compiler's own
# newer one: -B and -L put the sysroot's start files and libraries first.
rustflags=""
for arg in --sysroot="$SYSROOT" -B"$SYSROOT/usr/lib" -B"$SYSROOT/lib" -L"$SYSROOT/usr/lib" -L"$SYSROOT/lib" \
  "-Wl,-rpath-link,$SYSROOT/lib:$SYSROOT/usr/lib"; do
  rustflags+=" -C link-arg=$arg"
done
# Use the FPU and NEON while keeping the soft-float calling convention of the
# gnueabi target (and of glibc and Rust's std): float arguments still go in
# core registers, the ELF header still says soft-float ABI. Every webOS 5 and
# 6 TV has an ARMv8 core with NEON; on the owner's TV text layout was the
# main cost of slow frames without this. rustc warns that these features
# are unstable; check-elf.py verifies the ABI stays soft-float.
rustflags+=" -C target-feature=-soft-float,+vfp3,+d32,+neon"
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_RUSTFLAGS="${rustflags# }"
# C code (ring's, under rustls, and the picture decoders') is compiled
# against the sysroot's glibc 2.12 headers, like the binary is linked against its libraries (the cross
# compiler's own libc headers are not needed then), and without the stack
# protector: on 32-bit ARM its canary is a symbol of the dynamic loader,
# which would make ld-linux.so.3 a library the binary names (check-elf.py
# refuses that). For the same reason variables of a thread are reached as an
# executable's own. The decoders use NEON, with the same calling convention.
export CFLAGS_armv7_unknown_linux_gnueabi="--sysroot=$SYSROOT -isystem $SYSROOT/usr/include -fno-stack-protector \
  -ftls-model=initial-exec -march=armv7-a -mfpu=neon -mfloat-abi=softfp"
commit="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
if ! git diff --quiet HEAD -- . 2>/dev/null; then
  commit="$commit-dirty"
fi
export KPUPPY_BUILD_COMMIT="$commit"
export KPUPPY_BUILD_DATE="$(date -u +%Y-%m-%d)"

cargo build --release --locked --target "$TARGET" "${FEATURES[@]}"
# The package gets the program without its symbols; they stay beside it.
mkdir -p build dist
BIN=build/kpuppy-native
SYMBOLS="dist/kpuppy-native_${PACKAGE_VERSION}_symbols.gz"
arm-linux-gnueabi-strip --strip-all -o "$BIN" "target/$TARGET/release/kpuppy-native"
gzip -9nc "target/$TARGET/release/kpuppy-native" > "$SYMBOLS"
python3 -I scripts/check-elf.py "$BIN" "$SYSROOT"
# The control channel must be physically absent from release builds.
if LC_ALL=C grep -qaF "$MARKER" "$BIN"; then
  [ "$KIND" = test ] || { echo "release binary contains the control channel" >&2; exit 1; }
else
  [ "$KIND" != test ] || { echo "test binary lacks the control channel" >&2; exit 1; }
fi
echo "$KIND build: control channel $([ "$KIND" = test ] && echo present || echo absent)"
if [ -n "${KPUPPY_TMDB_KEY:-}" ]; then
  # Not as plain text (src/people.rs); the key comes through a pipe, not
  # through grep's arguments.
  if printf '%s' "$KPUPPY_TMDB_KEY" | LC_ALL=C grep -qaF -f - "$BIN"; then
    echo "the binary contains the key for TMDB as plain text" >&2
    exit 1
  fi
  echo "key for TMDB: built in"
else
  echo "key for TMDB: none, photos come from Wikipedia"
fi
if [ -n "${KPUPPY_SENTRY_DSN:-}" ]; then
  LC_ALL=C grep -qaF "$KPUPPY_SENTRY_DSN" "$BIN" || { echo "the binary lacks the address for reports" >&2; exit 1; }
  echo "crashes and reports: sent"
else
  echo "crashes and reports: not sent, this build has no address for them"
fi

stage="build/ipk/$APP_ID"
rm -rf build/ipk
mkdir -p "$stage/licenses" dist
cp "$BIN" "$stage/kpuppy-native"
cp webos/icon.png webos/largeIcon.png "$stage/"
cp assets/fonts/LICENSE-FiraSans.txt assets/faces/LICENSE-pico.txt "$stage/licenses/"
cp ../LICENSE "$stage/licenses/LICENSE-KPuppy.txt"
python3 -I scripts/licenses.py "$TARGET" > "$stage/licenses/THIRD-PARTY.txt"
sed -e "s/com\.kpuppy\.native/$APP_ID/" -e "s/0\.0\.0-placeholder/$PACKAGE_VERSION/" -e "s/\"title\": \"KPuppy Native\"/\"title\": \"$TITLE\"/" \
  webos/appinfo.json > "$stage/appinfo.json"
grep -qF "\"title\": \"$TITLE\"" "$stage/appinfo.json"

ipk="${APP_ID}_${PACKAGE_VERSION}_arm.ipk"
rm -f "dist/$ipk"
npx --yes -p "$ARES_CLI" ares-package "$stage" -o dist
test -f "dist/$ipk"
sha="$(sha256sum "dist/$ipk" | cut -d' ' -f1)"
if [ "$KIND" != release ]; then
  echo "dist/$ipk"
  echo "sha256 $sha"
  exit 0
fi
cat > "dist/$APP_ID.manifest.json" <<JSON
{
  "id": "$APP_ID",
  "version": "$VERSION",
  "type": "native",
  "title": "KPuppy Native",
  "appDescription": "Native Kino.watch (KinoPub) client for LG webOS TV",
  "iconUri": "https://raw.githubusercontent.com/$REPO/main/native/webos/icon.png",
  "sourceUrl": "https://github.com/$REPO/tree/main/native",
  "rootRequired": false,
  "ipkUrl": "$ipk",
  "ipkHash": { "sha256": "$sha" }
}
JSON
echo "dist/$ipk"
echo "sha256 $sha"
