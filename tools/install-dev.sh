#!/usr/bin/env bash
# Install this checkout's Codync Dev everywhere the user tests it: this Mac, the connected iPhone and the Mac mini.
# Touches only Codync Dev (com.pokai.Codync.dev, host com.pokai.codync.dev.host, port 19223); data directories stay.
# The iPhone is best-effort: tried once, and a phone that is away, locked (CoreDevice 4016) or unreachable is reported
# as skipped, never retried or waited for, and never makes the run fail. Only this Mac and the Mac mini can fail it.
# Every iPhone build is also published for over-the-air install over the tailnet (tools/ios-ota.sh); a phone that
# wasn't installed gets the address of its install page in the report, to open from anywhere.
# Run on the Mac mini itself, this Mac is the Mac mini: it is installed once, without ssh.
# Usage: tools/install-dev.sh   (IPHONE_UDID=<udid> picks the phone when more than one is connected)
set -euo pipefail

APP_NAME="Codync Dev"
IOS_BUNDLE_ID=com.pokai.Codync.ios.dev
HOST_LABEL=com.pokai.codync.dev.host
PORT=19223

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
app="$root/apps/desktop/dist/mac-arm64/$APP_NAME.app"
logs=$(mktemp -d)
failed=()

# --- Codync Screen first, on its own ---
# It and the iPhone app are Xcode builds of one project into one build/dd, which takes one build at a time (the second
# fails: "database is locked", or a package the first is still fetching), and the iPhone's xcodegen rewrites that
# project. This Mac's app needs Codync Screen and it takes seconds, so it goes first; the iPhone app then builds beside
# everything else.
screen_ok=1
node apps/desktop/tools/native-screen.mjs dev || screen_ok=""

# --- iPhone: built in the background while the desktop app builds; best-effort, its log's last line is its report ---
ios_app="$root/build/dd/Build/Products/DevDebug-iphoneos/$APP_NAME.app"
# The connected phone's UDID, or nothing; a failing lookup only means no phone and must not stop the run.
connected_iphone() {
  xcrun devicectl --timeout 20 list devices --json-output /dev/stdout 2>/dev/null \
    | jq -r '[(.result.devices // [])[] | select(.hardwareProperties.reality == "physical" and .hardwareProperties.platform == "iOS"
        and .connectionProperties.tunnelState == "connected")][0].hardwareProperties.udid // empty' 2>/dev/null || true
}
udid=${IPHONE_UDID:-$(connected_iphone)}
# Why devicectl refused, from its output (a locked phone answers error 4016); anything else stays in the log.
iphone_reason() {
  if grep -qE '(error |Code=)4016([^0-9]|$)' "$1" || grep -qiw locked "$1"; then echo locked
  elif grep -qiE 'timed out|not connected|disconnected|unreachable|could not connect' "$1"; then echo 'not reachable'
  else echo 'devicectl failed, see log'
  fi
}
# Why the OTA publish failed: its whole stderr into this log, its last non-empty line for the report's iPhone line;
# with no stderr (a crash), its exit status.
ota_failure() {
  local status=$1 last
  cat "$logs/ota.log" >&2
  last=$(grep -v '^[[:space:]]*$' "$logs/ota.log" | tail -n 1)
  echo "OTA publish failed: ${last:-exit $status, no message}"
}
install_iphone() {
  # xcodegen rewrites the project file; put it back when this checkout had it clean, so the tree stays as found.
  local clean=0 built=0 out="$logs/devicectl.log" link
  git diff --quiet -- apps/Codync.xcodeproj && clean=1
  xcodegen generate --spec apps/project.yml >/dev/null || { echo "skipped: xcodegen failed (log above)"; return; }
  tools/xcodebuild.sh build -project apps/Codync.xcodeproj -scheme "iOS Dev" -configuration DevDebug \
    -derivedDataPath build/dd -destination generic/platform=iOS -quiet || built=$?
  if ((clean)); then git checkout -- apps/Codync.xcodeproj; fi
  if ((built)); then echo "skipped: build failed (log above)"; return; fi
  link=$(tools/ios-ota.sh "$ios_app" 2>"$logs/ota.log") || link=$(ota_failure $?)
  if [[ -z $udid ]]; then echo "not connected; install over the tailnet: $link"; return; fi
  # One try each, with a timeout, so an away or locked phone never holds up the run.
  if ! xcrun devicectl --timeout 120 device install app --device "$udid" "$ios_app" 2>&1 | tee "$out"; then
    echo "skipped: $(iphone_reason "$out"); install over the tailnet: $link"
  elif ! xcrun devicectl --timeout 30 device process launch --terminate-existing --device "$udid" "$IOS_BUNDLE_ID" 2>&1 | tee "$out"; then
    echo "installed, not launched: $(iphone_reason "$out")"
  else
    echo "installed and launched"
  fi
}
install_iphone >"$logs/iphone.log" 2>&1 &
iphone_pid=$!

# This Mac is the Mac mini when it is one and `ssh -G` finds no `HostName` for `mac-mini` (the development Mac reaches
# the Mac mini through a `Host mac-mini` entry, which must carry its `HostName`, so a development Mac that is also a
# Mac mini still installs over ssh).
this_mac_is_mac_mini() {
  [[ $(ssh -G mac-mini 2>/dev/null | awk '$1 == "hostname" { print $2 }') == mac-mini ]] &&
    system_profiler -json SPHardwareDataType 2>/dev/null | jq -e '.SPHardwareDataType[0].machine_name == "Mac mini"' >/dev/null
}

# --- This Mac: build first, so the old app and host keep running through the build and stay up if it fails ---
local_health=""
install_mac() {
  # Called from ||, where set -e is off: every step chains with &&.
  local host_sha
  host_sha=$(shasum -a 256 "$app/Contents/Resources/codync-host" | cut -d' ' -f1) || return
  "$root/tools/stop-desktop.sh" "/Applications/$APP_NAME.app" || return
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
if [[ -n $screen_ok ]] && (cd apps/desktop && CODYNC_SCREEN_BUILT=1 npm run dist:mac:dev); then
  mac_ok=""
  if install_mac; then mac_ok=1; else failed+=("this Mac: install failed (see above)"); fi
  # --- Mac mini: the same build ---
  if [[ ${1:-} != --direct ]] && this_mac_is_mac_mini; then
    if [[ -n $mac_ok ]]; then
      echo "installed on this Mac (this Mac is the Mac mini)" >"$logs/mini.log"
    else
      echo "failed: this Mac is the Mac mini (see this Mac)" >"$logs/mini.log"
    fi
  else
    mini_args=(--no-build)
    if [[ ${1:-} == --direct ]]; then mini_args=(--direct --no-build); fi
    tools/install-dev-mac-mini.sh "${mini_args[@]}" >"$logs/mini.log" 2>&1 || failed+=("Mac mini: see $logs/mini.log")
  fi
else
  failed+=("this Mac: build failed (see above)")
  echo "skipped: this Mac's build failed" >"$logs/mini.log"
fi

wait "$iphone_pid" || true

echo
echo "this Mac: ${local_health:-failed}"
echo "Mac mini: $(grep -h '^installed on' "$logs/mini.log" || tail -n 3 "$logs/mini.log")"
echo "iPhone:   $(tail -n 1 "$logs/iphone.log") (best-effort, log: $logs/iphone.log)"
if ((${#failed[@]})); then
  printf 'failed: %s\n' "${failed[@]}" >&2
  exit 1
fi
