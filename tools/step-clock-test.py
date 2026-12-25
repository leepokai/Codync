"""Self-check for step-clock.py: python3 tools/step-clock-test.py"""

import importlib.util
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True

if os.name != "posix":
    sys.exit("step-clock.py runs on macOS and Linux only")

SCRIPT = pathlib.Path(__file__).with_name("step-clock.py")
spec = importlib.util.spec_from_file_location("step_clock", SCRIPT)
clock = importlib.util.module_from_spec(spec)
spec.loader.exec_module(clock)


def call(folder, *args):
    done = subprocess.run([sys.executable, str(SCRIPT), *args], capture_output=True, text=True, cwd=folder)
    return done.returncode, done.stdout.strip()


with tempfile.TemporaryDirectory() as temp:
    # A linked worktree, as every change has: its clock is in its own git folder, found from any folder in it.
    git, tree = pathlib.Path(temp, "main", ".git", "worktrees", "x"), pathlib.Path(temp, "x")
    git.mkdir(parents=True)
    (tree / "host").mkdir(parents=True)
    (tree / ".git").write_text(f"gitdir: {git}\n")
    file = git / "step-clock.jsonl"

    def ago(minutes, limit, *spans):
        """A step that started so many minutes ago; the spans are minutes ago too."""
        now = time.time()
        lines = [{"step": "gate-fix:1", "minutes": limit, "started": now - minutes * 60}]
        file.write_text("".join(json.dumps(line) + "\n" for line in lines + [[now - a * 60, now - b * 60] for a, b in spans]))

    assert call(tree) == (0, "STEP none")
    assert call(tree / "host", "start", "gate-fix:1", "40") == (0, "STEP gate-fix:1 worked=0m left=39m queued=0m")
    assert file.exists()

    # A step 40 minutes long by the clock on the wall, more than half of them in the queue.
    ago(41, 40, (31, 18), (12, 2))
    assert call(tree) == (0, "STEP gate-fix:1 worked=18m left=21m queued=23m"), call(tree)
    assert call(tree, "queued", "gate-fix:1") == (0, "23")
    assert call(tree, "queued", "e2e:1") == (0, "0"), "another step's wait is not this one's"
    # As much work ends it.
    ago(64, 40, (31, 18), (12, 2))
    assert call(tree) == (1, "STEP gate-fix:1 over worked=41m limit=40m queued=23m"), call(tree)
    # Two waits at once count once, and none from before the step.
    ago(20, 40, (30, 10), (15, 5))
    assert call(tree, "queued", "gate-fix:1") == (0, "15")
    # A queue that never moves ends the step too.
    ago(165, 40, (164, 0))
    code, out = call(tree)
    assert code == 1 and out.endswith("queued=120m"), out
    # A step long gone says nothing about today's work.
    ago(300, 40)
    assert call(tree) == (0, "STEP none")
    # A new step starts afresh.
    ago(64, 40, (31, 18))
    assert call(tree, "start", "docs", "20")[1] == "STEP docs worked=0m left=19m queued=0m"

    clock.held_up(pathlib.Path(temp), 0, 1)  # outside a worktree there is no clock, and nothing breaks
    assert call(tree, "start", "docs", "soon")[0] == 64

print("step-clock: all checks passed")
