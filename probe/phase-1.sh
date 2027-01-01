#!/bin/bash
# Round 1: the app of the branch's head built, and meanwhile a phone opened and what the rounds after it need fetched.
set -euo pipefail
git log -1 --format='the commit under test: %H %s' | tee "$OUT/head.txt"
mkdir -p "$RUNNER_TEMP/old" host/target/debug
(gh run download 53097524234 -R leepokai/Codync -n ios-e2e-host -D host/target/debug && chmod +x host/target/debug/codync-host) & host=$!
gh run download 53159693011 -R leepokai/Codync -n ios-e2e-app -D "$RUNNER_TEMP/old" & old=$!
node tools/maestro-install.mjs > "$OUT/maestro-install.log" 2>&1 & maestro=$!
DEVICE=$(node tools/ios-simulator.mjs start)
echo "$DEVICE" > "$RUNNER_TEMP/device"
echo "$(date -u +%T) phone $DEVICE"
command -v xcodegen > /dev/null || brew install xcodegen > /dev/null
python3 tools/trust-swift-plugins.py
xcodegen generate --spec apps/project.yml > /dev/null
BUILD=$(xcrun simctl create "Codync build" "iPhone 17")
xcodebuild build -project apps/Codync.xcodeproj -scheme "iOS Dev" -configuration DevDebug \
  -destination "id=$BUILD" -derivedDataPath build/dd -quiet \
  COMPILER_INDEX_STORE_ENABLE=NO CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= > "$RUNNER_TEMP/build.log" 2>&1 || { tail -60 "$RUNNER_TEMP/build.log"; exit 1; }
echo "$(date -u +%T) built"
app=$(find build/dd/Build/Products/DevDebug-iphonesimulator -maxdepth 1 -name '*.app' | head -1)
echo "$PWD/$app" > "$RUNNER_TEMP/app-path"
xcrun simctl install "$DEVICE" "$app"
wait "$host"; wait "$old"; wait "$maestro"
tools/ci-e2e-host.sh
echo "$(date -u +%T) ready"
