#!/bin/sh
# Wraps a built binary into dist/Zuujis.app.
# Signs with $CODESIGN_ID when it is set, otherwise for this Mac only.
set -eu
binary=${1:?usage: scripts/bundle-mac.sh <built binary>}
root=$(cd "$(dirname "$0")/.." && pwd)
app="$root/dist/Zuujis.app"
# The version is Cargo.toml's, which the About box shows too.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/zuujis-desktop"
sips -s format icns "$root/icons/icon.png" --out "$app/Contents/Resources/AppIcon.icns" >/dev/null
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>com.zuujis.desktop</string>
    <key>CFBundleName</key>
    <string>Zuujis</string>
    <key>CFBundleExecutable</key>
    <string>zuujis-desktop</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.data</string>
            </array>
        </dict>
    </array>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSCameraUsageDescription</key>
    <string>A Zuujis app you opened is asking for the camera.</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>A Zuujis app you opened is asking for the microphone.</string>
    <key>NSLocationUsageDescription</key>
    <string>Zuujis uses your location for the Weather widget and for apps you open that ask.</string>
    <key>NSLocationWhenInUseUsageDescription</key>
    <string>Zuujis uses your location for the Weather widget and for apps you open that ask.</string>
</dict>
</plist>
PLIST
# The app and its widgets share a folder. Its name starts with the signer's team, so an app signed only
# for this Mac has none, and the Radio and Player widgets stay empty.
team=
if [ -n "${CODESIGN_ID:-}" ]; then
    team=$(security find-certificate -c "$CODESIGN_ID" -p | openssl x509 -noout -subject -nameopt multiline |
        awk -F'= ' '/organizationalUnitName/ {print $2}')
fi
group=${team:+$team.com.zuujis.desktop}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
APP_GROUP="$group" "$root/scripts/build-widgets.sh" "$app" "$version"
# The zuujis command goes along when it was built beside the app.
command="$(dirname "$binary")/zuujis"
if [ -x "$command" ]; then
    mkdir -p "$app/Contents/Helpers"
    cp "$command" "$app/Contents/Helpers/zuujis"
    codesign --force --sign "${CODESIGN_ID:--}" "$app/Contents/Helpers/zuujis"
fi
if [ -n "$group" ]; then
    printf '%s' "$group" > "$app/Contents/Resources/app-group"
    printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>com.apple.security.application-groups</key><array><string>%s</string></array></dict></plist>' \
        "$group" > "$work/app.entitlements"
    "$root/scripts/build-redraw.sh" "$app" "$work/app.entitlements"
    APP_GROUP="$group" "$root/finder/build.sh" "$app" "$version"
    codesign --force --sign "$CODESIGN_ID" --entitlements "$work/app.entitlements" "$app"
else
    codesign --force --sign "${CODESIGN_ID:--}" "$app"
fi
codesign --verify --deep --strict "$app"
echo "$app"
