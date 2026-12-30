"""Self-check for ci-android-instrumented.sh with a fake adb and sleep: python3 tools/ci-android-instrumented-test.py"""

import os
import pathlib
import subprocess
import tempfile

SCRIPT = pathlib.Path(__file__).with_name("ci-android-instrumented.sh").resolve()
# The fake adb logs its command and the APK. Its Nth install says answers/N (the last one again once they run out) and
# fails unless that is a success; the tests themselves pass.
ADB = """#!/usr/bin/env bash
if [ "$1" != install ]; then echo tests >> calls; echo "OK (3 tests)"; exit; fi
echo "$4" >> calls
n=$(grep -c apk calls)
[ -e "answers/$n" ] || n=$(ls answers | wc -l | tr -d ' ')
echo "Performing Streamed Install"
grep -q Success "answers/$n" && exec cat "answers/$n"
cat "answers/$n" >&2
exit 1
"""


def run(*answers):
    """(exit code, output, what adb was asked for, the sleeps) with adb's installs answering `answers`."""
    with tempfile.TemporaryDirectory() as d:
        root = pathlib.Path(d)
        for name, body in {"bin/adb": ADB, "bin/sleep": '#!/usr/bin/env bash\necho "$1" >> sleeps\n'}.items():
            (root / name).parent.mkdir(exist_ok=True)
            (root / name).write_text(body)
            (root / name).chmod(0o755)
        (root / "answers").mkdir()
        for n, answer in enumerate(answers, 1):
            (root / "answers" / str(n)).write_text(answer + "\n")
        env = {**os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}"}
        out = subprocess.run(["bash", str(SCRIPT), "app.apk", "tests.apk", "out.txt"], cwd=root, env=env, capture_output=True, text=True)
        read = lambda name: (root / name).read_text().splitlines() if (root / name).exists() else []  # noqa: E731
        return out.returncode, out.stdout + out.stderr, read("calls"), read("sleeps")


# Both APKs go on, then the tests run.
code, out, calls, sleeps = run("Success")
assert (code, calls, sleeps) == (0, ["app.apk", "tests.apk", "tests"], []), (code, out, calls, sleeps)
# No answer once: what adb says then (the first is both red jobs' own line), and the install after it counts.
for lost in ("adb: failed to install app.apk: ", "adb: connect error for write: closed", "adb: device offline",
             "adb: no devices/emulators found", "adb: device 'emulator-5554' not found"):
    code, out, calls, sleeps = run(lost, "Success")
    assert (code, calls, sleeps) == (0, ["app.apk", "app.apk", "tests.apk", "tests"], ["2"]), (lost, code, out, calls, sleeps)
# An APK the device refuses, or that isn't there, fails at once and says why; no test runs. So does one whose refusal
# holds the words of a lost device, or comes after them.
for refused in ("adb: failed to install app.apk: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match]",
                "adb: failed to install app.apk: Failure [INSTALL_FAILED_INTERNAL_ERROR: device offline]",
                "adb: failed to run abb_exec. Error: device offline\n"
                "adb: failed to install app.apk: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match]",
                "adb: failed to stat app.apk: No such file or directory"):
    code, out, calls, sleeps = run(refused)
    assert (code, calls, sleeps) == (1, ["app.apk"], []) and refused in out, (code, out, calls, sleeps)
# So does one refused once the emulator answers.
code, out, calls, sleeps = run("adb: device offline", "adb: failed to install app.apk: Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]")
assert (code, calls, sleeps) == (1, ["app.apk"] * 2, ["2"]), (code, out, calls, sleeps)
# An emulator that never answers ends the job after two minutes, and no test runs.
code, out, calls, sleeps = run("adb: failed to install app.apk: ")
assert (code, calls, sleeps) == (1, ["app.apk"] * 60, ["2"] * 59), (code, len(calls), len(sleeps))
assert "Still no answer from the emulator after 2 minutes" in out, out
print("ok")
