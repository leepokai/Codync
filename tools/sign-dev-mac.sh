#!/bin/bash
set -euo pipefail
app='dist/mac-universal/Codync Dev.app'
screen="$app/Contents/Library/LoginItems/CodyncDevScreen.app"
resources="$app/Contents/Resources"
team='anchor apple generic and certificate leaf[subject.OU] = "7FUM8A8H72"'
codesign --verify --deep --strict -R="$team and identifier \"com.pokai.Codync.dev\"" "$app"
codesign --verify -R="$team and identifier \"codync-host\"" "$resources/codync-host"
codesign --verify -R="$team and identifier \"com.pokai.Codync.dev.screen\"" "$screen"
test "$(/usr/libexec/PlistBuddy -c 'Print :CodyncTeamID' "$screen/Contents/Info.plist")" = 7FUM8A8H72
for binary in "$app/Contents/MacOS/Codync Dev" "$resources/codync-host" "$resources/codync-speech" "$screen/Contents/MacOS/CodyncDevScreen"; do
  lipo "$binary" -verify_arch arm64 x86_64
done
node -e 'const c=require("./dist/mac-universal/Codync Dev.app/Contents/Resources/account-config.json"); if(c.environment!=="dev"||c.cloudURL!=="https://dev-api.codync.dev")process.exit(1)'
grep -q codync-mac-dev-updater "$resources/app-update.yml"
key="$RUNNER_TEMP/AuthKey_$ASC_KEY_ID.p8"
umask 077
printf '%s\n' "$ASC_PRIVATE_KEY" > "$key"
unset ASC_PRIVATE_KEY
notarize() {
  xcrun notarytool submit "$1" --key "$key" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait --timeout 30m
  xcrun stapler staple "$2"
  xcrun stapler validate "$2"
}
ditto -c -k --keepParent "$app" "$RUNNER_TEMP/app.zip"
notarize "$RUNNER_TEMP/app.zip" "$app"
spctl --assess --type execute -v "$app"
ditto -c -k --keepParent "$app" Codync-Dev.zip
mkdir image
ditto "$app" 'image/Codync Dev.app'
ln -s /Applications image/Applications
hdiutil create -volname 'Codync Dev' -srcfolder image -format UDZO Codync-Dev.dmg
identity=$(security find-identity -v -p codesigning | awk '/Developer ID Application:.*7FUM8A8H72/ {print $2}')
test -n "$identity"
codesign --timestamp --sign "$identity" Codync-Dev.dmg
notarize Codync-Dev.dmg Codync-Dev.dmg
codesign --verify --strict Codync-Dev.dmg
