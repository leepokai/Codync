"""Self-check for host-tests.py: python3 tools/host-tests-test.py"""

import importlib.util
import itertools
import os
import pathlib
import re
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

# A module only macOS builds says so in its name: only_macos() reads the file that changed, not the one that declares it.
for path in ht.git("ls-files", "host/*.rs", ":!host/vendor").splitlines():
    for marks, name in re.findall(r"((?:^[ \t]*#\[.*\]\n)+)[ \t]*(?:pub(?:\([a-z ]+\))? )?mod (\w+);", (ht.ROOT / path).read_text(), re.M):
        assert "macos" in f"{path} {name}" or not ht.ONLY_MACOS.search(marks), (
            f"{path}: call `mod {name}` something with `macos` in it, or a push from a Mac won't ask for its tests")

# In CI the first machine runs all of what a change picks, and all of them share the whole suite.
picked, whole = ["host/src/hub.rs", "host/tests/turns_e2e.rs"], ["host/src/hub.rs", "host/Cargo.toml"]
assert ht.command(picked, "1/4") == ht.command(picked) and ht.command(picked, "2/4") is None and ht.command([], "1/4") is None
for machine in ("1/4", "4/4"):
    assert ht.command(whole, machine) == [*ht.command(whole), "--partition", f"slice:{machine}"], machine
# In host.yml every machine of a push (`changed`) and of the final run (`test`) has a share of its own, and no share is missing.
workflows = pathlib.Path(__file__).parents[1] / ".github/workflows"
host = (workflows / "host.yml").read_text()
for lines in ("machine: [1, 2, 3, 4]\n    runs-on: ubuntu-latest", "MACHINE: ${{ matrix.machine }}/${{ strategy.job-total }}\n",
              "machine: [1, 2, 3, 4]\n        of: [4]\n", "--partition slice:${{ matrix.machine }}/${{ matrix.of }}\n"):
    assert host.count(lines) == 1, f"host.yml shares the suite otherwise than this test knows: {lines}"
# `changed` runs wherever the whole suite waits for the final run, or a push would show none of its host tests.
deferrable = re.search(r"DEFERRABLE: \$\{\{ (.+) \}\}\n", (workflows / "final-run.yml").read_text())[1]
assert f"if: inputs.since || github.event.action != 'labeled' && {deferrable}\n" in host, "host.yml's `changed` and final-run.yml's DEFERRABLE differ"
# A machine whose tests are skipped passes, so only the pick's word may skip a step after it.
steps = re.split(r"^      - ", re.search(r"^  changed:\n.*?^  \w+:\n", host, re.M | re.S)[0], flags=re.M)[1:]
said = ('        run: |\n          needed=$(python3 tools/host-tests.py --since "$SINCE" --machine "$MACHINE" --needed)\n'
        '          echo "needed=$needed" | tee -a "$GITHUB_OUTPUT"\n')
pick = next((n for n, step in enumerate(steps) if "id: pick\n" in step and step.endswith(said)), None)
assert pick is not None, "no step of host.yml's `changed` says whether the machine is needed"
conditions = [re.findall(r"^ *if: (.+)", step, re.M) for step in steps[pick:]]
assert conditions == [[]] + [["steps.pick.outputs.needed == 'true'"]] * len(conditions[1:]), f"host.yml's `changed` may skip its tests: {conditions}"
assert 'run: python3 tools/host-tests.py --since "$SINCE" --machine "$MACHINE"\n' in steps[-1], "host.yml's `changed` runs no tests"

