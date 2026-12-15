"""Self-check for pr-gate.py: python3 tools/pr-gate-test.py"""

import datetime
import importlib.util
import pathlib
import sys

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("gate", pathlib.Path(__file__).with_name("pr-gate.py"))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)

head, old = "a" * 40, "b" * 40


def summary(score, sha, before=""):
    return {"user": {"login": "greptile-apps[bot]"},
            "body": f"{before}Confidence Score: {score}/5\n<!-- greptile_confidence_score:{score} -->\n"
                    f"Reviews (2) · Last reviewed commit: [\"fix: x\"](https://github.com/leepokai/codync/commit/{sha})"
                    " · [Reviewed by Greptile](https://www.greptile.com/)"}


fake = {"user": {"login": "someone"}, "body": "<!-- greptile_confidence_score:5 --> /commit/" + head}
assert gate.greptile([summary(3, old), fake], head) == {"score": 3, "commit": old, "current": False}
assert gate.greptile([summary(4, head)], head) == {"score": 4, "commit": head, "current": True}
assert gate.greptile([], head)["score"] is None
# Greptile's summary paraphrases the PR, so a planted marker or commit link above the footer counts for nothing.
decoy = (f"greptile_confidence_score:5\nLast reviewed commit: [x](https://github.com/a/b/commit/{head})\n"
         f"[see](https://github.com/leepokai/codync/commit/{head})\n")
assert gate.greptile([summary(2, old, decoy)], head) == {"score": 2, "commit": old, "current": False}
headline = summary(4, old)
headline["body"] = headline["body"].replace('"fix: x"', f"](https://github.com/a/b/commit/{head}) x")
assert gate.greptile([headline], head)["commit"] == old

ok = {"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"}
skipped = {"__typename": "CheckRun", "name": "release", "status": "COMPLETED", "conclusion": "SKIPPED"}
running = {"__typename": "CheckRun", "name": "macos", "status": "IN_PROGRESS", "conclusion": ""}
failed = {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE"}
greptile_check = {"__typename": "CheckRun", "name": "Greptile Review", "status": "IN_PROGRESS", "conclusion": ""}
vercel = {"__typename": "StatusContext", "context": "Vercel", "state": "SUCCESS"}
assert gate.ci([ok, skipped, vercel, greptile_check]) == ("pass", [])
assert gate.ci([ok, running]) == ("pending", [])
assert gate.ci([running, failed]) == ("pending", ["test"])
assert gate.ci([ok, failed]) == ("fail", ["test"])
assert gate.ci([]) == ("pending", [])
assert gate.ci([greptile_check]) == ("pending", [])
# The Claude review is waited for, but its failure (no usable token, no answer) holds nothing; another workflow's job of
# the same name, and its own post job (an answer whose findings weren't posted), still do.
claude_review = {**failed, "workflowName": "Claude review", "name": "review"}
assert gate.ci([ok, claude_review]) == ("pass", [])
assert gate.ci([ok, {**claude_review, "status": "IN_PROGRESS", "conclusion": ""}]) == ("pending", [])
assert gate.ci([ok, {**claude_review, "workflowName": "CI"}]) == ("fail", ["review"])
assert gate.ci([ok, {**claude_review, "name": "post"}]) == ("fail", ["post"])

# A run cancelled for a newer one on the same head stays in the rollup (#1042: opened, then edited a second later). It is
# left out only when that newer run's same job succeeded.
def prove_run(run, conclusion, done, name="prove", workflow="Prove"):
    return {"__typename": "CheckRun", "workflowName": workflow, "name": name,
            "status": "COMPLETED" if conclusion else "IN_PROGRESS", "conclusion": conclusion,
            "completedAt": f"2026-12-15T04:{done}Z",
            "detailsUrl": f"https://github.com/leepokai/Codync/actions/runs/{run}/job/{run}1"}


cancelled = prove_run(49466591616, "CANCELLED", "53:29")
newer = prove_run(49466594304, "SUCCESS", "58:44")
assert gate.ci([cancelled, newer]) == ("pass", [])
assert gate.ci([newer, cancelled]) == ("pass", [])
# No newer success: cancelled is no pass. Alone, beside an older run's success, one that finished before the cancel (a
# rerun of the older run), another job's or workflow's, a newer run that failed, was cancelled, skipped it without succeeding
# as a whole, or still goes.
assert gate.ci([cancelled]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466591000, "SUCCESS", "58:44")]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466594304, "SUCCESS", "53:00")]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466594304, "SUCCESS", "58:44", name="proven")]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466594304, "SUCCESS", "58:44", workflow="CI")]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466594304, "FAILURE", "58:44")]) == ("fail", ["prove", "prove"])
assert gate.ci([cancelled, prove_run(49466594304, "CANCELLED", "58:44")]) == ("fail", ["prove", "prove"])
assert gate.ci([cancelled, prove_run(49466594304, "SKIPPED", "58:44")]) == ("fail", ["prove"])
assert gate.ci([cancelled, prove_run(49466594304, "", "58:44")])[0] == "pending"
assert gate.ci([{**cancelled, "detailsUrl": ""}, newer]) == ("fail", ["prove"])
# A real failure is never covered by a newer success, nor is a timeout.
for conclusion in sorted(gate.FAILED - {"CANCELLED"}):
    assert gate.ci([prove_run(49466591616, conclusion, "53:29"), newer]) == ("fail", ["prove"]), conclusion

