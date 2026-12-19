#!/bin/sh
# Builds the helper that redraws the widgets into an app bundle and signs it. It needs the app's
# identifier and its app group.
set -eu
app=${1:?usage: scripts/build-redraw.sh <app bundle> <entitlements>}
entitlements=${2:?usage: scripts/build-redraw.sh <app bundle> <entitlements>}
root=$(cd "$(dirname "$0")/.." && pwd)
helper="$app/Contents/Helpers/ZuujisRedraw.app"
mkdir -p "$helper/Contents/MacOS"
arch=$(uname -m)
sdk=$(xcrun --sdk macosx --show-sdk-path)
swiftc -O -target "$arch-apple-macos14.0" -sdk "$sdk" -module-name ZuujisRedraw \
    -o "$helper/Contents/MacOS/ZuujisRedraw" "$root/helpers/redraw.swift"
cat > "$helper/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>com.zuujis.desktop</string>
    <key>CFBundleName</key>
    <string>Zuujis</string>
    <key>CFBundleExecutable</key>
    <string>ZuujisRedraw</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSUIElement</key>
    <true/>
</dict>
</plist>
PLIST
codesign --force --options runtime --sign "${CODESIGN_ID:?}" --entitlements "$entitlements" "$helper"