# A Mac tests what a branch changed of the code only macOS runs, and a push from it needs a pass of that; the cloud tests the rest.
UNIX = """use std::io;

/// Shared.
fn shared() {
    one();
}

/// A Mac's own.
#[cfg(target_os = "macos")]
fn plist() {
    two();
}

#[cfg(not(target_os = "macos"))]
fn unit() {
    three();
}

#[cfg(target_os = "macos")]
impl Driver for Screen {
    fn list(
        &self,
    ) -> u8 {
        four()
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn size() {
    five();
}

fn opener(
    target: &str,
) -> &str {
    if cfg!(target_os = "macos") { "open" } else { "xdg-open" }
}

#[cfg(test)]
mod tests {
    #[test]
    fn everywhere() {
        six();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac() {}
}
"""
WATCHDOG = '#![cfg(target_os = "macos")]\n\nuse std::io;\n\nfn a() {\n    one();\n}\n'
MANIFEST = """[package]
name = "codync-host"

[dependencies]
serde = "1"

[target.'cfg(target_os = "macos")'.dependencies]
keyring = "3"
libc = "1"

[target.'cfg(windows)'.dependencies]
winapi = "1"
"""
with tempfile.TemporaryDirectory() as tmp:
    env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}

    def sh(*args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null",
                               *args], cwd=tmp, check=True, capture_output=True, text=True, env=env).stdout.strip()

    def write(path, text):
        file = pathlib.Path(tmp, path)
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def commit(path, text):
        write(path, text)
        sh("add", "-A")
        sh("commit", "-qm", path)
        return sh("rev-parse", "HEAD")

    ht.ROOT, ht.MAC = pathlib.Path(tmp), True
    unix, watchdog, manifest = "host/src/service/unix.rs", "host/src/watchdog.rs", "host/Cargo.toml"
    sh("init", "-q", "-b", "dev")
    write(unix, UNIX)
    write(watchdog, WATCHDOG)
    base = commit(manifest, MANIFEST)

    for path, text, old, new, own in [
        (unix, UNIX, "one()", "uno()", False),  # the item before a Mac's own
        (unix, UNIX, "two()", "due()", True),
        (unix, UNIX, "three()", "tre()", False),
        (unix, UNIX, "four()", "quattro()", True),
        (unix, UNIX, "five()", "cinque()", True),
        (unix, UNIX, '"open"', '"start"', True),
        (unix, UNIX, "six()", "sei()", True),  # a test beside a Mac's own, in the module both are in
        (unix, UNIX, '#[cfg(target_os = "macos")]\nfn plist', "fn plist", True),
        (watchdog, WATCHDOG, "one()", "uno()", True),  # marked for a Mac at the top of the file alone
        (manifest, MANIFEST, 'serde = "1"', 'serde = "2"', False),
        (manifest, MANIFEST, 'libc = "1"', 'libc = "2"', True),
        (manifest, MANIFEST, 'winapi = "1"', 'winapi = "2"', False),
    ]:
        assert text.count(old) == 1, old
        write(path, text.replace(old, new))
        assert ht.macos(base) == ([path] if own else []), f"{old} -> {new}: {ht.macos(base)}"
        write(path, text)
    profile = "host/crates/sandbox/vendor/codex/base.sbpl"
    write(profile, "(version 1)\n")
    write("host/src/proxy/macos.rs", "fn a() {}\n")
    write("host/src/new.rs", UNIX)
    write("host/src/shared.rs", "fn a() {}\n")
    assert ht.macos(base) == [profile, "host/src/new.rs", "host/src/proxy/macos.rs"], ht.macos(base)
    sh("clean", "-qfd")

    shared = commit("host/src/hub.rs", "fn a() {}\n")
    assert ht.untested(shared, base) == [], "the cloud tests what every system runs"
    own = commit(unix, UNIX.replace("two()", "due()"))
    assert ht.untested(own, base) == [unix]
    ht.MAC = False
    assert ht.untested(own, base) == [], "another system can't run them"
    ht.MAC = True
    ht.record(own)
    assert ht.untested(own, base) == []
    commit("docs/b.md", "b")
    later = commit("host/src/hub.rs", "fn b() {}\n")
    assert ht.untested(later, base) == [], "a later change of anything else keeps the pass"
    again = commit(unix, UNIX.replace("two()", "deux()"))
    assert ht.untested(again, base) == [unix], "a later change of a Mac's own code needs its own run"
    assert ht.untested(commit(unix, UNIX.replace("two()", "due()")), base) == [], "code that passed before needs no new run"
    sh("checkout", "-qb", "theirs", base)
    commit("host/src/proxy/macos.rs", "fn a() {}\n")
    sh("checkout", "-q", "dev")
    sh("merge", "-q", "-m", "merge", "theirs")
    assert ht.untested("HEAD", "theirs") == [], "nor does what came from dev, tested where it was changed"
    assert ht.toplevel(pathlib.Path(tmp, "host")).resolve() == pathlib.Path(tmp).resolve(), \
        "the tested checkout is the one the command runs in, not the script's own"

    # In CI a version bump alone needs no host tests (tools/bump-version.py), nor do agent instructions.
    def versioned(version):
        return MANIFEST.replace('host"', f'host"\nversion = "{version}"')

    before = commit(manifest, versioned("2.0.0"))
    commit("host/AGENTS.md", "rule")
    bumped = commit(manifest, versioned("2.0.1"))
    assert ht.changed(before, bumped) == []
    assert ht.changed(before, commit(manifest, versioned("2.0.1").replace('"1"', '"2"'))) == [manifest]

    # A crate only macOS builds reaches the whole workspace: a Mac runs the parts that have code of its own, not those
    # that only leave it out.
    write("host/src/desktop.rs", '#[cfg(not(target_os = "macos"))]\nfn a() {}\n')
    sh("add", "-A")
    assert ht.macos_parts([unix]) == [unix]
    assert ht.macos_parts([manifest]) == [unix, watchdog], ht.macos_parts([manifest])

