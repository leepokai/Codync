"""Self-check for ci-gradle.sh with a fake gradlew and sleep: python3 tools/ci-gradle-test.py"""

import os
import pathlib
import subprocess
import tempfile

SCRIPT = pathlib.Path(__file__).with_name("ci-gradle.sh").resolve()
# The fake gradlew prints line N of $ANSWERS on its Nth run, logs its arguments and exits 1 unless the line says ok.
GRADLEW = """#!/usr/bin/env bash
echo "$*" >> calls
line=$(sed -n "$(wc -l < calls | tr -d ' ')p" "$ANSWERS")
echo "$line"
[ "$line" = ok ]
"""


def run(*answers):
    """(exit code, output, the gradlew calls, the sleeps) of ci-gradle.sh :app:test with gradlew answering `answers`."""
    with tempfile.TemporaryDirectory() as d:
        root = pathlib.Path(d)
        (root / "answers").write_text("\n".join(answers) + "\n")
        for name, body in (("gradlew", GRADLEW), ("bin/sleep", 'echo "$1" >> "$SLEEPS"\n')):
            path = root / name
            path.parent.mkdir(exist_ok=True)
            path.write_text(body if body.startswith("#!") else "#!/usr/bin/env bash\n" + body)
            path.chmod(0o755)
        env = {**os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}", "RUNNER_TEMP": d,
               "ANSWERS": str(root / "answers"), "SLEEPS": str(root / "sleeps")}
        out = subprocess.run(["bash", str(SCRIPT), ":app:test"], cwd=root, env=env, capture_output=True, text=True)
        read = lambda name: (root / name).read_text().splitlines() if (root / name).exists() else []  # noqa: E731
        return out.returncode, out.stdout, read("calls"), read("sleeps")


# A test, lint or compile failure runs once: a second try can't turn a flaky test green.
code, out, calls, sleeps = run("FAILURE: There were failing tests")
assert (code, calls, sleeps) == (1, [":app:test"], []), (code, calls, sleeps)
assert "::error" not in out
# A failed download is retried with --refresh-dependencies after a minute, and the retry's success is the result.
code, out, calls, sleeps = run("Could not GET 'https://repo.maven.apache.org/x'. Received status code 429", "ok")
assert (code, calls, sleeps) == (0, [":app:test", "--refresh-dependencies :app:test"], ["60"]), (code, calls, sleeps)
# A download that still fails after three tries keeps its failure and leaves the annotation the gate reads as infra.
code, out, calls, sleeps = run(*["Could not resolve com.example:lib:1.0"] * 3)
assert (code, len(calls), sleeps) == (1, 3, ["60", "120"]), (code, calls, sleeps)
assert "::error title=Dependency download failed::Could not resolve com.example:lib:1.0" in out
# A retry whose download got through but whose tests then fail stops there, as a test failure.
code, out, calls, sleeps = run("Received status code 503", "FAILURE: There were failing tests")
assert (code, len(calls), sleeps) == (1, 2, ["60"]) and "::error" not in out, (code, calls, sleeps)
print("ok")
