#!/usr/bin/env bash
# Install this checkout's Codync Dev everywhere the user tests it: this Mac, the connected iPhone and the Mac mini.
# Touches only Codync Dev (com.pokai.Codync.dev, host com.pokai.codync.dev.host, port 19223); data directories stay.
# Usage: tools/install-dev.sh   (IPHONE_UDID=<udid> picks the phone when more than one is connected)
set -euo pipefail

APP_NAME="Codync Dev"
BUNDLE_ID=com.pokai.Codync.dev
IOS_BUNDLE_ID=com.pokai.Codync.ios.dev
HOST_LABEL=com.pokai.codync.dev.host
PORT=19223

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
app="$root/apps/desktop/dist/mac-arm64/$APP_NAME.app"
logs=$(mktemp -d)
failed=()

# --- iPhone: built in the background while the desktop app builds ---
udid=${IPHONE_UDID:-$(xcrun devicectl list devices --json-output /dev/stdout 2>/dev/null \
  | jq -r '[.result.devices[] | select(.hardwareProperties.reality == "physical" and .hardwareProperties.platform == "iOS"
      and .connectionProperties.tunnelState == "connected")][0].hardwareProperties.udid // empty')}
install_iphone() {
  # xcodegen rewrites the project file; put it back when this checkout had it clean, so the tree stays as found.
  local clean=0 built=0
  git diff --quiet -- apps/Codync.xcodeproj && clean=1
  xcodegen generate --spec apps/project.yml >/dev/null
  tools/xcodebuild.sh build -project apps/Codync.xcodeproj -scheme "iOS Dev" -configuration DevDebug \
    -derivedDataPath build/dd -destination "platform=iOS,id=$udid" -quiet || built=$?
  if ((clean)); then git checkout -- apps/Codync.xcodeproj; fi
  ((built == 0)) || return "$built"
  xcrun devicectl device install app --device "$udid" "build/dd/Build/Products/DevDebug-iphoneos/$APP_NAME.app"
  # A locked phone refuses the launch; the new build is installed either way.
  xcrun devicectl device process launch --terminate-existing --device "$udid" "$IOS_BUNDLE_ID" \
    || echo "installed; unlock the iPhone and open $APP_NAME"
}
if [[ -n $udid ]]; then
  install_iphone >"$logs/iphone.log" 2>&1 &
  iphone_pid=$!
else
  failed+=("iPhone: none connected")
fi

# --- This Mac: build first, so the old app and host keep running through the build and stay up if it fails ---
local_health=""
install_mac() {
  # Called from ||, where set -e is off: every step chains with &&.
  local host_sha
  host_sha=$(shasum -a 256 "$app/Contents/Resources/codync-host" | cut -d' ' -f1) || return
  osascript -e "tell application id \"$BUNDLE_ID\" to quit" 2>/dev/null || true
  pkill -x "$APP_NAME" || true
  launchctl bootout "gui/$(id -u)/$HOST_LABEL" 2>/dev/null || true
  rm -rf "/Applications/$APP_NAME.app" &&
    ditto "$app" "/Applications/$APP_NAME.app" &&
    "/Applications/$APP_NAME.app/Contents/Resources/codync-host" install --port "$PORT" &&
    open -a "/Applications/$APP_NAME.app" || return
  for _ in $(seq 20); do
    if local_health=$(curl -fsS "http://127.0.0.1:$PORT/health" 2>/dev/null) && [[ $local_health == *"$host_sha"* ]]; then return 0; fi
    local_health=""
    sleep 1
  done
  echo "/health never answered with the new host" >&2
  return 1
}
if (cd apps/desktop && npm run dist:mac:dev); then
  install_mac || failed+=("this Mac: install failed (see above)")
  # --- Mac mini: the same build ---
  tools/install-dev-mac-mini.sh --no-build >"$logs/mini.log" 2>&1 || failed+=("Mac mini: see $logs/mini.log")
else
  failed+=("this Mac: build failed (see above)")
  echo "skipped: this Mac's build failed" >"$logs/mini.log"
fi

if [[ -n ${iphone_pid:-} ]]; then
  wait "$iphone_pid" || failed+=("iPhone: see $logs/iphone.log")
fi

echo
echo "this Mac: ${local_health:-failed}"
echo "Mac mini: $(grep -h '^installed on' "$logs/mini.log" || tail -n 3 "$logs/mini.log")"
echo "iPhone:   $([[ -n $udid ]] && tail -n 1 "$logs/iphone.log" || echo 'none connected')"
if ((${#failed[@]})); then
  printf 'failed: %s\n' "${failed[@]}" >&2
  exit 1
fi