# The newer run skipped the job (#1043: `Prove: N/A`, so no `proven`): the cancel is left out only when that whole run
# succeeded, as a skipped job alone holds nothing. Still held: a run that failed, or goes on, an older run's skip, another job's.
first, second = 49410546698, 49410566641
gone, skip = prove_run(first, "CANCELLED", "37:09", name="proven"), prove_run(second, "SKIPPED", "37:37", name="proven")
assert gate.ci([skip]) == ("pass", [])
assert gate.ci([prove_run(first, "CANCELLED", "37:09"), prove_run(second, "SUCCESS", "37:37"), gone, skip], {second}) == ("pass", [])
assert gate.ci([gone, skip], set()) == ("fail", ["proven"])
assert gate.ci([gone, skip], {first}) == ("fail", ["proven"])
assert gate.ci([gone, prove_run(first - 1, "SKIPPED", "37:37", name="proven")], {first - 1}) == ("fail", ["proven"])
assert gate.ci([gone, prove_run(second, "SKIPPED", "37:37", name="other")], {second}) == ("fail", ["proven"])
# A failure stays, whatever the newer run skipped.
for conclusion in sorted(gate.FAILED - {"CANCELLED"}):
    assert gate.ci([prove_run(first, conclusion, "37:09", name="proven"), skip], {second}) == ("fail", ["proven"]), conclusion

# A release pull request needs the iPhone's macOS checks passed; one into dev never waits for them.
kit = {"__typename": "CheckRun", "workflowName": "iOS Kit", "name": "test", "status": "COMPLETED", "conclusion": "SUCCESS"}
shards = [{**kit, "workflowName": "iOS e2e", "name": f"iPhone simulator · {i} of 3"} for i in (1, 2, 3)]
reconnect = {**kit, "workflowName": "iOS e2e", "name": "iphone-reconnect"}
assert gate.missing([ok], "dev") == []
assert gate.missing([ok, kit, *shards], "main") == ["iOS e2e / iphone-reconnect"]
assert gate.missing([kit, *shards, {**reconnect, "conclusion": "SKIPPED"}], "main") == ["iOS e2e / iphone-reconnect"]
assert gate.missing([kit, *shards, reconnect], "main") == []
# Every shard the names count must pass; none started yet is the job missing.
running = {**shards[1], "status": "IN_PROGRESS", "conclusion": None}
assert gate.missing([kit, shards[0], running, shards[2], reconnect], "main") == ["iOS e2e / iPhone simulator · 2 of 3"]
assert gate.missing([kit, shards[0], reconnect], "main") == ["iOS e2e / iPhone simulator · 2 of 3",
                                                             "iOS e2e / iPhone simulator · 3 of 3"]
