#!/bin/sh
# Build and run the tests with a fake API in the same process. No network, keychain or Finder.
set -eu
root=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cache=${SWIFT_MODULE_CACHE_PATH:-"$work/modules"}
xcrun swiftc -swift-version 5 -parse-as-library -suppress-warnings -module-cache-path "$cache" -o "$work/tests" \
    "$root"/Shared/*.swift "$root"/Provider/Item.swift "$root"/Tests/*.swift
"$work/tests"
