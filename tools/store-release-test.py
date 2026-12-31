"""Only a merge bringing the published store notes back from main can carry them into dev."""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


env = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
env |= {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
for role in ("AUTHOR", "COMMITTER"):
    env[f"GIT_{role}_NAME"] = "Store test"
    env[f"GIT_{role}_EMAIL"] = "test@example.com"


def run(*args):
    return subprocess.run(args, cwd=root, env=env, check=True, capture_output=True, text=True).stdout.strip()


def rejected():
    result = subprocess.run([sys.executable, "tools/store_release.py", "--unwritten", "dev"],
                            cwd=root, env=env, capture_output=True, text=True)
    assert result.returncode == 1 and "WhatsNew.md" in result.stderr, result


with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / "tools").mkdir()
    shutil.copy(Path(__file__).with_name("store_release.py"), root / "tools")
    run("git", "init", "-q", "-b", "release")
    notes = [root / "apps" / app / "WhatsNew.md" for app in ("ios", "android")]
    for path in notes:
        path.parent.mkdir(parents=True)
        path.write_text("## 1.0.0\n")
    run("git", "add", "apps")
    run("git", "commit", "-qm", "base")
    run("git", "branch", "dev", "HEAD")
    for path in notes:
        path.write_text("## 2.0.0\n")
    run("git", "commit", "-qam", "release")
    # A PR copying the same text without merging the release still fails.
    other = run("git", "commit-tree", "HEAD^{tree}", "-p", "dev", "-m", "another commit")
    run("git", "update-ref", "refs/remotes/origin/main", other)
    run("git", "tag", "v1.9.0", other)
    rejected()
    run("git", "update-ref", "refs/remotes/origin/main", "HEAD")
    rejected()  # Untagged main.
    run("git", "tag", "v2.0.0")
    run(sys.executable, "tools/store_release.py", "--unwritten", "dev")
    notes[0].write_text("## 2.0.0\nExtra bullet\n")
    rejected()
    run("git", "commit", "-qam", "other changes")
    run("git", "branch", "-f", "dev", "HEAD")
    notes[0].write_text("## 2.0.0\n")
    rejected()  # Reverting to previously merged notes is not a back-merge.
print("ok: only unmodified notes carried from a new release pass")
