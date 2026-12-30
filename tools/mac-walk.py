#!/usr/bin/env python3
"""The walk on a Mac of code only a Mac builds, for a change made on Linux or Windows
(docs/guides/test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds).

python3 tools/mac-walk.py <pr>                        what to do now, on this computer
python3 tools/mac-walk.py <pr> --passed '<what ran>'  on the Mac, once all of it passed there

No other computer builds the iPhone app or runs what the host and the desktop app do on macOS alone, and no pull request
into dev meets a macOS machine in CI. So the merge gate (tools/pr-gate.py), run anywhere but on a Mac, holds a pull
request that changes such code (files()) until a Mac has walked it: --passed sets the commit status CONTEXT on the head,
which counts until a later commit changes that code again (waiting()). The gate leaves the status pending on the head it
holds, so a gate run on a Mac asks as well. A change made on a Mac was walked there before its pull request: its gate
finds no such status and asks nothing.
Without --passed this prints the message a Mac needs, and on that Mac what to run.
"""

import argparse
import importlib.util
import json
import pathlib
import re
import subprocess
import sys

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("host_tests", pathlib.Path(__file__).with_name("host-tests.py"))
host_tests = importlib.util.module_from_spec(spec)
spec.loader.exec_module(host_tests)
# The gate asks about commits, which this script's own checkout can fetch, so it may run from any folder; main() is about
# the checkout it is run in.
TOOLS = pathlib.Path(__file__).resolve().parent
host_tests.ROOT = TOOLS.parent
git = host_tests.git

REPO = "leepokai/Codync"
CONTEXT = "walk on a Mac"
# The iPhone app, what is built with it, and the desktop app's files for macOS that don't say so in their name (those
# that do are in host-tests.py's macos()). The texts in it are every client's.
APPLE = re.compile(r"^apps/(ios/(?!.*/Resources/(Languages|Announcements)/)|ios-screenshots/|Codync\.xcodeproj/|project\.yml$"
                   r"|speech-apple/|desktop/resources/(mac/|entitlements))")
# A changed line of the desktop app that says what it does on macOS.
DESKTOP = re.compile(r"^apps/desktop/src/(?!.*\.test\.tsx?$).*\.tsx?$")
DARWIN = re.compile(r"^[+-].*\b(darwin|isMac|macDev)\b", re.M)
LONG = "python3 tools/run-long.py --limit"
OUTSIDE = "It is someone else's code, which runs on a Mac only once the maintainer approved it (docs/guides/security-check/outside-code.md#running-outside-code)."


def files(since, head, paths=("apps", "host")):
    """What changed between two commits, among `paths`, of the code only a Mac builds."""
    macos = set(host_tests.macos(since, head, paths))
    return [p for p in host_tests.changed(since, head, paths) if not p.endswith(".md")
            and (p in macos or APPLE.search(p) or DESKTOP.match(p) and DARWIN.search(git("diff", "-U0", since, head, "--", p)))]


def run(*command):
    """A command's output. The merge gate puts its own in place, so that a network call that hangs ends in its time."""
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def branch_files(head):
    """What `head`'s branch changed of that code, since it left dev."""
    run("git", "-C", str(host_tests.ROOT), "fetch", "-q", "origin", "dev", head)
    return files(host_tests.fork_point("origin/dev", head), head)


def waiting(head, walks):
    """The files a Mac has to walk before `head` may merge. `walks`: the state of CONTEXT on each of the pull request's
    commits that has it; a Mac asks only when one does."""
    if host_tests.MAC and not walks:
        return []
    own = branch_files(head)
    passed = [sha for sha, state in walks.items() if state == "SUCCESS"]
    return [] if not own or any(not files(sha, head, own) for sha in passed) else own


def say(head, state, text):
    """Set the status CONTEXT on `head`, with as much of the text as GitHub takes."""
    run("gh", "api", "-X", "POST", f"repos/{REPO}/statuses/{head}", "-f", f"state={state}", "-f", f"context={CONTEXT}", "-f", f"description={text[:140]}")