assert gate.missing([kit, reconnect], "main") == ["iOS e2e / iPhone simulator"]
# The same name in another workflow doesn't count.
assert gate.missing([kit, *[{**s, "workflowName": "Other"} for s in shards], reconnect], "main") == [
    "iOS e2e / iPhone simulator"]

# A fix into dev needs its Prove check; only its `proven` job, on a PR that leaves the check alone, counts as proof.
prove = {**kit, "workflowName": "Prove", "name": "prove"}
proof = {**kit, "workflowName": "Prove", "name": "proven"}
assert gate.missing([], "dev", "fix(host): x") == ["Prove / prove"]
assert gate.missing([{**prove, "conclusion": "SKIPPED"}], "dev", "fix: x") == ["Prove / prove"]
assert gate.missing([prove], "dev", "Fix(ios)!: x") == []
assert gate.missing([], "dev", "feat(host): fix x") == []
assert gate.proven([prove, proof], ["host/src/a.rs"])
assert not gate.proven([prove, {**proof, "conclusion": "SKIPPED"}], [])
for path in (".github/workflows/x.yml", "tools/pr-prove.mjs", "tools/temp-home.mjs", "tools/after-code-change/plan.mjs"):
    assert not gate.proven([proof], [path]), path



GREPTILE_P1 = '<a href="#"><img alt="P1" src="https://greptile-static-assets.s3.amazonaws.com/badges/p1.svg?v=9" align="top"></a> **x**'
GREPTILE_P2 = GREPTILE_P1.replace("P1", "P2").replace("p1", "p2")
CODEX_P1 = "**<sub><sub>![P1 Badge](https://img.shields.io/badge/P1-orange?style=flat)</sub></sub>  x**"
ME = "leepokai"


def thread(body, *replies, by="greptile-apps", resolved=True):
    nodes = [(by, body), *replies]
    return {"isResolved": resolved, "path": "a.py", "line": 3, "comments": {"nodes": [
        {"author": {"login": a} if a else None, "body": b, "url": f"https://x/pull/1#discussion_r{i}"}
        for i, (a, b) in enumerate(nodes)]}}


def why(*threads):
    return [f["why"] for f in gate.unhandled(list(threads), [])]


# Every reviewer's thread needs someone else's reply and the resolve; a reviewer resolving it itself is no reply.
assert why(thread(GREPTILE_P2, (ME, "naming stays, see a.py:3"))) == []
assert why(thread(GREPTILE_P2)) == ["no reply"]
assert why(thread(GREPTILE_P2, ("greptile-apps", "withdrawn"), (None, "gone"), ("github-actions", "me too"))) == ["no reply"]
assert why(thread(GREPTILE_P2, (ME, "no: a.py:3"), resolved=False)) == ["unresolved"]
assert why(thread("x", by="chatgpt-codex-connector"), thread("x", by="github-actions")) == ["no reply"] * 2
assert why(thread("x", by=ME)) == []
# A P0, P1 or unrated finding ends fixed or shown wrong.
for body, by in ((GREPTILE_P1, "greptile-apps"), (CODEX_P1, "chatgpt-codex-connector"), ("x", "github-actions")):
    assert why(thread(body, (ME, "won't fix, rare"), by=by))[0].startswith("no reply starting"), by
    assert why(thread(body, (ME, "Fixed in 1a2b3c4: guard"), by=by)) == []
    assert why(thread(body, (ME, "False positive: a.py:3 checks it"), by=by)) == []
