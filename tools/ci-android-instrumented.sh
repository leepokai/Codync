#!/usr/bin/env bash
# The Android instrumented suite (apps/android/app/src/androidTest) on CI's emulator (.github/workflows/mobile-e2e.yml),
# from the APKs the build job made: `am instrument`, as apps/android/README.md runs it, since Gradle's connected run
# would build them again. The Live* suites skip themselves without the arguments that point them at a fixture host.
# Usage: tools/ci-android-instrumented.sh <app.apk> <test.apk> <output file>
set -euo pipefail
app=$1 tests=$2 out=$3
adb install -r -g "$app"
adb install -r -g "$tests"
# `am instrument` exits 0 whatever the tests did: the summary line says. "OK (n tests)" only when every test passed.
adb shell am instrument -w com.pokai.Codync.android.dev.test/androidx.test.runner.AndroidJUnitRunner | tee "$out"
grep -qE '^OK \([0-9]+ tests?\)' "$out"
