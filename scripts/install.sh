#!/bin/sh
# Install or update Tern from its latest release, on any Mac (Apple silicon or Intel) with macOS 13 or later:
#   curl -fsSL https://raw.githubusercontent.com/Nirmitee-tech/tern/main/scripts/install.sh | sh
# Installs into /Applications (TERN_INSTALL_DIR to choose another folder). Downloaded with curl
# rather than a browser, the app is not quarantined, so macOS opens it without asking.
set -eu
REPO=Nirmitee-tech/tern
ASSET=Tern-macos.zip
DEST=${TERN_INSTALL_DIR:-/Applications}
URL=${TERN_RELEASE_URL:-https://github.com/$REPO/releases/latest/download}

[ "$(uname -s)" = Darwin ] || { echo "Tern runs on macOS. Windows support is coming: https://github.com/$REPO/issues/5" >&2; exit 1; }
[ "$(sw_vers -productVersion | cut -d. -f1)" -ge 13 ] || { echo "Tern needs macOS 13 or later." >&2; exit 1; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
echo "Downloading Tern…"
curl -fsSL "$URL/$ASSET" -o "$TMP/$ASSET"
curl -fsSL "$URL/$ASSET.sha256" -o "$TMP/$ASSET.sha256"
(cd "$TMP" && shasum -a 256 -c "$ASSET.sha256" >/dev/null) || { echo "The download doesn't match its checksum." >&2; exit 1; }
ditto -x -k "$TMP/$ASSET" "$TMP/unpacked"
# Older releases were built for Apple silicon only. (hw.optional.arm64 is right even in a Rosetta shell.)
if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then ARCH=arm64; else ARCH=x86_64; fi
file -b "$TMP/unpacked/Tern.app/Contents/MacOS/Tern" | grep -q "$ARCH" || { echo "The latest release has no $ARCH build. Try again after the next release." >&2; exit 1; }
VERSION=$(plutil -extract CFBundleShortVersionString raw -o - "$TMP/unpacked/Tern.app/Contents/Info.plist")

mkdir -p "$DEST"
# Replace any installed copy in one step, so a half-copied app is never left behind.
rm -rf "$DEST/Tern.app.new"
ditto "$TMP/unpacked/Tern.app" "$DEST/Tern.app.new"
rm -rf "$DEST/Tern.app"
mv "$DEST/Tern.app.new" "$DEST/Tern.app"
echo "Installed Tern $VERSION in $DEST."
if pgrep -xq Tern; then
  echo "Tern is open: quit it (⌘Q) and open it again to use the new version."
else
  open "$DEST/Tern.app"
fi