def shown(paths, most=3):
    return ", ".join(paths[:most]) + (f" and {len(paths) - most} more" if len(paths) > most else "")


def message(pr, view):
    """What anyone without a Mac does: the message for one."""
    outside = view["isCrossRepository"]
    return f"""{'Once the maintainer approved it, send' if outside else 'Send'} this to a Codync bot on a Mac (list_bots, then send_message to bot:<id>); its answer comes back by itself:

Please walk pull request #{pr} of {REPO} on your Mac: it was made on a computer that can't build all of it.{' ' + OUTSIDE if outside else ''} In a worktree of `{view['headRefName']}` at {view['headRefOid']}, run `python3 tools/mac-walk.py {pr}`: it lists what to run there and how to record that it passed. Change and push nothing. Answer with what passed or failed, and the evidence.

With no bot on a Mac, say in your report that this walk is missing, and leave the pull request open."""


def steps(pr, own):
    """What to run on this Mac for these files, as tools/after-code-change/plan.mjs picks it for a change of them alone."""
    e2e = json.loads(run("node", str(TOOLS / "after-code-change/plan.mjs"), "--dir", str(host_tests.ROOT), "--only", ",".join(own)))["e2e"]
    out = []
    if any(p.endswith(".swift") for p in own):
        out.append("The Swift tests of what it changes, which nobody could run while writing it: docs/guides/development.md#component-checks")
    if e2e["maestro"]:
        out.append(f"The iPhone app: {LONG} 5400 -- 'node tools/maestro-run.mjs --minutes 30 --tags {','.join(e2e['maestro'])}'")
    if any(p.startswith("apps/ios") for p in own):
        out.append(f"Its screens, each changed one looked at: {LONG} 1800 -- 'node tools/ui-screenshots/run.mjs ios'")
    if e2e["wholeSuite"] or e2e["specs"]:
        out.append(f"The macOS app: {LONG} 3000 -- 'cd apps/desktop && npm run e2e{'' if e2e['wholeSuite'] else ' -- ' + ' '.join(e2e['specs'])}'")
    if any(p.startswith("host/") for p in own):
        out.append(f"The host's Rust for macOS: {LONG} 3000 -- 'python3 tools/host-tests.py'")
    return "\n".join([*(f"- {step}" for step in out), "", "How a walk is done: docs/guides/test-stack/e2e-checks.md. Once all of it passed:",
                      f"python3 tools/mac-walk.py {pr} --passed '<what ran>'"])


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("pr", type=int)
    p.add_argument("--passed", metavar="WHAT RAN", help="record that all of it passed on this Mac")
    a = p.parse_args()
    host_tests.ROOT = host_tests.toplevel(pathlib.Path.cwd())
    view = json.loads(run("gh", "pr", "view", str(a.pr), "--repo", REPO, "--json", "headRefOid,headRefName,isCrossRepository"))
    head = view["headRefOid"]
    own = branch_files(head)
    if not own:
        print(f"mac-walk: pull request #{a.pr} changes no code only a Mac builds: nothing to walk")
        return
    print(f"Pull request #{a.pr} changes code only a Mac builds: {shown(own)}." + (f" {OUTSIDE}" if view["isCrossRepository"] else ""))
    if not host_tests.MAC:
        if a.passed:
            sys.exit("mac-walk: only a Mac can walk it")
        print(message(a.pr, view))
        return
    if git("rev-parse", "HEAD").strip() != head or git("status", "--porcelain"):
        sys.exit(f"mac-walk: check out its head, {head} of `{view['headRefName']}`, with nothing uncommitted: only that commit counts")
    if not a.passed:
        print(steps(a.pr, own))
        return
    if left := host_tests.untested(head, "origin/dev"):
        sys.exit(f"mac-walk: the tests of {shown(left)} haven't passed here: {LONG} 3000 -- 'python3 tools/host-tests.py'")
    say(head, "success", a.passed)
    print(f"mac-walk: recorded on {head[:7]}; the merge gate asks again only when that code changes")


if __name__ == "__main__":
    main()