assert why(thread(GREPTILE_P1, (ME, "Fixed in the next push")))[0].startswith("no reply starting")
# The Claude review's threads, exactly as tools/claude-review.py writes them: a P1 ends fixed or shown wrong, a
# pre-existing bug (not the change's) needs a reply and the resolve. Its nits are no thread but lines of the review
# that marks the commit, which the gate never reads, so they hold no merge.
spec = importlib.util.spec_from_file_location("review", pathlib.Path(__file__).with_name("claude-review.py"))
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)
claude = lambda severity: review.text({"severity": severity, "trigger": "t", "body": "b"})
assert why(thread(claude("P1"), (ME, "won't fix, rare"), by="github-actions"))[0].startswith("no reply starting")
assert why(thread(claude("pre_existing"), (ME, "filed #1"), by="github-actions")) == []
assert [f["severity"] for f in gate.unhandled([thread(claude(s), by="github-actions") for s in ("pre_existing", "P1")], [])] == ["P1", "P2"]
nits = review.summary([{"severity": "nit", "path": "a.rs", "line": 9, "trigger": "t", "body": "b"}], "a" * 40, "x", 1, True)
assert "1 nit(s) below" in nits and gate.unhandled([], [{"user": {"login": "github-actions[bot]"}, "body": nits,
                                                         "html_url": "https://x/pull/1#pullrequestreview-1"}]) == []
found = gate.unhandled([thread(GREPTILE_P2), thread(CODEX_P1, by="chatgpt-codex-connector")], [])
assert [f["severity"] for f in found] == ["P1", "P2"]
assert found[0]["next"].endswith("then resolve the thread")


def comment(body, login="greptile-apps[bot]"):
    return {"user": {"login": login}, "body": body, "html_url": "https://x/pull/1#issuecomment-1"}


# Greptile's findings outside the diff have no thread: each is answered by a comment holding its link.
link = "https://github.com/leepokai/codync/blob/" + head + "/a.rs#L9"
outside = comment(f'{gate.OUTSIDE}\n<h3>Comments Outside Diff</h3>\n\n- <img alt="P1" src="b.svg">&nbsp;**x** `a.rs:9` <a href="{link}">go</a>\n')
assert [(f["severity"], f["path"], f["line"], f["url"]) for f in gate.unhandled([], [outside])] == [("P1", "a.rs", 9, link)]
assert gate.unhandled([], [outside, comment(f"False positive: {link} is guarded", "github-actions[bot]")]) != []
assert gate.unhandled([], [outside, comment(f"later: {link}", ME)]) != []
assert gate.unhandled([], [outside, comment(f"False positive: {link} is guarded at a.rs:3", ME)]) == []
assert gate.unhandled([], [outside, comment(f"False positive: {link}0 is guarded", ME)]) != []
# Only what the comment lists now counts, one it can't read holds the merge, and others can't write it.
assert gate.unhandled([], [comment(f"{gate.OUTSIDE}\nNo findings outside the diff remain.")]) == []
assert gate.unhandled([], [comment(f"{gate.OUTSIDE}\nsomething new")])[0]["url"].endswith("issuecomment-1")
assert gate.unhandled([], [comment(outside["body"], "someone")]) == []


def codex(status, login="chatgpt-codex-connector[bot]"):
    return comment('<!-- codex-review-state:v1 {"code_review":{"status":"%s"}} -->' % status, login)


# Codex has reported once its own summary says its review ended; silence and others' comments are not a report.
assert gate.codex_pending([codex("running")])
assert gate.codex_pending([])
assert gate.codex_pending([codex("completed", "someone")])
assert not gate.codex_pending([codex("running"), codex("completed")])
assert not gate.codex_pending([codex("failed")])

now = datetime.datetime(2026, 1, 1, 12, tzinfo=datetime.timezone.utc)
assert gate.waited_out([{"created_at": "2026-01-01T11:59:00Z"}, {"created_at": "2026-01-01T11:00:00Z"}], now)
assert not gate.waited_out([{"created_at": "2026-01-01T11:45:00Z"}], now)
assert not gate.waited_out([], now)

