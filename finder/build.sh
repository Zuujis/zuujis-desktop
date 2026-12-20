#!/bin/sh
set -eu
app=${1:?usage: finder/build.sh Zuujis.app VERSION}
version=${2:?usage: finder/build.sh Zuujis.app VERSION}
identity=${CODESIGN_ID:?set CODESIGN_ID to the containing app signing identity}
group=${APP_GROUP:?pass the team-prefixed APP_GROUP from bundle-mac.sh}
test -d "$app/Contents"
test "$identity" != "-"
case "$group" in
    *[!A-Za-z0-9.-]*|.com.zuujis.desktop) exit 2 ;;
    *.com.zuujis.desktop) ;;
    *) exit 2 ;;
esac
case "$version" in
    *[!A-Za-z0-9.-]*) exit 2 ;;
esac
root=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
"$root/compile.sh" "$work/bin"
host="$work/ZuujisFinder.app"
ext="$host/Contents/PlugIns/ZuujisProvider.appex"
mkdir -p "$host/Contents/MacOS" "$ext/Contents/MacOS"
cp "$work/bin/ZuujisFinder" "$host/Contents/MacOS/"
cp "$work/bin/ZuujisProvider" "$ext/Contents/MacOS/"
plist() {
    printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' '<plist version="1.0"><dict>' "$@" '</dict></plist>'
}
common() {
    printf '<key>CFBundleVersion</key><string>%s</string>\n' "$version"
    printf '<key>CFBundleShortVersionString</key><string>%s</string>\n' "$version"
    printf '<key>ZuujisGroup</key><string>%s</string>\n' "$group"
    printf '%s\n' '<key>LSMinimumSystemVersion</key><string>14.0</string>' '<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>'
}
plist "$(common)" \
    '<key>CFBundleExecutable</key><string>ZuujisFinder</string>' \
    '<key>CFBundleIdentifier</key><string>com.zuujis.desktop.finder</string>' \
    '<key>CFBundleName</key><string>Zuujis Finder</string>' \
    '<key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/>' > "$host/Contents/Info.plist"
plist "$(common)" \
    '<key>CFBundleExecutable</key><string>ZuujisProvider</string>' \
    '<key>CFBundleIdentifier</key><string>com.zuujis.desktop.finder.provider</string>' \
    '<key>CFBundleName</key><string>ZuujisProvider</string><key>CFBundleDisplayName</key><string>Zuujis</string>' \
    '<key>CFBundlePackageType</key><string>XPC!</string><key>NSExtension</key><dict>' \
    '<key>NSExtensionPointIdentifier</key><string>com.apple.fileprovider-nonui</string>' \
    '<key>NSExtensionPrincipalClass</key><string>ZuujisProvider.Extension</string>' \
    '<key>NSExtensionFileProviderSupportsEnumeration</key><true/>' \
    "<key>NSExtensionFileProviderDocumentGroup</key><string>$group</string></dict>" > "$ext/Contents/Info.plist"
shared="<key>com.apple.security.application-groups</key><array><string>$group</string></array>"
plist "$shared" > "$work/host.entitlements"
plist "$shared" '<key>com.apple.security.app-sandbox</key><true/>' \
    '<key>com.apple.security.network.client</key><true/>' > "$work/provider.entitlements"
plutil -lint "$host/Contents/Info.plist" "$ext/Contents/Info.plist" "$work/host.entitlements" "$work/provider.entitlements"
codesign --force --options runtime --sign "$identity" --entitlements "$work/provider.entitlements" "$ext"
codesign --force --options runtime --sign "$identity" --entitlements "$work/host.entitlements" "$host"
codesign --verify --deep --strict "$host"
mkdir -p "$app/Contents/Helpers"
ditto "$host" "$app/Contents/Helpers/ZuujisFinder.app"
