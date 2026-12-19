#!/bin/sh
# Builds "Zuujis Files Test.app" into dist/. CODESIGN_ID and TEAM_ID sign it as the person building;
# without them it is signed ad hoc.
set -eu
cd "$(dirname "$0")"
app="dist/Zuujis Files Test.app"
ext="$app/Contents/PlugIns/ZuujisFilesTest.appex"
rm -rf dist
mkdir -p "$app/Contents/MacOS" "$ext/Contents/MacOS"
group="${TEAM_ID:+$TEAM_ID.}com.zuujis.filestest"
identity="${CODESIGN_ID:--}"
xcrun swiftc -O -swift-version 5 -target "$(uname -m)-apple-macos14.0" \
    -o "$app/Contents/MacOS/ZuujisFilesTest" App.swift
xcrun swiftc -O -parse-as-library -application-extension -swift-version 5 -module-name ZuujisFilesExt \
    -target "$(uname -m)-apple-macos14.0" -Xlinker -e -Xlinker _NSExtensionMain \
    -o "$ext/Contents/MacOS/ZuujisFilesExt" Extension.swift Probe.swift

plist() {
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0"><dict>%s</dict></plist>\n' "$1"
}
key() {
    printf '<key>%s</key><string>%s</string>' "$1" "$2"
}
common="$(key CFBundleShortVersionString 0.1)$(key CFBundleVersion 1)$(key LSMinimumSystemVersion 14.0)$(key ZuujisGroup "$group")"
plist "$common$(key CFBundleIdentifier com.zuujis.filestest)$(key CFBundleName 'Zuujis Files Test')$(key CFBundleExecutable ZuujisFilesTest)$(key CFBundlePackageType APPL)<key>LSUIElement</key><true/>" > "$app/Contents/Info.plist"
plist "$common$(key CFBundleIdentifier com.zuujis.filestest.provider)$(key CFBundleName ZuujisFilesExt)$(key CFBundleDisplayName 'Zuujis Test')$(key CFBundleExecutable ZuujisFilesExt)$(key CFBundlePackageType 'XPC!')<key>NSExtension</key><dict>$(key NSExtensionPointIdentifier com.apple.fileprovider-nonui)$(key NSExtensionPrincipalClass ZuujisFilesExt.Extension)$(key NSExtensionFileProviderDocumentGroup "$group")<key>NSExtensionFileProviderSupportsEnumeration</key><true/></dict>" > "$ext/Contents/Info.plist"

shared="<key>com.apple.security.application-groups</key><array><string>$group</string></array>"
plist "<key>com.apple.security.app-sandbox</key><true/><key>com.apple.security.network.client</key><true/>$shared" > dist/extension.entitlements
plist "$shared" > dist/app.entitlements
codesign --force --options runtime --sign "$identity" --entitlements dist/extension.entitlements "$ext"
codesign --force --options runtime --sign "$identity" --entitlements dist/app.entitlements "$app"
codesign --verify --deep --strict "$app"
echo "built $app"
