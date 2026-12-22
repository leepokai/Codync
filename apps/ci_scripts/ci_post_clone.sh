#!/bin/sh
# Xcode Cloud runs this after cloning (it must sit beside apps/Codync.xcodeproj). Its builds can't answer
# Xcode's package plugin trust prompt, so SwiftTerm's build-tool plugin would stop the archive:
# docs/guides/dependency-updates.md#package-plugins.
set -eu
defaults write com.apple.dt.Xcode IDESkipPackagePluginFingerprintValidatation -bool YES
