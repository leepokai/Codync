#!/usr/bin/env bash
# The Android instrumented suite (apps/android/app/src/androidTest) on CI's emulator (.github/workflows/android-e2e.yml),
# from the APKs the build job made: `am instrument`, as apps/android/README.md runs it, since Gradle's connected run
# would build them again. The Live* suites skip themselves without the arguments that point them at a fixture host, and
# the tests tools/ci-android-instrumented-skip.txt lists are left out (it says why).
# Usage: tools/ci-android-instrumented.sh <app.apk> <test.apk> <output file> [Class,Class#method: these alone]
set -euo pipefail
app=$1 tests=$2 out=$3 only=${4:-}
adb install -r -g "$app"
adb install -r -g "$tests"
skip=$(awk -v pkg=com.codync.android '!/^#/ && NF { printf "%s%s.%s", (n++ ? "," : ""), pkg, $1 }' "$(dirname "$0")/ci-android-instrumented-skip.txt")
# `am instrument` exits 0 whatever the tests did: the summary line says. "OK (n tests)" only when every test passed.
[ -z "$only" ] || only=com.codync.android.${only//,/,com.codync.android.}
adb shell am instrument -w ${skip:+-e notClass "$skip"} ${only:+-e class "$only"} com.pokai.Codync.android.dev.test/androidx.test.runner.AndroidJUnitRunner | tee "$out"
grep -qE '^OK \([0-9]+ tests?\)' "$out"
