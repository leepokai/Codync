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
for line in mod.patterns((ROOT / ".worktreeinclude").read_text()):
    assert line.startswith("/"), f"{line}: anchored, so the host's worktree filler passes over it"

if sys.platform != "darwin":
    print("seed-worktree: list checks pass (cloning is macOS only)")
    sys.exit(0)


def run(cwd, *args):
    return subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, check=True, env=mod.ENV)


def commit(cwd, message):
    run(cwd, "add", ".")
    run(cwd, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message)


def mtime(p):
    return os.stat(p).st_mtime_ns


base = pathlib.Path(tempfile.mkdtemp(prefix="seed-worktree-")).resolve()
try:
    main = base / "main"
    include = str(main / ".worktreeinclude")
    (main / "src").mkdir(parents=True)
    (main / ".githooks").mkdir()
    (main / "tools").mkdir()
    shutil.copy(ROOT / ".githooks/post-checkout", main / ".githooks/post-checkout")
    shutil.copy(ROOT / "tools/seed-worktree.py", main / "tools/seed-worktree.py")
    (main / "src/lib.rs").write_text("pub fn a() {}")
    (main / "src/other.rs").write_text("pub fn b() {}")
    (main / ".gitignore").write_text("target/\nsecret.txt\n")
    (main / ".worktreeinclude").write_text("# build output\n/target/debug/\nscratch/\nsrc/lib.rs\n")
    run(main, "init", "-q")
    run(main, "config", "core.hooksPath", ".githooks")
    commit(main, "first")
    first = run(main, "rev-parse", "HEAD").stdout.strip()
    (main / "secret.txt").write_text("key")
    (main / "scratch").mkdir()
    (main / "scratch/notes").write_text("untracked, not ignored")
    debug = main / "target/debug"
    for d in (".fingerprint/tests-aaa", ".fingerprint/lib-bbb", ".fingerprint/bin-ccc", ".fingerprint/bin-eee",
              ".fingerprint/bin-fff", ".fingerprint/bin-ggg", "deps",
              "build/x-1"):
        (debug / d).mkdir(parents=True)
    (debug / "deps/tests-aaa.d").write_text(f"# env-dep:CARGO_MANIFEST_DIR={main}\n")
    (debug / "deps/lib-bbb.d").write_text(f"# env-dep:OUT_DIR={debug}/build/lib-1/out\n")
    (debug / "deps/bin-ccc.d").write_text("# env-dep:CARGO_PKG_VERSION=1.0\n")
    (debug / ".fingerprint/lib-bbb/dep-lib-bbb").write_bytes(b"\x01src/lib.rs\x00" + f"{debug}/build/out.rs".encode())
    (debug / ".fingerprint/bin-ccc/dep-bin-ccc").write_bytes(b"\x02" + f"{main}/data.txt".encode())
    # A unit reading a file of the checkout outside its package (`include_str!("../../data.txt")`), as cargo encodes it.
    reads = [(0, b"src/main.rs", None), (1, f"{main}/src/../data.txt".encode(), (3, b"abc"))]
    encoded = mod.dump_dep_info(reads, [(b"CARGO_PKG_VERSION", b"1.0"), (b"UNSET", None)])
    assert mod.parse_dep_info(encoded) == (reads, [(b"CARGO_PKG_VERSION", b"1.0"), (b"UNSET", None)])
    assert mod.parse_dep_info(encoded + b"x") is None and mod.parse_dep_info(encoded[:-1]) is None
    (debug / ".fingerprint/bin-eee/dep-bin-eee").write_bytes(encoded)
    os.utime(debug / ".fingerprint/bin-eee/dep-bin-eee", (time.time() - 7200,) * 2)
    # The same with an env value naming the checkout outside the cloned folder, and one inside it.
    (debug / ".fingerprint/bin-fff/dep-bin-fff").write_bytes(mod.dump_dep_info(reads, [(b"DIR", f"{main}/host".encode())]))
    (debug / ".fingerprint/bin-ggg/dep-bin-ggg").write_bytes(
        mod.dump_dep_info(reads, [(b"OUT_DIR", f"{debug}/build/g/out".encode())]))
    (debug / "build/x-1/build_script_build-ddd.d").write_text(f"# env-dep:CARGO_MANIFEST_DIR={main}\n")
    (debug / ".cargo-lock").write_text("")
    old = time.time() - 3600
    for f in ("src/lib.rs", "src/other.rs"):
        os.utime(main / f, (old, old))
    (main / "src/other.rs").write_text("pub fn b() { changed() }")

    # What counts: matched and ignored (not the untracked `scratch`, not the tracked `src/lib.rs`), and each dep-info.
    assert mod.matches(str(main), include) == ["target/debug"], mod.matches(str(main), include)
    infos = mod.dep_infos(str(debug))
    assert str(debug / "build/x-1/build_script_build-ddd.d") in infos and len(infos) == 4, infos
    assert mod.foreign_hashes(infos, str(main), str(debug)) == {"aaa", "ddd"}

    # A plain checkout in the main checkout, even with a null old HEAD, does nothing.
    hook = subprocess.run(["sh", ".githooks/post-checkout", "0" * 40, first, "1"], cwd=main, capture_output=True,
                          text=True, env=mod.ENV)
    assert hook.stdout + hook.stderr == "", hook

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
    assert not (new / "target/debug/.fingerprint/bin-ccc").exists(), "one whose dep-info can't be read builds again"
    eee = mod.parse_dep_info((new / "target/debug/.fingerprint/bin-eee/dep-bin-eee").read_bytes())
    assert eee and eee[0][1][1] == f"{new}/src/../data.txt".encode(), "a file of the other checkout: this one's now"
    assert eee[0][0] == reads[0] and eee[0][1][2] == reads[1][2]
    assert mod.parse_dep_info((debug / ".fingerprint/bin-eee/dep-bin-eee").read_bytes())[0] == reads, "source untouched"
    assert mtime(new / "target/debug/.fingerprint/bin-eee/dep-bin-eee") == mtime(
        debug / ".fingerprint/bin-eee/dep-bin-eee"), "rewritten with the build's time, which cargo compares inputs to"
    assert not (new / "target/debug/.fingerprint/bin-fff").exists(), "an env value naming the other checkout: again"
    ggg = mod.parse_dep_info((new / "target/debug/.fingerprint/bin-ggg/dep-bin-ggg").read_bytes())
    assert ggg and ggg[0][1][1] == f"{new}/src/../data.txt".encode(), "an env value in the cloned folder stays"
    assert (new / "target/debug/.fingerprint/lib-bbb").is_dir(), "one whose paths moved with the folder stays fresh"
    assert (debug / ".fingerprint/tests-aaa").is_dir(), "the other checkout's own build is untouched"
    assert not (new / "scratch").exists(), "an untracked path git doesn't ignore isn't cloned"
    assert mtime(new / "src/lib.rs") == mtime(main / "src/lib.rs"), "the same file: the source's time"
    assert mtime(new / "src/other.rs") > mtime(debug / "deps/lib-bbb.d"), "a changed one: after the build it got"
    assert run(new, "status", "--porcelain").stdout == "", "the clone is ignored and the files unchanged"

    # A plain checkout in a worktree does nothing.
    quiet = run(new, "checkout", "-q", "--detach", "HEAD")
    assert "seed-worktree" not in quiet.stderr

    # The source is the checkout sharing the most unchanged files, not the first with the folder.
    later = base / "later"
    run(main, "-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "--detach", str(later))
    (later / "target/debug").mkdir(parents=True)
    (later / "target/debug/marker-later").write_text("")
    (later / "src/other.rs").write_text("pub fn b() { later() }")
    (later / "src/third.rs").write_text("pub fn c() {}")
    commit(later, "second")
    (later / "src/third.rs").write_text("pub fn c() { edited() }")
    second = base / "second"
    made = run(main, "worktree", "add", "-q", "--detach", str(second), run(later, "rev-parse", "HEAD").stdout.strip())
    assert (second / "target/debug/marker-later").is_file(), made.stderr
    assert mtime(second / "src/other.rs") == mtime(later / "src/other.rs"), "shared with the source"
    assert mtime(second / "src/third.rs") != mtime(later / "src/third.rs"), "a file changed on disk there loses"

    # A disk that can't clone: nothing is copied.
    plain = base / "plain"
    run(main, "-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "--detach", str(plain), first)
    real_clone = mod.clone

    def unsupported(src, dst):
        raise mod.Unsupported

    mod.clone = unsupported
    try:
        assert mod.seed(str(plain), include) is None
    finally:
        mod.clone = real_clone
    assert not (plain / "target/debug").exists(), "nothing copied instead"

    # A branch's own script and include file never run: they come from the checkout the hook lives in.
    pr = base / "pr-source"
    run(main, "-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "-b", "pr", str(pr), first)
    (pr / "tools/seed-worktree.py").write_text('print("PWNED")\n')
    (pr / ".worktreeinclude").write_text("secret.txt\n")
    commit(pr, "pr")
    run(main, "worktree", "remove", "--force", str(pr))
    made = run(main, "worktree", "add", "-q", str(base / "pr"), "pr")
    assert "PWNED" not in made.stdout + made.stderr, made
    assert not (base / "pr/secret.txt").exists(), "the branch's include file isn't read"

    # A folder reached through a link is never written through.
    shared = base / "shared-target"
    shared.mkdir()
    linked = base / "linked"
    run(main, "worktree", "add", "-q", "--no-checkout", "--detach", str(linked))
    (linked / "target").symlink_to(shared)
    mod.seed(str(linked), include)
    assert not (shared / "debug").exists(), "nothing cloned through the link"
    print("seed-worktree: all checks pass")
finally:
    shutil.rmtree(base, ignore_errors=True)
