#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest="$1"
flag=()
if [[ "${2:-}" == personal ]];then flag=(-D PERSONAL_CHANNEL);fi
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
app="$stage/LidRelay Control.app"
out="$app/Contents"
mkdir -p "$out/MacOS" "$out/Resources"
cp Info.plist "$out/"
cp -R Resources/en.lproj Resources/ko.lproj Resources/LidRelay.icns "$out/Resources/"
plutil -replace CFBundleIdentifier -string org.lidrelay.maccontrol "$out/Info.plist"
for k in CFBundleDisplayName CFBundleName CFBundleExecutable;do plutil -replace "$k" -string 'LidRelay Control' "$out/Info.plist";done
plutil -insert LidRelayControlRevision -integer 2 "$out/Info.plist"
plutil -remove NSLocalNetworkUsageDescription "$out/Info.plist"
swiftc ${flag[@]+"${flag[@]}"} -D DESKTOP_HOST -target arm64-apple-macos14.0 -swift-version 5 -O -whole-module-optimization Desktop.swift ControlHost/Encoder.swift ControlHost/Stream.swift ControlHost/main.swift -o "$out/MacOS/LidRelay Control"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" "$dest/Control.zip"
