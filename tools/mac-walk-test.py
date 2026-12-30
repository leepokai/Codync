"""Self-check for mac-walk.py: python3 tools/mac-walk-test.py"""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("mac_walk", pathlib.Path(__file__).with_name("mac-walk.py"))
mw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mw)

SWIFT, HOST, WINDOW = "apps/ios/App/ChatView.swift", "host/src/service/unix.rs", "apps/desktop/src/main/window.ts"
RUST = '#[cfg(target_os = "macos")]\nfn plist() {\n    one();\n}\n\nfn unit() {\n    two();\n}\n'
WINDOWS = "export const bar = isMac ? 28 : 0\nexport const wide = 900\n"
with tempfile.TemporaryDirectory() as tmp:
    env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
    github, here = pathlib.Path(tmp, "github"), pathlib.Path(tmp, "here")
    mw.host_tests.ROOT = here

    def sh(*args, cwd=here):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null", *args],
                              cwd=cwd, check=True, capture_output=True, text=True, env=env).stdout.strip()

    def commit(**files):
        """The commit that writes these files, `__` for a slash in their names."""
        for name, text in files.items():
            file = here / name.replace("__", "/")
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)
        sh("add", "-A")
        sh("commit", "-qm", "x")
        return sh("rev-parse", "HEAD")

    def put(path, text):
        return commit(**{path.replace("/", "__"): text})

    here.mkdir()
    sh("init", "-q", "--bare", "-b", "dev", str(github))
    sh("init", "-q", "-b", "dev")
    sh("remote", "add", "origin", str(github))
    PROJECT = "    MARKETING_VERSION: 2.67.0\n    IPHONEOS_DEPLOYMENT_TARGET: 27.0\n"
    XCODE = "\t\t\t\tMARKETING_VERSION = 2.67.0;\n\t\t\t\tSWIFT_VERSION = 6.0;\n"
    for path, text in ((SWIFT, "one"), (HOST, RUST), (WINDOW, WINDOWS), ("apps/project.yml", PROJECT), ("apps/Codync.xcodeproj/project.pbxproj", XCODE)):
        base = put(path, text)

    # What only a Mac builds: the iPhone app and what is built with it, the desktop app's and the host's own code for macOS.
    # Not the texts every client shows, a page, a version bump, or the rest of a file.
    for path, text, own in [
        (SWIFT, "two", True),
        ("apps/ios/Kit/Tests/CodyncKitTests/ChatTests.swift", "x", True),
        ("apps/ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json", "{}", False),
        ("apps/ios/Kit/Sources/CodyncKit/Resources/Announcements/2.67.0.json", "{}", False),
        ("apps/ios/AGENTS.md", "x", False),
        ("apps/ios/README.md", "x", False),
        ("apps/shared/Config/links.json", "{}", False),
        ("apps/speech-apple/Sources/main.swift", "x", True),
        ("apps/project.yml", PROJECT.replace("2.67.0", "2.68.0"), False),
        ("apps/project.yml", PROJECT.replace("27.0\n", "27.1\n"), True),
        ("apps/Codync.xcodeproj/project.pbxproj", XCODE.replace("2.67.0", "2.68.0"), False),
        ("apps/Codync.xcodeproj/project.pbxproj", XCODE.replace("6.0", "6.4"), True),
        ("apps/desktop/resources/entitlements.mac.plist", "x", True),
        ("apps/desktop/resources/mac/helper.sh", "x", True),
        (WINDOW, WINDOWS.replace("28", "32"), True),
        (WINDOW, WINDOWS.replace("900", "960"), False),
        ("apps/desktop/src/main/window.test.ts", "platform('darwin')", False),
        ("apps/android/app/src/main/kotlin/Chat.kt", "x", False),
        (HOST, RUST.replace("one()", "uno()"), True),
        (HOST, RUST.replace("two()", "due()"), False),
        ("docs/macos.md", "x", False),
    ]:
        sh("checkout", "-q", "--detach", base)
        assert mw.files(base, put(path, text)) == ([path] if own else []), (path, text)

    # The walk of a branch that left dev before dev went on.
    sh("push", "-q", "origin", f"{base}:refs/heads/dev")
    sh("checkout", "-q", "-B", "feat/x", base)
    walked = commit(**{SWIFT.replace("/", "__"): "two", HOST.replace("/", "__"): RUST.replace("one()", "uno()")})
    other = put("host/src/hub.rs", "fn a() {}\n")
    again = put(SWIFT, "three")
    sh("checkout", "-q", "--detach", base)
    sh("push", "-q", "origin", f"{put('apps/ios/App/Other.swift', 'x')}:refs/heads/dev", f"{again}:refs/heads/feat/x")
    fetched, git_run = [], mw.run
    mw.run = lambda *command: fetched.append(command) or git_run(*command)
    own = [SWIFT, HOST]
    # A gate on a Mac asks for nothing of a change no other computer asked about, and reads nothing for it.
    mw.host_tests.MAC = True
    assert mw.waiting(walked, {}) == [] == fetched
    assert mw.waiting(walked, {walked: "PENDING"}) == own
    mw.host_tests.MAC = False
    assert mw.waiting(walked, {}) == own and len(fetched) == 2
    # Walked once, it stays walked until that code changes again.
    assert mw.waiting(walked, {walked: "SUCCESS"}) == [] == mw.waiting(other, {walked: "SUCCESS"})
    assert mw.waiting(again, {walked: "SUCCESS", other: "PENDING"}) == own
    assert mw.waiting(again, {walked: "SUCCESS", again: "SUCCESS"}) == []
    assert mw.waiting(base, {}) == [], "a branch with nothing of a Mac's"
    # A head pushed from another computer is one this checkout doesn't have yet.
    there = pathlib.Path(tmp, "there")
    sh("clone", "-q", "-b", "feat/x", str(github), str(there))
    (there / "host/src/hub.rs").write_text("fn b() {}\n")
    sh("commit", "-qam", "x", cwd=there)
    sh("push", "-q", "origin", "HEAD", cwd=there)
    assert mw.waiting(sh("rev-parse", "HEAD", cwd=there), {again: "SUCCESS"}) == []

    # The command: what each computer does with the same line.
    said, plan = [], {"maestro": ["chat"], "wholeSuite": False, "specs": []}

    def answered(*command):
        if command[0] == "git":
            return git_run(*command)
        if command[0] == "node":
            assert command[-2:] == ("--only", ",".join(own)), command
            return json.dumps({"e2e": plan})
        if command[:3] == ("gh", "pr", "view"):
            return json.dumps({"headRefOid": walked, "headRefName": "feat/x", "isCrossRepository": outside})
        said.append(command)
        return "{}"

    def told(*args):
        """What `mac-walk.py 7 <args>` prints, and how it refuses (None when it doesn't)."""
        out, sys.argv = io.StringIO(), ["mac-walk.py", "7", *args]
        with contextlib.redirect_stdout(out):
            try:
                mw.main()
            except SystemExit as e:
                return out.getvalue(), str(e)
        return out.getvalue(), None

    mw.run, outside = answered, False
    os.chdir(here)
    out, refused = told()
    assert refused is None and "send_message to bot:<id>" in out and "python3 tools/mac-walk.py 7" in out and f"`feat/x` at {walked}" in out, out
    assert "only a Mac can walk it" in told("--passed", "all")[1] and said == []
    mw.host_tests.MAC = True
    assert f"check out its head, {walked}" in told()[1], "another commit is checked out"
    sh("checkout", "-q", "feat/x")
    sh("reset", "-q", "--hard", walked)
    out, refused = told()
    assert refused is None and "--tags chat" in out and "ui-screenshots/run.mjs ios" in out and "tools/host-tests.py" in out and "npm run e2e" not in out, out
    assert "The Swift tests of what it changes" in out
    assert "maintainer" not in out
    # Someone else's code runs on a Mac once the maintainer said so: both computers are told, the Mac in its message too.
    outside = True
    assert "once the maintainer approved it" in told()[0]
    mw.host_tests.MAC = False
    first, _, letter = told()[0].partition("comes back by itself:")
    assert "Once the maintainer approved it, send this" in first and "once the maintainer approved it" in letter, letter
    mw.host_tests.MAC = True
    plan = {"maestro": [], "wholeSuite": False, "specs": ["e2e/tray.spec.ts"]}
    assert "npm run e2e -- e2e/tray.spec.ts'" in told()[0]
    (here / SWIFT).write_text("changed")
    assert "nothing uncommitted" in told("--passed", "all")[1]
    sh("checkout", "-q", "--", SWIFT)
    # The host's own tests for macOS leave a record of their own: without it the walk isn't whole.
    assert f"the tests of {HOST} haven't passed here" in told("--passed", "all")[1] and said == []
    mw.host_tests.record(walked)
    out, refused = told("--passed", "chat flows, " + "x" * 200)
    assert refused is None and "recorded" in out and len(said) == 1, (out, refused)
    assert f"repos/leepokai/Codync/statuses/{walked}" in said[0] and {"state=success", "context=walk on a Mac"} < set(said[0]), said
    assert len(said[0][-1].removeprefix("description=")) == 140, "GitHub takes 140 characters"
    # Nothing of a Mac's: nothing to do, on any computer.
    walked = base
    assert "nothing to walk" in told()[0]
    # The host's code alone picks neither the iPhone nor its tests.
    own, plan = [HOST], {"maestro": [], "wholeSuite": False, "specs": []}
    alone = mw.steps(7, own)
    assert "tools/host-tests.py" in alone and "Swift" not in alone and "ui-screenshots" not in alone, alone
    os.chdir(pathlib.Path(__file__).parent)
print("ok")
