#!/usr/bin/env python3
"""python3 tools/seed-worktree-test.py: checks tools/seed-worktree.py and .githooks/post-checkout on scratch repos."""

import fcntl
import importlib.util
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("seed_worktree", ROOT / "tools/seed-worktree.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

# Lists and patterns.
assert mod.patterns("# c\n\nhost/target/debug/\n  !keep\n") == ["host/target/debug/", "!keep"]
assert mod.prefix("/host/target/debug/") == "host/target/debug"
assert mod.prefix("vendor/**/config.json") == "vendor"
assert mod.prefix("**/x") == ""
assert mod.prefix("!x") is None
listed = "\0".join(["100644 aaa 0\tsrc/main.rs", "120000 bbb 0\tlink", "100755 ccc 0\tdir with space/run.sh", ""])
assert mod.blobs(listed) == {"src/main.rs": "aaa", "dir with space/run.sh": "ccc"}, "a link's time is its own"
assert mod.changed(":100644 100644 a b M\0 lead.rs\0:100644 000000 c d D\0gone.rs\0") == {" lead.rs", "gone.rs"}
assert mod.checkouts("worktree /repo\0HEAD a\0\0worktree /w/a b\0HEAD b\0detached\0\0") == ["/repo", "/w/a b"]
assert mod.names_source("# env-dep:CARGO_MANIFEST_DIR=/w/old/host\n", "/w/old", "/w/old/host/target/debug")
assert not mod.names_source("# env-dep:OUT_DIR=/w/old/host/target/debug/build/x/out\n", "/w/old",
                            "/w/old/host/target/debug"), "OUT_DIR moves with the cloned folder"

if sys.platform != "darwin":
    print("seed-worktree: list checks pass (cloning is macOS only)")
    sys.exit(0)


def run(cwd, *args):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    return subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, check=True, env=env)


base = pathlib.Path(tempfile.mkdtemp(prefix="seed-worktree-")).resolve()
try:
    main = base / "main"
    (main / "src").mkdir(parents=True)
    (main / ".githooks").mkdir()
    (main / "tools").mkdir()
    shutil.copy(ROOT / ".githooks/post-checkout", main / ".githooks/post-checkout")
    shutil.copy(ROOT / "tools/seed-worktree.py", main / "tools/seed-worktree.py")
    (main / "src/lib.rs").write_text("pub fn a() {}")
    (main / "src/other.rs").write_text("pub fn b() {}")
    (main / ".gitignore").write_text("target/\n")
    (main / ".worktreeinclude").write_text("# build output\ntarget/debug/\n")
    run(main, "init", "-q")
    run(main, "config", "core.hooksPath", ".githooks")
    run(main, "add", ".")
    run(main, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "first")
    debug = main / "target/debug"
    for d in (".fingerprint/tests-aaa", ".fingerprint/lib-bbb", "deps"):
        (debug / d).mkdir(parents=True)
    (debug / "deps/tests-aaa.d").write_text(f"# env-dep:CARGO_MANIFEST_DIR={main}\n")
    (debug / "deps/lib-bbb.d").write_text(f"# env-dep:OUT_DIR={debug}/build/lib-1/out\n")
    (debug / ".cargo-lock").write_text("")
    old = time.time() - 3600
    for f in ("src/lib.rs", "src/other.rs"):
        os.utime(main / f, (old, old))
    (main / "src/other.rs").write_text("pub fn b() { changed() }")

    # A build holds cargo's lock: nothing is cloned, and the worktree is still made.
    with open(debug / ".cargo-lock", "rb") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        run(main, "worktree", "add", "-q", "--detach", str(base / "busy"))
    assert (base / "busy/src/lib.rs").is_file(), "the worktree is made"
    assert not (base / "busy/target").exists(), "nothing cloned while cargo builds there"
    run(main, "worktree", "remove", "--force", str(base / "busy"))

    new = base / "new"
    made = run(main, "worktree", "add", "-q", "--detach", str(new))
    assert "seed-worktree: cloned target" in made.stderr, made.stderr
    assert (new / "target/debug/deps/lib-bbb.d").is_file(), "the folder is cloned"
    assert not (new / "target/debug/.fingerprint/tests-aaa").exists(), "a unit holding the other path builds again"
    assert (new / "target/debug/.fingerprint/lib-bbb").is_dir(), "one whose paths moved with the folder stays fresh"
    assert (debug / ".fingerprint/tests-aaa").is_dir(), "the other checkout's own build is untouched"
    mtime = lambda p: os.stat(p).st_mtime_ns  # noqa: E731
    assert mtime(new / "src/lib.rs") == mtime(main / "src/lib.rs"), "the same file: the source's time"
    assert mtime(new / "src/other.rs") != mtime(main / "src/other.rs"), "a changed one keeps its own"
    assert run(new, "status", "--porcelain").stdout == "", "the clone is ignored and the files unchanged"

    # A plain checkout in a worktree does nothing.
    quiet = run(new, "checkout", "-q", "--detach", "HEAD")
    assert "seed-worktree" not in quiet.stderr

    # A folder reached through a link is never written through.
    shared = base / "shared-target"
    shared.mkdir()
    linked = base / "linked"
    run(main, "worktree", "add", "-q", "--no-checkout", "--detach", str(linked))
    (linked / "target").symlink_to(shared)
    assert mod.seed(str(linked)) is None or not (shared / "debug").exists()
    assert not (shared / "debug").exists()
    print("seed-worktree: all checks pass")
finally:
    shutil.rmtree(base, ignore_errors=True)
