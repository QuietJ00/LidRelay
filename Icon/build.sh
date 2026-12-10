#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
dir=$(mktemp -d)
mkdir "$dir/LidRelay.iconset"
swift Icon/generate.swift "$dir/LidRelay.iconset"
iconutil -c icns "$dir/LidRelay.iconset" -o Resources/LidRelay.icns
rm -r "$dir/LidRelay.iconset"
rmdir "$dir"