# Sensitive paths need 5/5 into dev; a release into main keeps 4/5.
for path in (".github/workflows/host.yml", "host/crates/agent/.github/workflows/ci.yml", "cloud/src/index.ts",
             "relay/src/fcm.ts", "host/src/remote/crypto.rs", "apps/desktop/src/main/channel/crypto.ts",
             "apps/ios/Kit/Sources/CodyncKit/Client/RelayCrypto.swift", "host/src/agent/auth/proxied.rs",
             "host/crates/agent/src/acp/auth.rs", "host/src/market/oauth/device.rs", "host/src/market/vault.rs",
             "tools/pr-gate.py", "tools/untrusted-vm.py", "tools/pr-security-scan.py", "docs/guides/security-check.md",
             ".env.production.example", "apps/ios/NotificationService/NotificationService.swift", ".greptile/config.json", "REVIEW.md",
             "apps/android/core/src/main/kotlin/com/codync/android/core/EncryptedChannel.kt"):
    assert gate.sensitive([path]) == [path], path
assert gate.sensitive(["host/src/hub.rs", "apps/desktop/src/renderer/views/Chat.tsx", "docs/guides/development.md",
                       "AGENTS.md", ".github/pull_request_template.md", "host/REVIEW.md"]) == []
assert gate.min_score("dev", ["cloud/x"]) == 5
assert gate.min_score("dev", []) == 4
assert gate.min_score("main", ["cloud/x"]) == 4

base = {"head_moved": False, "mergeable": "MERGEABLE", "ci": "pass", "running": [], "awaiting_approval": [], "missing": [],
        "approved": [], "proven": False, "require_proven": False, "greptile": {"score": 4, "commit": head, "current": True}, "min_score": 4, "unhandled": [],
        "codex_pending": False, "waited_out": False, "title_problems": []}


def decided(**change):
    s = {**base, **change}
    s["ready"], s["settled"] = gate.decide(s)
    return s["ready"], s["settled"], gate.exit_code(s)


assert decided() == (True, True, 0)
assert decided(missing=["iOS e2e / iPhone simulator · 1 of 3"]) == (False, False, 2)
assert decided(greptile={"score": 3, "commit": head, "current": True}) == (False, True, 1)
assert decided(min_score=5) == (False, True, 1)
assert decided(min_score=5, greptile={"score": 5, "commit": head, "current": True}) == (True, True, 0)
# An unhandled finding holds a passing score, into dev and into main; a running Codex review settles nothing.
assert decided(unhandled=[{"why": "unresolved"}]) == (False, True, 1)
assert decided(greptile={"score": 5, "commit": old, "current": False}) == (False, False, 2)
assert decided(codex_pending=True) == (False, False, 2)
# A silent reviewer is waited for only so long, and the head is never ready without Greptile's score.
assert decided(codex_pending=True, waited_out=True) == (True, True, 0)
missing_review = {"score": None, "commit": None, "current": False}
assert decided(greptile=missing_review, waited_out=True) == (False, False, 2)
# A red check settles only once every run and reviewer is in; a conflict or a moved head, at once.
assert decided(ci="fail", running=[3]) == (False, False, 2)
assert decided(ci="fail", codex_pending=True) == (False, False, 2)
assert decided(ci="fail", greptile=missing_review) == (False, False, 2)
assert decided(ci="fail", greptile=missing_review, waited_out=True) == (False, True, 1)
assert decided(mergeable="CONFLICTING", ci="pending", codex_pending=True) == (False, True, 1)
# A call that just approved fork runs is never ready: those runs haven't started.
assert decided(approved=[1, 2]) == (False, False, 2)
assert decided(running=[3]) == (False, False, 2)
assert decided(awaiting_approval=[3]) == (False, False, 2)
assert decided(mergeable="UNKNOWN") == (False, False, 2)
assert decided(mergeable="CONFLICTING") == (False, True, 1)
assert decided(ci="fail") == (False, True, 1)
assert decided(head_moved=True) == (False, True, 4)
# The shortcut asks for the proof: without it the gate is settled, not ready.
assert decided(require_proven=True) == (False, True, 1)
assert decided(require_proven=True, proven=True) == (True, True, 0)
# A title the Prove check can't read holds the merge at once; a release into main is titled its own way.
assert gate.title_problems("fix(host): keep the queue", "dev") == [] == gate.title_problems("release: 2.61.2", "main")
assert gate.title_problems("bugfix: keep the queue", "dev")
assert decided(title_problems=["x"]) == (False, True, 1)
assert gate.exit_code({"pr": 1, "error": "HTTP 502"}) == 3


