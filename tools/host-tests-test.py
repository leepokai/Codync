"""Self-check for host-tests.py: python3 tools/host-tests-test.py"""

import importlib.util
import itertools
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("host_tests", pathlib.Path(__file__).with_name("host-tests.py"))
ht = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ht)

# What a branch changed picks its tests: a crate whole, a host module's unit tests, a test file's binary.
assert ht.filterset(["host/crates/agent/src/pi.rs"]) == "package(codync-agent)"
assert ht.filterset(["host/src/chat/manage.rs", "host/src/hub.rs", "host/src/chat/send.rs"]) == (
    "(package(codync-host) & test(/^chat::/)) | (package(codync-host) & test(/^hub::/))")
assert ht.filterset(["host/tests/turns_e2e.rs"]) == "binary_id(codync-host::turns_e2e)"
# What every test goes through runs the whole workspace.
for path in ("host/Cargo.toml", "host/Cargo.lock", "host/src/main.rs", "host/tests/common/mod.rs", "host/vendor/x/a.rs",
             "host/crates/nope/src/a.rs", "host/README.md"):
    assert ht.filterset([path]) is None, path
assert ht.command([]) is None
# A module with no test of its own selects none: that passes (nextest's default fails it), so its pass is recorded.
assert ht.command(["host/src/hub.rs"])[-3:] == ["-E", "(package(codync-host) & test(/^hub::/))", "--no-tests=pass"]
assert "-E" not in ht.command(["host/Cargo.toml"])

# In CI one machine runs the parts a change picks, and several share the whole suite; nothing under host/ takes none.
assert ht.machines([]) == []
assert ht.machines(["host/src/hub.rs", "host/tests/turns_e2e.rs"]) == [1]
assert ht.machines(["host/src/hub.rs", "host/Cargo.toml"]) == [1, 2, 3, 4]
assert ht.command(["host/Cargo.toml"], "2/4")[-2:] == ["--partition", "slice:2/4"]
# The final run's machines are listed in the workflow itself: as many, each running its own share.
workflow = pathlib.Path(__file__).parents[1].joinpath(".github/workflows/host.yml").read_text()
assert f"machine: {ht.machines(['host/Cargo.toml'])}\n        of: [{ht.MACHINES}]\n" in workflow, "host.yml's `test` job has another number of machines than MACHINES"
assert "--partition slice:${{ matrix.machine }}/${{ matrix.of }}\n" in workflow

# --check: a commit is pushable when it changes nothing under host/, or a recorded pass covers its host/.
with tempfile.TemporaryDirectory() as tmp:
    env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}

    def sh(*args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null",
                               *args], cwd=tmp, check=True, capture_output=True, text=True, env=env).stdout.strip()

    def commit(path, text):
        file = pathlib.Path(tmp, path)
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        sh("add", "-A")
        sh("commit", "-qm", path)
        return sh("rev-parse", "HEAD")

    sh("init", "-q", "-b", "dev")
    base = commit("README.md", "x")
    ht.ROOT = pathlib.Path(tmp)
    docs = commit("docs/a.md", "a")
    assert ht.check(docs, base) == 0
    rules = commit("host/AGENTS.md", "rule")
    assert ht.check(rules, base) == 0, "agent instructions need no host tests"
    host = commit("host/src/hub.rs", "fn a() {}")
    assert ht.check(host, base) == 1
    ht.record(host)
    assert ht.check(host, base) == 0
    later_docs = commit("docs/b.md", "b")
    assert ht.check(later_docs, base) == 0, "a docs commit after a recorded pass needs no new run"
    later_host = commit("host/src/hub.rs", "fn b() {}")
    assert ht.check(later_host, base) == 1, "a later host change needs its own run"
    back = commit("host/src/hub.rs", "fn a() {}")
    assert ht.check(back, base) == 0, "a host/ that passed before, even on another commit, needs no new run"
    bumped = commit("host/Cargo.toml", '[package]\nname = "codync-host"\nversion = "2.0.0"\n')
    record_point = commit("host/Cargo.toml", '[package]\nname = "codync-host"\nversion = "2.0.1"\n')
    assert ht.check(record_point, bumped) == 0, "a version bump alone needs no host tests (tools/bump-version.py)"
    dep = commit("host/Cargo.toml", '[package]\nname = "codync-host"\nversion = "2.0.1"\n[dependencies]\nx = "1"\n')
    assert ht.check(dep, record_point) == 1, "a manifest change beyond its version does"
    assert ht.toplevel(pathlib.Path(tmp, "host")).resolve() == pathlib.Path(tmp).resolve(), \
        "the tested checkout is the one the command runs in, not the script's own"

