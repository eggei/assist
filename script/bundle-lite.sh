#!/usr/bin/env bash
# Builds "lite/.build/assist lite.app": a release build with an icon, signed ad hoc so macOS
# runs it on this machine. It needs Xcode 16 or newer, and nothing of assist itself.
#
#   script/bundle-lite.sh            build the bundle
#   script/bundle-lite.sh --install  also copy it to /Applications
#
# Set SIGN_IDENTITY to a Developer ID to sign for other machines (notarizing is up to you).
# Set BUNDLE_ID to change the bundle identifier.
set -euo pipefail

cd "$(dirname "$0")/../lite"
NAME="assist lite"
BINARY=assist-lite
BUNDLE_ID=${BUNDLE_ID:-local.assist.lite}
SIGN_IDENTITY=${SIGN_IDENTITY:--}
VERSION=0.1.0
APP=".build/$NAME.app"

swift build -c release
built="$(swift build -c release --show-bin-path)/$BINARY"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Icon: the app draws it once at 1024px, scale it to every size macOS asks for.
"$built" --icon "$work/icon.png"
iconset="$work/$BINARY.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size "$work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$built" "$APP/Contents/MacOS/$BINARY"
iconutil -c icns "$iconset" -o "$APP/Contents/Resources/$BINARY.icns"

# LSUIElement: no Dock icon and no menus, only the notch or the menu bar.
# NSAppleEventsUsageDescription: without it macOS refuses to let Chat control the terminal.
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleExecutable</key><string>$BINARY</string>
  <key>CFBundleIconFile</key><string>$BINARY</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>Chat opens a window in your terminal, and brings it back to the front.</string>
</dict>
</plist>
PLIST

codesign --force --sign "$SIGN_IDENTITY" --timestamp=none "$APP"
codesign --verify "$APP"
echo "Built lite/$APP ($VERSION)"

if [[ "${1:-}" == "--install" ]]; then
  # A running copy would keep the old version on screen.
  osascript -e "if application id \"$BUNDLE_ID\" is running then tell application id \"$BUNDLE_ID\" to quit" >/dev/null 2>&1 || true
  rm -rf "/Applications/$NAME.app"
  cp -R "$APP" /Applications/
  echo "Installed /Applications/$NAME.app"
fi
