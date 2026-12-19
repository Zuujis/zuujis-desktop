#!/bin/sh
# Builds the widgets into an app bundle's PlugIns folder and signs them. The app is signed
# afterwards.
set -eu
app=${1:?usage: scripts/build-widgets.sh <app bundle> <version>}
version=${2:?usage: scripts/build-widgets.sh <app bundle> <version>}
group=${APP_GROUP:-}
root=$(cd "$(dirname "$0")/.." && pwd)
developer=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
sdk="$developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"
widgets="$app/Contents/PlugIns/ZuujisWidgets.appex"
mkdir -p "$widgets/Contents/MacOS"
sdk_version=$(plutil -extract Version raw "$sdk/SDKSettings.plist")
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Widget buttons are App Intents, and macOS only runs those it finds described in the bundle.
printf '["AppIntent","EntityQuery","AppEntity","TransientEntity","AppEnum","AppShortcutsProvider","AppIntentsPackage"]' \
    > "$work/protocols.json"
DEVELOPER_DIR="$developer" xcrun swiftc -O -parse-as-library -application-extension -swift-version 6 \
    -target "$arch-apple-macos14.0" -sdk "$sdk" -module-name ZuujisWidgets -whole-module-optimization \
    -emit-const-values-path "$work/ZuujisWidgets.swiftconstvalues" \
    -Xfrontend -const-gather-protocols-file -Xfrontend "$work/protocols.json" \
    -Xlinker -e -Xlinker _NSExtensionMain \
    -o "$widgets/Contents/MacOS/ZuujisWidgets" "$root"/widgets/*.swift
mkdir -p "$widgets/Contents/Resources"
ls "$root"/widgets/*.swift > "$work/sources"
echo "$work/ZuujisWidgets.swiftconstvalues" > "$work/constants"
DEVELOPER_DIR="$developer" xcrun appintentsmetadataprocessor \
    --output "$widgets/Contents/Resources" \
    --toolchain-dir "$developer/Toolchains/XcodeDefault.xctoolchain" \
    --module-name ZuujisWidgets --sdk-root "$sdk" --platform-family macOS --deployment-target 14.0 \
    --xcode-version "$(DEVELOPER_DIR="$developer" xcodebuild -version | awk '/Build version/ {print $3}')" \
    --target-triple "$arch-apple-macos14.0" --binary-file "$widgets/Contents/MacOS/ZuujisWidgets" \
    --source-file-list "$work/sources" --swift-const-vals-list "$work/constants"
test -s "$widgets/Contents/Resources/Metadata.appintents/extract.actionsdata"
cat > "$widgets/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>com.zuujis.desktop.widgets</string>
    <key>CFBundleName</key>
    <string>ZuujisWidgets</string>
    <key>CFBundleDisplayName</key>
    <string>Zuujis</string>
    <key>CFBundleExecutable</key>
    <string>ZuujisWidgets</string>
    <key>CFBundlePackageType</key>
    <string>XPC!</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>DTPlatformName</key>
    <string>macosx</string>
    <key>DTPlatformVersion</key>
    <string>$sdk_version</string>
    <key>DTSDKName</key>
    <string>macosx$sdk_version</string>
    <key>CFBundleSupportedPlatforms</key>
    <array>
        <string>MacOSX</string>
    </array>
    ${group:+<key>ZuujisGroup</key><string>$group</string>}
    <key>NSWidgetWantsLocation</key>
    <true/>
    <key>NSLocationUsageDescription</key>
    <string>The Weather widget shows the weather where you are.</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSExtension</key>
    <dict>
        <key>NSExtensionPointIdentifier</key>
        <string>com.apple.widgetkit-extension</string>
    </dict>
</dict>
</plist>
PLIST
cp "$root/widgets/widgets.entitlements" "$work/widgets.entitlements"
if [ -n "$group" ]; then
    plutil -insert 'com\.apple\.security\.application-groups' -json "[\"$group\"]" "$work/widgets.entitlements"
fi
codesign --force --options runtime --sign "${CODESIGN_ID:--}" \
    --entitlements "$work/widgets.entitlements" "$widgets"