# A pass covers only the host/ the tests started on. Runs the whole script, with a `node` that stands in for the queue
# and for the tests: the "tests" pass, after doing what $WHILE_WAITING and $WHILE_TESTING say.
with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as bin_dir:
    env = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
    env |= {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
            "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t", "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}"}
    stub = pathlib.Path(bin_dir, "node")
    stub.write_text("""#!/bin/sh
set -e
case "$*" in
  *work-queue.mjs*) cd "$REPO"; eval "$WHILE_WAITING" ;;
  *temp-home.mjs*) printf '%s\\n' "$*" >> "$REPO/.git/ran"; cd "$REPO"; eval "$WHILE_TESTING" ;;
esac
""")
    stub.chmod(0o755)
    pathlib.Path(bin_dir, "cargo-nextest").symlink_to(stub)
    source = pathlib.Path(tmp, "host/src/hub.rs")
    source.parent.mkdir(parents=True)
    commits = itertools.count(1)
    ht.ROOT = pathlib.Path(tmp)

    def git(*args):
        return subprocess.run(["git", *args], cwd=tmp, check=True, capture_output=True, text=True, env=env).stdout.strip()

    def run(testing="", waiting="", dirty=None):
        """Runs the host tests of a new commit to hub.rs (then `dirty` written over it, uncommitted); what it printed."""
        source.write_text(f"fn n{next(commits)}() {{}}")
        git("add", "-A")
        git("commit", "-qm", "host")
        if dirty:
            source.write_text(dirty)
        r = subprocess.run([sys.executable, pathlib.Path(__file__).with_name("host-tests.py"), "--base", "base"], cwd=tmp,
                           capture_output=True, text=True, env={**env, "REPO": tmp, "WHILE_TESTING": testing, "WHILE_WAITING": waiting})
        assert r.returncode == 0, r.stderr
        return r.stdout

    git("init", "-q", "-b", "dev")
    git("commit", "-q", "--allow-empty", "-m", "base")
    git("branch", "base")

    out = run()
    assert ht.passed("HEAD") and "recorded for the pre-push hook" in out, out

    out = run(testing="echo 'fn untested() {}' > host/src/hub.rs; git commit -qam later")
    assert not ht.passed("HEAD"), "a commit made while the tests ran was never tested"
    assert not ht.passed("HEAD~1"), "nor is it known which of the two the tests were built from"
    assert "HEAD moved" in out and "host-tests.py --base base" in out, out

    out = run(dirty="fn tested() {}", testing="git commit -qam later")
    assert not ht.passed("HEAD") and "HEAD moved" in out, out

    out = run(testing="cp host/src/hub.rs .git/kept; echo 'fn x() {}' > host/src/hub.rs; cp .git/kept host/src/hub.rs")
    assert not ht.passed("HEAD"), "an edit put back before the end may have been what the tests were built from"
    assert "host/src/hub.rs" in out and "host-tests.py --base base" in out, out

    out = run(testing="echo 'fn new() {}' > host/src/new.rs")
    assert not ht.passed("HEAD") and "host/src/new.rs" in out, out
    source.with_name("new.rs").unlink()

    out = run(testing="echo x > notes.md")
    assert ht.passed("HEAD"), "a file outside host/ is no part of what was tested"

    out = run(dirty="fn uncommitted() {}")
    assert not ht.passed("HEAD") and "uncommitted changes" in out, out

    # One machine's share is a part of the tests: on a computer it runs nothing, so it can't record a pass.
    git("checkout", "-q", ".")
    source.write_text("fn share() {}")
    git("commit", "-qam", "share")
    share = subprocess.run([sys.executable, pathlib.Path(__file__).with_name("host-tests.py"), "--base", "base", "--machine", "1/4"], cwd=tmp,
                           capture_output=True, text=True, env={**env, "REPO": tmp, "WHILE_TESTING": "", "WHILE_WAITING": ""})
    assert share.returncode == 2 and "--machine needs --since" in share.stderr and not ht.passed("HEAD"), share

    # CI tests a pull request's merge commit: only what it changed against its base, not what the base got meanwhile. A
    # machine of its own waits for no turn (the queue's stand-in would fail here) and leaves no record.
    def ci(*args):
        return subprocess.run([sys.executable, pathlib.Path(__file__).with_name("host-tests.py"), "--since", "HEAD^1", *args], cwd=tmp,
                              check=True, capture_output=True, text=True, env={**env, "REPO": tmp, "WHILE_TESTING": "", "WHILE_WAITING": "exit 1"}).stdout

    git("checkout", "-q", ".")
    git("checkout", "-qb", "change")
    source.with_name("chat.rs").write_text("fn change() {}")
    git("add", "-A")
    git("commit", "-qm", "change")
    git("checkout", "-q", "dev")
    source.write_text("fn meanwhile() {}")
    git("commit", "-qam", "meanwhile")
    git("merge", "-q", "--no-ff", "-m", "merge", "change")
    assert ci("--machines") == "[1]\n"
    ci("--machine", "1/1")
    picked = pathlib.Path(tmp, ".git/ran").read_text().splitlines()[-1]
    assert "test(/^chat::/)" in picked and "hub" not in picked, picked
    assert not ht.passed("HEAD"), "a pass in CI is nothing for the pre-push hook"
    git("commit", "-q", "--allow-empty", "-m", "docs")
    assert ci("--machines") == "[]\n" and "nothing under host/ changed" in ci("--machine", "1/1")

    # What changes while it waits for its turn is tested, so it counts.
    out = run(waiting="mkdir -p host/tests; echo 'fn t() {}' > host/tests/a_e2e.rs; git add -A; git commit -qm waited")
    assert ht.passed("HEAD"), out
    assert "binary_id(codync-host::a_e2e)" in pathlib.Path(tmp, ".git/ran").read_text().splitlines()[-1], \
        "the tests are picked from what is there when they start"
print("ok")
