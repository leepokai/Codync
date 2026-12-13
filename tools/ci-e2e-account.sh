#!/usr/bin/env bash
# First-run setup signed in to an account with no computer (computer-choice-empty.yaml), on the CI emulator: a Clerk
# test account of this run's own, which android-e2e.yml's "Delete the test account" step deletes afterwards (even when
# the job fails or is cancelled), so its name is fixed by the run. Needs CODYNC_CLERK_SECRET_KEY (not on fork pull
# requests) and runs last, since it clears the app. Its arguments go to tools/maestro-run.mjs (--results <file>).
set -euo pipefail
cd "$(dirname "$0")/.."
name="ci-${GITHUB_RUN_ID:?}-${GITHUB_RUN_ATTEMPT:?}-android"
mkdir -p "$HOME/.codync-dev-$name"
echo '{}' > "$HOME/.codync-dev-$name/sandbox.json"
serial=$(adb devices | awk '$2 == "device" { print $1; exit }')
adb -s "$serial" shell pm clear com.pokai.Codync.android.dev
node apps/desktop/tools/phone-account.mjs --android "$serial" --name "$name"
node tools/maestro-run.mjs --retries 1 --flows computer-choice-empty.yaml "$@"