# A pass covers only the host/ the tests started on. Runs the whole script as on a Mac, with a `node` that stands in for
# the queue and for the tests: the "tests" pass, after doing what $WHILE_WAITING and $WHILE_TESTING say.
AS = "import runpy, sys; sys.platform = sys.argv[1]; sys.argv = sys.argv[2:]; runpy.run_path(sys.argv[0], run_name='__main__')"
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
    source = pathlib.Path(tmp, "host/src/macos.rs")
    source.parent.mkdir(parents=True)
    commits = itertools.count(1)
    ht.ROOT = pathlib.Path(tmp)

    def git(*args):
        return subprocess.run(["git", *args], cwd=tmp, check=True, capture_output=True, text=True, env=env).stdout.strip()

    def script(*args, system="darwin", testing="", waiting=""):
        return subprocess.run([sys.executable, "-c", AS, system, pathlib.Path(__file__).with_name("host-tests.py"), *args], cwd=tmp,
                              capture_output=True, text=True, env={**env, "REPO": tmp, "WHILE_TESTING": testing, "WHILE_WAITING": waiting})

    def run(testing="", waiting="", dirty=None):
        """Runs the tests of a new commit to macos.rs (then `dirty` written over it, uncommitted); what it printed."""
        source.write_text(f"fn n{next(commits)}() {{}}")
        git("add", "-A")
        git("commit", "-qm", "host")
        if dirty:
            source.write_text(dirty)
        r = script("--base", "base", testing=testing, waiting=waiting)
        assert r.returncode == 0, r.stderr
        return r.stdout

    def passed(commit):
        return ht.passed(commit, ["host/src/macos.rs"])

    git("init", "-q", "-b", "dev")
    git("commit", "-q", "--allow-empty", "-m", "base")
    git("branch", "base")

    out = run()
    assert passed("HEAD") and "recorded for the pre-push hook" in out, out

    out = run(testing="echo 'fn untested() {}' > host/src/macos.rs; git commit -qam later")
    assert not passed("HEAD"), "a commit made while the tests ran was never tested"
    assert not passed("HEAD~1"), "nor is it known which of the two the tests were built from"
    assert "HEAD moved" in out and "host-tests.py --base base" in out, out

    out = run(dirty="fn tested() {}", testing="git commit -qam later")
    assert not passed("HEAD") and "HEAD moved" in out, out

    out = run(testing="cp host/src/macos.rs .git/kept; echo 'fn x() {}' > host/src/macos.rs; cp .git/kept host/src/macos.rs")
    assert not passed("HEAD"), "an edit put back before the end may have been what the tests were built from"
    assert "host/src/macos.rs" in out and "host-tests.py --base base" in out, out

    out = run(testing="echo 'fn new() {}' > host/src/new.rs")
    assert not passed("HEAD") and "host/src/new.rs" in out, out
    source.with_name("new.rs").unlink()

    out = run(testing="echo x > notes.md")
    assert passed("HEAD"), "a file outside host/ is no part of what was tested"

    out = run(dirty="fn uncommitted() {}")
    assert not passed("HEAD") and "uncommitted changes" in out, out

    # One machine's share is a part of the tests: on a computer it runs nothing, so it can't record a pass.
    git("checkout", "-q", ".")
    source.write_text("fn share() {}")
    git("commit", "-qam", "share")
    share = script("--base", "base", "--machine", "1/4")
    assert share.returncode == 2 and "needs --since" in share.stderr and not passed("HEAD"), share

    # Another system has nothing to run, nor a Mac whose branch changed only what every system runs: the cloud does.
    ran = pathlib.Path(tmp, ".git/ran").read_text()
    out = script("--base", "base", system="linux").stdout
    assert "only a Mac runs tests here" in out and "cloud-tests.mjs --rust" in out and not passed("HEAD"), out
    source.with_name("hub.rs").write_text("fn a() {}")
    out = script("--base", "HEAD").stdout
    assert "no code that only macOS runs" in out and "cloud-tests.mjs --rust" in out, out
    assert pathlib.Path(tmp, ".git/ran").read_text() == ran, "nothing ran"
    source.with_name("hub.rs").unlink()

    # CI tests a pull request's merge commit: only what it changed against its base, not what the base got meanwhile. A
    # machine of its own waits for no turn (the queue's stand-in would fail here) and leaves no record.
    def ci(*args):
        r = script("--since", "HEAD^1", *args, system="linux", waiting="exit 1")
        assert r.returncode == 0, r.stderr
        return r.stdout

    git("checkout", "-q", ".")
    git("checkout", "-qb", "change")
    source.with_name("chat.rs").write_text("fn change() {}")
    git("add", "-A")
    git("commit", "-qm", "change")
    git("checkout", "-q", "dev")
    source.write_text("fn meanwhile() {}")
    git("commit", "-qam", "meanwhile")
    git("merge", "-q", "--no-ff", "-m", "merge", "change")
    assert [ci("--machine", f"{n}/4", "--needed") for n in (1, 2, 4)] == ["true\n", "false\n", "false\n"]
    ci("--machine", "1/4")
    picked = pathlib.Path(tmp, ".git/ran").read_text().splitlines()[-1]
    assert "test(/^chat::/)" in picked and "macos" not in picked, picked
    assert not passed("HEAD"), "a pass in CI is nothing for the pre-push hook"
    git("commit", "-q", "--allow-empty", "-m", "docs")
    assert ci("--machine", "1/4", "--needed") == "false\n" and "nothing to run" in ci("--machine", "1/4")

    # What changes while it waits for its turn is tested, so it counts.
    out = run(waiting="mkdir -p host/tests; echo 'fn t() {}' > host/tests/macos_e2e.rs; git add -A; git commit -qm waited")
    assert passed("HEAD"), out
    assert "binary_id(codync-host::macos_e2e)" in pathlib.Path(tmp, ".git/ran").read_text().splitlines()[-1], \
        "the tests are picked from what is there when they start"
print("ok")
