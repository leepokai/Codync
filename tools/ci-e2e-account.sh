#!/usr/bin/env bash
# First-run setup signed in to an account with no computer (computer-choice-empty.yaml), on the CI emulator: a Clerk
# test account of this run's own, deleted afterwards. Needs CODYNC_CLERK_SECRET_KEY (not on fork pull requests) and
# runs last, since it clears the app.
set -euo pipefail
cd "$(dirname "$0")/.."
name="ci-${GITHUB_RUN_ID:?}-${GITHUB_RUN_ATTEMPT:?}-$RANDOM$RANDOM"
mkdir -p "$HOME/.codync-dev-$name"
echo '{}' > "$HOME/.codync-dev-$name/sandbox.json"
cleanup() {
  node -e 'import("./apps/desktop/tools/dev-account.mjs").then((m) => m.deleteTestAccount(process.argv[1]))' "$name"
}
trap cleanup EXIT
serial=$(adb devices | awk '$2 == "device" { print $1; exit }')
adb -s "$serial" shell pm clear com.pokai.Codync.android.dev
node apps/desktop/tools/phone-account.mjs --android "$serial" --name "$name"
node tools/maestro-run.mjs --retries 1 --flows computer-choice-empty.yaml