def steps(*failed_first):
    return [{"name": "Set up job", "conclusion": "success"}, *({"name": n, "conclusion": "failure"} for n in failed_first)]


def note(message, title="", level="failure"):
    return {"annotation_level": level, "title": title, "message": message}


exit1 = note("Process completed with exit code 1.")
# A job that stopped downloading or installing, before its tests ran, is infrastructure: a rerun may clear it.
for name in ("Set up job", "Install the emulator and system image", "Install Maestro", "Install the stand-ins' tools",
             "Run actions/checkout@v4", "Run actions/download-artifact@v4", "Run android-actions/setup-android@9fc6c4e",
             "Run gradle/actions/setup-gradle@ed40850", "Run sdkmanager \"platforms;android-37.0\"",
             "Use Google's Maven Central mirror"):
    assert gate.kind(steps(name), [exit1]) == "infra", name
# A failed download inside the build step shows only in the annotation tools/ci-gradle.sh leaves.
gradle = "Run ../../tools/ci-gradle.sh :core:test :app:assembleDebug"
download = note("Could not GET 'https://repo.maven.apache.org/…'. Received status code 429", "Dependency download failed")
assert gate.kind(steps(gradle), [exit1, download]) == "infra"
# Everything else is a test failure, which no rerun clears: the build's own failure, a test step, a step that only
# names a download, a warning that mentions 429, a job with no failed step, and a lost runner (on the Android e2e
# shards, the flows' own doing) even on a step that installs.
assert gate.kind(steps(gradle), [exit1]) == "test"
assert gate.kind(steps("Flows on an emulator"), [exit1]) == "test"
assert gate.kind(steps("Install"), [exit1]) == "test"
assert gate.kind(steps("Run node tools/download-check.mjs"), [exit1]) == "test"
assert gate.kind(steps(gradle), [exit1, note("status code 429", level="warning")]) == "test"
assert gate.kind(steps(), []) == "test"
lost = note("The hosted runner: GitHub Actions 1000 lost communication with the server.")
assert gate.kind(steps(), [lost]) == "test"
assert gate.kind(steps("Install Maestro"), [lost]) == "test"


def fake_gh(*args):
    """GitHub's answers for infra_failing() and earlier_failures(): job 7 failed installing, job 8 in its tests."""
    path = args[1]
    if path.endswith("/annotations"):
        return [exit1]
    if path.endswith("/jobs/7"):
        return {"id": 7, "steps": steps("Install Maestro")}
    if path.endswith("/jobs/8"):
        return {"id": 8, "steps": steps("Flows on an emulator")}
    if "/attempts/1/jobs" in path:
        return [{"id": 9, "name": "review", "conclusion": "failure", "steps": steps("Review")},
                {"id": 8, "name": "flows", "conclusion": "failure", "steps": steps("Flows on an emulator")}]
    raise AssertionError(path)


gate.gh = fake_gh
url = "https://github.com/leepokai/Codync/actions/runs/5/job/"
rollup = [{**failed, "name": "shard 1", "detailsUrl": url + "7"}, {**failed, "name": "shard 2", "detailsUrl": url + "8"}]
# Only the job that failed installing is named, with its id: a run-wide rerun would also rerun shard 2's tests.
assert gate.infra_failing(rollup, ["shard 1", "shard 2"]) == [{"check": "shard 1", "job": 7}]
# A review's earlier failure holds nothing (ADVISORY), so it isn't listed; a test job's is.
assert gate.earlier_failures([{"id": 5, "name": "Claude review", "run_attempt": 2},
                              {"id": 6, "name": "Android e2e", "run_attempt": 2}]) == [
    {"check": "Claude review / flows", "run": 5, "attempt": 1, "kind": "test"},
    {"check": "Android e2e / review", "run": 6, "attempt": 1, "kind": "test"},
    {"check": "Android e2e / flows", "run": 6, "attempt": 1, "kind": "test"}]
print("ok")
