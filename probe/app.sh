#!/usr/bin/env bash
# A probe, never merged: puts one build of the app over the other, with what the phone has kept (its pairing).
#   probe/app.sh <ios-app.tar>
set -euo pipefail
cd "$(dirname "$0")/.."
device=$(node tools/ios-simulator.mjs start | tail -1)
at=$(mktemp -d)
tar -C "$at" -xf "$1"
app=$(find "$at" -maxdepth 1 -name '*.app' | head -1)
xcrun simctl terminate "$device" com.pokai.Codync.ios.dev || true
xcrun simctl install "$device" "$app"
# Which build this is, in the log.
find "$app" -maxdepth 1 -type f \( -name '*.debug.dylib' -o -perm -u+x \) -exec shasum -a 256 {} +
