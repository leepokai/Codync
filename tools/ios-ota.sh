#!/usr/bin/env bash
# Publish an iOS Dev build for over-the-air install from anywhere on the tailnet, and print the address of its install
# page. Packs the signed .app (development profile: only the registered iPhones can install it) into an IPA with its
# itms-services manifest and a page with the install button in ~/.codync-ota, served by a localhost-only static server
# (launchd agent) behind Tailscale Serve on https port 8443: tailnet only, never Funnel. The Mac App Store/standalone
# Tailscale is sandboxed and can't serve a folder itself, hence the local server.
# Usage: tools/ios-ota.sh <path/to/App.app>
set -euo pipefail

app=${1:?usage: tools/ios-ota.sh <path/to/App.app>}
dir="$HOME/.codync-ota"
label=com.pokai.codync.dev.ota
local_port=18443
https_port=8443
plist="$HOME/Library/LaunchAgents/$label.plist"

# The Tailscale CLI: `tailscale` on PATH, else the app's own binary, called by its full path (a symlink to it crashes:
# the app checks the name it runs under). `type -P` accepts only a file on PATH, never a shell function or alias.
if tailscale_cli=$(type -P tailscale); then
  :
elif [[ -x /Applications/Tailscale.app/Contents/MacOS/Tailscale ]]; then
  tailscale_cli=/Applications/Tailscale.app/Contents/MacOS/Tailscale
else
  echo "no Tailscale CLI: install Tailscale (app or brew) and sign in to the tailnet" >&2
  exit 1
fi

host=$("$tailscale_cli" status --json | jq -er '.Self.DNSName | rtrimstr(".")')
url="https://$host:$https_port"
info() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Info.plist"; }
bundle_id=$(info CFBundleIdentifier)
version=$(info CFBundleShortVersionString)
title=$(info CFBundleName)

# IPA = the .app inside Payload/, signature untouched. The files are staged inside the served folder, then moved into
# place, so the server never hands out a half-written one.
mkdir -p "$dir"
stage=$(mktemp -d "$dir/.stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/Payload"
ditto "$app" "$stage/Payload/$(basename "$app")"
(cd "$stage" && zip -qry app.ipa Payload)
cat >"$stage/manifest.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>items</key><array><dict>
  <key>assets</key><array><dict>
    <key>kind</key><string>software-package</string>
    <key>url</key><string>$url/app.ipa</string>
  </dict></array>
  <key>metadata</key><dict>
    <key>bundle-identifier</key><string>$bundle_id</string>
    <key>bundle-version</key><string>$version</string>
    <key>kind</key><string>software</string>
    <key>title</key><string>$title</string>
  </dict>
</dict></array></dict></plist>
EOF
# The address to give is this page's: Codync's chat, like most apps, opens web links only, never an itms-services one.
cat >"$stage/index.html" <<EOF
<!doctype html>
<html lang="zh-Hant"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>$title</title>
<style>
:root{color-scheme:light dark}
body{margin:0;min-height:100vh;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;font:17px/1.5 -apple-system,system-ui,sans-serif;text-align:center;padding:24px;box-sizing:border-box}
a{display:inline-block;padding:14px 28px;border-radius:999px;background:CanvasText;color:Canvas;text-decoration:none;font-weight:600}
p{margin:0;opacity:.7;font-size:15px}
</style></head>
<body>
<a href="itms-services://?action=download-manifest&amp;url=$url/manifest.plist">安裝 $title</a>
<p>按下後選「安裝」，再回到主畫面等它裝完。</p>
</body></html>
EOF
mv "$stage/app.ipa" "$stage/manifest.plist" "$stage/index.html" "$dir/"

# The server: bound to 127.0.0.1, serving only this folder; kept alive by launchd across logins, and restarted when its
# plist (port or folder) changed.
cat >"$stage/agent.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array>
    <string>/usr/bin/python3</string><string>-m</string><string>http.server</string><string>$local_port</string>
    <string>--bind</string><string>127.0.0.1</string><string>--directory</string><string>$dir</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict></plist>
EOF
if ! cmp -s "$stage/agent.plist" "$plist" || ! launchctl print "gui/$(id -u)/$label" >/dev/null 2>&1; then
  launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
  mkdir -p "$(dirname "$plist")"
  mv "$stage/agent.plist" "$plist"
  launchctl bootstrap "gui/$(id -u)" "$plist"
fi
"$tailscale_cli" serve --bg --https="$https_port" "http://127.0.0.1:$local_port" >/dev/null

echo "$url/"
