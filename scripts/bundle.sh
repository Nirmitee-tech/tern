#!/bin/sh
# Build Tern.app (release).
#   --install  copy it into /Applications
#   --zip      also make target/app.noindex/Tern-macos.zip and its .sha256, as a release carries them
#   --locked   build with the versions in Cargo.lock only (CI)
# It is built in a folder ending in .noindex, so Spotlight does not list it next to the installed app.
set -eu
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

INSTALL=0 ZIP=0 LOCKED=
for arg in "$@"; do
  case $arg in
    --install) INSTALL=1 ;;
    --zip) ZIP=1 ;;
    --locked) LOCKED=--locked ;;
    *) echo "unknown option $arg" >&2; exit 2 ;;
  esac
done

cargo build --release $LOCKED
OUT=target/app.noindex
APP=$OUT/Tern.app
mkdir -p "$OUT"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/bin"
cp target/release/tern "$APP/Contents/MacOS/Tern"
cp bin/tern "$APP/Contents/Resources/bin/tern"
chmod +x "$APP/Contents/Resources/bin/tern"

# App icon from the shared 1024px PNG.
ICONSET=$OUT/Tern.iconset
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Tern.icns"
rm -rf "$ICONSET"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Tern</string>
  <key>CFBundleDisplayName</key><string>Tern</string>
  <key>CFBundleIdentifier</key><string>dev.tern.terminal</string>
  <key>CFBundleExecutable</key><string>Tern</string>
  <key>CFBundleIconFile</key><string>Tern</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature. Downloaded with curl (the install script, or Tern's own updater) it opens as is;
# downloaded with a browser, macOS asks once (right-click → Open). A Developer ID would avoid that.
codesign --force --deep --sign - "$APP"
echo "Built $APP ($(du -sh "$APP" | cut -f1))"

if [ $ZIP = 1 ]; then
  # The zip Tern's updater and scripts/install.sh download, with its checksum next to it.
  rm -f "$OUT/Tern-macos.zip" "$OUT/Tern-macos.zip.sha256"
  ditto -c -k --keepParent "$APP" "$OUT/Tern-macos.zip"
  (cd "$OUT" && shasum -a 256 Tern-macos.zip > Tern-macos.zip.sha256)
  echo "Zipped $OUT/Tern-macos.zip ($(du -h "$OUT/Tern-macos.zip" | cut -f1)), version $VERSION"
fi

if [ $INSTALL = 1 ]; then
  # Replace the installed copy in one step, so a half-copied app is never left behind.
  ditto "$APP" /Applications/Tern.app.new
  rm -rf /Applications/Tern.app
  mv /Applications/Tern.app.new /Applications/Tern.app
  echo "Installed /Applications/Tern.app"
fi
