#!/bin/sh
# Xcode Cloud runs this after cloning (it must sit beside apps/Codync.xcodeproj). Its builds can't answer Xcode's
# package plugin trust prompt, so the plugins we reviewed are trusted first; any other stops the archive:
# docs/guides/dependency-updates.md#package-plugins.
set -eu
python3 "$(dirname "$0")/../../tools/trust-swift-plugins.py"
