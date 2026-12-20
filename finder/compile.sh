#!/bin/sh
# Link both production executables without signing, loading or running either one.
set -eu
out=${1:?usage: compile.sh OUTPUT_DIRECTORY}
root=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
cache=${SWIFT_MODULE_CACHE_PATH:-"$out/modules"}
target="${ARCH:-$(uname -m)}-apple-macos14.0"
xcrun swiftc -O -swift-version 5 -parse-as-library -module-cache-path "$cache" -target "$target" \
    -o "$out/ZuujisFinder" "$root"/Shared/*.swift "$root"/Host/*.swift
xcrun swiftc -O -swift-version 5 -parse-as-library -application-extension -module-cache-path "$cache" -target "$target" \
    -module-name ZuujisProvider -Xlinker -e -Xlinker _NSExtensionMain \
    -o "$out/ZuujisProvider" "$root"/Shared/*.swift "$root"/Provider/*.swift
