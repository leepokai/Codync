#!/usr/bin/env bash
# ./gradlew <args>, retried only when a dependency download failed (.github/workflows/android.yml).
# Maven Central answers GitHub's runners with HTTP 429 now and then; a test, lint or compile failure is never retried,
# so a flaky test can't pass on a second try. A download that still fails after three tries leaves an annotation the
# merge gate reads as infrastructure (tools/pr-gate.py INFRA_ANNOTATION), not as a test failure.
set -uo pipefail

log="${RUNNER_TEMP:-/tmp}/gradle.log"
download='Could not (resolve|GET|HEAD|download)|Received status code (429|5[0-9][0-9])|Premature end of Content|Connection reset|(Read|Connect) timed out'
refresh=
for wait in 60 120 0; do
    # shellcheck disable=SC2086 # empty, or the one flag
    ./gradlew $refresh "$@" 2>&1 | tee "$log"
    status=${PIPESTATUS[0]}
    [ "$status" -eq 0 ] && exit 0
    line=$(grep -m1 -E "$download" "$log") || exit "$status"
    [ "$wait" -eq 0 ] && break
    echo "Dependency download failed, retrying in $wait s: $line"
    # sleep-ok: the back-off before retrying a dependency download that failed, which no event signals.
    sleep "$wait"
    # Gradle caches the failed lookup: a plain retry fails again in seconds.
    refresh=--refresh-dependencies
done
echo "::error title=Dependency download failed::$line"
exit "$status"
