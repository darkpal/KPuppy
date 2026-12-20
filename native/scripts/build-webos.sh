#!/usr/bin/env bash
# Builds KPuppy Native for LG webOS (ARMv7, soft-float ABI, linked against
# glibc 2.12) and writes to native/dist/:
#   com.kpuppy.native_<version>_arm.ipk
#   com.kpuppy.native.manifest.json   (Homebrew Channel manifest)
#
# Needs: rustup (installs the toolchain from rust-toolchain.toml), the
# Debian/Ubuntu package gcc-arm-linux-gnueabi, python3 and readelf, Node.js
# (npx runs ares-package), curl and tar (sysroot download).
# Set WEBOS_SYSROOT to use an already unpacked sysroot.
set -euo pipefail
cd "$(dirname "$0")/.."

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

# Link against the sysroot's glibc 2.12 rather than the cross compiler's own
# newer one: -B and -L put the sysroot's start files and libraries first.
rustflags=""
for arg in --sysroot="$SYSROOT" -B"$SYSROOT/usr/lib" -B"$SYSROOT/lib" -L"$SYSROOT/usr/lib" -L"$SYSROOT/lib" \
  "-Wl,-rpath-link,$SYSROOT/lib:$SYSROOT/usr/lib"; do
  rustflags+=" -C link-arg=$arg"
done
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_RUSTFLAGS="${rustflags# }"
commit="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
if ! git diff --quiet HEAD -- . 2>/dev/null; then
  commit="$commit-dirty"
fi
export KPUPPY_BUILD_COMMIT="$commit"
export KPUPPY_BUILD_DATE="$(date -u +%Y-%m-%d)"

cargo build --release --locked --target "$TARGET"
BIN="target/$TARGET/release/kpuppy-native"
python3 -I scripts/check-elf.py "$BIN" "$SYSROOT"

stage="build/ipk/$APP_ID"
rm -rf build/ipk
mkdir -p "$stage/licenses" dist
cp "$BIN" "$stage/kpuppy-native"
cp webos/icon.png webos/largeIcon.png "$stage/"
cp assets/fonts/LICENSE-Roboto.txt "$stage/licenses/"
cp ../LICENSE "$stage/licenses/LICENSE-KPuppy.txt"
sed "s/0\.0\.0-placeholder/$VERSION/" webos/appinfo.json > "$stage/appinfo.json"

ipk="${APP_ID}_${VERSION}_arm.ipk"
rm -f "dist/$ipk"
npx --yes -p "$ARES_CLI" ares-package "$stage" -o dist
test -f "dist/$ipk"
sha="$(sha256sum "dist/$ipk" | cut -d' ' -f1)"
cat > "dist/$APP_ID.manifest.json" <<JSON
{
  "id": "$APP_ID",
  "version": "$VERSION",
  "type": "native",
  "title": "KPuppy Native",
  "appDescription": "Native KinoPub client for LG webOS TV (preview)",
  "iconUri": "https://raw.githubusercontent.com/$REPO/main/native/webos/icon.png",
  "sourceUrl": "https://github.com/$REPO/tree/main/native",
  "rootRequired": false,
  "ipkUrl": "$ipk",
  "ipkHash": { "sha256": "$sha" }
}
JSON
echo "dist/$ipk"
echo "sha256 $sha"
